//! Error types shared by the whole crate.

use crate::os::libc;
use std::{io, path::PathBuf};

/// Why a relative path was refused by `safe_join`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    #[error("path is empty")]
    Empty,
    #[error("path is absolute")]
    Absolute,
    #[error("path contains a parent directory segment")]
    ParentDir,
    #[error("path contains an invalid character")]
    InvalidChar,
}

/// What kind of failure an [`Error`] is, so a UI can pick its message and next step without
/// matching on the error's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// No connection, a timeout, a dropped transfer or a busy server: try again later.
    Network,
    /// The disk (or the user's quota) is full.
    DiskFull,
    /// A server sent something we refuse: wrong hash or size, unsafe path, unparsable data.
    BadServerData,
    /// A local file or setting is wrong (instance config, client ID, data folder).
    LocalConfig,
    /// The saved login is missing, expired, rejected or unusable: sign in again.
    SignInAgain,
    /// The account does not own Minecraft: Java Edition.
    NotOwned,
    /// Mojang has not approved the launcher's app registration yet.
    AppNotApproved,
    /// Something this launcher does not support (an old version format, a missing runtime).
    Unsupported,
    /// Another launcher (or `pgl`) is using the data folder right now: close it, or wait.
    Busy,
    /// A game's interrupted version move cannot be undone right now ([`Error::HalfMoved`]): free its folder, try again.
    HalfMoved,
    Other,
}

/// Which service a network error came from, so a UI can name it ("Modrinth nie odpowiada") instead of blaming the
/// player's internet or the sign-in. Read from the failed request's host; `None` from [`Error::service`] when the
/// host is none of these (a test server, a pack's own host).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    /// Microsoft's and Xbox's sign-in and Minecraft's account service (`api.minecraftservices.com`).
    SignIn,
    /// Mojang's game files, versions, Java and session server.
    Mojang,
    Modrinth,
    CurseForge,
    AtLauncher,
    Fabric,
    Quilt,
    NeoForge,
    Forge,
    Ornithe,
    LegacyFabric,
    Babric,
    /// Maven Central (`repo1.maven.org`, `repo.maven.apache.org`).
    MavenCentral,
    GitHub,
    GitLab,
}

impl Service {
    /// The service a host belongs to (`api.modrinth.com` → Modrinth).
    pub fn of_host(host: &str) -> Option<Service> {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        let under = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
        Some(match () {
            _ if under("login.microsoftonline.com")
                || under("login.live.com")
                || under("xboxlive.com")
                || under("minecraftservices.com") =>
            {
                Service::SignIn
            }
            _ if under("mojang.com") || under("minecraft.net") => Service::Mojang,
            _ if under("modrinth.com") => Service::Modrinth,
            _ if under("curseforge.com") || under("forgecdn.net") => Service::CurseForge,
            _ if under("atlauncher.com") || under("nodecdn.net") => Service::AtLauncher,
            _ if under("fabricmc.net") => Service::Fabric,
            _ if under("quiltmc.org") => Service::Quilt,
            _ if under("neoforged.net") => Service::NeoForge,
            _ if under("minecraftforge.net") => Service::Forge,
            _ if under("ornithemc.net") => Service::Ornithe,
            _ if under("legacyfabric.net") => Service::LegacyFabric,
            _ if under("glass-launcher.net") => Service::Babric,
            _ if under("repo1.maven.org") || under("repo.maven.apache.org") => {
                Service::MavenCentral
            }
            _ if under("github.com") || under("githubusercontent.com") => Service::GitHub,
            _ if under("gitlab.com") => Service::GitLab,
            _ => return None,
        })
    }

    /// The service's own name, the same in every language.
    pub fn name(self) -> &'static str {
        match self {
            Service::SignIn => "Microsoft",
            Service::Mojang => "Mojang",
            Service::Modrinth => "Modrinth",
            Service::CurseForge => "CurseForge",
            Service::AtLauncher => "ATLauncher",
            Service::Fabric => "Fabric",
            Service::Quilt => "Quilt",
            Service::NeoForge => "NeoForge",
            Service::Forge => "Forge",
            Service::Ornithe => "Ornithe",
            Service::LegacyFabric => "Legacy Fabric",
            Service::Babric => "Babric",
            Service::MavenCentral => "Maven Central",
            Service::GitHub => "GitHub",
            Service::GitLab => "GitLab",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("http error: {}", http_text(.0))]
    Http(#[from] reqwest::Error),
    /// The Java the player chose for the game (`InstanceConfig::java_path`) does not run or does not fit the game.
    #[error("{0}")]
    ChosenJava(String),
    #[error("{url}: unexpected status {status}")]
    Status { url: String, status: u16 },
    #[error("{url}: hash mismatch (expected {expected}, got {actual})")]
    HashMismatch {
        url: String,
        expected: String,
        actual: String,
    },
    #[error("{url}: size mismatch (expected {expected} bytes, got {actual})")]
    SizeMismatch {
        url: String,
        expected: u64,
        actual: u64,
    },
    #[error("unsafe path: {0}")]
    Path(#[from] PathError),
    #[error("cannot parse {what}: {source}")]
    Parse {
        what: String,
        #[source]
        source: serde_json::Error,
    },
    /// Data from a server that is refused (not a hash or size mismatch, which have their own
    /// variants).
    #[error("refused server data: {0}")]
    BadData(String),
    /// An archive or pack refused whole over one file name (a path out of the game folder, a name Windows cannot
    /// hold, the launcher's own file, a link): `name` is that entry, already made safe to show ([`shown_name`]),
    /// `why` in plain English. A UI names the entry from `name` in its own words.
    #[error("refused file name {name:?}: {why}")]
    UnsafeName { name: String, why: String },
    /// A version or runtime this launcher does not support.
    #[error("not supported: {0}")]
    Unsupported(String),
    /// Two mods that cannot load together, and no older versions that could (`modrinth::solve`): `by` declares
    /// it (Fabric's `breaks`, or a dependency at another version), `other` is the mod it is about.
    #[error("{by} does not work with {other}, and no older version of either fixes it")]
    Incompatible { by: String, other: String },
    /// The solver gave up trying older versions: it downloaded `mib` MiB in `secs` seconds, past its budget
    /// (`modrinth::solve::MAX_BYTES`, `MAX_TIME`).
    #[error(
        "trying older versions stopped after {mib} MiB and {secs} s: change fewer mods at once"
    )]
    SolverBudget { mib: u64, secs: u64 },
    /// The saved account file cannot be used (wrong mode or owner, a symlink, not parseable).
    /// `Display` only says to sign in again; the detail (path, mode) is in the field, for logs.
    #[error("the saved login cannot be used – sign in again")]
    Account(String),
    #[error("configuration: {0}")]
    Config(String),
    /// Too little free space for a copy the launcher must make first (a pack's version move backs up its worlds,
    /// `crate::packmove`): `need` bytes, `free` on the target's file system.
    #[error("not enough free disk space: {need} bytes needed, {free} free")]
    NoSpace { need: u64, free: u64 },
    /// An interrupted version move whose renamed folders cannot be put back now (a program holds the game's folder, a
    /// read-only disk): they are whole in `kept`, their only copy, and the game must not start (`crate::packmove`).
    #[error("an interrupted version move cannot be undone yet: the game's files are in {}", kept.display())]
    HalfMoved { kept: PathBuf },
    /// The data folder's lock (the path) is held by another process.
    #[error("the data folder is in use by another Playergency Launcher or pgl ({})", .0.display())]
    Locked(PathBuf),
    #[error("login: {0}")]
    Auth(#[from] crate::auth::AuthError),
    /// Steam's `shortcuts.vdf` cannot be read (a local file).
    #[error("steam shortcuts file: {0}")]
    Vdf(#[from] crate::steam::vdf::VdfError),
}

impl Error {
    /// [`Error::UnsafeName`] of the raw entry name `raw` (shown through [`shown_name`]).
    pub fn unsafe_name(raw: &str, why: impl Into<String>) -> Error {
        Error::UnsafeName {
            name: shown_name(raw),
            why: why.into(),
        }
    }
}

/// The most characters of a file name [`shown_name`] keeps.
pub const SHOWN_NAME_MAX: usize = 80;

/// A file name from an archive as a message may show it: control characters and the invisible direction and
/// formatting marks (which can make a name read as another) left out, at most [`SHOWN_NAME_MAX`] characters (the
/// start and the end kept, `…` between: the end is the file's own name).
pub fn shown_name(raw: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
    };
    let kept: Vec<char> = raw.chars().filter(|&c| !hidden(c)).collect();
    if kept.len() <= SHOWN_NAME_MAX {
        return kept.into_iter().collect();
    }
    let tail = SHOWN_NAME_MAX / 2;
    let head = SHOWN_NAME_MAX - tail - 1;
    let mut out: String = kept[..head].iter().collect();
    out.push('…');
    out.extend(&kept[kept.len() - tail..]);
    out
}

/// reqwest's text, plus the reason for a refused redirect (reqwest keeps it in the source).
fn http_text(e: &reqwest::Error) -> String {
    match std::error::Error::source(e) {
        Some(why) if e.is_redirect() => format!("{e}: {why}"),
        _ => e.to_string(),
    }
}

impl Error {
    /// The service whose request failed, read from its URL (see [`Service`]); `None` for an error with no request
    /// or a host of none of them.
    pub fn service(&self) -> Option<Service> {
        let host = match self {
            Error::Http(e) => e.url().and_then(|u| u.host_str().map(str::to_string)),
            Error::Status { url, .. }
            | Error::HashMismatch { url, .. }
            | Error::SizeMismatch { url, .. } => reqwest::Url::parse(url)
                .ok()?
                .host_str()
                .map(str::to_string),
            _ => None,
        }?;
        Service::of_host(&host)
    }

    /// The kind of failure, for the UI.
    pub fn kind(&self) -> ErrorKind {
        use crate::auth::AuthError as A;
        match self {
            Error::Io { source, .. } => match source.raw_os_error() {
                Some(libc::ENOSPC | libc::EDQUOT) => ErrorKind::DiskFull,
                _ => ErrorKind::Other,
            },
            // A redirect the client refused (off the host list, or too many hops).
            Error::Http(e) if e.is_redirect() => ErrorKind::BadServerData,
            Error::Http(e) => {
                if e.is_connect()
                    || e.is_timeout()
                    || e.is_body()
                    || e.is_decode()
                    || e.is_request()
                {
                    ErrorKind::Network
                } else {
                    ErrorKind::Other
                }
            }
            Error::Status { status, .. } => match status {
                408 | 429 | 500..=599 => ErrorKind::Network,
                _ => ErrorKind::BadServerData,
            },
            Error::HashMismatch { .. }
            | Error::SizeMismatch { .. }
            | Error::Path(_)
            | Error::Parse { .. }
            | Error::BadData(_)
            | Error::UnsafeName { .. } => ErrorKind::BadServerData,
            Error::Unsupported(_) | Error::Incompatible { .. } | Error::SolverBudget { .. } => {
                ErrorKind::Unsupported
            }
            Error::Account(_) => ErrorKind::SignInAgain,
            Error::Config(_) | Error::Vdf(_) | Error::ChosenJava(_) => ErrorKind::LocalConfig,
            Error::Locked(_) => ErrorKind::Busy,
            Error::HalfMoved { .. } => ErrorKind::HalfMoved,
            Error::NoSpace { .. } => ErrorKind::DiskFull,
            Error::Auth(a) => match a {
                A::NotSignedIn
                | A::Declined
                | A::CodeExpired
                | A::RefreshRejected
                | A::SessionExpired => ErrorKind::SignInAgain,
                A::NotOwned => ErrorKind::NotOwned,
                A::AppNotApproved => ErrorKind::AppNotApproved,
                A::NoClientId => ErrorKind::LocalConfig,
                A::NoXboxAccount
                | A::ChildAccount
                | A::XboxRefused(_)
                | A::NoProfile
                | A::MultiplayerBlocked => ErrorKind::Other,
            },
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::AuthError;

    fn io(code: i32) -> Error {
        Error::Io {
            path: "/x".into(),
            source: io::Error::from_raw_os_error(code),
        }
    }

    #[test]
    fn shown_names_lose_hidden_characters_and_are_capped() {
        assert_eq!(shown_name("mods/a:b.jar"), "mods/a:b.jar");
        assert_eq!(
            shown_name("mods/\u{7}a\nb\u{202e}gpj.exe\u{200b}\u{feff}"),
            "mods/abgpj.exe"
        );
        // Capped by characters (never inside one): the start and the file's own name kept.
        let long = format!("config/{}ż.txt", "ą".repeat(200));
        let s = shown_name(&long);
        assert_eq!(s.chars().count(), SHOWN_NAME_MAX);
        assert!(
            s.starts_with("config/ąą") && s.ends_with("ąż.txt") && s.contains('…'),
            "{s}"
        );
        let at_cap = "a".repeat(SHOWN_NAME_MAX);
        assert_eq!(shown_name(&at_cap), at_cap);
        let e = Error::unsafe_name("x\u{1b}y", "why");
        assert!(matches!(&e, Error::UnsafeName { name, .. } if name == "xy"));
        assert_eq!(e.kind(), ErrorKind::BadServerData);
    }

    #[test]
    fn kinds() {
        let status = |s| Error::Status {
            url: "u".into(),
            status: s,
        };
        let cases: Vec<(Error, ErrorKind)> = vec![
            (io(libc::ENOSPC), ErrorKind::DiskFull),
            (io(libc::EDQUOT), ErrorKind::DiskFull),
            (io(libc::EACCES), ErrorKind::Other),
            (status(503), ErrorKind::Network),
            (status(429), ErrorKind::Network),
            (status(408), ErrorKind::Network),
            (status(404), ErrorKind::BadServerData),
            (
                Error::HashMismatch {
                    url: "u".into(),
                    expected: "a".into(),
                    actual: "b".into(),
                },
                ErrorKind::BadServerData,
            ),
            (
                Error::SizeMismatch {
                    url: "u".into(),
                    expected: 1,
                    actual: 2,
                },
                ErrorKind::BadServerData,
            ),
            (PathError::ParentDir.into(), ErrorKind::BadServerData),
            (Error::BadData("x".into()), ErrorKind::BadServerData),
            (Error::Unsupported("x".into()), ErrorKind::Unsupported),
            (Error::Account("x".into()), ErrorKind::SignInAgain),
            (Error::Config("x".into()), ErrorKind::LocalConfig),
            (Error::Locked("/r/.lock".into()), ErrorKind::Busy),
            (
                Error::HalfMoved {
                    kept: "/r/old".into(),
                },
                ErrorKind::HalfMoved,
            ),
            (
                crate::steam::vdf::VdfError::Truncated.into(),
                ErrorKind::LocalConfig,
            ),
            (AuthError::NotSignedIn.into(), ErrorKind::SignInAgain),
            (AuthError::RefreshRejected.into(), ErrorKind::SignInAgain),
            (AuthError::SessionExpired.into(), ErrorKind::SignInAgain),
            (AuthError::CodeExpired.into(), ErrorKind::SignInAgain),
            (AuthError::Declined.into(), ErrorKind::SignInAgain),
            (AuthError::NotOwned.into(), ErrorKind::NotOwned),
            (AuthError::AppNotApproved.into(), ErrorKind::AppNotApproved),
            (AuthError::NoClientId.into(), ErrorKind::LocalConfig),
            (AuthError::NoProfile.into(), ErrorKind::Other),
            (AuthError::XboxRefused(1).into(), ErrorKind::Other),
        ];
        for (e, k) in cases {
            assert_eq!(e.kind(), k, "{e:?}");
        }
        let parse = serde_json::from_str::<u8>("x").unwrap_err();
        assert_eq!(
            Error::Parse {
                what: "w".into(),
                source: parse
            }
            .kind(),
            ErrorKind::BadServerData
        );
    }

    #[test]
    fn account_error_text_is_for_the_user() {
        let e = Error::Account("/h/account.json has mode 644; run chmod 600".into());
        assert!(!e.to_string().contains("chmod"), "{e}");
        assert!(e.to_string().contains("sign in again"));
    }

    #[tokio::test]
    async fn transport_error_is_network() {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let e: Error = reqwest::get(format!("http://127.0.0.1:{port}/"))
            .await
            .unwrap_err()
            .into();
        assert_eq!(e.kind(), ErrorKind::Network);
    }

    /// A network failure names the service it came from, by the request's host (review 1.0 #9: a Modrinth or maven
    /// hiccup must not read as Microsoft's sign-in); the default endpoints each map to theirs.
    #[test]
    fn a_failed_request_names_its_service() {
        let status = |url: &str| Error::Status {
            url: url.into(),
            status: 503,
        };
        let cases = [
            (
                "https://api.modrinth.com/v2/project/x",
                Some(Service::Modrinth),
            ),
            (
                "https://cdn.modrinth.com/data/x.jar",
                Some(Service::Modrinth),
            ),
            (
                "https://login.microsoftonline.com/consumers",
                Some(Service::SignIn),
            ),
            (
                "https://xsts.auth.xboxlive.com/xsts/authorize",
                Some(Service::SignIn),
            ),
            (
                "https://api.minecraftservices.com/launcher/login",
                Some(Service::SignIn),
            ),
            (
                "https://piston-meta.mojang.com/mc/x.json",
                Some(Service::Mojang),
            ),
            (
                "https://resources.download.minecraft.net/ab/abc",
                Some(Service::Mojang),
            ),
            (
                "https://edge.forgecdn.net/files/1/2/x.jar",
                Some(Service::CurseForge),
            ),
            (
                "https://maven.minecraftforge.net/net/x",
                Some(Service::Forge),
            ),
            (
                "https://maven.neoforged.net/releases/x",
                Some(Service::NeoForge),
            ),
            (
                "https://repo.legacyfabric.net/legacyfabric/x",
                Some(Service::LegacyFabric),
            ),
            ("https://evilmodrinth.com/x", None),
            ("http://127.0.0.1:4000/x", None),
            ("not a url", None),
        ];
        for (url, want) in cases {
            assert_eq!(status(url).service(), want, "{url}");
        }
        let e = crate::net::Endpoints::default();
        for (url, want) in [
            (&e.ms_login, Service::SignIn),
            (&e.xbl_user, Service::SignIn),
            (&e.xsts, Service::SignIn),
            (&e.mc_services, Service::SignIn),
            (&e.piston_meta, Service::Mojang),
            (&e.libraries, Service::Mojang),
            (&e.session_server, Service::Mojang),
            (&e.fabric_meta, Service::Fabric),
            (&e.quilt_maven, Service::Quilt),
            (&e.ornithe_meta, Service::Ornithe),
            (&e.babric_maven, Service::Babric),
            (&e.maven_central, Service::MavenCentral),
            (&e.atlauncher_files, Service::AtLauncher),
            (&e.curseforge_api, Service::CurseForge),
        ] {
            assert_eq!(status(url).service(), Some(want), "{url}");
        }
        assert_eq!(Error::Config("x".into()).service(), None);
    }
}
