//! CurseForge: modpacks (search, a pack's versions,
//! install of its zip: `manifest.json` and its overrides), pack updates, a pack zip's import and single mods in Mody.
//!
//! - **The key** (`x-api-key`) is compiled only into official builds ([`key`]: `PGL_CURSEFORGE_KEY` at build time,
//!   from Sezam in the release scripts). Without one CurseForge does not appear at all. It is a [`Secret`]: never in
//!   logs or `Debug`; the API client follows a redirect only on the API's own host (no other host ever sees it), and
//!   files are fetched by another client without it.
//! - **Files** only from CurseForge's file host ([`crate::net::Endpoints::curseforge_file_hosts`]; redirected to its
//!   storage host only), each against the hash the API publishes: SHA-1, else MD5. A file the API gives no
//!   `downloadUrl` (its author allows no app downloads) is never fetched from an address built by hand: the player
//!   downloads it from its page and the launcher picks it up by hash ([`crate::manual`]).
//! - **Terms** (3rd Party API Terms §3.1(e), no caching of API data): nothing the API answers is kept on disk; the
//!   app keeps answers only in memory for the session's needs.

pub mod pack;
#[cfg(test)]
mod tests;

use crate::download::{Downloader, Hash};
use crate::error::{Error, Result};
use crate::net::{AllowedHosts, ClientOpts, Endpoints, JSON_MAX, http_client, read_capped};
use crate::secret::Secret;
use serde::{Deserialize, Serialize};

/// Minecraft's game id on CurseForge.
pub const MINECRAFT: u32 = 432;
/// The classes (`/v1/categories?gameId=432&classesOnly=true`).
pub const CLASS_MODS: u32 = 6;
pub const CLASS_RESOURCE_PACKS: u32 = 12;
pub const CLASS_SHADERS: u32 = 6552;
pub const CLASS_MODPACKS: u32 = 4471;
/// The API's limit on `index + pageSize` of a search.
pub const SEARCH_WINDOW: u32 = 10_000;
/// The most results one search page asks for (the API's own limit).
pub const PAGE_MAX: u32 = 50;
/// The most ids one bulk call sends.
const BULK_MAX: usize = 500;
/// The largest picture read (a logo, a screenshot).
pub const PICTURE_MAX: u64 = 2 << 20;

/// The key official builds carry (`PGL_CURSEFORGE_KEY` when this crate was built); `None` in forks, dev builds and
/// public CI: CurseForge is then left out everywhere, without an error.
pub fn key() -> Option<Secret> {
    option_env!("PGL_CURSEFORGE_KEY")
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(Secret::new)
}

/// CurseForge's mod loader ids (`modLoaderType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LoaderType {
    Forge = 1,
    Fabric = 4,
    Quilt = 5,
    NeoForge = 6,
}

impl LoaderType {
    /// The name CurseForge lists among a file's `gameVersions`.
    pub fn name(self) -> &'static str {
        match self {
            LoaderType::Forge => "Forge",
            LoaderType::Fabric => "Fabric",
            LoaderType::Quilt => "Quilt",
            LoaderType::NeoForge => "NeoForge",
        }
    }

    pub const ALL: [LoaderType; 4] = [
        LoaderType::Fabric,
        LoaderType::Quilt,
        LoaderType::NeoForge,
        LoaderType::Forge,
    ];
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Links {
    #[serde(default)]
    pub website_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Picture {
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Author {
    pub name: String,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileIndex {
    pub game_version: String,
    pub file_id: u64,
    #[serde(default)]
    pub mod_loader: Option<u32>,
}

/// A project ("mod" in the API: a mod, a pack, a modpack).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mod {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub links: Links,
    #[serde(default)]
    pub logo: Option<Picture>,
    #[serde(default)]
    pub screenshots: Vec<Picture>,
    #[serde(default)]
    pub authors: Vec<Author>,
    #[serde(default)]
    pub download_count: f64,
    #[serde(default)]
    pub class_id: Option<u32>,
    /// `false`: the author allows no downloads from apps (its files then have no `downloadUrl`).
    #[serde(default)]
    pub allow_mod_distribution: Option<bool>,
    #[serde(default)]
    pub latest_files_indexes: Vec<FileIndex>,
}

impl Mod {
    /// The project's page on CurseForge.
    pub fn page(&self) -> Option<&str> {
        self.links
            .website_url
            .as_deref()
            .filter(|u| u.starts_with("https://www.curseforge.com/"))
    }

    /// The page of one of its files (where the player downloads a file the API gives no address for; Prism Launcher
    /// sends the player to the same page).
    pub fn file_page(&self, file: u64) -> Option<String> {
        self.page()
            .map(|p| format!("{}/download/{file}", p.trim_end_matches('/')))
    }

    /// The loaders it has files for (from its latest files' index).
    pub fn loaders(&self) -> Vec<LoaderType> {
        let mut out: Vec<LoaderType> = (LoaderType::ALL.iter().copied())
            .filter(|l| (self.latest_files_indexes.iter()).any(|i| i.mod_loader == Some(*l as u32)))
            .collect();
        out.dedup();
        out
    }

    /// The newest Minecraft it has a file for (the index's first entry: the API lists newest first).
    pub fn newest_minecraft(&self) -> Option<&str> {
        self.latest_files_indexes
            .first()
            .map(|i| i.game_version.as_str())
    }

    pub fn author_names(&self) -> String {
        (self.authors.iter().map(|a| a.name.as_str()))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct FileHash {
    pub value: String,
    pub algo: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDependency {
    pub mod_id: u64,
    /// 3: required.
    pub relation_type: u32,
}

/// One file of a project.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
    pub id: u64,
    pub mod_id: u64,
    #[serde(default)]
    pub display_name: String,
    pub file_name: String,
    /// 1 release, 2 beta, 3 alpha.
    #[serde(default)]
    pub release_type: u32,
    #[serde(default)]
    pub hashes: Vec<FileHash>,
    #[serde(default)]
    pub file_date: String,
    #[serde(default)]
    pub file_length: u64,
    /// `None`: the author allows no app downloads.
    #[serde(default)]
    pub download_url: Option<String>,
    /// Minecraft versions and loader names mixed (`["Fabric", "26.3", "Client"]`).
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub dependencies: Vec<FileDependency>,
    #[serde(default = "yes")]
    pub is_available: bool,
}

fn yes() -> bool {
    true
}

fn hex(len: usize, s: &str) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

impl File {
    /// The hash to check it against: SHA-1, else MD5 (the API publishes no stronger one).
    pub fn hash(&self) -> Option<Hash> {
        let of = |algo: u32, len: usize| {
            (self.hashes.iter())
                .find(|h| h.algo == algo && hex(len, &h.value))
                .map(|h| h.value.to_ascii_lowercase())
        };
        of(1, 40)
            .map(Hash::Sha1)
            .or_else(|| of(2, 32).map(Hash::Md5))
    }

    /// Whether it is for loader `l` (named in its versions).
    pub fn for_loader(&self, l: LoaderType) -> bool {
        self.game_versions.iter().any(|v| v == l.name())
    }

    /// The loaders it names.
    pub fn loaders(&self) -> Vec<LoaderType> {
        (LoaderType::ALL.iter().copied())
            .filter(|l| self.for_loader(*l))
            .collect()
    }

    /// The Minecraft versions it names (the entries that start with a digit).
    pub fn minecraft(&self) -> Vec<String> {
        (self.game_versions.iter())
            .filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))
            .cloned()
            .collect()
    }

    /// The projects it needs (relation 3).
    pub fn required(&self) -> impl Iterator<Item = u64> + '_ {
        (self.dependencies.iter())
            .filter(|d| d.relation_type == 3)
            .map(|d| d.mod_id)
    }

    /// `YYYY-MM-DD`.
    pub fn date(&self) -> &str {
        self.file_date.get(..10).unwrap_or("")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pagination {
    #[serde(default)]
    pub index: u32,
    #[serde(default)]
    pub result_count: u32,
    #[serde(default)]
    pub total_count: u64,
}

/// One page of a search.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SearchPage {
    pub hits: Vec<Mod>,
    pub total: u32,
}

#[derive(Deserialize)]
struct Data<T> {
    data: T,
    #[serde(default)]
    pagination: Option<Pagination>,
}

/// A search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Search {
    pub class: u32,
    pub text: String,
    pub minecraft: Option<String>,
    pub loader: Option<LoaderType>,
    pub offset: u32,
    pub limit: u32,
}

/// The API client (with the key) and the downloader of CurseForge's file host (without it).
#[derive(Clone)]
pub struct CurseForge {
    api_client: reqwest::Client,
    api: String,
    key: Secret,
    pub(crate) dl: Downloader,
    pictures: reqwest::Client,
    picture_hosts: AllowedHosts,
    file_hosts: AllowedHosts,
}

impl std::fmt::Debug for CurseForge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CurseForge")
            .field("api", &self.api)
            .field("key", &self.key)
            .finish()
    }
}

impl CurseForge {
    /// The client of `ep`'s CurseForge with `key`.
    pub fn new(ep: &Endpoints, opts: ClientOpts, key: Secret) -> Result<Self> {
        // Redirects of the API only to the host it is talking to: the key goes nowhere else.
        let api_client = crate::net::login_client(opts)?;
        let files = http_client(opts, ep.curseforge_redirect_hosts())?;
        Ok(Self {
            api_client,
            api: ep.curseforge_api.trim_end_matches('/').to_string(),
            key,
            dl: Downloader::new(files, ep.curseforge_file_hosts()),
            pictures: http_client(opts, ep.curseforge_picture_hosts())?,
            picture_hosts: ep.curseforge_picture_hosts(),
            file_hosts: ep.curseforge_file_hosts(),
        })
    }

    /// The official build's client, or `None` without a key.
    pub fn official(ep: &Endpoints, opts: ClientOpts) -> Option<Self> {
        key().and_then(|k| Self::new(ep, opts, k).ok())
    }

    /// The downloader's retry delay (tests shorten it).
    pub fn with_retry_base(mut self, d: std::time::Duration) -> Self {
        self.dl = self.dl.with_retry_base(d);
        self
    }

    fn key_header(&self) -> Result<reqwest::header::HeaderValue> {
        let mut v = reqwest::header::HeaderValue::from_str(self.key.expose())
            .map_err(|_| Error::Config("the CurseForge key is not a header value".into()))?;
        v.set_sensitive(true);
        Ok(v)
    }

    async fn send(&self, req: reqwest::RequestBuilder, what: &str) -> Result<Option<Vec<u8>>> {
        let resp = req
            .header("x-api-key", self.key_header()?)
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await?;
        let status = resp.status().as_u16();
        if status == 404 {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(Error::Status {
                url: format!("CurseForge {what}"),
                status,
            });
        }
        read_capped(resp, what, JSON_MAX).await.map(Some)
    }

    async fn get<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<Option<Data<T>>> {
        let mut url = reqwest::Url::parse(&format!("{}{path}", self.api))
            .map_err(|e| Error::Config(format!("CurseForge endpoint: {e}")))?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let body = self.send(self.api_client.get(url), path).await?;
        body.map(|b| parse(&b, path)).transpose()
    }

    async fn post<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        json: &serde_json::Value,
    ) -> Result<Option<Data<T>>> {
        let url = format!("{}{path}", self.api);
        let body = self
            .send(self.api_client.post(url).json(json), path)
            .await?;
        body.map(|b| parse(&b, path)).transpose()
    }

    /// Projects of `s.class` for Minecraft (most downloaded first).
    pub async fn search(&self, s: &Search) -> Result<SearchPage> {
        let limit = s.limit.clamp(1, PAGE_MAX);
        if s.offset.saturating_add(limit) > SEARCH_WINDOW {
            return Ok(SearchPage::default());
        }
        let mut q = vec![
            ("gameId", MINECRAFT.to_string()),
            ("classId", s.class.to_string()),
            ("sortField", "2".into()),
            ("sortOrder", "desc".into()),
            ("index", s.offset.to_string()),
            ("pageSize", limit.to_string()),
        ];
        if !s.text.trim().is_empty() {
            q.push(("searchFilter", s.text.trim().to_string()));
        }
        if let Some(mc) = &s.minecraft {
            q.push(("gameVersion", mc.clone()));
        }
        if let Some(l) = s.loader {
            q.push(("modLoaderType", (l as u32).to_string()));
        }
        let d: Data<Vec<Mod>> = self
            .get("/v1/mods/search", &q)
            .await?
            .ok_or_else(|| Error::BadData("CurseForge: no search".into()))?;
        let total = d.pagination.map_or(0, |p| p.total_count);
        Ok(SearchPage {
            hits: d.data,
            total: total.min(u64::from(SEARCH_WINDOW)) as u32,
        })
    }

    /// A project (`None`: no such one).
    pub async fn project(&self, id: u64) -> Result<Option<Mod>> {
        Ok(self
            .get::<Mod>(&format!("/v1/mods/{id}"), &[])
            .await?
            .map(|d| d.data))
    }

    /// Projects by id, in one call per [`BULK_MAX`].
    pub async fn projects(&self, ids: &[u64]) -> Result<Vec<Mod>> {
        let mut out = Vec::new();
        for chunk in ids.chunks(BULK_MAX) {
            let d: Option<Data<Vec<Mod>>> = self
                .post("/v1/mods", &serde_json::json!({ "modIds": chunk }))
                .await?;
            out.extend(d.map(|d| d.data).unwrap_or_default());
        }
        Ok(out)
    }

    /// Files by id, in one call per [`BULK_MAX`].
    pub async fn files(&self, ids: &[u64]) -> Result<Vec<File>> {
        let mut out = Vec::new();
        for chunk in ids.chunks(BULK_MAX) {
            let d: Option<Data<Vec<File>>> = self
                .post("/v1/mods/files", &serde_json::json!({ "fileIds": chunk }))
                .await?;
            out.extend(d.map(|d| d.data).unwrap_or_default());
        }
        Ok(out)
    }

    /// A project's files, newest first (at most `limit`), for Minecraft `minecraft` and `loader` when given.
    pub async fn project_files(
        &self,
        id: u64,
        minecraft: Option<&str>,
        loader: Option<LoaderType>,
        limit: u32,
    ) -> Result<Vec<File>> {
        let mut q = vec![("pageSize", limit.clamp(1, PAGE_MAX).to_string())];
        if let Some(mc) = minecraft {
            q.push(("gameVersion", mc.to_string()));
        }
        if let Some(l) = loader {
            q.push(("modLoaderType", (l as u32).to_string()));
        }
        Ok(self
            .get::<Vec<File>>(&format!("/v1/mods/{id}/files"), &q)
            .await?
            .map(|d| d.data)
            .unwrap_or_default())
    }

    /// A project's long description (HTML).
    pub async fn description(&self, id: u64) -> Result<String> {
        Ok(self
            .get::<String>(&format!("/v1/mods/{id}/description"), &[])
            .await?
            .map(|d| d.data)
            .unwrap_or_default())
    }

    /// Downloads file `url` (CurseForge's file host only) to `to`, checked against `hash` (and `size` when known).
    pub async fn download(
        &self,
        url: &str,
        to: &std::path::Path,
        hash: Hash,
        size: u64,
    ) -> Result<()> {
        self.dl
            .fetch(&crate::download::Download {
                url: url.to_string(),
                dest: to.to_path_buf(),
                hash,
                size: (size > 0).then_some(size),
                executable: false,
            })
            .await
    }

    /// Whether `url` is on CurseForge's file host.
    pub fn file_host_allows(&self, url: &str) -> bool {
        self.file_hosts.check(url).is_ok()
    }

    /// Whether `url` is on CurseForge's picture host.
    pub fn picture_host_allows(&self, url: &str) -> bool {
        self.picture_hosts.check(url).is_ok()
    }

    /// A picture (logo, screenshot) from CurseForge's picture host, at most `max` bytes.
    pub async fn picture(&self, url: &str, max: u64) -> Result<Vec<u8>> {
        self.picture_hosts.check(url)?;
        crate::net::get_bytes(&self.pictures, url, max).await
    }
}

fn parse<T: serde::de::DeserializeOwned>(body: &[u8], what: &str) -> Result<T> {
    serde_json::from_slice(body).map_err(|source| Error::Parse {
        what: format!("CurseForge {what}"),
        source,
    })
}

/// What the key answers (the live probe, `scripts/curseforge-probe`): the HTTP status of a search and of a project
/// read, never the key itself.
pub async fn probe(ep: &Endpoints, key: Secret) -> Result<(u16, u16)> {
    let cf = CurseForge::new(ep, ClientOpts::default(), key)?;
    let status = |r: Result<()>| match r {
        Ok(()) => 200,
        Err(Error::Status { status, .. }) => status,
        Err(_) => 0,
    };
    let search = cf
        .search(&Search {
            class: CLASS_MODPACKS,
            text: String::new(),
            minecraft: None,
            loader: None,
            offset: 0,
            limit: 1,
        })
        .await
        .map(|_| ());
    // Just Enough Items: a project that has been there for years.
    let project = cf.project(238_222).await.map(|_| ());
    Ok((status(search), status(project)))
}
