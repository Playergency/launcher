//! A CurseForge modpack zip: `manifest.json` (Minecraft, its loader, the files by project and file id) and the
//! overrides folder it names. The same hostile-archive rules as a `.mrpack` (`modrinth::mrpack`): plain relative paths
//! only, no links, capped entries and size.
//!
//! The manifest holds ids only, so every install asks the API for the files (one bulk call) and their projects (one
//! more): addresses, hashes, the folder by the project's class. Files whose author allows no app downloads become
//! [`ManualFile`]s for the player.

use super::{CLASS_MODS, CLASS_RESOURCE_PACKS, CLASS_SHADERS, CurseForge};
use crate::atlauncher::PackLoader;
use crate::download::Hash;
use crate::error::{Error, Result};
use crate::manual::ManualFile;
use crate::modrinth::Target;
use crate::modrinth::mrpack::{
    self, ENTRIES_MAX, From, INDEX_MAX, Installed, OnStep, Override, PackFile, Source, safe_path,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The manifest at a pack's root.
pub const MANIFEST: &str = "manifest.json";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub manifest_type: String,
    pub manifest_version: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub overrides: Option<String>,
    pub minecraft: Game,
    #[serde(default)]
    pub files: Vec<ManifestFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub version: String,
    #[serde(default)]
    pub mod_loaders: Vec<ModLoader>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ModLoader {
    pub id: String,
    #[serde(default)]
    pub primary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestFile {
    #[serde(rename = "projectID")]
    pub project_id: u64,
    #[serde(rename = "fileID")]
    pub file_id: u64,
    #[serde(default = "yes")]
    pub required: bool,
}

fn yes() -> bool {
    true
}

impl Manifest {
    /// The loader it runs on: the primary entry (else the first), `forge-47.2.0`, `neoforge-21.1.83` (sometimes
    /// `neoforge-1.20.1-47.1.79`), `fabric-0.16.7`, `quilt-0.26.0`.
    pub fn loader(&self) -> Result<PackLoader> {
        let l =
            (self.mod_loaders().iter().find(|l| l.primary)).or_else(|| self.mod_loaders().first());
        let Some(l) = l else {
            return Ok(PackLoader::Vanilla);
        };
        let (kind, v) =
            l.id.split_once('-')
                .ok_or_else(|| Error::BadData(format!("CurseForge pack: loader {:?}", l.id)))?;
        // NeoForge on 1.20.1 names the game first.
        let v = v
            .strip_prefix(&format!("{}-", self.minecraft.version))
            .unwrap_or(v)
            .to_string();
        let plain = !v.is_empty()
            && v.len() <= 64
            && v.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-+_".contains(&b));
        if !plain {
            return Err(Error::BadData(format!(
                "CurseForge pack: loader {:?}",
                l.id
            )));
        }
        Ok(match kind {
            "fabric" => PackLoader::Fabric(v),
            "quilt" => PackLoader::Quilt(v),
            "neoforge" => PackLoader::NeoForge(v),
            "forge" => PackLoader::Forge(v),
            other => {
                return Err(Error::Unsupported(format!(
                    "a CurseForge pack on the loader {other:?}"
                )));
            }
        })
    }

    fn mod_loaders(&self) -> &[ModLoader] {
        &self.minecraft.mod_loaders
    }

    /// Checks what can be checked without the API: the type, the format, a plain Minecraft version, the overrides
    /// folder a plain name, the count of files.
    pub fn check(&self) -> Result<()> {
        if self.manifest_type != "minecraftModpack" || self.manifest_version != 1 {
            return Err(Error::Unsupported(format!(
                "a CurseForge manifest {:?} {} (this launcher reads minecraftModpack 1)",
                self.manifest_type, self.manifest_version
            )));
        }
        let mc = &self.minecraft.version;
        let plain = !mc.is_empty()
            && mc.len() <= 64
            && mc
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_ ".contains(&b));
        if !plain {
            return Err(Error::BadData(
                "CurseForge pack: no Minecraft version".into(),
            ));
        }
        if let Some(o) = &self.overrides {
            let p = safe_path(o)?;
            if p.components().count() != 1 {
                return Err(Error::BadData(format!(
                    "CurseForge pack: overrides folder {o:?}"
                )));
            }
        }
        if self.files.len() > ENTRIES_MAX {
            return Err(Error::BadData(format!(
                "CurseForge pack: {} files",
                self.files.len()
            )));
        }
        self.loader().map(|_| ())
    }
}

/// A pack zip read and checked.
#[derive(Debug, Clone)]
pub struct Pack {
    pub manifest: Manifest,
    path: PathBuf,
    overrides: Vec<Override>,
}

/// Whether the zip at `path` is a CurseForge pack (has a `manifest.json` at its root); nothing else is read.
pub fn is_pack(path: &Path) -> bool {
    let Ok(f) = fs::File::open(path) else {
        return false;
    };
    zip::ZipArchive::new(f).is_ok_and(|mut z| z.by_name(MANIFEST).is_ok())
}

/// Reads and checks the pack at `path`.
pub fn open(path: &Path) -> Result<Pack> {
    let io = |source| Error::Io {
        path: path.to_path_buf(),
        source,
    };
    let file = fs::File::open(path).map_err(io)?;
    let bad = |e: zip::result::ZipError| Error::BadData(format!("{}: {e}", path.display()));
    let mut zip = zip::ZipArchive::new(file).map_err(bad)?;
    let manifest: Manifest = {
        let mut f = zip.by_name(MANIFEST).map_err(|_| {
            Error::BadData(format!(
                "{}: no {MANIFEST}: not a CurseForge pack",
                path.display()
            ))
        })?;
        if f.size() > INDEX_MAX {
            return Err(Error::BadData("CurseForge pack: manifest too large".into()));
        }
        let mut bytes = Vec::new();
        (&mut f)
            .take(INDEX_MAX)
            .read_to_end(&mut bytes)
            .map_err(io)?;
        serde_json::from_slice(&bytes).map_err(|source| Error::Parse {
            what: MANIFEST.into(),
            source,
        })?
    };
    manifest.check()?;
    drop(zip);
    let overrides = match &manifest.overrides {
        Some(o) => mrpack::read_overrides(path, &[&format!("{o}/")])?,
        None => Vec::new(),
    };
    Ok(Pack {
        manifest,
        path: path.to_path_buf(),
        overrides,
    })
}

/// What installing a pack takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub minecraft: String,
    pub loader: PackLoader,
    pub files: Vec<PackFile>,
    pub manual: Vec<ManualFile>,
    /// Each project's name and authors (the screens credit them).
    pub credits: Vec<(String, String)>,
}

/// The folder of a project's class in the game folder; `None` for a class a pack's file cannot be installed as.
fn folder(class: Option<u32>) -> Option<&'static str> {
    match class {
        Some(CLASS_MODS) | None => Some("mods"),
        Some(CLASS_RESOURCE_PACKS) => Some("resourcepacks"),
        Some(CLASS_SHADERS) => Some("shaderpacks"),
        Some(_) => None,
    }
}

impl Pack {
    /// What installing it takes: two API calls (its files, their projects). A file on another host than
    /// CurseForge's, without a hash, of a class that is not a mod, resource pack or shader pack refuses the pack by
    /// name; a file without an address is the player's to download.
    pub async fn plan(&self, api: &CurseForge) -> Result<Plan> {
        let wanted: Vec<&ManifestFile> =
            self.manifest.files.iter().filter(|f| f.required).collect();
        let file_ids: Vec<u64> = wanted.iter().map(|f| f.file_id).collect();
        let project_ids: Vec<u64> = wanted.iter().map(|f| f.project_id).collect();
        let files: HashMap<u64, super::File> = (api.files(&file_ids).await?.into_iter())
            .map(|f| (f.id, f))
            .collect();
        let projects: HashMap<u64, super::Mod> = (api.projects(&project_ids).await?.into_iter())
            .map(|m| (m.id, m))
            .collect();
        plan_from(&self.manifest, &files, &projects, api)
    }

    /// Installs `plan` into `target` (`found`: the player's copies of `plan.manual`, in its order).
    pub async fn install(
        &self,
        api: &CurseForge,
        plan: &Plan,
        found: &[PathBuf],
        target: &Target,
        previous: Option<&Installed>,
        progress: OnStep<'_>,
    ) -> Result<Installed> {
        if found.len() != plan.manual.len() {
            return Err(Error::BadData(
                "CurseForge pack: a file to download by hand is missing".into(),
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
        let (files, projects) = mrpack::install_files(
            &api.dl,
            files,
            Some((&self.path, &self.overrides)),
            target,
            previous,
            progress,
        )
        .await?;
        Ok(Installed {
            format: 1,
            name: self.manifest.name.clone(),
            source: Source::CurseForge,
            project_id: None,
            version_id: None,
            version_number: self.manifest.version.clone(),
            files,
            projects,
        })
    }

    /// The paths its overrides write.
    pub fn override_count(&self) -> usize {
        self.overrides.len()
    }
}

/// The plan from the API's answers (pure: tests give the answers).
pub fn plan_from(
    m: &Manifest,
    files: &HashMap<u64, super::File>,
    projects: &HashMap<u64, super::Mod>,
    api: &CurseForge,
) -> Result<Plan> {
    let mut out = Plan {
        minecraft: m.minecraft.version.clone(),
        loader: m.loader()?,
        files: Vec::new(),
        manual: Vec::new(),
        credits: Vec::new(),
    };
    let mut refused = Vec::new();
    for want in m.files.iter().filter(|f| f.required) {
        let file = files.get(&want.file_id).ok_or_else(|| {
            Error::BadData(format!(
                "CurseForge: file {} of project {} is gone",
                want.file_id, want.project_id
            ))
        })?;
        let project = projects.get(&want.project_id);
        let name = project.map_or_else(|| file.display_name.clone(), |p| p.name.clone());
        let Some(dir) = folder(project.and_then(|p| p.class_id)) else {
            refused.push(name);
            continue;
        };
        if file.file_name.contains(['/', '\\']) {
            return Err(Error::BadData(format!(
                "CurseForge: {name} has a path as its file name"
            )));
        }
        let path = format!("{dir}/{}", file.file_name);
        safe_path(&path)?;
        let hash: Hash = file
            .hash()
            .ok_or_else(|| Error::BadData(format!("CurseForge: {name} has no hash")))?;
        let size = (file.file_length > 0).then_some(file.file_length);
        let key = Some(format!("cf:{}", want.project_id));
        if let Some(p) = project {
            out.credits.push((p.name.clone(), p.author_names()));
        }
        match &file.download_url {
            Some(url) if !url.is_empty() => {
                if !api.file_host_allows(url) {
                    return Err(Error::BadData(format!(
                        "CurseForge: {name} is not on CurseForge's file host"
                    )));
                }
                out.files.push(PackFile {
                    path,
                    from: From::Url(url.clone()),
                    hash,
                    size,
                    project: key,
                });
            }
            // The author allows no app downloads: never an address built by hand.
            _ => out.manual.push(ManualFile {
                name: name.clone(),
                file_name: file.file_name.clone(),
                path,
                hash,
                size,
                page: project
                    .and_then(|p| p.file_page(file.id))
                    .unwrap_or_default(),
                project: key,
            }),
        }
    }
    if !refused.is_empty() {
        return Err(Error::Unsupported(format!(
            "the pack has files of a kind this launcher does not install: {}",
            refused.join(", ")
        )));
    }
    Ok(out)
}
