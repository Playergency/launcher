//! The Modrinth API v2 client: only the calls the launcher needs, typed as the API answers them.

use super::{Kind, Target};
use crate::{
    download::Downloader,
    error::{Error, Result},
    net::{AllowedHosts, ClientOpts, Endpoints, JSON_MAX, http_client, read_capped},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, time::Duration};

/// How often one call is sent when Modrinth answers 429.
const RATE_TRIES: u32 = 3;
/// The longest `Retry-After` we wait for; a longer one fails the call ("try again later").
const RATE_MAX_WAIT: Duration = Duration::from_secs(30);
/// The most results one search page may ask for (Modrinth's own limit).
pub const SEARCH_MAX: u32 = 100;
/// The largest project icon read (Modrinth's are a few KB to some tens of KB).
pub const ICON_MAX: u64 = 256 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VersionType {
    Release,
    Beta,
    Alpha,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DependencyType {
    Required,
    Optional,
    Incompatible,
    Embedded,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Dependency {
    pub version_id: Option<String>,
    pub project_id: Option<String>,
    pub file_name: Option<String>,
    pub dependency_type: DependencyType,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FileHashes {
    pub sha512: String,
    pub sha1: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct VersionFile {
    pub hashes: FileHashes,
    pub url: String,
    pub filename: String,
    #[serde(default)]
    pub primary: bool,
    pub size: u64,
}

/// One version of a project (`GET /project/{id}/version`, `/version/{id}`, `/version_file/{hash}`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Version {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub version_number: String,
    pub version_type: VersionType,
    pub date_published: String,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
    #[serde(default)]
    pub files: Vec<VersionFile>,
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
    /// Where it runs (`client_only`, `client_and_server`, …); `None` when Modrinth does not say.
    #[serde(default)]
    pub environment: Option<String>,
}

impl Version {
    /// The file to install: the primary one, else the first.
    pub fn primary_file(&self) -> Option<&VersionFile> {
        self.files
            .iter()
            .find(|f| f.primary)
            .or_else(|| self.files.first())
    }

    /// The project ids this version requires.
    pub fn required_projects(&self) -> impl Iterator<Item = &str> {
        self.dependencies
            .iter()
            .filter(|d| d.dependency_type == DependencyType::Required)
            .filter_map(|d| d.project_id.as_deref())
    }
}

/// A project (`GET /project/{id|slug}`, `/projects`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Project {
    pub id: String,
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub icon_url: Option<String>,
    pub project_type: String,
    #[serde(default)]
    pub downloads: u64,
    /// The loaders any of its versions is for (Modrinth's project `loaders`); empty when not known.
    #[serde(default)]
    pub loaders: Vec<String>,
    /// The long description (Markdown), shown trimmed on a modpack's page.
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub gallery: Vec<GalleryImage>,
    #[serde(default)]
    pub game_versions: Vec<String>,
}

/// One picture of a project's gallery.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GalleryImage {
    pub url: String,
    #[serde(default)]
    pub featured: bool,
    pub title: Option<String>,
}

impl Project {
    /// The gallery picture to show: the featured one, else the first.
    pub fn picture(&self) -> Option<&str> {
        (self.gallery.iter().find(|g| g.featured))
            .or_else(|| self.gallery.first())
            .map(|g| g.url.as_str())
    }
}

/// One search result.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SearchHit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub icon_url: Option<String>,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub author: String,
    pub project_type: String,
    /// Its categories, loaders among them (`fabric`, `forge`, …).
    #[serde(default)]
    pub categories: Vec<String>,
    /// The game versions it has versions for.
    #[serde(default)]
    pub versions: Vec<String>,
    /// The featured gallery picture (a thumbnail on Modrinth's CDN), when it has one.
    #[serde(default)]
    pub featured_gallery: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SearchPage {
    pub hits: Vec<SearchHit>,
    pub offset: u32,
    pub limit: u32,
    pub total_hits: u32,
}

/// What to search for. Only projects that have a version for the instance's game version (and loader, for mods
/// and shader packs) are found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    pub text: String,
    pub kind: Kind,
    /// Results to skip (paging).
    pub offset: u32,
    /// Results per page, 1 to [`SEARCH_MAX`].
    pub limit: u32,
}

impl SearchQuery {
    pub fn new(text: impl Into<String>, kind: Kind) -> Self {
        Self {
            text: text.into(),
            kind,
            offset: 0,
            limit: 20,
        }
    }
}

/// The Modrinth API client and the downloader of its files (only Modrinth's file host).
#[derive(Debug, Clone)]
pub struct Modrinth {
    client: reqwest::Client,
    api: reqwest::Url,
    pub(crate) dl: Downloader,
    /// Modrinth's file host: the only one an icon is read from.
    files: AllowedHosts,
    /// A `.mrpack`'s downloads: Modrinth's file host and the other hosts its pack format allows
    /// ([`Endpoints::mrpack_file_hosts`]), redirects within [`Endpoints::mrpack_redirect_hosts`].
    pub(crate) pack_dl: Downloader,
    pack_files: AllowedHosts,
    #[cfg(test)]
    opts: ClientOpts,
    #[cfg(test)]
    pack_redirects: AllowedHosts,
    rate_max_wait: Duration,
}

/// The Modrinth loaders whose modpacks the launcher installs (`mrpack::PackLoader`: Fabric, Quilt, NeoForge, Forge); a pack
/// on any other (LiteLoader, …) is named, not installed.
pub const PACK_LOADERS: [&str; 4] = ["fabric", "quilt", "neoforge", "forge"];

impl Modrinth {
    /// A client that follows redirects only within Modrinth's hosts and downloads only from its file host.
    pub fn new(ep: &Endpoints, opts: ClientOpts) -> Result<Self> {
        let client = http_client(opts, ep.modrinth_hosts())?;
        let mut api = reqwest::Url::parse(&ep.modrinth_api)
            .map_err(|e| Error::Config(format!("modrinth endpoint {}: {e}", ep.modrinth_api)))?;
        if api.cannot_be_a_base() {
            return Err(Error::Config(format!(
                "modrinth endpoint {} cannot be a base URL",
                ep.modrinth_api
            )));
        }
        // `path_segments_mut.push` appends after the last segment: drop a trailing empty one.
        api.path_segments_mut()
            .map_err(|()| Error::Config("modrinth endpoint".into()))?
            .pop_if_empty();
        let pack_client = http_client(opts, ep.mrpack_redirect_hosts())?;
        Ok(Self {
            dl: Downloader::new(client.clone(), ep.modrinth_file_hosts()),
            files: ep.modrinth_file_hosts(),
            pack_dl: Downloader::new(pack_client, ep.mrpack_file_hosts()),
            pack_files: ep.mrpack_file_hosts(),
            #[cfg(test)]
            opts,
            #[cfg(test)]
            pack_redirects: ep.mrpack_redirect_hosts(),
            client,
            api,
            rate_max_wait: RATE_MAX_WAIT,
        })
    }

    /// The longest `Retry-After` waited for (tests shorten it).
    pub fn with_rate_max_wait(mut self, d: Duration) -> Self {
        self.rate_max_wait = d;
        self
    }

    /// The downloader's retry delay (tests shorten it).
    pub fn with_retry_base(mut self, d: Duration) -> Self {
        self.dl = self.dl.with_retry_base(d);
        self.pack_dl = self.pack_dl.with_retry_base(d);
        self
    }

    /// More hosts a `.mrpack`'s files may come from (tests only: a second mock server standing in for GitHub).
    #[cfg(test)]
    pub(crate) fn with_pack_hosts(mut self, extra: AllowedHosts) -> Result<Self> {
        self.pack_files = self.pack_files.union(extra.clone());
        self.pack_redirects = self.pack_redirects.union(extra);
        let client = http_client(self.opts, self.pack_redirects.clone())?;
        self.pack_dl = Downloader::new(client, self.pack_files.clone())
            .with_retry_base(self.pack_dl.retry_base());
        Ok(self)
    }

    /// `<api>/<segments…>`, each segment percent-encoded (an id or slug never adds a path segment).
    fn url(&self, segments: &[&str]) -> Result<reqwest::Url> {
        for s in segments {
            if s.is_empty() || s.len() > 128 {
                return Err(Error::Config(format!("invalid Modrinth id {s:?}")));
            }
        }
        let mut u = self.api.clone();
        u.path_segments_mut()
            .map_err(|()| Error::Config("modrinth endpoint".into()))?
            .extend(segments);
        Ok(u)
    }

    /// Sends a request (built again for each try), waits out a 429's `Retry-After` up to the cap, and returns the
    /// body of a 2xx answer. `Ok(None)` on a 404.
    async fn send(&self, build: impl Fn() -> reqwest::RequestBuilder) -> Result<Option<Vec<u8>>> {
        let mut tries = 0;
        loop {
            tries += 1;
            let resp = build().send().await?;
            let status = resp.status();
            let url = shown(resp.url());
            if status.as_u16() == 429 && tries < RATE_TRIES {
                let wait = retry_after(&resp).unwrap_or(Duration::from_secs(1));
                if wait <= self.rate_max_wait {
                    tokio::time::sleep(wait).await;
                    continue;
                }
            }
            if status.as_u16() == 404 {
                return Ok(None);
            }
            if !status.is_success() {
                return Err(Error::Status {
                    url,
                    status: status.as_u16(),
                });
            }
            return read_capped(resp, &url, JSON_MAX).await.map(Some);
        }
    }

    async fn get<T: serde::de::DeserializeOwned>(
        &self,
        segments: &[&str],
        query: &[(&str, String)],
    ) -> Result<Option<T>> {
        let mut url = self.url(segments)?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let body = self.send(|| self.client.get(url.clone())).await?;
        body.map(|b| parse(&b, &segments.join("/"))).transpose()
    }

    async fn post<T: serde::de::DeserializeOwned>(
        &self,
        segments: &[&str],
        json: &serde_json::Value,
    ) -> Result<Option<T>> {
        let url = self.url(segments)?;
        let body = self
            .send(|| self.client.post(url.clone()).json(json))
            .await?;
        body.map(|b| parse(&b, &segments.join("/"))).transpose()
    }

    /// Projects of the query's kind that have a version for `target`.
    pub async fn search(&self, target: &Target, q: &SearchQuery) -> Result<SearchPage> {
        let loaders = target.loaders_for(q.kind)?;
        let mut facets = vec![
            vec![format!("project_type:{}", q.kind.project_type())],
            vec![format!("versions:{}", target.minecraft)],
        ];
        if q.kind != super::Kind::ResourcePack {
            // One facet group is an OR: on Quilt a mod for Quilt or for Fabric.
            facets.push(loaders.iter().map(|l| format!("categories:{l}")).collect());
        }
        let query = [
            ("query", q.text.clone()),
            ("facets", serde_json::to_string(&facets).unwrap_or_default()),
            ("offset", q.offset.to_string()),
            ("limit", q.limit.clamp(1, SEARCH_MAX).to_string()),
        ];
        self.get(&["search"], &query)
            .await?
            .ok_or_else(|| Error::BadData("modrinth search: not found".into()))
    }

    /// Modpacks (`project_type:modpack`), optionally only those with a version for `minecraft`, and only those on a
    /// loader the launcher installs packs for (Fabric, Quilt, NeoForge, Forge: [`PACK_LOADERS`]) when `installable_only`
    /// (otherwise every loader: the caller marks the ones we cannot run).
    pub async fn search_modpacks(
        &self,
        text: &str,
        minecraft: Option<&str>,
        installable_only: bool,
        offset: u32,
        limit: u32,
    ) -> Result<SearchPage> {
        let mut facets = vec![vec!["project_type:modpack".to_string()]];
        if let Some(mc) = minecraft {
            facets.push(vec![format!("versions:{mc}")]);
        }
        if installable_only {
            // One facet list is an OR: a pack on any of them.
            facets.push(
                (PACK_LOADERS.iter())
                    .map(|l| format!("categories:{l}"))
                    .collect(),
            );
        }
        let query = [
            ("query", text.to_string()),
            ("facets", serde_json::to_string(&facets).unwrap_or_default()),
            ("offset", offset.to_string()),
            ("limit", limit.clamp(1, SEARCH_MAX).to_string()),
        ];
        self.get(&["search"], &query)
            .await?
            .ok_or_else(|| Error::BadData("modrinth search: not found".into()))
    }

    /// Every version of a project, newest first as Modrinth lists them; `None` when the project does not exist.
    pub async fn all_versions(&self, project: &str) -> Result<Option<Vec<Version>>> {
        self.get(
            &["project", project, "version"],
            &[("include_changelog", "false".to_string())],
        )
        .await
    }

    /// The versions files belong to, by sha512 (`POST /version_files`); hashes Modrinth does not know are left out.
    pub async fn versions_for_hashes(&self, hashes: &[String]) -> Result<HashMap<String, Version>> {
        if hashes.is_empty() {
            return Ok(HashMap::new());
        }
        let mut all = HashMap::new();
        // Modrinth takes long lists, but a pack of hundreds of mods is sent in parts.
        for part in hashes.chunks(500) {
            let body = serde_json::json!({"hashes": part, "algorithm": "sha512"});
            let got: HashMap<String, Version> = self
                .post(&["version_files"], &body)
                .await?
                .unwrap_or_default();
            all.extend(got);
        }
        Ok(all)
    }

    /// Whether a download URL is on Modrinth's file host (the only host files are taken from).
    pub fn file_host_allows(&self, url: &str) -> bool {
        self.files.check(url).is_ok()
    }

    /// Whether a `.mrpack` file's download URL is on a host its pack format allows ([`Self::pack_dl`]).
    pub fn pack_host_allows(&self, url: &str) -> bool {
        self.pack_files.check(url).is_ok()
    }

    /// A picture from Modrinth's file host for the screen (a gallery thumbnail), at most `max` bytes; never stored.
    pub async fn picture(&self, url: &str, max: u64) -> Result<Vec<u8>> {
        self.files.check(url)?;
        let resp = self.client.get(url).send().await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(Error::Status {
                url: url.to_string(),
                status: status.as_u16(),
            });
        }
        read_capped(resp, url, max).await
    }

    /// A project's icon (the bytes of its picture; Modrinth publishes no hash for it), read only from Modrinth's
    /// file host, at most [`ICON_MAX`] bytes. These bytes are never stored as they came: the screen shows them, and a
    /// game made from a modpack keeps only its own re-encoded copy (decoded with limits, cropped, scaled, written as
    /// a fresh PNG; `SECURITY-CHECKLIST.md` "Modpack icons").
    pub async fn icon(&self, url: &str) -> Result<Vec<u8>> {
        self.files.check(url)?;
        let resp = self.client.get(url).send().await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(Error::Status {
                url: url.to_string(),
                status: status.as_u16(),
            });
        }
        read_capped(resp, url, ICON_MAX).await
    }

    /// The icon of project `id_or_slug` (a game made from a Modrinth modpack wears the pack's own
    /// icon): its `icon_url` read through [`Self::icon`] (Modrinth's file host only, capped). `None` when the project
    /// has no icon or is not there; an icon on another host is refused with an error, like any download.
    pub async fn project_icon(&self, id_or_slug: &str) -> Result<Option<Vec<u8>>> {
        let Some(p) = self.project(id_or_slug).await? else {
            return Ok(None);
        };
        match p
            .icon_url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
        {
            None => Ok(None),
            Some(url) => self.icon(url).await.map(Some),
        }
    }

    /// A project by id or slug; `None` when there is none.
    pub async fn project(&self, id_or_slug: &str) -> Result<Option<Project>> {
        self.get(&["project", id_or_slug], &[]).await
    }

    /// Projects by id (unknown ids are left out).
    pub async fn projects(&self, ids: &[String]) -> Result<Vec<Project>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids = serde_json::to_string(ids).unwrap_or_default();
        Ok(self
            .get(&["projects"], &[("ids", ids)])
            .await?
            .unwrap_or_default())
    }

    /// The versions of a project listed for `target` and `kind` (Modrinth filters; [`super::pick_version`] still
    /// checks each one). `None` when the project does not exist.
    pub async fn project_versions(
        &self,
        project: &str,
        kind: Kind,
        target: &Target,
    ) -> Result<Option<Vec<Version>>> {
        let loaders = target.loaders_for(kind)?;
        let query = [
            (
                "loaders",
                serde_json::to_string(loaders).unwrap_or_default(),
            ),
            (
                "game_versions",
                serde_json::to_string(&[&target.minecraft]).unwrap_or_default(),
            ),
            ("include_changelog", "false".to_string()),
        ];
        self.get(&["project", project, "version"], &query).await
    }

    /// Versions by id (unknown ids are left out).
    pub async fn versions(&self, ids: &[String]) -> Result<Vec<Version>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids = serde_json::to_string(ids).unwrap_or_default();
        Ok(self
            .get(&["versions"], &[("ids", ids)])
            .await?
            .unwrap_or_default())
    }

    /// One version by id; `None` when there is none.
    pub async fn version(&self, id: &str) -> Result<Option<Version>> {
        self.get(&["version", id], &[]).await
    }

    /// The version a file belongs to, by the file's sha512; `None` when Modrinth does not know it.
    pub async fn version_from_hash(&self, sha512: &str) -> Result<Option<Version>> {
        self.get(
            &["version_file", sha512],
            &[("algorithm", "sha512".to_string())],
        )
        .await
    }

    /// For each sha512, the newest version of its project that fits `kind` on `target` (Modrinth's choice: it
    /// may be a beta). Hashes Modrinth does not know are left out.
    pub async fn latest_for_hashes(
        &self,
        hashes: &[String],
        kind: Kind,
        target: &Target,
    ) -> Result<HashMap<String, Version>> {
        if hashes.is_empty() {
            return Ok(HashMap::new());
        }
        let body = serde_json::json!({
            "hashes": hashes,
            "algorithm": "sha512",
            "loaders": target.loaders_for(kind)?,
            "game_versions": [target.minecraft],
        });
        Ok(self
            .post(&["version_files", "update"], &body)
            .await?
            .unwrap_or_default())
    }
}

fn parse<T: serde::de::DeserializeOwned>(body: &[u8], what: &str) -> Result<T> {
    serde_json::from_slice(body).map_err(|source| Error::Parse {
        what: format!("modrinth {what}"),
        source,
    })
}

/// `Retry-After` in seconds (Modrinth sends whole seconds), else `X-Ratelimit-Reset`.
fn retry_after(resp: &reqwest::Response) -> Option<Duration> {
    ["retry-after", "x-ratelimit-reset"].iter().find_map(|h| {
        resp.headers()
            .get(*h)?
            .to_str()
            .ok()?
            .trim()
            .parse::<u64>()
            .ok()
            .map(Duration::from_secs)
    })
}

/// Scheme, host and path (no query) of a URL, for error texts.
fn shown(u: &reqwest::Url) -> String {
    format!(
        "{}://{}{}",
        u.scheme(),
        u.host_str().unwrap_or(""),
        u.path()
    )
}
