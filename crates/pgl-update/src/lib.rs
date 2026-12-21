//! The Playergency Launcher's own updater (stage 4 A).
//!
//! Portable: nothing here assumes Linux outside the `cfg(unix)` / `cfg(windows)` parts of [`install`], and the
//! crate builds without its `http` feature for the Windows compile check.

pub mod backend;
pub mod channel;
pub mod complete;
#[cfg(feature = "http")]
pub mod http;
pub mod install;
pub mod manifest;
pub mod schedule;
pub mod version;

pub use backend::{UpdateBackend, UpdateError};
pub use channel::{Channel, InstallKind, Mode};
pub use manifest::{Found, Offer, PublicKey};
pub use version::Version;

/// What a manifest's `target` must say for this build.
pub const TARGET: &str = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    "linux-x86_64"
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    "linux-aarch64"
} else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
    "windows-x86_64"
} else if cfg!(all(target_os = "windows", target_arch = "aarch64")) {
    "windows-aarch64"
} else {
    "unsupported"
};

/// The channel file of `channel` for a build of `target`: `<channel>.json` for linux-x86_64 (the first target; the
/// name every Linux launcher already reads), `<channel>-<target>.json` for any other (`test-windows-x86_64.json`; `test-linux-aarch64.json`, `test-windows-aarch64.json`), so each platform and CPU
/// reads the manifest of its own binary.
pub fn channel_file(channel: &str, target: &str) -> String {
    if target == "linux-x86_64" {
        format!("{channel}.json")
    } else {
        format!("{channel}-{target}.json")
    }
}

/// The release key's minisign public key (the private half is held by the release manager, never in the repository;
/// scripts/release.sh signs with it). A fork builds with its own: `PGL_UPDATE_PUBKEY=<base64 line>`.
pub const DEFAULT_PUBKEY: &str = "RWT4Q3YlABQqr6Rqb/YmGd+Xb/Rav2qBgcyTz5d19kUbWaw89pJa5Wy4";

/// The public channels' update folder: GitHub Releases of `Playergency/launcher`. The channel
/// files are the assets of one fixed release, tag `updates` (a prerelease, so it is never "latest"), replaced per
/// publish; each version's files are the assets of its own release `v<version>`, on the same origin.
pub const GITHUB_BASE_URL: &str =
    "https://github.com/Playergency/launcher/releases/download/updates";

/// Where GitHub sends a release download (`github.com/…/releases/download/…` answers 302): redirect targets of a
/// GitHub channel only, never a first URL (a manifest naming one is refused: [`manifest::check`]'s origin rule).
/// `release-assets` seen (`curl -sI` on a public release asset); `objects` is the older name.
pub const GITHUB_ASSET_ORIGINS: [&str; 2] = [
    "https://release-assets.githubusercontent.com",
    "https://objects.githubusercontent.com",
];

/// Where one channel's updates come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateHost {
    /// The folder of the channel files (`<base>/<channel file>`); the manifest's downloads must be on its origin.
    pub base: String,
    /// Other origins a download may be redirected to (`https://host[:port]`); the base's own origin always may.
    pub redirect_origins: Vec<String>,
    /// A private host: the install's read token goes to its origin. A public host never gets a token.
    pub private: bool,
}

impl UpdateHost {
    pub fn private(base: &str) -> UpdateHost {
        UpdateHost {
            base: base.to_string(),
            redirect_origins: Vec::new(),
            private: true,
        }
    }
}

/// The private channels' update folders, a build-time setting (`PGL_PRIVATE_CHANNELS="test=https://host/folder"`,
/// several separated by spaces or commas), read with the install's read token. Our private release scripts set it;
/// a public build has none, so it knows only the public channels.
pub fn private_channels() -> &'static str {
    option_env!("PGL_PRIVATE_CHANNELS").unwrap_or("")
}

/// The folder `spec` (the format of [`private_channels`]) names for channel code `code`, if any. Only https URLs
/// count; anything else is ignored.
pub fn private_base(spec: &str, code: &str) -> Option<String> {
    spec.split([',', ' ', '\n'])
        .filter_map(|e| e.trim().split_once('='))
        .find(|(c, u)| *c == code && u.starts_with("https://") && u.len() > "https://".len())
        .map(|(_, u)| u.trim_end_matches('/').to_string())
}

/// The update host of `channel`, compiled in (the host is set per channel): every public channel (`stable`) on GitHub
/// Releases; a private channel (`test`) only where the build was given its folder ([`private_channels`]), else
/// `None` and that channel cannot check. A build with `PGL_UPDATE_URL` (a fork, a private mirror) reads every
/// channel from that one private folder.
pub fn update_host(channel: Channel) -> Option<UpdateHost> {
    update_host_with(channel, option_env!("PGL_UPDATE_URL"), private_channels())
}

fn update_host_with(channel: Channel, fork: Option<&str>, private: &str) -> Option<UpdateHost> {
    if let Some(u) = fork.filter(|u| !u.trim().is_empty()) {
        return Some(UpdateHost::private(u));
    }
    match channel {
        Channel::Test => private_base(private, channel.code()).map(|b| UpdateHost::private(&b)),
        Channel::Stable => Some(UpdateHost {
            base: GITHUB_BASE_URL.to_string(),
            redirect_origins: GITHUB_ASSET_ORIGINS.iter().map(|o| o.to_string()).collect(),
            private: false,
        }),
    }
}

/// The key this build trusts, chosen at compile time, so only that literal is compiled in: scripts/release.sh looks for
/// scripts/release.pub's key in a binary before publishing it (also those it cannot run) and refuses one that trusts
/// another key, e.g. a rehearsal build (scripts/release-rehearsal, a throwaway key through `PGL_UPDATE_PUBKEY`).
const BUILD_PUBKEY: &str = match option_env!("PGL_UPDATE_PUBKEY") {
    Some(k) if !k.trim_ascii().is_empty() => k.trim_ascii(),
    _ => DEFAULT_PUBKEY,
};

/// The public key this build trusts.
pub fn pubkey_text() -> &'static str {
    BUILD_PUBKEY
}

#[cfg(test)]
mod tests {
    #[test]
    fn each_target_reads_its_own_channel_file() {
        assert_eq!(super::channel_file("test", "linux-x86_64"), "test.json");
        assert_eq!(
            super::channel_file("stable", "windows-x86_64"),
            "stable-windows-x86_64.json"
        );
        assert_eq!(
            super::channel_file("test", "linux-aarch64"),
            "test-linux-aarch64.json"
        );
        assert_eq!(
            super::channel_file("stable", "windows-aarch64"),
            "stable-windows-aarch64.json"
        );
    }

    #[test]
    fn public_channels_on_github_private_ones_only_when_the_build_names_them() {
        use super::{Channel, update_host_with};
        let stable = update_host_with(Channel::Stable, None, "").unwrap();
        assert_eq!(
            stable.base,
            "https://github.com/Playergency/launcher/releases/download/updates"
        );
        assert!(!stable.private, "a public host never gets the read token");
        assert!(
            stable
                .redirect_origins
                .iter()
                .all(|o| o.starts_with("https://") && o.ends_with(".githubusercontent.com")),
            "{:?}",
            stable.redirect_origins
        );
        // A public build (no private channels) cannot check the test channel at all.
        assert_eq!(update_host_with(Channel::Test, None, ""), None);
        // A build given the folder reads it as a private host; stable stays public.
        let spec = "test=https://updates.example/folder/1/";
        let test = update_host_with(Channel::Test, None, spec).unwrap();
        assert_eq!(
            test,
            super::UpdateHost::private("https://updates.example/folder/1")
        );
        assert_eq!(
            update_host_with(Channel::Stable, None, spec).unwrap(),
            stable
        );
        // A fork's single folder serves every channel.
        let fork = update_host_with(Channel::Stable, Some("https://mirror.example/u"), "").unwrap();
        assert!(fork.private && fork.base == "https://mirror.example/u");
    }

    #[test]
    fn private_channel_settings_are_parsed_strictly() {
        use super::private_base;
        assert_eq!(private_base("", "test"), None);
        assert_eq!(private_base("stable=https://a.example/x", "test"), None);
        assert_eq!(
            private_base("beta=https://b.example/y, test=https://a.example/x", "test").as_deref(),
            Some("https://a.example/x")
        );
        assert_eq!(
            private_base("test=http://a.example/x", "test"),
            None,
            "https only"
        );
        assert_eq!(private_base("test=", "test"), None);
        assert_eq!(private_base("test", "test"), None);
    }

    #[test]
    fn this_build_names_its_own_target() {
        let want = match (std::env::consts::OS, std::env::consts::ARCH) {
            ("linux", "x86_64") => "linux-x86_64",
            ("linux", "aarch64") => "linux-aarch64",
            ("windows", "x86_64") => "windows-x86_64",
            ("windows", "aarch64") => "windows-aarch64",
            _ => "unsupported",
        };
        assert_eq!(super::TARGET, want);
    }
}
