//! HTTP client and the endpoints the launcher talks to.

use crate::error::{Error, Result};
use futures::StreamExt;
use std::collections::HashSet;
use std::time::Duration;

/// Cap for JSON documents (version list, version JSON, Fabric profile, asset index, runtime
/// manifests).
pub(crate) const JSON_MAX: u64 = 16 << 20;
/// Cap for a checksum file next to a library.
pub(crate) const SIDECAR_MAX: u64 = 1024;
/// Cap for login service answers.
pub(crate) const AUTH_MAX: u64 = 1 << 20;

/// Mojang serves runtime files and client jars from this host; it is not one of the endpoints.
const PISTON_DATA: &str = "https://piston-data.mojang.com";

/// Base URLs of every remote service. Tests point them all at one mock server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    pub ms_login: String,
    pub xbl_user: String,
    pub xsts: String,
    pub mc_services: String,
    pub piston_meta: String,
    pub resources: String,
    pub libraries: String,
    pub fabric_meta: String,
    pub fabric_maven: String,
    /// Ornithe's meta (`meta.ornithemc.net`): loader profiles for versions before 1.14.
    pub ornithe_meta: String,
    /// Ornithe's maven (`maven.ornithemc.net/releases`): its intermediary mappings.
    pub ornithe_maven: String,
    /// NeoForge's maven (`maven.neoforged.net`): its installer, libraries and version list for 26.3 and 26.4.
    pub neoforge_maven: String,
    /// Forge's maven (`maven.minecraftforge.net`): its version list, installers and libraries (`crate::forge`).
    pub forge_maven: String,
    /// Forge's file site (`files.minecraftforge.net`): only its promotions list (the recommended build per Minecraft
    /// version), JSON read by `crate::forge::promotions`; never a download host.
    pub forge_files: String,
    /// Quilt's meta (`meta.quiltmc.org`): Quilt Loader's versions and launcher profiles (`crate::quilt`).
    pub quilt_meta: String,
    /// Quilt's maven (`maven.quiltmc.org`): Quilt Loader and its libraries.
    pub quilt_maven: String,
    /// Legacy Fabric's meta (`meta.legacyfabric.net`): loaders and profiles for 1.3–1.13.2 (`crate::legacyfabric`).
    pub legacyfabric_meta: String,
    /// Legacy Fabric's maven as served (`repo.legacyfabric.net/legacyfabric`; `maven.legacyfabric.net` redirects
    /// there, so a profile's URLs are rewritten to it).
    pub legacyfabric_maven: String,
    /// Babric's meta (`meta.babric.glass-launcher.net`): Fabric Loader on b1.7.3 (`crate::legacyfabric`).
    pub babric_meta: String,
    /// Babric's maven (`maven.glass-launcher.net/babric`).
    pub babric_maven: String,
    /// Maven Central (`repo1.maven.org/maven2`): one library of Babric's profile. Allowed only for a Babric install
    /// (`crate::legacyfabric::extra_hosts`), never for every game.
    pub maven_central: String,
    /// Modrinth's API v2 (mods, shader packs, resource packs).
    pub modrinth_api: String,
    /// Modrinth's file host.
    pub modrinth_cdn: String,
    /// Where the profile's skin pictures are (`textures.minecraft.net`): a skin URL from the
    /// profile is used only when its host is this one, and is fetched from here.
    pub textures: String,
    /// Mojang's session server (`sessionserver.mojang.com`): the join and `hasJoined` the launcher makes for
    /// pre-1.6 games and our old-server mod (`legacyjoin`). Never a download or redirect host.
    pub session_server: String,
    /// CurseForge's API (`api.curseforge.com`, key in `x-api-key`; only official builds carry a key).
    pub curseforge_api: String,
    /// CurseForge's file host: every file's `downloadUrl` (seen: `edge.forgecdn.net`, which redirects to
    /// [`CURSEFORGE_REDIRECT_HOSTS`]).
    pub curseforge_files: String,
    /// ATLauncher's public API v1 (`api.atlauncher.com/v1`, no key).
    pub atlauncher_api: String,
    /// ATLauncher's file host (`download.nodecdn.net/containers/atl`): `Configs.json`, `Configs.zip` and every mod a pack
    /// lists as a `server` download.
    pub atlauncher_files: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        let s = |v: &str| v.to_string();
        Self {
            ms_login: s("https://login.microsoftonline.com"),
            xbl_user: s("https://user.auth.xboxlive.com"),
            xsts: s("https://xsts.auth.xboxlive.com"),
            mc_services: s("https://api.minecraftservices.com"),
            piston_meta: s("https://piston-meta.mojang.com"),
            resources: s("https://resources.download.minecraft.net"),
            libraries: s("https://libraries.minecraft.net"),
            fabric_meta: s("https://meta.fabricmc.net"),
            fabric_maven: s("https://maven.fabricmc.net"),
            ornithe_meta: s("https://meta.ornithemc.net"),
            ornithe_maven: s("https://maven.ornithemc.net"),
            neoforge_maven: s("https://maven.neoforged.net"),
            forge_maven: s("https://maven.minecraftforge.net"),
            forge_files: s("https://files.minecraftforge.net"),
            quilt_meta: s("https://meta.quiltmc.org"),
            quilt_maven: s("https://maven.quiltmc.org"),
            legacyfabric_meta: s("https://meta.legacyfabric.net"),
            legacyfabric_maven: s("https://repo.legacyfabric.net/legacyfabric"),
            babric_meta: s("https://meta.babric.glass-launcher.net"),
            babric_maven: s("https://maven.glass-launcher.net/babric"),
            maven_central: s("https://repo1.maven.org/maven2"),
            modrinth_api: s("https://api.modrinth.com/v2"),
            modrinth_cdn: s("https://cdn.modrinth.com"),
            textures: s("https://textures.minecraft.net"),
            session_server: s("https://sessionserver.mojang.com"),
            curseforge_api: s("https://api.curseforge.com"),
            curseforge_files: s("https://edge.forgecdn.net"),
            atlauncher_api: s("https://api.atlauncher.com/v1"),
            atlauncher_files: s("https://download.nodecdn.net/containers/atl"),
        }
    }
}

impl Endpoints {
    /// Every endpoint set to `base` (for tests).
    pub fn all(base: &str) -> Self {
        let s = || base.to_string();
        Self {
            ms_login: s(),
            xbl_user: s(),
            xsts: s(),
            mc_services: s(),
            piston_meta: s(),
            resources: s(),
            libraries: s(),
            fabric_meta: s(),
            fabric_maven: s(),
            ornithe_meta: s(),
            ornithe_maven: s(),
            neoforge_maven: s(),
            forge_maven: s(),
            forge_files: s(),
            quilt_meta: s(),
            quilt_maven: s(),
            legacyfabric_meta: s(),
            legacyfabric_maven: s(),
            babric_meta: s(),
            babric_maven: s(),
            maven_central: s(),
            modrinth_api: s(),
            modrinth_cdn: s(),
            textures: s(),
            session_server: s(),
            curseforge_api: s(),
            curseforge_files: s(),
            atlauncher_api: s(),
            atlauncher_files: s(),
        }
    }
}

impl Endpoints {
    /// The hosts game files may come from: the Mojang, Fabric, Ornithe, Quilt and NeoForge endpoints plus
    /// `piston-data.mojang.com`. Login hosts are not download hosts.
    pub fn allowed_hosts(&self) -> AllowedHosts {
        let mut set = HashSet::new();
        for base in [
            self.piston_meta.as_str(),
            self.resources.as_str(),
            self.libraries.as_str(),
            self.fabric_meta.as_str(),
            self.fabric_maven.as_str(),
            self.ornithe_meta.as_str(),
            self.ornithe_maven.as_str(),
            self.neoforge_maven.as_str(),
            self.forge_maven.as_str(),
            self.quilt_meta.as_str(),
            self.quilt_maven.as_str(),
            self.legacyfabric_meta.as_str(),
            self.legacyfabric_maven.as_str(),
            self.babric_meta.as_str(),
            self.babric_maven.as_str(),
            PISTON_DATA,
        ] {
            if let Some(k) = host_key(base) {
                set.insert(k);
            }
        }
        // Linux ARM64 only: Temurin and Maven Central (crate::arm64); empty elsewhere.
        set.extend(
            crate::arm64::extra_hosts()
                .iter()
                .filter_map(|h| host_key(h)),
        );
        AllowedHosts(set)
    }

    /// The hosts of Modrinth (API and file host): redirect targets of the Modrinth client only.
    /// Neither is a game-file host, and no game-file host is on this list.
    pub fn modrinth_hosts(&self) -> AllowedHosts {
        AllowedHosts(
            [self.modrinth_api.as_str(), self.modrinth_cdn.as_str()]
                .into_iter()
                .filter_map(host_key)
                .collect(),
        )
    }

    /// The host Modrinth's files may be downloaded from.
    pub fn modrinth_file_hosts(&self) -> AllowedHosts {
        AllowedHosts(host_key(&self.modrinth_cdn).into_iter().collect())
    }

    /// The hosts a `.mrpack`'s files may be downloaded from: Modrinth's file host and the other hosts Modrinth's own
    /// modpack format allows ([`MRPACK_EXTRA_HOSTS`]). Every such file is
    /// checked against the pack's sha512 before use.
    pub fn mrpack_file_hosts(&self) -> AllowedHosts {
        self.modrinth_file_hosts().union(AllowedHosts(
            MRPACK_EXTRA_HOSTS
                .iter()
                .copied()
                .filter_map(host_key)
                .collect(),
        ))
    }

    /// Where a `.mrpack` download may be redirected: Modrinth's hosts, the pack hosts and GitHub's file host that
    /// its release downloads redirect to ([`MRPACK_REDIRECT_HOSTS`]; never a first URL).
    pub fn mrpack_redirect_hosts(&self) -> AllowedHosts {
        self.modrinth_hosts()
            .union(self.mrpack_file_hosts())
            .union(AllowedHosts(
                MRPACK_REDIRECT_HOSTS
                    .iter()
                    .copied()
                    .filter_map(host_key)
                    .collect(),
            ))
    }

    /// CurseForge's API host: the API client follows no redirect anywhere else (it sends the key).
    pub fn curseforge_api_hosts(&self) -> AllowedHosts {
        AllowedHosts(host_key(&self.curseforge_api).into_iter().collect())
    }

    /// The hosts a CurseForge file may be downloaded from (its `downloadUrl`), never a game-file host.
    pub fn curseforge_file_hosts(&self) -> AllowedHosts {
        AllowedHosts(host_key(&self.curseforge_files).into_iter().collect())
    }

    /// Where a CurseForge file download may be redirected: the file host and its storage host
    /// ([`CURSEFORGE_REDIRECT_HOSTS`]).
    pub fn curseforge_redirect_hosts(&self) -> AllowedHosts {
        self.curseforge_file_hosts().union(AllowedHosts(
            CURSEFORGE_REDIRECT_HOSTS
                .iter()
                .copied()
                .filter_map(host_key)
                .collect(),
        ))
    }

    /// CurseForge's picture host (logos, screenshots): only pictures are read from it.
    pub fn curseforge_picture_hosts(&self) -> AllowedHosts {
        AllowedHosts(
            CURSEFORGE_PICTURE_HOSTS
                .iter()
                .copied()
                .filter_map(host_key)
                .chain(host_key(&self.curseforge_api))
                .collect(),
        )
    }

    /// ATLauncher's hosts: the API and the file host (redirect targets of its client; no other).
    pub fn atlauncher_hosts(&self) -> AllowedHosts {
        AllowedHosts(
            [self.atlauncher_api.as_str(), self.atlauncher_files.as_str()]
                .into_iter()
                .filter_map(host_key)
                .collect(),
        )
    }

    /// The one host an ATLauncher pack's files may be downloaded from.
    pub fn atlauncher_file_hosts(&self) -> AllowedHosts {
        AllowedHosts(host_key(&self.atlauncher_files).into_iter().collect())
    }

    /// The hosts of the login services (Microsoft, Xbox Live, Minecraft services). They are
    /// redirect targets for the HTTP client, never download hosts.
    pub fn login_hosts(&self) -> AllowedHosts {
        AllowedHosts(
            [
                self.ms_login.as_str(),
                self.xbl_user.as_str(),
                self.xsts.as_str(),
                self.mc_services.as_str(),
            ]
            .into_iter()
            .filter_map(host_key)
            .collect(),
        )
    }
}

/// The hosts besides `cdn.modrinth.com` that Modrinth's modpack format allows a file's download on
/// (<https://support.modrinth.com/en/articles/8802351-modrinth-modpack-format-mrpack>, "downloads").
pub const MRPACK_EXTRA_HOSTS: [&str; 3] = [
    "https://github.com",
    "https://raw.githubusercontent.com",
    "https://gitlab.com",
];

/// Where GitHub sends a release download from `github.com` (seen: `releases/download/…` → 302 to
/// `release-assets.githubusercontent.com`; `…/raw/…` → `raw.githubusercontent.com`, already a pack host; GitLab's
/// raw files answer directly): redirect targets of a `.mrpack` download only.
pub const MRPACK_REDIRECT_HOSTS: [&str; 1] = ["https://release-assets.githubusercontent.com"];

/// Where `edge.forgecdn.net` sends a file (seen: 302 to `mediafilez.forgecdn.net`, same path).
pub const CURSEFORGE_REDIRECT_HOSTS: [&str; 1] = ["https://mediafilez.forgecdn.net"];

/// CurseForge's pictures (project logos, screenshots; seen in the API's `logo` and `screenshots`).
pub const CURSEFORGE_PICTURE_HOSTS: [&str; 1] = ["https://media.forgecdn.net"];

/// `host:port` of a URL, lower-cased; `None` when it has no host.
pub(crate) fn host_key(url: &str) -> Option<String> {
    url_key(&reqwest::Url::parse(url).ok()?)
}

fn url_key(u: &reqwest::Url) -> Option<String> {
    let host = u.host_str()?.to_ascii_lowercase();
    let port = u.port_or_known_default()?;
    Some(format!("{host}:{port}"))
}

/// The set of hosts a URL from server metadata may point at. The default is empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AllowedHosts(HashSet<String>);

impl AllowedHosts {
    /// The hosts of `bases` (URLs or `https://host` bases).
    pub fn of(bases: &[&str]) -> Self {
        AllowedHosts(bases.iter().filter_map(|b| host_key(b)).collect())
    }

    /// Every host of `self` and of `other`.
    pub fn union(mut self, other: AllowedHosts) -> Self {
        self.0.extend(other.0);
        self
    }

    /// True when the URL's host (and port) is on the list.
    pub fn allows(&self, url: &reqwest::Url) -> bool {
        url_key(url).is_some_and(|k| self.0.contains(&k))
    }

    /// Refuses a URL whose host (and port) is not on the list.
    pub fn check(&self, url: &str) -> Result<()> {
        match host_key(url) {
            Some(k) if self.0.contains(&k) => Ok(()),
            _ => Err(Error::BadData(format!(
                "{url}: not an official download server"
            ))),
        }
    }
}

/// Reads a response body, refusing more than `max` bytes (checked against Content-Length
/// first, then while streaming).
pub(crate) async fn read_capped(resp: reqwest::Response, url: &str, max: u64) -> Result<Vec<u8>> {
    let too_big = || Error::BadData(format!("{url}: answer is larger than {max} bytes"));
    if resp.content_length().is_some_and(|n| n > max) {
        return Err(too_big());
    }
    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        if (out.len() + chunk.len()) as u64 > max {
            return Err(too_big());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// GET a URL and return the body (at most `max` bytes), failing on a non-2xx status.
pub(crate) async fn get_bytes(client: &reqwest::Client, url: &str, max: u64) -> Result<Vec<u8>> {
    let resp = client.get(url).send().await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(Error::Status {
            url: url.to_string(),
            status: status.as_u16(),
        });
    }
    read_capped(resp, url, max).await
}

/// Scheme, host and path of a URL: no user info, port, query or fragment (a query may carry
/// a token).
fn shown_url(u: &reqwest::Url) -> String {
    format!(
        "{}://{}{}",
        u.scheme(),
        u.host_str().unwrap_or(""),
        u.path()
    )
}

/// Why the client stopped following a redirect.
#[derive(Debug)]
struct RedirectRefused(String);

impl std::fmt::Display for RedirectRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RedirectRefused {}

/// The most redirect hops one request may take.
pub const MAX_REDIRECTS: usize = 10;

#[derive(Debug, Clone, Copy, Default)]
pub struct ClientOpts {
    /// Allow plain `http://` URLs. Only for tests against a local mock server.
    pub allow_http: bool,
}

/// The `User-Agent` sent on every request, with the release version ([`crate::release_version`]).
pub fn user_agent() -> String {
    format!(
        "PlayergencyLauncher/{} (+https://playergency.com)",
        crate::release_version()
    )
}

/// A rustls HTTP client with our User-Agent and timeouts. It follows a redirect (at most
/// [`MAX_REDIRECTS`] hops) only to a host on `redirects`; any other hop is an error and no
/// request is sent there. `Ctx::new` passes the download and login hosts.
pub fn http_client(opts: ClientOpts, redirects: AllowedHosts) -> Result<reqwest::Client> {
    client_with(opts, move |to, _| redirects.allows(to))
}

/// The client of the login services (`Auth`): it follows a redirect only to the host (and
/// port) it is already talking to. reqwest sends a POST body again on a 307 or 308, so a hop
/// to another host, even an official download host, would hand it the device code or a
/// token in the body; such a hop is an error and nothing is sent there.
pub fn login_client(opts: ClientOpts) -> Result<reqwest::Client> {
    client_with(opts, |to, from| {
        from.is_some_and(|from| url_key(from).is_some() && url_key(from) == url_key(to))
    })
}

/// A client whose redirects are followed when `allow(target, previous hop)` says so.
fn client_with(
    opts: ClientOpts,
    allow: impl Fn(&reqwest::Url, Option<&reqwest::Url>) -> bool + Send + Sync + 'static,
) -> Result<reqwest::Client> {
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() > MAX_REDIRECTS {
            attempt.error(RedirectRefused(format!(
                "more than {MAX_REDIRECTS} redirects"
            )))
        } else if allow(attempt.url(), attempt.previous().last()) {
            attempt.follow()
        } else {
            let to = shown_url(attempt.url());
            attempt.error(RedirectRefused(format!(
                "redirect to {to}: not an official server"
            )))
        }
    });
    Ok(reqwest::Client::builder()
        .redirect(policy)
        .user_agent(user_agent())
        .https_only(!opts.allow_http)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .build()?)
}

/// A test client for plain HTTP that follows redirects only to `base`'s host.
#[cfg(test)]
pub(crate) fn test_client(base: &str) -> reqwest::Client {
    http_client(
        ClientOpts { allow_http: true },
        Endpoints::all(base).allowed_hosts(),
    )
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_endpoints() {
        let e = Endpoints::default();
        assert_eq!(e.ms_login, "https://login.microsoftonline.com");
        assert_eq!(e.xbl_user, "https://user.auth.xboxlive.com");
        assert_eq!(e.xsts, "https://xsts.auth.xboxlive.com");
        assert_eq!(e.mc_services, "https://api.minecraftservices.com");
        assert_eq!(e.piston_meta, "https://piston-meta.mojang.com");
        assert_eq!(e.resources, "https://resources.download.minecraft.net");
        assert_eq!(e.libraries, "https://libraries.minecraft.net");
        assert_eq!(e.fabric_meta, "https://meta.fabricmc.net");
        assert_eq!(e.fabric_maven, "https://maven.fabricmc.net");
        assert_eq!(e.quilt_meta, "https://meta.quiltmc.org");
        assert_eq!(e.quilt_maven, "https://maven.quiltmc.org");
        let hosts = e.allowed_hosts();
        hosts
            .check("https://maven.quiltmc.org/repository/release/org/quiltmc/quilt-loader/0.30.2/quilt-loader-0.30.2.jar")
            .unwrap();
        hosts
            .check("https://meta.quiltmc.org/v3/versions/loader/26.3")
            .unwrap();
        assert!(hosts.check("https://quiltmc.org/x.jar").is_err());
        assert_eq!(e.modrinth_api, "https://api.modrinth.com/v2");
        assert_eq!(e.modrinth_cdn, "https://cdn.modrinth.com");
    }

    #[test]
    fn modrinth_hosts_are_separate() {
        let e = Endpoints::default();
        let m = e.modrinth_hosts();
        m.check("https://api.modrinth.com/v2/search").unwrap();
        m.check("https://cdn.modrinth.com/data/x/y.jar").unwrap();
        assert!(m.check("https://piston-data.mojang.com/x").is_err());
        assert!(
            e.allowed_hosts()
                .check("https://cdn.modrinth.com/x")
                .is_err()
        );
        let files = e.modrinth_file_hosts();
        files
            .check("https://cdn.modrinth.com/data/x/y.jar")
            .unwrap();
        assert!(files.check("https://api.modrinth.com/v2/x").is_err());
    }

    #[test]
    fn all_sets_every_field() {
        let e = Endpoints::all("http://x");
        for v in [
            &e.ms_login,
            &e.xbl_user,
            &e.xsts,
            &e.mc_services,
            &e.piston_meta,
            &e.resources,
            &e.libraries,
            &e.fabric_meta,
            &e.fabric_maven,
            &e.quilt_meta,
            &e.quilt_maven,
            &e.modrinth_api,
            &e.modrinth_cdn,
        ] {
            assert_eq!(v, "http://x");
        }
    }

    #[test]
    fn mrpack_hosts_are_modrinths_list_and_never_game_hosts() {
        let e = Endpoints::default();
        let p = e.mrpack_file_hosts();
        for ok in [
            "https://cdn.modrinth.com/data/a/b.jar",
            "https://github.com/o/r/releases/download/v1/b.jar",
            "https://raw.githubusercontent.com/o/r/main/b.jar",
            "https://gitlab.com/o/r/-/raw/main/b.jar",
        ] {
            p.check(ok).unwrap();
        }
        for bad in [
            "https://release-assets.githubusercontent.com/x",
            "https://evil.github.com.example/x",
            "https://gist.github.com/x",
            "http://github.com/x",
            "https://api.modrinth.com/v2/x",
        ] {
            assert!(p.check(bad).is_err(), "{bad}");
        }
        let r = e.mrpack_redirect_hosts();
        r.check("https://release-assets.githubusercontent.com/x")
            .unwrap();
        assert!(r.check("https://objects.githubusercontent.com/x").is_err());
        r.check("https://api.modrinth.com/v2/x").unwrap();
        // Neither list reaches the game-file or login hosts' list.
        // (An ARM64 build allows github.com for its pinned Temurin download: crate::arm64::extra_hosts.)
        if !crate::arm64::ACTIVE {
            assert!(e.allowed_hosts().check("https://github.com/x").is_err());
        }
        assert!(
            e.modrinth_file_hosts()
                .check("https://github.com/x")
                .is_err()
        );
    }

    #[test]
    fn allowed_hosts_from_endpoints() {
        let h = Endpoints::default().allowed_hosts();
        for ok in [
            "https://piston-meta.mojang.com/v1/packages/x/manifest.json",
            "https://piston-data.mojang.com/v1/objects/x/java",
            "https://libraries.minecraft.net/a/b.jar",
            "https://resources.download.minecraft.net/aa/aabb",
            "https://maven.fabricmc.net/net/fabricmc/x.jar",
            "https://meta.fabricmc.net/v2/versions/loader/26.3",
            "https://PISTON-DATA.mojang.com:443/x",
        ] {
            h.check(ok).unwrap();
        }
        for bad in [
            "https://evil.example/x.jar",
            "https://piston-data.mojang.com.evil.example/x",
            "https://piston-data.mojang.com:8443/x",
            "https://login.microsoftonline.com/x",
            "not a url",
            "file:///etc/passwd",
        ] {
            let e = h.check(bad).unwrap_err();
            assert_eq!(e.kind(), crate::ErrorKind::BadServerData, "{bad}");
        }
        let t = Endpoints::all("http://127.0.0.1:4567").allowed_hosts();
        t.check("http://127.0.0.1:4567/f").unwrap();
        assert!(t.check("http://127.0.0.1:4568/f").is_err());
    }

    #[tokio::test]
    async fn get_bytes_caps_the_body() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::method};
        let s = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b'x'; 2000]))
            .mount(&s)
            .await;
        let c = test_client(&s.uri());
        let url = format!("{}/a", s.uri());
        assert_eq!(get_bytes(&c, &url, 2000).await.unwrap().len(), 2000);
        let e = get_bytes(&c, &url, SIDECAR_MAX).await.unwrap_err();
        assert!(matches!(e, Error::BadData(_)), "{e:?}");
    }

    /// F10: the redirect target is a second live server, so only the policy can stop the hop.
    #[tokio::test]
    async fn redirect_to_unknown_host_refused() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::method};
        let first = MockServer::start().await;
        let other = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"other".to_vec()))
            .mount(&other)
            .await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", format!("{}/x", other.uri())),
            )
            .mount(&first)
            .await;
        let url = format!("{}/a", first.uri());

        // Only the first server's host is on the list: the hop is refused, nothing reaches the
        // other server, and the error says why.
        let c = test_client(&first.uri());
        let e = get_bytes(&c, &url, 100).await.unwrap_err();
        match &e {
            Error::Http(h) => assert!(h.is_redirect(), "{h:?}"),
            other => panic!("not a redirect error: {other:?}"),
        }
        assert!(e.to_string().contains("not an official server"), "{e}");
        assert_eq!(e.kind(), crate::ErrorKind::BadServerData);
        assert_eq!(other.received_requests().await.unwrap().len(), 0);

        // With the other server on the list the same hop is followed.
        let hosts = Endpoints::all(&first.uri())
            .allowed_hosts()
            .union(Endpoints::all(&other.uri()).allowed_hosts());
        let c = http_client(ClientOpts { allow_http: true }, hosts).unwrap();
        assert_eq!(get_bytes(&c, &url, 100).await.unwrap(), b"other");
        assert_eq!(other.received_requests().await.unwrap().len(), 1);
    }

    /// Security M5: the login client follows no hop to another host, also not to an
    /// official download host (a 307 would re-send the POST body there), but one on the same
    /// host is followed.
    #[tokio::test]
    async fn login_client_stays_on_its_host() {
        use wiremock::{
            Mock, MockServer, ResponseTemplate,
            matchers::{method, path},
        };
        let login = MockServer::start().await;
        let download = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
            .mount(&download)
            .await;
        Mock::given(method("POST"))
            .and(path("/away"))
            .respond_with(
                ResponseTemplate::new(307)
                    .insert_header("location", format!("{}/token", download.uri())),
            )
            .mount(&login)
            .await;
        Mock::given(method("POST"))
            .and(path("/here"))
            .respond_with(
                ResponseTemplate::new(307).insert_header("location", format!("{}/ok", login.uri())),
            )
            .mount(&login)
            .await;
        Mock::given(method("POST"))
            .and(path("/ok"))
            .respond_with(ResponseTemplate::new(200).set_body_string("fine"))
            .mount(&login)
            .await;
        let ep = Endpoints {
            ms_login: login.uri(),
            xbl_user: login.uri(),
            xsts: login.uri(),
            mc_services: login.uri(),
            ..Endpoints::all(&download.uri())
        };
        let ctx = crate::Ctx::new(
            crate::Layout::new("/nonexistent"),
            ep,
            ClientOpts { allow_http: true },
        )
        .unwrap();
        let sent = ctx
            .auth_client
            .post(format!("{}/away", login.uri()))
            .body("device_code=secret")
            .send()
            .await;
        let e = sent.expect_err("the hop to another host is refused");
        assert!(e.is_redirect(), "{e:?}");
        assert_eq!(download.received_requests().await.unwrap().len(), 0);
        let ok = ctx
            .auth_client
            .post(format!("{}/here", login.uri()))
            .body("x")
            .send()
            .await
            .unwrap();
        assert_eq!(ok.text().await.unwrap(), "fine");
        // The game-file client would have followed the first hop (the download host is on its
        // list): the login calls must not use it.
        let followed = ctx
            .client
            .post(format!("{}/away", login.uri()))
            .body("x")
            .send()
            .await
            .unwrap();
        assert!(followed.status().is_success());
    }

    /// The refused URL is shown without its query string or fragment (they may carry tokens).
    #[tokio::test]
    async fn refused_redirect_text_has_no_query() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::method};
        let first = MockServer::start().await;
        let other = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(302).insert_header(
                "location",
                format!("{}/dl/file.jar?token=s3cr3t&x=1#frag", other.uri()),
            ))
            .mount(&first)
            .await;
        let e = get_bytes(
            &test_client(&first.uri()),
            &format!("{}/a", first.uri()),
            100,
        )
        .await
        .unwrap_err();
        let text = e.to_string();
        assert!(!text.contains("s3cr3t"), "{text}");
        assert!(!text.contains("token="), "{text}");
        assert!(!text.contains("frag"), "{text}");
        assert!(
            text.contains("redirect to http://127.0.0.1/dl/file.jar: not an official server"),
            "{text}"
        );
        assert_eq!(other.received_requests().await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn redirect_loop_stops_after_ten_hops() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::method};
        let s = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", format!("{}/a", s.uri())),
            )
            .mount(&s)
            .await;
        let e = get_bytes(&test_client(&s.uri()), &format!("{}/a", s.uri()), 100)
            .await
            .unwrap_err();
        assert!(matches!(&e, Error::Http(h) if h.is_redirect()), "{e:?}");
        assert_eq!(
            s.received_requests().await.unwrap().len(),
            MAX_REDIRECTS + 1
        );
    }

    #[test]
    fn login_hosts_are_not_download_hosts() {
        let e = Endpoints::default();
        let login = e.login_hosts();
        for ok in [
            "https://login.microsoftonline.com/consumers",
            "https://user.auth.xboxlive.com/user/authenticate",
            "https://xsts.auth.xboxlive.com/xsts/authorize",
            "https://api.minecraftservices.com/authentication",
        ] {
            login.check(ok).unwrap();
            assert!(e.allowed_hosts().check(ok).is_err(), "{ok}");
        }
        assert!(login.check("https://piston-meta.mojang.com/x").is_err());
        let both = e.allowed_hosts().union(login);
        both.check("https://piston-data.mojang.com/x").unwrap();
        both.check("https://xsts.auth.xboxlive.com/x").unwrap();
        assert!(!AllowedHosts::default().allows(&reqwest::Url::parse("https://x.y/").unwrap()));
    }

    #[test]
    fn user_agent_format() {
        assert!(user_agent().starts_with(&format!(
            "PlayergencyLauncher/{} ",
            crate::release_version()
        )));
        assert!(user_agent().ends_with("(+https://playergency.com)"));
    }
}
