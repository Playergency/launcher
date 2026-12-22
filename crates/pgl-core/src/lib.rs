//! Core library of the Playergency Launcher.

// Windows: a mode set only on unix (`os`) leaves its trait import unused there.
#![cfg_attr(windows, allow(unused_imports))]

pub mod accounts;
pub mod arm64;
pub mod assets;
pub mod atlauncher;
pub mod auth;
pub mod comfort;
pub mod crashfile;
pub mod curseforge;
pub mod discord;
pub mod download;
pub mod error;
pub mod fabric;
pub mod forge;
mod fsutil;
pub mod gamelang;
pub mod gameres;
pub mod host;
pub mod identity;
pub mod import;
pub mod instance;
pub mod java;
pub mod lan;
pub mod launch;
pub mod launchopts;
pub mod layout;
pub mod legacyfabric;
pub mod loaderfit;
mod logcap;
pub mod manual;
pub mod mmc;
pub mod modcheck;
pub mod modfile;
pub mod modkeys;
pub mod modrinth;
pub mod modules;
pub mod mojang;
pub mod natives;
pub mod neoforge;
pub mod net;
mod optfile;
pub mod optversion;
pub mod ornithe;
pub mod os;
pub mod packact;
pub mod packmove;
pub mod packopts;
pub mod pad;
pub mod padbridge;
pub mod playerdir;
pub mod preflight;
pub mod qr;
pub mod quilt;
mod rezip;
pub mod runlogs;
pub mod secret;
pub mod selfinstall;
pub mod session;
pub mod skin;
pub mod split;
pub mod steam;
pub mod support;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
pub mod testsplit;
pub mod tokens;
pub mod voicechat;
pub mod vr;

/// The launcher's release version: `PGL_VERSION` at build time (every release build stamps it: scripts/release.sh,
/// release-windows.sh, flatpak/build.sh, the Flathub manifest), else the crate's version (a dev or test build). The
/// User-Agent and the game's `${launcher_version}` carry it, so a release names itself as what it is.
pub fn release_version() -> &'static str {
    match option_env!("PGL_VERSION") {
        Some(v) if !v.trim().is_empty() => v,
        _ => env!("CARGO_PKG_VERSION"),
    }
}

pub use accounts::{AccountEntry, AccountStore, Accounts, AccountsLock, CachedProfile, Migrated};
pub use auth::{Auth, AuthError, DeviceCode, MsTokens, Session};
pub use download::{Download, Downloader, Hash, Phase, Progress, verify_file};
pub use error::{Error, ErrorKind, PathError, Result, Service};
pub use fsutil::{spawn_retrying_busy, write_atomic, write_players_file};
pub use host::HostInfo;
pub use instance::{GameModePref, GamescopeOpts, Installed, InstanceConfig};
pub use layout::{Layout, RootLock, safe_join};
pub use net::{AllowedHosts, ClientOpts, Endpoints, http_client};
pub use qr::{QrMatrix, qr_matrix};
pub use secret::Secret;
pub use tokens::{FileStore, MemoryStore, StoredAccount, TokenStore, open_store};

/// Everything an operation needs to reach the network and the data folder.
#[derive(Debug, Clone)]
pub struct Ctx {
    /// Game files and version lists: redirects only to the download and login hosts.
    pub client: reqwest::Client,
    /// The login services (`Auth`): redirects only within the host of the request.
    pub auth_client: reqwest::Client,
    pub ep: Endpoints,
    pub layout: Layout,
    pub dl: Downloader,
}

impl Ctx {
    /// The client follows redirects only to the download and login hosts of `ep`, the login
    /// client only within a request's own host; the downloader fetches only from the
    /// download hosts.
    pub fn new(layout: Layout, ep: Endpoints, opts: ClientOpts) -> Result<Self> {
        let client = http_client(opts, ep.allowed_hosts().union(ep.login_hosts()))?;
        Ok(Self {
            auth_client: net::login_client(opts)?,
            dl: Downloader::new(client.clone(), ep.allowed_hosts()),
            client,
            ep,
            layout,
        })
    }
}
