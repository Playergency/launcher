//! Mods, shader packs and resource packs from Modrinth (API v2, no key; stage 3 of design.md).
//!
//! - [`api`]: the HTTP client ([`Modrinth`]): search, project and version lists, lookups by hash, with our
//!   User-Agent, a size cap, and `Retry-After` honoured on a 429.
//! - [`pick`]: which version of a project fits an instance (pure).
//! - [`content`]: what is installed in an instance: the record `<instance>/pgl-content.json` and the folder scan
//!   (hand-placed files are "local" and never deleted silently).
//! - [`ops`]: install with dependencies, update, remove (with the dependencies nothing else needs), enable and
//!   disable. Each change is two-phase where the caller has a choice: a plan first, then apply.
//!
//! Nothing here takes the data folder's lock: the app holds it while it runs, the CLI takes it per command.

pub mod api;
pub mod content;
pub mod mrpack;
#[cfg(test)]
mod mrpack_tests;
pub mod ops;
pub mod pick;
pub mod snapshot;
pub mod solve;
#[cfg(test)]
mod tests;

use crate::packopts::ShaderLoader;
use crate::{
    error::{Error, Result},
    instance::InstanceConfig,
    layout::Layout,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub use api::{
    Dependency, DependencyType, FileHashes, Modrinth, Project, SearchHit, SearchPage, SearchQuery,
    Version, VersionFile, VersionType,
};
pub use content::{Entry, Item, RECORD_FILE, RECORD_FORMAT, Record, Scan};
pub use ops::{
    Applied, InstallPlan, Offer, OfferReason, Pins, Planned, Problem, RemovePlan, Update,
    apply_install, apply_install_solved, apply_remove, apply_update, apply_update_solved,
    check_updates, fill_record, plan_install, plan_install_pinned, plan_remove, preview_updates,
    restore_previous, set_enabled, shader_loader_ready,
};
pub use pick::pick_version;

/// Iris, the shader loader for Fabric (Modrinth project id). Shader packs on a Fabric instance need it; it brings
/// Sodium as its own required dependency.
pub const IRIS_PROJECT: &str = "YL57xq9U";
/// Xaero's Minimap and Xaero's World Map (Modrinth project ids): the minimap never comes alone (`ops::paired`).
pub const XAERO_MINIMAP: &str = "1bokaNcj";
pub const XAERO_WORLD_MAP: &str = "NcUtCpym";
/// Iris's Fabric mod id (to recognise a hand-placed Iris jar).
pub const IRIS_MOD_ID: &str = "iris";

/// What kind of content a project is; each has its own folder in the game directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Mod,
    Shader,
    #[serde(rename = "resourcepack")]
    ResourcePack,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Mod, Kind::Shader, Kind::ResourcePack];

    /// Modrinth's `project_type`.
    pub fn project_type(self) -> &'static str {
        match self {
            Kind::Mod => "mod",
            Kind::Shader => "shader",
            Kind::ResourcePack => "resourcepack",
        }
    }

    /// The folder in the game directory (`.minecraft`).
    pub fn folder(self) -> &'static str {
        match self {
            Kind::Mod => "mods",
            Kind::Shader => "shaderpacks",
            Kind::ResourcePack => "resourcepacks",
        }
    }

    /// From Modrinth's `project_type` (or our own name); `None` for a type we do not install (modpack, plugin,
    /// data pack).
    pub fn from_project_type(s: &str) -> Option<Kind> {
        match s {
            "mod" => Some(Kind::Mod),
            "shader" => Some(Kind::Shader),
            "resourcepack" => Some(Kind::ResourcePack),
            _ => None,
        }
    }
}

/// Whether Minecraft `minecraft` reads resource packs (1.6.1 and 13w24a on; before them, and in Beta, Alpha,
/// Infdev, Classic and pre-Classic, texture packs: no Modrinth resource pack fits). A name that reads as neither
/// a release nor a weekly snapshot (`26.4-snapshot-1`, `1.14-pre1`) counts as new.
pub fn resource_packs_supported(minecraft: &str) -> bool {
    if minecraft.starts_with(['a', 'b', 'c', 'r']) || minecraft.starts_with("inf-") {
        return false;
    }
    // Weekly snapshots: YYwWWx.
    if let Some((yy, rest)) = minecraft.split_once('w')
        && let (Ok(yy), Some(ww)) = (
            yy.parse::<u32>(),
            rest.get(..2).and_then(|w| w.parse::<u32>().ok()),
        )
    {
        return (yy, ww) >= (13, 24);
    }
    let core = minecraft.split(['-', ' ']).next().unwrap_or(minecraft);
    let n: Vec<u32> = core.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    let v = |i: usize| n.get(i).copied().unwrap_or(0);
    !(v(0) == 1 && (v(1), v(2)) < (6, 1))
}

impl std::str::FromStr for Kind {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        Kind::from_project_type(s)
            .ok_or_else(|| format!("unknown kind {s:?}: use mod, shader or resourcepack"))
    }
}

/// The instance a Modrinth operation works on: where its content lives and what it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// `<instance>`: the record lives here, next to `instance.toml`.
    pub dir: PathBuf,
    /// `<instance>/.minecraft`, the game directory.
    pub game_dir: PathBuf,
    /// The Minecraft version id.
    pub minecraft: String,
    /// Whether the instance runs Fabric (Fabric's loader or Quilt's).
    pub fabric: bool,
    /// Whether that loader is Quilt's, which runs Quilt's and Fabric's mods.
    pub quilt: bool,
    /// Legacy Fabric's or Babric's Modrinth loader tag (`legacy-fabric`, `babric`) when the instance runs one of them
    /// (`fabric` is true then): its mods are that loader's builds only.
    pub old_fabric: Option<&'static str>,
    /// Whether the instance runs NeoForge (then `fabric` is false): its mods are Modrinth's `neoforge` builds, its
    /// shader loader Iris's NeoForge build where Modrinth has one (NeoForge's mod browser in 1.0).
    pub neoforge: bool,
    /// Whether the instance runs Forge (then `fabric` and `neoforge` are false): its mods are Modrinth's `forge`
    /// builds; shader packs are not offered there (Iris has no Forge build).
    pub forge: bool,
    /// The shader loader among the game's enabled mod jars (`packopts::shader_loader_in_folder`): on Forge, Oculus or
    /// OptiFine there lets shader packs in (Iris has no Forge build); anywhere, it is the one whose settings choose
    /// the shader pack. `None` in [`Target::new`].
    pub shader_loader: Option<crate::packopts::ShaderLoader>,
    /// The Fabric Loader version and Java's feature version, for the mod check (`None`: not known, not checked).
    pub loader_version: Option<String>,
    pub java: Option<u32>,
}

impl Target {
    /// An instance by its folder; the game directory is `<dir>/.minecraft` (as `launch` uses it).
    pub fn new(dir: impl Into<PathBuf>, minecraft: impl Into<String>, fabric: bool) -> Self {
        let dir = dir.into();
        Self {
            game_dir: dir.join(".minecraft"),
            dir,
            minecraft: minecraft.into(),
            fabric,
            quilt: false,
            old_fabric: None,
            neoforge: false,
            forge: false,
            shader_loader: None,
            loader_version: None,
            java: None,
        }
    }

    /// The game the mod check judges against.
    pub fn env(&self) -> crate::modcheck::GameEnv {
        crate::modcheck::GameEnv {
            minecraft: Some(self.minecraft.clone()),
            fabricloader: self.loader_version.clone(),
            java: self.java,
        }
    }

    /// The target of a saved instance.
    pub fn for_instance(layout: &Layout, cfg: &InstanceConfig) -> Result<Self> {
        let mut t = Self::new(layout.instance(&cfg.name)?, &cfg.minecraft, false);
        t.set_loader(layout, cfg);
        t.java = crate::modcheck::env_for(layout, &cfg.name).java;
        t.shader_loader = crate::packopts::shader_loader_in_folder(&t.folder(Kind::Mod));
        Ok(t)
    }

    /// The instance's loader as Modrinth's operations see it: Fabric (or Quilt, which runs Fabric's mods too),
    /// NeoForge, or none. The one place both the launcher's core and its app read it from `cfg`.
    pub fn set_loader(&mut self, layout: &Layout, cfg: &InstanceConfig) {
        self.neoforge = cfg.neoforge.is_some();
        self.forge = cfg.forge.is_some() && !self.neoforge;
        self.fabric = cfg.fabric_loader.is_some() && !self.neoforge && !self.forge;
        self.quilt = self.fabric && cfg.loader == crate::instance::LoaderKind::Quilt;
        self.old_fabric = (cfg.loader.old_fabric())
            .filter(|_| self.fabric)
            .map(|f| f.modrinth());
        // The mod check judges `fabricloader` against Quilt's provided Fabric version on Quilt.
        self.loader_version = cfg.fabric_level(layout).filter(|_| self.fabric);
    }

    /// Whether mods and shader packs can be added at all (a mod loader runs).
    pub fn modded(&self) -> bool {
        self.fabric || self.neoforge || self.forge
    }

    /// The Modrinth loader a version of `kind` must list to fit this instance: the instance's loader for mods,
    /// `iris` for shader packs (the shader loader on Fabric and on NeoForge; OptiFine runs on neither), `minecraft` for
    /// resource packs. Mods and shader packs on a vanilla instance are not supported.
    pub fn loader_for(&self, kind: Kind) -> Result<&'static str> {
        self.loaders_for(kind).map(|l| l[0])
    }

    /// Every Modrinth loader a version of `kind` may list to fit this instance, the instance's own first: on Quilt a
    /// mod's Quilt or Fabric build (Quilt runs both); otherwise the one of [`Self::loader_for`].
    pub fn loaders_for(&self, kind: Kind) -> Result<&'static [&'static str]> {
        if kind == Kind::ResourcePack && !resource_packs_supported(&self.minecraft) {
            return Err(Error::Unsupported(format!(
                "Minecraft {} has texture packs, not resource packs (those came with 1.6.1)",
                self.minecraft
            )));
        }
        match (kind, self.fabric) {
            (Kind::Mod, _) if self.forge => Ok(&["forge"]),
            // A Forge game with a shader loader of its own (a modpack's): Oculus runs Iris's packs, OptiFine its own.
            (Kind::Shader, _) if self.forge && self.shader_loader == Some(ShaderLoader::Oculus) => {
                Ok(&["iris"])
            }
            (Kind::Shader, _)
                if self.forge && self.shader_loader == Some(ShaderLoader::OptiFine) =>
            {
                Ok(&["optifine"])
            }
            // Iris, the shader loader the launcher installs, has no Forge build.
            (Kind::Shader, _) if self.forge => Err(Error::Unsupported(
                "shader packs are not offered on Forge (Iris, their loader, has no Forge build)"
                    .into(),
            )),
            (Kind::Mod, _) if self.neoforge => Ok(&["neoforge"]),
            // Iris's NeoForge build runs the same shader packs (Modrinth's `iris` loader tag).
            (Kind::Shader, _) if self.neoforge => Ok(&["iris"]),
            (Kind::Mod, true) if self.quilt => Ok(&["quilt", "fabric"]),
            (Kind::Mod, true) if self.old_fabric == Some("legacy-fabric") => Ok(&["legacy-fabric"]),
            (Kind::Mod, true) if self.old_fabric == Some("babric") => Ok(&["babric"]),
            // Iris has no build for these old versions; Modrinth's shader packs need it.
            (Kind::Shader, true) if self.old_fabric.is_some() => Err(Error::Unsupported(format!(
                "shader packs need Iris, which has no build for Minecraft {}",
                self.minecraft
            ))),
            (Kind::Mod, true) => Ok(&["fabric"]),
            (Kind::Shader, true) => Ok(&["iris"]),
            (Kind::ResourcePack, _) => Ok(&["minecraft"]),
            (Kind::Mod | Kind::Shader, false) => Err(Error::Unsupported(format!(
                "{}s need an instance with Fabric, Quilt, NeoForge or Forge",
                kind.project_type()
            ))),
        }
    }

    /// The folder of `kind` in the game directory.
    pub fn folder(&self, kind: Kind) -> PathBuf {
        self.game_dir.join(kind.folder())
    }

    pub fn record_path(&self) -> PathBuf {
        self.dir.join(RECORD_FILE)
    }
}
