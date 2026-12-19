//! ATLauncher's public packs: the API v1 for the list
//! and a pack's versions, ATLauncher's file host for a version's `Configs.json` (loader, mods) and `Configs.zip` (its
//! configs, sha1-checked).
//!
//! - **Files:** only `download: "server"` mods, from ATLauncher's own file host, each against its published MD5 (the
//!   only hash ATLauncher gives for mods; integrity, not authenticity). A `browser` or `direct` mod is never fetched
//!   by the launcher: the player downloads it from its page and the launcher picks it up by its MD5
//!   ([`crate::manual`]), as CurseForge's blocked mods.
//! - **Accepted:** Fabric, Quilt and NeoForge packs (Forge through the app's Forge hook when it has one), mods of the
//!   types `mods`, `resourcepack` and `shaderpack`; any other type (jar mods, coremods, extract, decomp…) refuses the
//!   pack by name. A pack without a `loader` is an old one with Forge as a mod entry: refused.
//! - **Optional mods:** those ATLauncher marks recommended or selected are installed (the pack as its author
//!   suggests), the others left out; `client: false` mods are a server's.
//! - **Pictures:** a pack's picture is what ATLauncher's own launcher shows: `<file host>/launcher/images/<safe name in
//!   lower case>.png`, listed with its sha1 and size in the file host's `launcher/json/files.json` (read once, folder
//!   `images`); the same address is the `iconUrl` of ATLauncher's GraphQL search. A pack the list does not name has no
//!   picture. ATLauncher publishes no install or download counts for its packs (neither API v1 nor the v2 schema).
//! - **Gentle:** the API answers 429 quickly (seen after ~60 calls): the list is read once and searched
//!   here, a pack's details only when its page opens.

use crate::download::{Download, Downloader, Hash};
use crate::error::{Error, Result};
use crate::modrinth::Target;
use crate::modrinth::mrpack::{self, From, Installed, OnStep, PackFile, Source, safe_path};
use crate::net::{AllowedHosts, ClientOpts, Endpoints, JSON_MAX, http_client, read_capped};
use serde::Deserialize;
use std::path::Path;

/// The answer around every API v1 result.
#[derive(Debug, Deserialize)]
struct Envelope<T> {
    #[serde(default)]
    error: bool,
    #[serde(default)]
    message: Option<String>,
    data: Option<T>,
}

/// One pack of the public list (`packs/simple`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackSummary {
    pub id: u64,
    pub name: String,
    pub safe_name: String,
    #[serde(rename = "type", default)]
    pub kind: String,
}

/// A pack's details (`pack/<safeName>`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackInfo {
    pub id: u64,
    pub name: String,
    pub safe_name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, rename = "websiteURL")]
    pub website_url: Option<String>,
    #[serde(default, rename = "supportURL")]
    pub support_url: Option<String>,
    #[serde(default)]
    pub versions: Vec<PackVersion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PackVersion {
    pub version: String,
    pub minecraft: String,
    /// Unix seconds.
    #[serde(default)]
    pub published: u64,
}

/// A version's `Configs.json` (the fields the install reads).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Configs {
    pub version: String,
    pub minecraft: String,
    #[serde(default)]
    pub loader: Option<LoaderSpec>,
    #[serde(default)]
    pub mods: Vec<Mod>,
    #[serde(default)]
    pub configs: Option<ConfigsZip>,
    #[serde(default)]
    pub no_configs: bool,
    /// `lower` / `upper`: ATLauncher saves every mod's file name in that case.
    #[serde(default)]
    pub case_all_files: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LoaderSpec {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub metadata: LoaderMeta,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct LoaderMeta {
    /// Fabric's and Quilt's loader version.
    #[serde(default)]
    pub loader: Option<String>,
    /// NeoForge's and Forge's version.
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ConfigsZip {
    #[serde(default)]
    pub filesize: u64,
    pub sha1: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Mod {
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub url: String,
    pub file: String,
    pub download: String,
    #[serde(default)]
    pub md5: Option<String>,
    #[serde(default)]
    pub filesize: u64,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default = "yes")]
    pub client: bool,
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub recommended: bool,
    #[serde(default)]
    pub selected: bool,
    #[serde(default)]
    pub website: Option<String>,
    #[serde(default)]
    pub authors: Vec<String>,
}

fn yes() -> bool {
    true
}

/// The loader a pack runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackLoader {
    Vanilla,
    Fabric(String),
    Quilt(String),
    NeoForge(String),
    Forge(String),
}

/// What installing a version takes: its loader, the files fetched from ATLauncher, the ones the player fetches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub minecraft: String,
    pub loader: PackLoader,
    pub files: Vec<PackFile>,
    pub manual: Vec<crate::manual::ManualFile>,
    /// The mods' names and authors (the pack page credits them).
    pub credits: Vec<(String, Vec<String>)>,
}

/// The API client and the downloader of ATLauncher's file host.
#[derive(Debug, Clone)]
pub struct AtLauncher {
    client: reqwest::Client,
    api: String,
    files: String,
    pub(crate) dl: Downloader,
    file_hosts: AllowedHosts,
}

impl AtLauncher {
    pub fn new(ep: &Endpoints, opts: ClientOpts) -> Result<Self> {
        let client = http_client(opts, ep.atlauncher_hosts())?;
        Ok(Self {
            dl: Downloader::new(client.clone(), ep.atlauncher_file_hosts()),
            file_hosts: ep.atlauncher_file_hosts(),
            client,
            api: ep.atlauncher_api.trim_end_matches('/').to_string(),
            files: ep.atlauncher_files.trim_end_matches('/').to_string(),
        })
    }

    /// The downloader's retry delay (tests shorten it).
    pub fn with_retry_base(mut self, d: std::time::Duration) -> Self {
        self.dl = self.dl.with_retry_base(d);
        self
    }

    async fn get(&self, url: &str) -> Result<Option<Vec<u8>>> {
        let resp = self.client.get(url).send().await?;
        let status = resp.status().as_u16();
        if status == 404 {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(Error::Status {
                url: url.to_string(),
                status,
            });
        }
        read_capped(resp, url, JSON_MAX).await.map(Some)
    }

    async fn api<T: serde::de::DeserializeOwned>(&self, segments: &[&str]) -> Result<Option<T>> {
        let url = join(&self.api, segments)?;
        let Some(body) = self.get(&url).await? else {
            return Ok(None);
        };
        let env: Envelope<T> = serde_json::from_slice(&body).map_err(|source| Error::Parse {
            what: format!("ATLauncher {}", segments.join("/")),
            source,
        })?;
        if env.error {
            return Err(Error::BadData(format!(
                "ATLauncher: {}",
                env.message.unwrap_or_default()
            )));
        }
        Ok(env.data)
    }

    /// The public packs (one call; search them with [`search`]).
    pub async fn packs(&self) -> Result<Vec<PackSummary>> {
        let list: Vec<PackSummary> = self.api(&["packs", "simple"]).await?.unwrap_or_default();
        Ok(list.into_iter().filter(|p| p.kind == "public").collect())
    }

    /// A pack's details, its versions newest first (`None`: no such pack).
    pub async fn pack(&self, safe_name: &str) -> Result<Option<PackInfo>> {
        self.api(&["pack", safe_name]).await
    }

    /// Version `version` of pack `safe_name`: its `Configs.json`.
    pub async fn configs(&self, safe_name: &str, version: &str) -> Result<Configs> {
        let url = join(
            &self.files,
            &["packs", safe_name, "versions", version, "Configs.json"],
        )?;
        let body = self.get(&url).await?.ok_or_else(|| {
            Error::BadData(format!(
                "ATLauncher: {safe_name} {version} has no Configs.json"
            ))
        })?;
        serde_json::from_slice(&body).map_err(|source| Error::Parse {
            what: format!("ATLauncher {safe_name} {version} Configs.json"),
            source,
        })
    }

    /// Whether `url` is on ATLauncher's file host.
    pub fn file_host_allows(&self, url: &str) -> bool {
        self.file_hosts.check(url).is_ok()
    }

    /// What installing `configs` takes, or why it cannot be installed.
    pub fn plan(&self, configs: &Configs) -> Result<Plan> {
        plan(&self.files, configs)
    }

    /// Installs `plan` into `target`'s game folder (`previous`: an update's old record); `found`: where the player's
    /// own copies of `plan.manual` are, in its order (each checked again by its MD5). The configs zip comes first
    /// (sha1-checked), then the mods.
    #[allow(clippy::too_many_arguments)]
    pub async fn install(
        &self,
        safe_name: &str,
        configs: &Configs,
        plan: &Plan,
        found: &[std::path::PathBuf],
        target: &Target,
        previous: Option<&Installed>,
        work: &Path,
        progress: OnStep<'_>,
    ) -> Result<Installed> {
        if found.len() != plan.manual.len() {
            return Err(Error::BadData(
                "ATLauncher: a file to download by hand is missing".into(),
            ));
        }
        let mut files = plan.files.clone();
        for (m, at) in plan.manual.iter().zip(found) {
            files.push(PackFile {
                path: m.path.clone(),
                from: From::Local(at.clone()),
                hash: m.hash.clone(),
                size: m.size,
                project: m.project.clone(),
            });
        }
        // The configs zip: fetched beside the game (never inside it) under a name no other process can guess, checked,
        // read as overrides at its root, removed whatever happens.
        let zip = work.join(format!(
            ".atl-configs-{}.zip",
            crate::padbridge::random_key()?
        ));
        let r = self
            .install_with_configs(configs, safe_name, &zip, files, target, previous, progress)
            .await;
        let _ = std::fs::remove_file(&zip);
        r
    }

    /// [`Self::install`]'s second half: the configs zip at `zip`, then the engine.
    #[allow(clippy::too_many_arguments)]
    async fn install_with_configs(
        &self,
        configs: &Configs,
        safe_name: &str,
        zip: &Path,
        files: Vec<PackFile>,
        target: &Target,
        previous: Option<&Installed>,
        progress: OnStep<'_>,
    ) -> Result<Installed> {
        let overrides = match &configs.configs {
            Some(c) if !configs.no_configs => {
                let url = join(
                    &self.files,
                    &[
                        "packs",
                        safe_name,
                        "versions",
                        &configs.version,
                        "Configs.zip",
                    ],
                )?;
                self.dl
                    .fetch(&Download {
                        url,
                        dest: zip.to_path_buf(),
                        hash: Hash::Sha1(c.sha1.to_ascii_lowercase()),
                        size: (c.filesize > 0).then_some(c.filesize),
                        executable: false,
                    })
                    .await?;
                Some(mrpack::read_overrides(zip, &[""])?)
            }
            _ => None,
        };
        let r = mrpack::install_files(
            &self.dl,
            files,
            overrides.as_ref().map(|o| (zip, o.as_slice())),
            target,
            previous,
            progress,
        )
        .await;
        let (files, projects) = r?;
        Ok(Installed {
            format: 1,
            name: safe_name.to_string(),
            source: Source::AtLauncher,
            project_id: Some(safe_name.to_string()),
            version_id: Some(configs.version.clone()),
            version_number: configs.version.clone(),
            files,
            projects,
        })
    }
}

/// The largest `files.json` read (its list is about 20 KiB).
pub const FILES_JSON_MAX: u64 = 1 << 20;
/// The largest pack picture read (the biggest listed was 100 KiB).
pub const PICTURE_MAX: u64 = 512 << 10;

/// One entry of the file host's `launcher/json/files.json`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct LauncherFile {
    name: String,
    folder: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    sha1: String,
}

/// A pack picture the file host lists: its address and published sha1 and size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub url: String,
    pub sha1: String,
    pub size: u64,
}

impl AtLauncher {
    /// Every pack picture the file host lists, by the pack's safe name in lower case (one call).
    pub async fn pictures(&self) -> Result<std::collections::HashMap<String, Picture>> {
        let url = join(&self.files, &["launcher", "json", "files.json"])?;
        let resp = self.client.get(&url).send().await?;
        if !resp.status().is_success() {
            return Err(Error::Status {
                url,
                status: resp.status().as_u16(),
            });
        }
        let body = read_capped(resp, &url, FILES_JSON_MAX).await?;
        let list: Vec<LauncherFile> =
            serde_json::from_slice(&body).map_err(|source| Error::Parse {
                what: "ATLauncher files.json".into(),
                source,
            })?;
        let mut out = std::collections::HashMap::new();
        for f in list {
            let Some(stem) = f.name.strip_suffix(".png") else {
                continue;
            };
            let sha_ok = f.sha1.len() == 40 && f.sha1.bytes().all(|b| b.is_ascii_hexdigit());
            if f.folder != "images" || !sha_ok || f.size == 0 || f.size > PICTURE_MAX {
                continue;
            }
            let Ok(url) = join(&self.files, &["launcher", "images", &f.name]) else {
                continue;
            };
            out.insert(
                stem.to_ascii_lowercase(),
                Picture {
                    url,
                    sha1: f.sha1.to_ascii_lowercase(),
                    size: f.size,
                },
            );
        }
        Ok(out)
    }

    /// A picture's bytes, checked against its published size and sha1 (a mismatch is an error, never shown).
    pub async fn picture(&self, p: &Picture) -> Result<Vec<u8>> {
        if !self.file_host_allows(&p.url) {
            return Err(Error::BadData(format!("ATLauncher picture {}", p.url)));
        }
        let resp = self.client.get(&p.url).send().await?;
        if !resp.status().is_success() {
            return Err(Error::Status {
                url: p.url.clone(),
                status: resp.status().as_u16(),
            });
        }
        let body = read_capped(resp, &p.url, PICTURE_MAX).await?;
        let got = Hash::Sha1(String::new()).digest(&body);
        if body.len() as u64 != p.size || got != p.sha1 {
            return Err(Error::BadData(format!(
                "ATLauncher picture {}: size or sha1 does not match files.json",
                p.url
            )));
        }
        Ok(body)
    }
}

/// `base/<segments…>`, each percent-encoded (a name never adds a path segment).
fn join(base: &str, segments: &[&str]) -> Result<String> {
    let mut u = reqwest::Url::parse(base)
        .map_err(|e| Error::Config(format!("ATLauncher endpoint {base}: {e}")))?;
    for s in segments {
        if s.is_empty() || s.len() > 128 || *s == "." || *s == ".." {
            return Err(Error::BadData(format!("ATLauncher: invalid name {s:?}")));
        }
    }
    u.path_segments_mut()
        .map_err(|()| Error::Config("ATLauncher endpoint".into()))?
        .pop_if_empty()
        .extend(segments);
    Ok(u.to_string())
}

/// The packs of `list` whose name has every word of `query` (case ignored), in the list's order.
pub fn search<'a>(list: &'a [PackSummary], query: &str) -> Vec<&'a PackSummary> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    (list.iter())
        .filter(|p| {
            let name = p.name.to_lowercase();
            words.iter().all(|w| name.contains(w))
        })
        .collect()
}

/// The mod types a pack may use here, with their folder in the game folder.
fn folder(kind: &str) -> Option<&'static str> {
    match kind {
        "mods" => Some("mods"),
        "resourcepack" => Some("resourcepacks"),
        "shaderpack" => Some("shaderpacks"),
        _ => None,
    }
}

fn is_md5(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// [`AtLauncher::plan`] against file host `files`.
pub fn plan(files: &str, c: &Configs) -> Result<Plan> {
    let loader = match &c.loader {
        None if c.mods.iter().any(|m| m.kind == "forge" || m.kind == "mcpc") => {
            return Err(Error::Unsupported(
                "an old ATLauncher pack with Forge as a mod (not supported)".into(),
            ));
        }
        None => PackLoader::Vanilla,
        Some(l) => {
            let v = |o: &Option<String>| o.clone().filter(|s| !s.is_empty());
            match (
                l.kind.as_str(),
                v(&l.metadata.loader),
                v(&l.metadata.version),
            ) {
                ("fabric", Some(v), _) => PackLoader::Fabric(v),
                ("quilt", Some(v), _) => PackLoader::Quilt(v),
                ("neoforge", _, Some(v)) => PackLoader::NeoForge(v),
                ("forge", _, Some(v)) => PackLoader::Forge(v),
                (other, _, _) => {
                    return Err(Error::Unsupported(format!(
                        "an ATLauncher pack on the loader {other:?} without a version (not supported)"
                    )));
                }
            }
        }
    };
    let case = |f: &str| match c.case_all_files.as_deref() {
        Some("lower") => f.to_lowercase(),
        Some("upper") => f.to_uppercase(),
        _ => f.to_string(),
    };
    let mut out = Plan {
        minecraft: c.minecraft.clone(),
        loader,
        files: Vec::new(),
        manual: Vec::new(),
        credits: Vec::new(),
    };
    let mut refused = Vec::new();
    for m in &c.mods {
        if !m.client || (m.optional && !m.recommended && !m.selected) {
            continue;
        }
        let Some(dir) = folder(&m.kind) else {
            refused.push(format!("{} ({})", m.name, m.kind));
            continue;
        };
        let md5 = (m.md5.as_deref())
            .filter(|h| is_md5(h))
            .ok_or_else(|| Error::BadData(format!("ATLauncher: {} has no MD5", m.name)))?
            .to_ascii_lowercase();
        let name = case(&m.file);
        // One plain file name: no folder, no `..`.
        if name.contains('/') {
            return Err(Error::BadData(format!(
                "ATLauncher: {} has a path as its file name",
                m.name
            )));
        }
        let path = format!("{dir}/{name}");
        safe_path(&path)?;
        let size = (m.filesize > 0).then_some(m.filesize);
        let project = Some(format!("atl:{}", m.name));
        out.credits.push((m.name.clone(), m.authors.clone()));
        match m.download.as_str() {
            "server" => {
                // A relative address on ATLauncher's file host, never another host.
                if m.url.contains("://") || m.url.starts_with('/') {
                    return Err(Error::BadData(format!(
                        "ATLauncher: {} is not on ATLauncher's file host",
                        m.name
                    )));
                }
                let segments: Vec<&str> = m.url.split('/').collect();
                out.files.push(PackFile {
                    path,
                    from: From::Url(join(files, &segments)?),
                    hash: Hash::Md5(md5),
                    size,
                    project,
                });
            }
            "browser" | "direct" => out.manual.push(crate::manual::ManualFile {
                name: m.name.clone(),
                file_name: m.file.clone(),
                path,
                hash: Hash::Md5(md5),
                size,
                // The exact file's page (its `url`; matched by hash, so the project's page is only the fallback).
                page: Some(m.url.clone())
                    .filter(|u| u.starts_with("https://"))
                    .or_else(|| (m.website.clone()).filter(|w| w.starts_with("https://")))
                    .unwrap_or_default(),
                project,
            }),
            other => {
                return Err(Error::Unsupported(format!(
                    "ATLauncher: {} downloads as {other:?}",
                    m.name
                )));
            }
        }
    }
    if !refused.is_empty() {
        return Err(Error::Unsupported(format!(
            "the pack has mods of a kind this launcher does not install: {}",
            refused.join(", ")
        )));
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
