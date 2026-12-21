//! Instances (`instances/{name}/instance.toml`) and their verified install.

use crate::{
    Ctx,
    assets::{AssetLayout, asset_downloads, index_objects, index_path, object_path},
    download::{Download, Hash, Phase, Progress, verify_file},
    error::{Error, Result},
    fabric::{fabric_loaders, fetch_fabric_profile},
    fsutil::{blocking, write_atomic},
    java::{ensure_runtime, java_is_complete, update_runtime},
    layout::{Layout, safe_join, safe_segment},
    mojang::{
        manifest::fetch_manifest,
        resolve::{LibraryFile, ResolvedVersion, resolve},
        rules::Env,
        version::fetch_version,
    },
    net::{SIDECAR_MAX, get_bytes},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs, io,
    path::{Path, PathBuf},
};

pub const CONFIG_FILE: &str = "instance.toml";
/// The instance the shell plays until stage 3: the latest release with the latest stable Fabric.
/// Made on a true first start only ([`default_wanted`]); the player can remove it like any other.
pub const DEFAULT_INSTANCE: &str = "main";
/// Written in the data folder when the player removes [`DEFAULT_INSTANCE`]: it is never made again.
pub const DEFAULT_REMOVED_FILE: &str = ".pgl-default-removed";
pub(crate) const MARKER_FILE: &str = ".installed.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GamescopeOpts {
    pub enabled: bool,
    pub width: u32,
    pub height: u32,
    /// The nested gamescope's refresh (`-r`); 0, the default: none given, gamescope follows the display it runs on
    /// (never a fixed 60 – TVs and monitors run 120, 144 Hz and more).
    pub refresh: u32,
    pub upscale: Option<String>,
}

impl Default for GamescopeOpts {
    fn default() -> Self {
        Self {
            enabled: false,
            width: 1280,
            height: 800,
            refresh: 0,
            upscale: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameModePref {
    #[default]
    Auto,
    Off,
}

/// One instance. `minecraft` and `fabric_loader` are concrete versions ("latest" is resolved
/// by the caller before `create`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceConfig {
    pub name: String,
    pub minecraft: String,
    /// The mod loader's version (`None`: vanilla); which loader it is, is [`InstanceConfig::loader`].
    pub fabric_loader: Option<String>,
    /// A NeoForge game: NeoForge's version (`26.4.0.21-beta`, `crate::neoforge`), never with `fabric_loader`. Only for
    /// a released module (26.3, 26.4). Not written when `None`, as `pack`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neoforge: Option<String>,
    /// A Forge game: Forge's maven version (`1.20.1-47.4.28`, `1.7.10-10.13.4.1614-1.7.10`; `crate::forge`), never
    /// with `fabric_loader` or `neoforge`. Our pad mod is not built for Forge: such a game gets none. Not written
    /// when `None`, as `pack`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forge: Option<String>,
    /// Which loader `fabric_loader` names: Fabric (the default, not written) or Quilt, which runs Fabric mods (release
    /// 1.0 plan; `crate::quilt`). Every Fabric-mod rule (our pad jar, Modrinth's Fabric builds) holds for
    /// both; only the install and the version our jar's `fabricloader` is judged against differ ([`Self::fabric_level`]).
    #[serde(default, skip_serializing_if = "LoaderKind::is_fabric")]
    pub loader: LoaderKind,
    pub java_heap_mb: Option<u32>,
    #[serde(default)]
    pub extra_jvm_args: Vec<String>,
    #[serde(default)]
    pub gamemode: GameModePref,
    /// Read and kept, never used by the launcher: Zaawansowane's gamescope rows are gone and the launcher's starts
    /// leave it out (`launch::PlanOpts::no_gamescope`); only `pgl` (the CLI, in no release) still honours it. The
    /// field stays because the struct denies unknown fields: an older launcher's `[gamescope]` table must still load.
    #[serde(default)]
    pub gamescope: GamescopeOpts,
    /// The ready pack this instance was made for (`assets/packs/packs.toml`'s id): its name on
    /// screen comes from there. Not written when `None`, so a plain instance's file reads in a
    /// launcher that does not know the field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack: Option<String>,
    /// The name the player gave a game of his own („Stwórz własną paczkę”): shown instead of the id. Not written
    /// when `None`, as `pack`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// „Język gry”: Minecraft's language code for this game (`pl_pl`, `de_de`, …); `None` is „Jak w launcherze”,
    /// the launcher's own language (`crate::gamelang`). Not written when `None`, as `pack`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_lang: Option<String>,
    /// „Java” in Zaawansowane (batch B): a Java the player chose for this game, its `java` binary as an
    /// absolute path; `None`, the default, is „Automatyczna” (the launcher's runtime from Mojang). Checked before
    /// every start (`java::probe` against the game's major version). Not written when `None`, as `pack`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_path: Option<PathBuf>,
    /// „Zmienne środowiskowe” in Zaawansowane: set in the game's environment (`crate::launchopts` checks them). Not
    /// written when empty, as `pack`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// „Polecenie startowe” in Zaawansowane: a program from the `PATH` and its words, run right before java
    /// (`prime-run`); never through a shell (`crate::launchopts`). Not written when empty, as `pack`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wrapper: Vec<String>,
}

/// The loader of a game with a `fabric_loader`: Fabric's own, or Quilt's (which runs Fabric mods). A shared loader
/// switch for the loaders of release 1.0; NeoForge is not a Fabric-mod loader and is not one of these.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind {
    #[default]
    Fabric,
    Quilt,
    /// Legacy Fabric on 1.3–1.13.2 (`crate::legacyfabric`): Fabric Loader with Legacy Fabric's mappings, its own mods;
    /// never our pad jars ([`InstanceConfig::pad_loader`]).
    LegacyFabric,
    /// Babric on b1.7.3 (`crate::legacyfabric`), as Legacy Fabric.
    Babric,
}

impl LoaderKind {
    pub fn is_fabric(&self) -> bool {
        *self == LoaderKind::Fabric
    }

    /// Its name on screen and in messages.
    pub fn name(&self) -> &'static str {
        match self {
            LoaderKind::Fabric => "Fabric",
            LoaderKind::Quilt => "Quilt",
            LoaderKind::LegacyFabric => "Legacy Fabric",
            LoaderKind::Babric => "Babric",
        }
    }

    /// Legacy Fabric or Babric: which, for `crate::legacyfabric`.
    pub fn old_fabric(&self) -> Option<crate::legacyfabric::Flavour> {
        match self {
            LoaderKind::LegacyFabric => Some(crate::legacyfabric::Flavour::LegacyFabric),
            LoaderKind::Babric => Some(crate::legacyfabric::Flavour::Babric),
            _ => None,
        }
    }
}

/// Java heap limits in MB.
pub const HEAP_MB: std::ops::RangeInclusive<u32> = 512..=65536;
/// gamescope `-F` filters this launcher passes on (`sgsr` is left out: older gamescope builds,
/// as on SteamOS, do not know it).
pub const UPSCALE_FILTERS: [&str; 5] = ["linear", "nearest", "fsr", "nis", "pixel"];

impl InstanceConfig {
    /// Checks the values a user can edit: heap in [`HEAP_MB`], a known upscale filter, and a
    /// gamescope size above zero (a refresh of 0 follows the display).
    pub fn validate(&self) -> Result<()> {
        let loaders = [
            self.fabric_loader.is_some(),
            self.neoforge.is_some(),
            self.forge.is_some(),
        ];
        if loaders.iter().filter(|l| **l).count() > 1 {
            return Err(Error::Config(format!(
                "instance {}: a game runs on one of Fabric, NeoForge and Forge, not more",
                self.name
            )));
        }
        if let Some(h) = self.java_heap_mb
            && !HEAP_MB.contains(&h)
        {
            return Err(Error::Config(format!(
                "instance {}: java_heap_mb {h} is outside {}..={}",
                self.name,
                HEAP_MB.start(),
                HEAP_MB.end()
            )));
        }
        if let Some(j) = &self.java_path
            && !j.is_absolute()
        {
            return Err(Error::Config(format!(
                "instance {}: java_path {} is not an absolute path",
                self.name,
                j.display()
            )));
        }
        if let Some(code) = &self.game_lang
            && !crate::gamelang::valid_code(code)
        {
            return Err(Error::Config(format!(
                "instance {}: game_lang {code:?} is no Minecraft language code",
                self.name
            )));
        }
        // The launch options are not checked here: a file written by hand or by an older launcher still loads, and
        // the plan leaves out what `crate::launchopts` refuses (with a warning); the UI refuses it when typed.
        let g = &self.gamescope;
        if let Some(up) = &g.upscale
            && !UPSCALE_FILTERS.contains(&up.as_str())
        {
            return Err(Error::Config(format!(
                "instance {}: gamescope upscale {up:?} is not one of {}",
                self.name,
                UPSCALE_FILTERS.join(", ")
            )));
        }
        if g.width == 0 || g.height == 0 {
            return Err(Error::Config(format!(
                "instance {}: gamescope width and height must be above zero",
                self.name
            )));
        }
        Ok(())
    }

    /// A vanilla instance with default settings.
    pub fn new(name: impl Into<String>, minecraft: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            minecraft: minecraft.into(),
            fabric_loader: None,
            neoforge: None,
            forge: None,
            loader: LoaderKind::Fabric,
            java_heap_mb: None,
            extra_jvm_args: Vec::new(),
            gamemode: GameModePref::Auto,
            gamescope: GamescopeOpts::default(),
            pack: None,
            title: None,
            game_lang: None,
            java_path: None,
            env: BTreeMap::new(),
            wrapper: Vec::new(),
        }
    }

    /// The Fabric Loader version our Fabric jars' `fabricloader` dependency is judged against: Fabric's own version,
    /// or for Quilt the Fabric version the installed Quilt Loader provides ([`crate::quilt::provided_fabric`]).
    pub fn fabric_level(&self, layout: &Layout) -> Option<String> {
        let v = self.fabric_loader.as_deref()?;
        Some(match self.loader {
            LoaderKind::Fabric | LoaderKind::LegacyFabric | LoaderKind::Babric => v.to_string(),
            LoaderKind::Quilt => crate::quilt::provided_fabric(&layout.libraries(), v),
        })
    }

    /// The loader our pad jars are judged against: Fabric's or Quilt's; none on Legacy Fabric or Babric (our old jars
    /// are Ornithe-mapped and never go there) or vanilla.
    pub fn pad_loader(&self) -> Option<&str> {
        self.fabric_loader
            .as_deref()
            .filter(|_| self.loader.old_fabric().is_none())
    }
}

/// What a finished install left behind; stored as `.installed.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Installed {
    /// The instance's `minecraft` when this install was made.
    pub minecraft: String,
    /// The instance's `fabric_loader` when this install was made.
    pub fabric_loader: Option<String>,
    /// The instance's `neoforge` when this install was made (absent in records from before NeoForge).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neoforge: Option<String>,
    /// The instance's `forge` when this install was made (absent in records from before Forge).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forge: Option<String>,
    /// The instance's `loader` when this install was made (a record without it: Fabric).
    #[serde(default, skip_serializing_if = "LoaderKind::is_fabric")]
    pub loader: LoaderKind,
    /// An imported MultiMC/Prism instance's fingerprint (`crate::mmc`) when this install was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mmc: Option<String>,
    pub version: ResolvedVersion,
    /// `bin/java` relative to `runtimes/` (the file is editable: use [`Installed::java_path`]).
    pub java: String,
}

impl Installed {
    /// As [`InstanceConfig::pad_loader`].
    pub fn pad_loader(&self) -> Option<&str> {
        self.fabric_loader
            .as_deref()
            .filter(|_| self.loader.old_fabric().is_none())
    }

    /// The absolute path of `bin/java`, rebuilt with `safe_join` so it always lies under the
    /// launcher's own `runtimes/` folder.
    pub fn java_path(&self, layout: &Layout) -> Result<PathBuf> {
        safe_join(&layout.runtimes(), &self.java)
    }
}

/// `^[a-z0-9][a-z0-9_-]{0,31}$`.
pub fn valid_name(name: &str) -> bool {
    let Some((&first, rest)) = name.as_bytes().split_first() else {
        return false;
    };
    (first.is_ascii_lowercase() || first.is_ascii_digit())
        && rest.len() <= 31
        && rest
            .iter()
            .all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-')
}

/// A new instance's id made from `base` (a pack's id or title): lower-case letters, digits and
/// `-` only (a name both core and the dev build's session folders take), at most 32 characters,
/// never [`DEFAULT_INSTANCE`]; `-2`, `-3`, … added while it is in `taken`.
pub fn new_id(base: &str, taken: &[String]) -> String {
    let mut slug = String::new();
    for c in base.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'ą' => 'a',
            'ć' => 'c',
            'ę' => 'e',
            'ł' => 'l',
            'ń' => 'n',
            'ó' => 'o',
            'ś' => 's',
            'ź' | 'ż' => 'z',
            c => c,
        };
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.truncate(26);
    let slug = match slug.trim_end_matches('-') {
        "" => "gra".to_string(),
        s => s.to_string(),
    };
    let free = |id: &str| id != DEFAULT_INSTANCE && !taken.iter().any(|t| t == id);
    if free(&slug) {
        return slug;
    }
    (2..)
        .map(|n| format!("{slug}-{n}"))
        .find(|id| free(id))
        .unwrap_or(slug)
}

/// Removes an instance's folder (its settings, install record and game folder: worlds, mods,
/// servers). Never a name that is not valid, never a link: a link under `instances/` is not ours
/// to follow. The game's shared files (libraries, assets, versions, runtimes) stay. Removing
/// [`DEFAULT_INSTANCE`] writes [`DEFAULT_REMOVED_FILE`] first: it is never made again.
pub fn remove(layout: &Layout, name: &str) -> Result<()> {
    let dir = instance_dir(layout, name)?;
    match fs::symlink_metadata(&dir) {
        Ok(m) if m.is_dir() => {
            // The default's marker first: a removal cut off half-way never brings it back.
            if name == DEFAULT_INSTANCE {
                write_atomic(&layout.root().join(DEFAULT_REMOVED_FILE), b"", 0o644)?;
            }
            fs::remove_dir_all(&dir).map_err(io_err(&dir))
        }
        Ok(_) => Err(Error::Config(format!(
            "{} is not an instance folder",
            dir.display()
        ))),
        // The default listed before its first Play made it: removing it is only the marker.
        Err(e) if e.kind() == io::ErrorKind::NotFound && name == DEFAULT_INSTANCE => {
            write_atomic(&layout.root().join(DEFAULT_REMOVED_FILE), b"", 0o644)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            Err(Error::Config(format!("no instance named {name}")))
        }
        Err(e) => Err(io_err(&dir)(e)),
    }
}

/// The folder of a validly named instance.
fn instance_dir(layout: &Layout, name: &str) -> Result<PathBuf> {
    if !valid_name(name) {
        return Err(Error::Config(format!(
            "invalid instance name {name:?}: use 1 to 32 of a-z, 0-9, _ and -, starting with a letter or digit"
        )));
    }
    layout.instance(name)
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Checks what `create` and `save` write: concrete versions (not empty, not "latest") and
/// [`InstanceConfig::validate`]. Returns the TOML text.
pub(crate) fn checked_toml(cfg: &InstanceConfig) -> Result<String> {
    if cfg.minecraft.is_empty()
        || cfg.minecraft == "latest"
        || cfg
            .fabric_loader
            .as_deref()
            .is_some_and(|l| l.is_empty() || l == "latest")
    {
        return Err(Error::Config(format!(
            "instance {}: Minecraft and Fabric loader versions must be concrete",
            cfg.name
        )));
    }
    cfg.validate()?;
    toml::to_string(cfg)
        .map_err(|e| Error::Config(format!("cannot write instance {}: {e}", cfg.name)))
}

/// Writes a new instance; fails if one with that name already exists.
pub fn create(layout: &Layout, cfg: &InstanceConfig) -> Result<()> {
    let dir = instance_dir(layout, &cfg.name)?;
    let text = checked_toml(cfg)?;
    let instances = layout.instances();
    fs::create_dir_all(&instances).map_err(io_err(&instances))?;
    match fs::create_dir(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            return Err(Error::Config(format!(
                "instance {} already exists",
                cfg.name
            )));
        }
        Err(e) => return Err(io_err(&dir)(e)),
    }
    if let Err(e) = write_atomic(&dir.join(CONFIG_FILE), text.as_bytes(), 0o644) {
        // The folder is ours: it did not exist a moment ago.
        let _ = fs::remove_dir_all(&dir);
        return Err(e);
    }
    Ok(())
}

/// Replaces the `instance.toml` of an existing instance (atomically: temp file in the same
/// folder, fsync, rename). An invalid config or a missing instance changes nothing.
pub fn save(layout: &Layout, cfg: &InstanceConfig) -> Result<()> {
    let dir = instance_dir(layout, &cfg.name)?;
    let text = checked_toml(cfg)?;
    let path = dir.join(CONFIG_FILE);
    if !path.is_file() {
        return Err(Error::Config(format!("no instance named {}", cfg.name)));
    }
    write_atomic(&path, text.as_bytes(), 0o644)
}

/// Turns what a user asked for into concrete versions: `minecraft` is `"latest"` (the latest
/// release) or an id from Mojang's manifest; `fabric` is `"none"` (no loader request is made),
/// `"latest"` (the first stable loader Fabric lists for that version) or an offered loader.
/// Anything else is [`Error::Config`].
pub async fn resolve_versions(
    ctx: &Ctx,
    minecraft: &str,
    fabric: &str,
) -> Result<(String, Option<String>)> {
    let manifest = fetch_manifest(&ctx.client, &ctx.ep).await?;
    let mc = if minecraft == "latest" {
        manifest.latest.release.clone()
    } else if manifest.versions.iter().any(|v| v.id == minecraft) {
        minecraft.to_string()
    } else {
        return Err(Error::Config(format!(
            "Minecraft version {minecraft} is not in Mojang's version list – see `pgl versions`."
        )));
    };
    let loader = match fabric {
        "none" => None,
        // A new game of a version before 1.14 whose module is not released is vanilla by default, as in the app
        // : Ornithe's loader serves our old modules' jars. An explicit loader version still
        // installs it (the rig's old-version games, `pgl-rig`'s `ensure_plain`).
        "latest" if crate::ornithe::has_loader(&mc) && !crate::pad::has_module(&mc) => None,
        want => {
            // Before 1.14 the Fabric loader comes through Ornithe (crate::ornithe), on Mojang's own game files.
            let loaders = if crate::ornithe::has_loader(&mc) {
                crate::ornithe::ornithe_loaders(&ctx.client, &ctx.ep, &mc).await?
            } else {
                fabric_loaders(&ctx.client, &ctx.ep, &mc).await?
            };
            if want == "latest" {
                let l = loaders.iter().find(|l| l.stable).ok_or_else(|| {
                    Error::Config(format!("Fabric has no stable loader for Minecraft {mc}."))
                })?;
                Some(l.version.clone())
            } else if loaders.iter().any(|l| l.version == want) {
                Some(want.to_string())
            } else {
                return Err(Error::Config(format!(
                    "Fabric loader {want} is not offered for Minecraft {mc}."
                )));
            }
        }
    };
    Ok((mc, loader))
}

/// Quilt Loader's version for Minecraft `mc` (a concrete id): `want` is `"latest"` (Quilt's newest stable loader for
/// it) or a version Quilt offers. Quilt's meta decides where (every version Quilt supports).
pub async fn resolve_quilt(ctx: &Ctx, mc: &str, want: &str) -> Result<String> {
    let loaders = crate::quilt::quilt_loaders(&ctx.client, &ctx.ep, mc).await?;
    let found = if want == "latest" {
        loaders.iter().find(|l| l.stable)
    } else {
        loaders.iter().find(|l| l.version == want)
    };
    found.map(|l| l.version.clone()).ok_or_else(|| {
        Error::Config(match want {
            "latest" => format!("Quilt has no stable loader for Minecraft {mc}."),
            _ => format!("Quilt loader {want} is not offered for Minecraft {mc}."),
        })
    })
}

/// Legacy Fabric's or Babric's loader version for Minecraft `mc`: `want` is `"latest"` (the newest stable) or one it
/// offers (`crate::legacyfabric`).
pub async fn resolve_old_fabric(
    ctx: &Ctx,
    flavour: crate::legacyfabric::Flavour,
    mc: &str,
    want: &str,
) -> Result<String> {
    let loaders = crate::legacyfabric::loaders(&ctx.client, &ctx.ep, flavour, mc).await?;
    let found = if want == "latest" {
        loaders.iter().find(|l| l.stable)
    } else {
        loaders.iter().find(|l| l.version == want)
    };
    found.map(|l| l.version.clone()).ok_or_else(|| {
        Error::Config(match want {
            "latest" => format!(
                "{} has no stable loader for Minecraft {mc}.",
                flavour.name()
            ),
            _ => format!(
                "{} loader {want} is not offered for Minecraft {mc}.",
                flavour.name()
            ),
        })
    })
}

/// Whether `cfg` is a game of a version before 1.14 that Ornithe maps but that has no loader yet (made vanilla by a
/// launcher before or by hand). The rule: every such game runs on Ornithe's Fabric
/// loader, chosen by the launcher, never by the player ([`adopt_ornithe`]). The seven Mojang ids Ornithe has no jar
/// for (`rd-*`, `c0.0.11a`, `c0.0.13a`) run on it too, with our own intermediary ([`crate::ornithe::OwnGame`]). An existing game is only moved where a pad jar of ours exists
/// (Alpha today, [`crate::pad::has_module`]): a vanilla 1.3–1.13 game with the player's worlds is not put on a loader
/// no start has been tested on; its stage moves it. New games get Ornithe regardless.
pub fn wants_ornithe(cfg: &InstanceConfig) -> bool {
    cfg.fabric_loader.is_none()
        && crate::ornithe::has_loader(&cfg.minecraft)
        && crate::pad::has_module(&cfg.minecraft)
}

/// Whether `cfg` is a vanilla game of a Fabric-era version (1.14+) that one of our Fabric jars (1.21.x, 26.x) runs on: finish plan decision 3
/// : an existing vanilla game of a version we have a module for moves onto the loader by itself,
/// as the old ones move onto Ornithe ([`wants_ornithe`]); [`crate::pad::moves_onto_fabric`] says which versions.
pub fn wants_fabric(cfg: &InstanceConfig) -> bool {
    cfg.fabric_loader.is_none()
        && !crate::ornithe::has_loader(&cfg.minecraft)
        && crate::pad::moves_onto_fabric(&cfg.minecraft)
}

/// Gives a game [`wants_ornithe`] picks Ornithe's newest stable loader, and a game [`wants_fabric`] picks Fabric's
/// newest stable loader our jars accept, and saves its config, so the install that follows is an update
/// (`OutOfDate`) onto the loader (and the pad jar, `crate::pad::sync_instance`). Returns the config as it was, for the
/// caller to put back when that install fails (the old install record still matches it, so the vanilla game keeps
/// starting, offline too). `None` when nothing changed. Asks the loader's meta once; an error (offline) is the
/// caller's to ignore.
pub async fn adopt_ornithe(ctx: &Ctx, name: &str) -> Result<Option<InstanceConfig>> {
    let cfg = load(&ctx.layout, name)?;
    // An imported instance with jar mods (crate::mmc) is its own game: never moved onto a loader.
    if crate::mmc::recorded(&instance_dir(&ctx.layout, name)?).is_some() {
        return Ok(None);
    }
    let (loaders, who) = if wants_ornithe(&cfg) {
        let l = crate::ornithe::ornithe_loaders(&ctx.client, &ctx.ep, &cfg.minecraft).await?;
        (l, "Ornithe")
    } else if wants_fabric(&cfg) {
        let mut l = fabric_loaders(&ctx.client, &ctx.ep, &cfg.minecraft).await?;
        l.retain(|l| crate::pad::loader_fits(&l.version));
        (l, "Fabric")
    } else {
        return Ok(None);
    };
    let Some(l) = loaders.iter().find(|l| l.stable) else {
        return Err(Error::Config(format!(
            "{who} has no stable loader for Minecraft {}.",
            cfg.minecraft
        )));
    };
    let adopted = InstanceConfig {
        fabric_loader: Some(l.version.clone()),
        ..cfg.clone()
    };
    save(&ctx.layout, &adopted)?;
    Ok(Some(cfg))
}

/// The config of [`DEFAULT_INSTANCE`], creating it first when it does not exist yet and is
/// [`default_wanted`] (`None` when it is not: the player removed it, or other games came first) (latest
/// release, latest stable Fabric, default settings) from the public version lists only: no
/// account is needed. When it exists, nothing touches the network. A folder of that name
/// without its `instance.toml` (lost between a create's two steps, or deleted by hand) gets a
/// new one and keeps everything else in it; otherwise it would fail every start for good.
/// The caller holds the data folder's lock; a caller that only wants to show it (the shell's
/// Refresh) ignores an error.
pub async fn ensure_default(ctx: &Ctx) -> Result<Option<InstanceConfig>> {
    if list(&ctx.layout)?.iter().any(|n| n == DEFAULT_INSTANCE) {
        return load(&ctx.layout, DEFAULT_INSTANCE).map(Some);
    }
    if !default_wanted(&ctx.layout) {
        return Ok(None);
    }
    let (mc, fabric_loader) = resolve_versions(ctx, "latest", "latest").await?;
    let cfg = InstanceConfig {
        fabric_loader,
        ..InstanceConfig::new(DEFAULT_INSTANCE, mc)
    };
    let dir = instance_dir(&ctx.layout, DEFAULT_INSTANCE)?;
    // A real folder only: a file or a link under that name is not ours to fill.
    if fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
        let text = checked_toml(&cfg)?;
        write_atomic(&dir.join(CONFIG_FILE), text.as_bytes(), 0o644)?;
    } else {
        create(&ctx.layout, &cfg)?;
    }
    Ok(Some(cfg))
}

/// Whether the player has removed [`DEFAULT_INSTANCE`] ([`DEFAULT_REMOVED_FILE`] is there).
pub fn default_removed(layout: &Layout) -> bool {
    fs::symlink_metadata(layout.root().join(DEFAULT_REMOVED_FILE)).is_ok()
}

/// Whether [`DEFAULT_INSTANCE`] is there or is to be made ([`ensure_default`]): it is listed, or it
/// was never removed and this is a true first start (no instance at all) or its folder lost only
/// its `instance.toml`. Once removed, never again.
pub fn default_wanted(layout: &Layout) -> bool {
    let names = list(layout).unwrap_or_default();
    if names.iter().any(|n| n == DEFAULT_INSTANCE) {
        return true;
    }
    !default_removed(layout)
        && (names.is_empty()
            || layout
                .instance(DEFAULT_INSTANCE)
                .is_ok_and(|d| fs::symlink_metadata(d).is_ok_and(|m| m.is_dir())))
}

pub fn load(layout: &Layout, name: &str) -> Result<InstanceConfig> {
    let path = instance_dir(layout, name)?.join(CONFIG_FILE);
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(Error::Config(format!("no instance named {name}")));
        }
        Err(e) => return Err(io_err(&path)(e)),
    };
    let mut cfg: InstanceConfig =
        toml::from_str(&text).map_err(|e| Error::Config(format!("{}: {e}", path.display())))?;
    // The old fixed default (60, written into every instance.toml before) on a gamescope that is off is
    // that untouched default: it reads as 0, the display's own (no fixed refresh). With gamescope on, a 60 may
    // be the player's choice and stays. Nothing is written here; the next save stores the 0.
    if !cfg.gamescope.enabled && cfg.gamescope.refresh == 60 {
        cfg.gamescope.refresh = 0;
    }
    if cfg.name != name {
        return Err(Error::Config(format!(
            "{}: names instance {:?}, expected {name:?}",
            path.display(),
            cfg.name
        )));
    }
    cfg.validate()?;
    Ok(cfg)
}

/// Names of every instance, sorted.
pub fn list(layout: &Layout) -> Result<Vec<String>> {
    let dir = layout.instances();
    let entries = match fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io_err(&dir)(e)),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(io_err(&dir))?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if valid_name(&name) && entry.path().join(CONFIG_FILE).is_file() {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

/// Why [`installed`] has nothing to offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotInstalled {
    /// There is no install record: the game was never installed here.
    Never,
    /// The record is for other versions than `instance.toml` now names, or for another Java than the game now gets
    /// (`pad::game_java`).
    OutOfDate,
    /// The record cannot be read, or what it points at (the Java runtime, the config) is
    /// gone or incomplete: the files have to be put right.
    Broken,
}

/// Tells "never installed" from "installed for other versions" and from "installed, but
/// damaged", for an instance [`installed`] answers `None` for.
pub fn why_not_installed(layout: &Layout, name: &str) -> Result<NotInstalled> {
    let path = instance_dir(layout, name)?.join(MARKER_FILE);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(NotInstalled::Never),
        Err(_) => return Ok(NotInstalled::Broken),
    };
    let (Ok(marker), Ok(cfg)) = (
        serde_json::from_slice::<Installed>(&bytes),
        load(layout, name),
    ) else {
        return Ok(NotInstalled::Broken);
    };
    let same_java = crate::pad::game_java(
        &marker.minecraft,
        marker.pad_loader(),
        crate::pad::wanted(&instance_dir(layout, name)?),
        marker.version.java.clone(),
    ) == marker.version.java;
    Ok(
        if marker.minecraft == cfg.minecraft
            && marker.fabric_loader == cfg.fabric_loader
            && marker.neoforge == cfg.neoforge
            && marker.forge == cfg.forge
            && marker.loader == cfg.loader
            && marker.mmc == crate::mmc::recorded(&instance_dir(layout, name)?)
            && same_java
        {
            NotInstalled::Broken
        } else {
            NotInstalled::OutOfDate
        },
    )
}

/// The versions the install record on disk was made for (the game's and the mod loader's),
/// whatever `instance.toml` names now: what an update starts from. `None` without a record
/// that can be read.
pub fn installed_for(layout: &Layout, name: &str) -> Option<(String, Option<String>)> {
    let path = instance_dir(layout, name).ok()?.join(MARKER_FILE);
    let marker: Installed = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    Some((marker.minecraft, marker.fabric_loader))
}

/// Whether the install record on disk was made for the loader `instance.toml` names now (Fabric's or Quilt's); false
/// without a record or config that can be read.
pub fn installed_same_loader(layout: &Layout, name: &str) -> bool {
    let read = || -> Option<bool> {
        let path = instance_dir(layout, name).ok()?.join(MARKER_FILE);
        let marker: Installed = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        Some(marker.loader == load(layout, name).ok()?.loader)
    };
    read().unwrap_or(false)
}

/// The install marker, or `None` when it is missing, unreadable as an install record, has a
/// java path that is not a plain path under `runtimes/` (markers from before versioned
/// runtimes stored an absolute one) or not the `bin/java` of a complete
/// `runtimes/<component>/<sha>/` folder (one with its completion marker), or was made for another `minecraft`/`fabric_loader` than
/// `instance.toml` now names (or that file is missing or invalid).
pub fn installed(layout: &Layout, name: &str) -> Result<Option<Installed>> {
    let path = instance_dir(layout, name)?.join(MARKER_FILE);
    let marker: Installed = match fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(m) => m,
            Err(_) => return Ok(None),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_err(&path)(e)),
    };
    // The runtime it names must still be there, complete: else a reinstall, not a spawn error.
    if marker.java_path(layout).is_err() || !java_is_complete(layout, &marker.java) {
        return Ok(None);
    }
    // An install made before our jar served its game on Java 17 (`pad::game_java`): reinstalled onto that runtime.
    let want = crate::pad::game_java(
        &marker.minecraft,
        marker.pad_loader(),
        crate::pad::wanted(&instance_dir(layout, name)?),
        marker.version.java.clone(),
    );
    if want != marker.version.java {
        return Ok(None);
    }
    let Ok(cfg) = load(layout, name) else {
        return Ok(None);
    };
    Ok((marker.minecraft == cfg.minecraft
        && marker.fabric_loader == cfg.fabric_loader
        && marker.neoforge == cfg.neoforge
        && marker.forge == cfg.forge
        && marker.loader == cfg.loader
        && marker.mmc == crate::mmc::recorded(&instance_dir(layout, name)?))
    .then_some(marker))
}

/// Downloads and verifies everything the instance needs, then writes `.installed.json`.
///
/// The marker is replaced atomically only after everything verified, so a failed or cancelled
/// reinstall keeps the last good one (and `installed` ignores a marker made for another
/// config). Progress comes in phases: metadata, libraries, assets, runtime, finishing.
/// Offline callers ask `installed` first (`launch::prepare` does).
pub async fn install(
    ctx: &Ctx,
    name: &str,
    on_progress: impl Fn(Progress) + Send + Sync,
) -> Result<Installed> {
    let cfg = load(&ctx.layout, name)?;
    let marker = instance_dir(&ctx.layout, name)?.join(MARKER_FILE);
    install_as(ctx, name, cfg, &marker, true, on_progress).await
}

/// [`install`] for a config that is not saved yet, its marker written to `marker` (a pack's version move,
/// `crate::packmove`: the new version's files are all there and verified before the instance is switched to it, the
/// marker moved into place with the switch). `sync_pad`: our gamepad mod synced into the instance's `mods/` at the
/// end (the move does that in its staged folder instead).
pub async fn install_as(
    ctx: &Ctx,
    name: &str,
    cfg: InstanceConfig,
    marker: &Path,
    sync_pad: bool,
    on_progress: impl Fn(Progress) + Send + Sync,
) -> Result<Installed> {
    let marker = marker.to_path_buf();
    on_progress(Progress::step(Phase::Metadata, 0, 1));
    if cfg.neoforge.is_some() {
        cfg.validate()?;
        crate::neoforge::offered(&cfg.minecraft)?;
    }
    if cfg.forge.is_some() {
        cfg.validate()?;
        crate::forge::offered(&cfg.minecraft)?;
    }

    let manifest = fetch_manifest(&ctx.client, &ctx.ep).await?;
    let vref = manifest
        .versions
        .iter()
        .find(|v| v.id == cfg.minecraft)
        .ok_or_else(|| {
            Error::Config(format!(
                "Minecraft version {} is not in Mojang's version list",
                cfg.minecraft
            ))
        })?;
    let hosts = ctx.ep.allowed_hosts();
    hosts.check(&vref.url)?;
    let mut hosts = hosts;
    let (mut base, _) = fetch_version(&ctx.client, vref).await?;
    if base.id != cfg.minecraft {
        return Err(Error::BadData(format!(
            "Mojang's version list entry {} served version JSON {}",
            cfg.minecraft, base.id
        )));
    }
    // A NeoForge game: its installer (hash-checked), read and checked before anything else is fetched (crate::neoforge).
    let neo = match &cfg.neoforge {
        Some(neo) => Some(neoforge_installer(ctx, &cfg, neo, &on_progress).await?),
        None => None,
    };
    // A Forge game: its installer (against Forge's strongest published checksum), read and checked (crate::forge).
    let forge = match &cfg.forge {
        Some(f) => Some(forge_installer(ctx, &cfg, f, &on_progress).await?),
        None => None,
    };
    // An imported MultiMC/Prism instance with patches and jar mods: its game built on Mojang's JSON (crate::mmc).
    let inst_dir = instance_dir(&ctx.layout, name)?;
    let mmc = crate::mmc::recorded(&inst_dir);
    let mut jarmods = Vec::new();
    if let Some(fp) = &mmc {
        if cfg.fabric_loader.is_some() || cfg.neoforge.is_some() || cfg.forge.is_some() {
            return Err(Error::Config(format!(
                "instance {name}: an imported instance with jar mods runs without a loader"
            )));
        }
        let (dir, fp, b) = (inst_dir.join(crate::mmc::DIR), fp.clone(), base.clone());
        let built = blocking(&inst_dir, move || crate::mmc::build(&dir, &fp, b)).await?;
        base = built.version;
        jarmods = built.jarmods;
    }
    // The hosts this install may download from beyond every game's: an instance's own patches', Babric's Maven Central.
    let extra = if mmc.is_some() {
        crate::net::AllowedHosts::of(&crate::mmc::HOSTS)
    } else if let Some(f) = cfg
        .loader
        .old_fabric()
        .filter(|_| cfg.fabric_loader.is_some())
    {
        crate::legacyfabric::extra_hosts(&ctx.ep, f)
    } else {
        crate::net::AllowedHosts::default()
    };
    let dl = ctx.dl.clone().with_hosts(extra.clone());
    let child = match &cfg.fabric_loader {
        _ if neo.is_some() => neo.as_ref().map(|(_, i)| i.profile.clone()),
        _ if forge.is_some() => forge.as_ref().map(|(_, f)| {
            let mut p = f.profile.clone();
            if f.processors.is_none() {
                crate::forge::adapt_legacy(&mut p, &base);
            }
            p
        }),
        Some(loader) if cfg.loader.old_fabric().is_some() => {
            let f = cfg
                .loader
                .old_fabric()
                .unwrap_or(crate::legacyfabric::Flavour::LegacyFabric);
            let mut p =
                crate::legacyfabric::fetch_profile(&ctx.client, &ctx.ep, f, &cfg.minecraft, loader)
                    .await?;
            crate::legacyfabric::adapt(&mut base, &mut p);
            Some(p)
        }
        Some(loader) if cfg.loader == LoaderKind::Quilt => Some(
            crate::quilt::fetch_quilt_profile(&ctx.client, &ctx.ep, &cfg.minecraft, loader).await?,
        ),
        Some(loader) if crate::ornithe::has_loader(&cfg.minecraft) => {
            crate::ornithe::adapt_base(&mut base)?;
            Some(
                crate::ornithe::fetch_ornithe_profile(&ctx.client, &ctx.ep, &cfg.minecraft, loader)
                    .await?,
            )
        }
        Some(loader) => {
            let p = fetch_fabric_profile(&ctx.client, &ctx.ep, &cfg.minecraft, loader).await?;
            if p.inherits_from.as_deref() != Some(cfg.minecraft.as_str()) {
                return Err(Error::BadData(format!(
                    "Fabric profile {} does not build on Minecraft {}",
                    p.id, cfg.minecraft
                )));
            }
            Some(p)
        }
        None => None,
    };
    let mut version = resolve(&base, child.as_ref(), &Env::host(HashMap::new()))?;
    // A legacy Forge profile's game arguments (FML's tweaker) replace Mojang's, as Mojang's launcher does it.
    if let Some(args) = forge.as_ref().and_then(|(_, f)| f.legacy_args.as_deref())
        && version.legacy
    {
        version.game_args = args.split_whitespace().map(str::to_string).collect();
    }
    // The processor engine of a NeoForge or (spec 0/1) Forge installer, and the files its installer carries.
    let engine: Option<(&Path, &crate::neoforge::Installer)> = match (&neo, &forge) {
        (Some((p, i)), _) => Some((p.as_path(), i)),
        (_, Some((p, f))) => f.processors.as_ref().map(|i| (p.as_path(), i)),
        _ => None,
    };
    let embedded: HashMap<String, Vec<u8>> = match (&neo, &forge) {
        (Some((_, i)), _) => i.embedded.clone(),
        (_, Some((_, f))) => f.embedded.clone(),
        _ => HashMap::new(),
    };
    // A Java 8 game our Fabric jar serves starts on Mojang's Java 17 runtime (the jars are Java 16/17 bytecode).
    version.java = crate::pad::game_java(
        &cfg.minecraft,
        cfg.pad_loader(),
        crate::pad::wanted(&instance_dir(&ctx.layout, name)?),
        version.java,
    );

    // Our own intermediary (crate::ornithe::OwnGame) is written, not downloaded: held back from the host and hash
    // checks and the downloads, written and put back after them.
    let own = crate::ornithe::take_own(&mut version.libraries);
    hosts = hosts.union(extra);
    // A library with no URL (a loader's): one its installer carries, written now with the hash it has; or a processor's
    // output (the patched client jar), recorded when the processors ran. Anything else fails closed.
    let produced_rels: Vec<String> = match engine {
        Some((_, inst)) => inst.outputs(),
        None => Vec::new(),
    };
    for lf in version.libraries.iter_mut() {
        if !lf.url.is_empty() {
            continue;
        }
        if let Some(bytes) = embedded.get(&lf.rel_path) {
            *lf = write_embedded(&ctx.layout.libraries(), &lf.rel_path, bytes)?;
        } else if !produced_rels.contains(&lf.rel_path) {
            return Err(Error::BadData(format!(
                "{} has no download and no installer file or processor makes it",
                lf.rel_path
            )));
        }
    }
    // A file without a published hash gets the checksum file published next to it.
    for lf in std::iter::once(&mut version.client).chain(version.libraries.iter_mut()) {
        if lf.url.is_empty() {
            // Written above from the installer, or a processor's output.
            continue;
        }
        hosts.check(&lf.url)?;
        if lf.hash.is_none() {
            lf.hash = Some(published_hash(&ctx.client, &lf.url).await?);
        }
    }

    for lf in (version.natives.iter_mut().map(|n| &mut n.file)).chain(version.log_config.as_mut()) {
        hosts.check(&lf.url)?;
        if lf.hash.is_none() {
            lf.hash = Some(published_hash(&ctx.client, &lf.url).await?);
        }
    }
    // NeoForge's own libraries outside its profile (installertools, the universal jar): downloaded, off the classpath.
    // NeoForge 1.20.2–1.21.11 remaps the client with Mojang's client mappings: downloaded here against the sha1 of
    // Mojang's version JSON, never by NeoForge's DOWNLOAD_MOJMAPS task (crate::neoforge::Installer::mojmaps).
    if let Some((_, inst)) = engine {
        let name = inst.flavor.name;
        if let Some(rel) = inst.mojmaps(&cfg.minecraft)? {
            let m = (base.downloads.as_ref())
                .and_then(|d| d.client_mappings.as_ref())
                .ok_or_else(|| {
                    Error::BadData(format!(
                        "{name} needs Mojang's client mappings, which Minecraft {} does not publish",
                        cfg.minecraft
                    ))
                })?;
            hosts.check(&m.url)?;
            version.loader_files.retain(|l| l.rel_path != rel);
            version.loader_files.push(LibraryFile {
                rel_path: rel,
                url: m.url.clone(),
                hash: Some(crate::download::Hash::Sha1(m.sha1.clone())),
                size: Some(m.size),
            });
        }
        for lf in &inst.libraries {
            if lf.url.is_empty() {
                // Carried by the installer: written now, off the classpath unless the profile lists it.
                if !version.libraries.iter().any(|l| l.rel_path == lf.rel_path) {
                    let bytes = embedded.get(&lf.rel_path).ok_or_else(|| {
                        Error::BadData(format!("{} is not in the installer", lf.rel_path))
                    })?;
                    let w = write_embedded(&ctx.layout.libraries(), &lf.rel_path, bytes)?;
                    version.loader_files.retain(|l| l.rel_path != w.rel_path);
                    version.loader_files.push(w);
                }
                continue;
            }
            hosts.check(&lf.url)?;
            if !version.libraries.iter().any(|l| l.rel_path == lf.rel_path)
                && !version
                    .loader_files
                    .iter()
                    .any(|l| l.rel_path == lf.rel_path)
            {
                version.loader_files.push(lf.clone());
            }
        }
    }
    let mut items = Vec::with_capacity(version.libraries.len() + 1);
    items.push(download_of(&ctx.layout.versions(), &version.client)?);
    for lf in (version.libraries.iter())
        .chain(version.natives.iter().map(|n| &n.file))
        .chain(version.loader_files.iter())
    {
        // Installer files and processor outputs are written, not downloaded.
        if lf.url.is_empty() {
            continue;
        }
        items.push(download_of(&ctx.layout.libraries(), lf)?);
    }
    if let Some(lf) = &version.log_config {
        items.push(download_of(&ctx.layout.assets(), lf)?);
    }
    let assets = asset_downloads(&ctx.client, &ctx.ep, &ctx.layout, &version.asset_index).await?;
    // How the game reads its assets: by hash (1.7.3 on), by name from a virtual tree, or from its folder.
    let index_body = {
        let p = index_path(&ctx.layout, &version.asset_index.id)?;
        fs::read(&p).map_err(io_err(&p))?
    };
    let asset_layout = crate::assets::index_layout(&index_body)?;
    let tree = format!("virtual/{}", safe_segment(&version.asset_index.id)?);
    (version.game_assets, version.resources) = match asset_layout {
        AssetLayout::Objects => (String::new(), None),
        AssetLayout::Virtual => (format!("${{assets_root}}/{tree}"), None),
        AssetLayout::Resources => ("${game_directory}/resources".into(), Some(tree)),
    };
    on_progress(Progress::step(Phase::Metadata, 1, 1));
    dl.fetch_all(items, Phase::Libraries, &on_progress).await?;
    // The jar mods over Mojang's client jar, kept by its inputs' hash (crate::mmc::merge_jar).
    if let Some(fp) = &mmc {
        let rel = format!("mmc/{}/{}.jar", &fp[..16], &fp[..16]);
        let out = safe_join(&ctx.layout.versions(), &rel)?;
        let vanilla = safe_join(&ctx.layout.versions(), &version.client.rel_path)?;
        let (o, j) = (out.clone(), jarmods.clone());
        let sha1 = blocking(&out, move || {
            crate::mmc::merge_jar(&vanilla, &j, &o)?;
            let bytes = fs::read(&o).map_err(io_err(&o))?;
            Ok(hex::encode(<sha1::Sha1 as sha1::Digest>::digest(&bytes)))
        })
        .await?;
        let size = fs::metadata(&out).map_err(io_err(&out))?.len();
        version.game_jar = Some(LibraryFile {
            rel_path: rel,
            url: String::new(),
            hash: Some(Hash::Sha1(sha1)),
            size: Some(size),
        });
    }
    if let Some(lf) = own {
        crate::ornithe::place_own(&ctx.layout.libraries(), &lf, &cfg.minecraft)?;
        version.libraries.push(lf);
        // The client jar the loader may need without a class it trips on (crate::ornithe::loader_client).
        crate::ornithe::loader_client(
            &ctx.layout.versions(),
            &version.client.rel_path,
            &cfg.minecraft,
        )?;
    }
    ctx.dl
        .fetch_all(assets, Phase::Assets, &on_progress)
        .await?;

    if asset_layout != AssetLayout::Objects {
        let (layout, id) = (ctx.layout.clone(), version.asset_index.id.clone());
        blocking(ctx.layout.root(), move || {
            crate::assets::materialize_virtual(&layout, &id, &index_body)
        })
        .await?;
    }
    {
        let (layout, v) = (ctx.layout.clone(), version.clone());
        blocking(ctx.layout.root(), move || {
            crate::natives::unpack(&layout, &v)
        })
        .await?;
    }

    let java = ensure_runtime(
        &ctx.client,
        &ctx.ep,
        &ctx.layout,
        &ctx.dl,
        &version.java,
        &on_progress,
    )
    .await?;
    on_progress(Progress::step(Phase::Finishing, 0, 1));
    // NeoForge's processor (the patched client jar), on the game's own Java, once every input is here and checked.
    if let Some((installer, inst)) = engine {
        let what = cfg
            .neoforge
            .as_deref()
            .or(cfg.forge.as_deref())
            .unwrap_or_default();
        let produced =
            run_neoforge(ctx, &version, &cfg.minecraft, &java, installer, inst, what).await?;
        for lf in produced.files {
            // An output the profile puts on the classpath (Forge 1.20.2 on: the patched client jar) stays there.
            if let Some(l) = version
                .libraries
                .iter_mut()
                .find(|l| l.rel_path == lf.rel_path)
            {
                adopt_made(l, lf, &produced.recompressed);
                continue;
            }
            version.loader_files.retain(|l| l.rel_path != lf.rel_path);
            version.loader_files.push(lf);
        }
    }
    // Every library without a URL is now a file with the hash its profile gives (written from the installer or made
    // by a processor: Forge's patched client jar has its sha1 in `version.json`).
    for lf in version.libraries.iter().filter(|l| l.url.is_empty()) {
        let path = safe_join(&ctx.layout.libraries(), &lf.rel_path)?;
        let ok = match &lf.hash {
            Some(h) => verify_file(&path, h)?,
            None => false,
        };
        if !ok {
            return Err(Error::BadData(format!(
                "{}: not made, or not the hash its profile gives",
                lf.rel_path
            )));
        }
    }
    let done = Installed {
        minecraft: cfg.minecraft,
        fabric_loader: cfg.fabric_loader,
        neoforge: cfg.neoforge,
        forge: cfg.forge,
        loader: cfg.loader,
        mmc,
        version,
        java,
    };
    write_marker(marker, &done, name).await?;
    // At install: our gamepad mod into the instance it fits (crate::pad; checked again before every launch).
    if sync_pad {
        crate::pad::sync_instance(&ctx.layout, &load(&ctx.layout, name)?)?;
    }
    on_progress(Progress::step(Phase::Finishing, 1, 1));
    Ok(done)
}

/// The installer of NeoForge `neo` for the game `cfg` (a released module only), downloaded against its published
/// checksum into `libraries/`, read and checked ([`crate::neoforge::read_installer`]). Returns its path and contents.
async fn neoforge_installer(
    ctx: &Ctx,
    cfg: &InstanceConfig,
    neo: &str,
    on_progress: &(impl Fn(Progress) + Send + Sync),
) -> Result<(PathBuf, crate::neoforge::Installer)> {
    let (rel, url) = crate::neoforge::installer(&ctx.ep, neo)?;
    ctx.ep.allowed_hosts().check(&url)?;
    let lf = LibraryFile {
        rel_path: rel,
        hash: Some(published_hash(&ctx.client, &url).await?),
        url,
        size: None,
    };
    ctx.dl
        .fetch_all(
            vec![download_of(&ctx.layout.libraries(), &lf)?],
            Phase::Metadata,
            on_progress,
        )
        .await?;
    let path = safe_join(&ctx.layout.libraries(), &lf.rel_path)?;
    let (p, mc, n) = (path.clone(), cfg.minecraft.clone(), neo.to_string());
    let inst = blocking(&path, move || crate::neoforge::read_installer(&p, &mc, &n)).await?;
    Ok((path, inst))
}

/// The installer of Forge maven version `full` for the game `cfg`, downloaded against the strongest checksum Forge
/// publishes beside it into `libraries/`, read and checked ([`crate::forge::read_installer`]).
async fn forge_installer(
    ctx: &Ctx,
    cfg: &InstanceConfig,
    full: &str,
    on_progress: &(impl Fn(Progress) + Send + Sync),
) -> Result<(PathBuf, crate::forge::ForgeInstaller)> {
    let (rel, url) = crate::forge::installer(&ctx.ep, full)?;
    ctx.ep.allowed_hosts().check(&url)?;
    let lf = LibraryFile {
        rel_path: rel,
        hash: Some(strongest_published_hash(&ctx.client, &url).await?),
        url,
        size: None,
    };
    ctx.dl
        .fetch_all(
            vec![download_of(&ctx.layout.libraries(), &lf)?],
            Phase::Metadata,
            on_progress,
        )
        .await?;
    let path = safe_join(&ctx.layout.libraries(), &lf.rel_path)?;
    let (p, mc, f, ep) = (
        path.clone(),
        cfg.minecraft.clone(),
        full.to_string(),
        ctx.ep.clone(),
    );
    let inst = blocking(&path, move || {
        crate::forge::read_installer(&p, &mc, &f, &ep)
    })
    .await?;
    Ok((path, inst))
}

/// A file an installer carries, written under `libraries/` (atomically) and recorded with the sha1 and size it has.
fn write_embedded(libraries: &Path, rel: &str, bytes: &[u8]) -> Result<LibraryFile> {
    let dest = safe_join(libraries, rel)?;
    if let Some(d) = dest.parent() {
        fs::create_dir_all(d).map_err(io_err(d))?;
    }
    crate::fsutil::write_atomic(&dest, bytes, 0o644)?;
    use sha1::{Digest, Sha1};
    Ok(LibraryFile {
        rel_path: rel.to_string(),
        url: String::new(),
        hash: Some(Hash::Sha1(hex::encode(Sha1::digest(bytes)))),
        size: Some(bytes.len() as u64),
    })
}

/// A processor output `made` that is also a profile library `l`: the size is the file's, the hash stays the profile's
/// (the install checks it next) unless there was none, or the processor engine accepted this very file by content
/// against that very sha1 (`recompressed`, [`crate::neoforge::Made`]: zlib-ng's other bytes for the same jar).
fn adopt_made(l: &mut LibraryFile, made: LibraryFile, recompressed: &[(String, String)]) {
    l.size = made.size;
    let accepted = matches!(&l.hash, Some(Hash::Sha1(want))
        if recompressed.iter().any(|(rel, sha)| *rel == made.rel_path && sha.eq_ignore_ascii_case(want)));
    if l.hash.is_none() || accepted {
        l.hash = made.hash;
    }
}

/// Runs NeoForge's client processors with the game's Java (`java`, relative to `runtimes/`) in a staging folder beside
/// the installer, removed afterwards; returns the files they produced, now in `libraries/`.
async fn run_neoforge(
    ctx: &Ctx,
    version: &ResolvedVersion,
    minecraft: &str,
    java: &str,
    installer: &Path,
    inst: &crate::neoforge::Installer,
    neo: &str,
) -> Result<crate::neoforge::Made> {
    let java = safe_join(&ctx.layout.runtimes(), java)?;
    let libraries = ctx.layout.libraries();
    let minecraft_jar = safe_join(&ctx.layout.versions(), &version.client.rel_path)?;
    let parent = installer
        .parent()
        .ok_or_else(|| Error::BadData(format!("{}: no folder", installer.display())))?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let staging = parent.join(format!(".staging-{}-{nanos}", std::process::id()));
    // Mojang's id (`{MINECRAFT_VERSION}`, DOWNLOAD_MOJMAPS's `--version`), never the merged profile's (`neoforge-…`).
    let (installer, inst, minecraft) =
        (installer.to_path_buf(), inst.clone(), minecraft.to_string());
    let neo = neo.to_string();
    blocking(&staging.clone(), move || {
        fs::create_dir_all(&staging).map_err(io_err(&staging))?;
        let result = (|| {
            let plan = inst.plan(&crate::neoforge::Paths {
                libraries: &libraries,
                minecraft_jar: &minecraft_jar,
                installer: &installer,
                staging: &staging,
                minecraft: &minecraft,
            })?;
            let log = staging.join("processor.log");
            crate::neoforge::execute(&plan, &libraries, |step, main| {
                crate::neoforge::run_java(&java, &staging, &log, step, main)
            })
        })();
        let _ = fs::remove_dir_all(&staging);
        let name = inst.flavor.name;
        result.map_err(|e| match e {
            Error::BadData(m) => Error::BadData(format!("{name} {neo}: {m}")),
            e => e,
        })
    })
    .await
}

/// How closely [`verify`] checks the files of an install.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verify {
    /// Every file exists with its recorded size (a stat per file: cheap enough for every Play).
    Size,
    /// [`Verify::Size`] plus the recorded hash of every file (reads everything: "repair").
    Full,
}

/// The broken files of an install: missing, the wrong size and, with [`Verify::Full`], the
/// wrong hash. Covers the client jar, the libraries, the asset index and its objects (read from
/// the local index; when the index itself is broken, its objects are not listed).
///
/// Nothing read from `.installed.json` is trusted: every path goes through `safe_join`. A file
/// with no recorded size is checked for existence only by [`Verify::Size`]; one with no
/// recorded hash counts as broken under [`Verify::Full`] (an install records every hash). The
/// Java runtime is not covered: [`installed`] checks its folder and completion marker.
pub fn verify(layout: &Layout, inst: &Installed, level: Verify) -> Result<Vec<PathBuf>> {
    let v = &inst.version;
    let mut files: Vec<(PathBuf, Option<Hash>, Option<u64>)> = Vec::new();
    for c in std::iter::once(&v.client).chain(v.game_jar.as_ref()) {
        files.push((
            safe_join(&layout.versions(), &c.rel_path)?,
            c.hash.clone(),
            c.size,
        ));
    }
    for lf in (v.libraries.iter())
        .chain(v.natives.iter().map(|n| &n.file))
        .chain(v.loader_files.iter())
    {
        files.push((
            safe_join(&layout.libraries(), &lf.rel_path)?,
            lf.hash.clone(),
            lf.size,
        ));
    }
    if let Some(lf) = &v.log_config {
        files.push((
            safe_join(&layout.assets(), &lf.rel_path)?,
            lf.hash.clone(),
            lf.size,
        ));
    }
    let index = index_path(layout, &v.asset_index.id)?;
    let index_hash = Hash::Sha1(v.asset_index.sha1.to_ascii_lowercase());
    let mut broken = Vec::new();
    for (path, hash, size) in files {
        if !file_ok(&path, hash.as_ref(), size, level)? {
            broken.push(path);
        }
    }
    // The unpacked natives (old versions): a folder whose marker does not name the jars counts as broken.
    if !crate::natives::ready(layout, v)?
        && let Some(d) = crate::natives::dir(layout, v)?
    {
        broken.push(d);
    }
    // The index is always hashed (it is small and lists the objects); its objects only when it
    // is intact.
    if !file_ok(
        &index,
        Some(&index_hash),
        Some(v.asset_index.size),
        Verify::Full,
    )? {
        broken.push(index);
        return Ok(broken);
    }
    let body = fs::read(&index).map_err(io_err(&index))?;
    for (hash, size) in index_objects(&body)? {
        let path = object_path(layout, &hash);
        if !file_ok(&path, Some(&Hash::Sha1(hash)), Some(size), level)? {
            broken.push(path);
        }
    }
    Ok(broken)
}

/// Mojang republished an asset index (the same index id, a new sha1) and a game installed since put the new file on
/// disk, so this game's record names the old hash and [`verify`] calls its index broken. When the index on disk is
/// exactly the one another installed game recorded for the same id (that record was written after the index was
/// downloaded against the version JSON's published sha1) and the whole install verifies against it (every object
/// present, every hash read), the record is updated and returned: Play starts without the network. An index that
/// matches no hash we hold, a missing or changed object, or any other broken file gives `None` (the caller reinstalls
/// as before). No hash check is skipped: the index is hashed against a recorded published hash, then everything else
/// is hashed again.
pub async fn adopt_republished_index(
    ctx: &Ctx,
    name: &str,
    rec: &Installed,
) -> Result<Option<Installed>> {
    let (layout, rec2, me) = (ctx.layout.clone(), rec.clone(), name.to_string());
    let updated = blocking(ctx.layout.root(), move || {
        let id = rec2.version.asset_index.id.clone();
        let index = index_path(&layout, &id)?;
        for other in list(&layout)? {
            if other == me {
                continue;
            }
            let Ok(Some(o)) = installed(&layout, &other) else {
                continue;
            };
            let theirs = &o.version.asset_index;
            if theirs.id != id
                || theirs
                    .sha1
                    .eq_ignore_ascii_case(&rec2.version.asset_index.sha1)
            {
                continue;
            }
            let h = Hash::Sha1(theirs.sha1.to_ascii_lowercase());
            if !file_ok(&index, Some(&h), Some(theirs.size), Verify::Full)? {
                continue;
            }
            let mut next = rec2.clone();
            next.version.asset_index = theirs.clone();
            if !verify(&layout, &next, Verify::Full)?.is_empty() {
                return Ok(None);
            }
            // A game that reads its assets from a tree made out of the index gets the tree of the new one.
            if !next.version.game_assets.is_empty() || next.version.resources.is_some() {
                let body = fs::read(&index).map_err(io_err(&index))?;
                crate::assets::materialize_virtual(&layout, &id, &body)?;
            }
            return Ok(Some(next));
        }
        Ok(None)
    })
    .await?;
    if let Some(next) = &updated {
        let marker = instance_dir(&ctx.layout, name)?.join(MARKER_FILE);
        write_marker(marker, next, name).await?;
    }
    Ok(updated)
}

/// One file of [`verify`]: a regular file (links followed, as the game reads it) with the
/// expected size and, at [`Verify::Full`], the expected hash.
fn file_ok(path: &Path, hash: Option<&Hash>, size: Option<u64>, level: Verify) -> Result<bool> {
    let md = match fs::metadata(path) {
        Ok(m) => m,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(false);
        }
        Err(e) => return Err(io_err(path)(e)),
    };
    if !md.is_file() || size.is_some_and(|s| s != md.len()) {
        return Ok(false);
    }
    match (level, hash) {
        (Verify::Size, _) => Ok(true),
        (Verify::Full, Some(h)) => verify_file(path, h),
        (Verify::Full, None) => Ok(false),
    }
}

/// A full install pass that re-downloads every broken file (every file is hash-checked), then
/// replaces the marker only after everything verified, as [`install`] does.
pub async fn repair(
    ctx: &Ctx,
    name: &str,
    on_progress: impl Fn(Progress) + Send + Sync,
) -> Result<Installed> {
    install(ctx, name, on_progress).await
}

/// Installs Mojang's current Java runtime for an installed instance. No install gives
/// `Ok(false)`; otherwise `java::update_runtime` runs and, when the runtime changed, the
/// marker is rewritten atomically to name it (`Ok(true)`). On an error the marker and the
/// runtime in use stay as they were.
pub async fn update_java(
    ctx: &Ctx,
    name: &str,
    on_progress: impl Fn(Progress) + Send + Sync,
) -> Result<bool> {
    let Some(inst) = installed(&ctx.layout, name)? else {
        return Ok(false);
    };
    let java = update_runtime(
        &ctx.client,
        &ctx.ep,
        &ctx.layout,
        &ctx.dl,
        &inst.version.java,
        &on_progress,
    )
    .await?;
    if java == inst.java {
        return Ok(false);
    }
    let marker = instance_dir(&ctx.layout, name)?.join(MARKER_FILE);
    write_marker(marker, &Installed { java, ..inst }, name).await?;
    Ok(true)
}

/// Replaces `.installed.json` atomically.
async fn write_marker(marker: PathBuf, rec: &Installed, name: &str) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(rec)
        .map_err(|e| Error::Config(format!("cannot record the install of {name}: {e}")))?;
    blocking(&marker.clone(), move || {
        write_atomic(&marker, &bytes, 0o644)
    })
    .await
}

fn download_of(store: &Path, lf: &LibraryFile) -> Result<Download> {
    let hash = lf
        .hash
        .clone()
        .ok_or_else(|| Error::BadData(format!("{}: no checksum to verify it", lf.url)))?;
    Ok(Download {
        url: lf.url.clone(),
        dest: safe_join(store, &lf.rel_path)?,
        hash,
        size: lf.size,
        executable: false,
    })
}

/// The digest in `<url>.sha1`, else `.sha256`, else `.sha512`. A missing checksum file moves
/// on to the next kind; a malformed one is an error; none at all refuses the file.
pub(crate) async fn published_hash(client: &reqwest::Client, url: &str) -> Result<Hash> {
    sidecar_hash(client, url, false).await
}

/// [`published_hash`] trying the strongest first (`.sha512`, `.sha256`, `.sha1`): Forge's installers.
pub(crate) async fn strongest_published_hash(client: &reqwest::Client, url: &str) -> Result<Hash> {
    sidecar_hash(client, url, true).await
}

async fn sidecar_hash(client: &reqwest::Client, url: &str, strongest: bool) -> Result<Hash> {
    type Make = fn(String) -> Hash;
    let mut kinds: [(&str, usize, Make); 3] = [
        ("sha1", 40, Hash::Sha1),
        ("sha256", 64, Hash::Sha256),
        ("sha512", 128, Hash::Sha512),
    ];
    if strongest {
        kinds.reverse();
    }
    for (ext, len, make) in kinds {
        let sidecar = format!("{url}.{ext}");
        match get_bytes(client, &sidecar, SIDECAR_MAX).await {
            Ok(body) => {
                let hex = (body.len() <= 1024)
                    .then(|| std::str::from_utf8(&body).ok())
                    .flatten()
                    .and_then(|t| parse_sidecar(t, len));
                return match hex {
                    Some(h) => Ok(make(h)),
                    None => Err(Error::BadData(format!(
                        "{sidecar}: not a valid {ext} checksum"
                    ))),
                };
            }
            // Only a file that is not there means "no such checksum"; a 429 or 408 is a failure of its own.
            Err(Error::Status {
                status: 403 | 404 | 410,
                ..
            }) => continue,
            Err(e) => return Err(e),
        }
    }
    Err(Error::BadData(format!(
        "{url}: no published checksum (.sha1, .sha256 or .sha512); refusing to download it unverified"
    )))
}

/// The first token of a checksum file, if it is `len` hex characters (lower-cased).
fn parse_sidecar(text: &str, len: usize) -> Option<String> {
    let token = text.split_whitespace().next()?;
    (token.len() == len && token.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| token.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_profile_library_takes_a_made_files_hash_only_when_accepted_by_content() {
        let lib = |sha: Option<&str>| LibraryFile {
            rel_path: "net/f/forge-client.jar".into(),
            url: String::new(),
            hash: sha.map(|s| Hash::Sha1(s.into())),
            size: Some(1),
        };
        let made = lib(Some("e1b0"));
        // Accepted against that sha1 (any case): the file's own hash and size.
        let mut l = lib(Some("FD32"));
        super::adopt_made(
            &mut l,
            made.clone(),
            &[(made.rel_path.clone(), "fd32".into())],
        );
        assert_eq!(l, made);
        // Accepted against another sha1, or another file, or not at all: the profile's stays (the install refuses).
        for rc in [
            vec![(made.rel_path.clone(), "0000".to_string())],
            vec![("net/other.jar".to_string(), "fd32".to_string())],
            vec![],
        ] {
            let mut l = lib(Some("fd32"));
            super::adopt_made(&mut l, made.clone(), &rc);
            assert_eq!(l.hash, Some(Hash::Sha1("fd32".into())));
        }
        // No profile hash: the file's.
        let mut l = lib(None);
        super::adopt_made(&mut l, made.clone(), &[]);
        assert_eq!(l.hash, made.hash);
    }

    use super::*;
    use crate::net::{ClientOpts, Endpoints};
    use crate::testing::{
        ASSETS, CLIENT, Faults, JAVA, MAC_LIB, VANILLA_LIB, get, lib_body, serve, serve_quilt,
        serve_versions, sha1_hex,
    };
    use serde_json::json;
    use wiremock::MockServer;

    #[test]
    fn instance_name_validation() {
        for ok in ["a", "0", "survival", "my-pack_2", &"a".repeat(32)] {
            assert!(valid_name(ok), "{ok}");
        }
        for bad in [
            "",
            "-a",
            "_a",
            "A",
            "Survival",
            "a b",
            "a.b",
            "a/b",
            "..",
            ".",
            "ą",
            &"a".repeat(33),
        ] {
            assert!(!valid_name(bad), "{bad}");
        }
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let err = create(&layout, &InstanceConfig::new("Bad Name", "26.3")).unwrap_err();
        assert!(matches!(err, Error::Config(_)), "{err}");
        assert!(load(&layout, "../x").is_err());
        assert!(installed(&layout, "../x").is_err());
    }

    #[test]
    fn new_ids_are_slugs_never_the_default_and_never_taken() {
        let none: [String; 0] = [];
        assert_eq!(new_id("wydajnosc", &none), "wydajnosc");
        assert_eq!(new_id("Shadery na TV", &none), "shadery-na-tv");
        assert_eq!(new_id("Wydajność", &none), "wydajnosc");
        assert_eq!(new_id("../../etc", &none), "etc");
        assert_eq!(new_id("..", &none), "gra");
        assert_eq!(new_id("main", &none), "main-2");
        let taken = ["vanilla-plus".to_string(), "vanilla-plus-2".to_string()];
        assert_eq!(new_id("vanilla-plus", &taken), "vanilla-plus-3");
        let long = new_id(&"x".repeat(80), &none);
        assert!(long.len() <= 32 && valid_name(&long), "{long}");
        for id in [long, new_id("Ź 1_2", &none), new_id("-a-", &none)] {
            assert!(valid_name(&id), "{id}");
            assert!(
                id.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
                "{id}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn remove_takes_one_instance_never_the_default_or_a_path() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        for name in [DEFAULT_INSTANCE, "pack"] {
            create(&layout, &InstanceConfig::new(name, "26.3")).unwrap();
        }
        let world = layout.instance("pack").unwrap().join(".minecraft/saves/w");
        fs::create_dir_all(&world).unwrap();
        for bad in ["../main", "..", "", "a/b", "/etc"] {
            assert!(remove(&layout, bad).is_err(), "{bad}");
        }
        assert!(remove(&layout, "nothing").is_err());
        // A link under instances/ is never followed.
        std::os::unix::fs::symlink(dir.path(), layout.instances().join("link")).unwrap();
        let link = layout.instances().join("link");
        assert!(
            matches!(remove(&layout, "link"),
                Err(Error::Config(m)) if m == format!("{} is not an instance folder", link.display())),
            "a link is refused as not an instance folder"
        );
        assert!(dir.path().join("instances").is_dir());
        remove(&layout, "pack").unwrap();
        assert_eq!(list(&layout).unwrap(), vec![DEFAULT_INSTANCE.to_string()]);
        assert!(!default_removed(&layout));
        // The default goes like any other, and says so for good.
        remove(&layout, DEFAULT_INSTANCE).unwrap();
        assert!(list(&layout).unwrap().is_empty());
        assert!(default_removed(&layout));
        assert!(!default_wanted(&layout));
    }

    /// Removed once, `main` is never made again: not by `ensure_default` (Refresh, Play, the
    /// rig), not on a later start with no instance at all; the marker stays.
    #[tokio::test]
    async fn a_removed_default_is_never_made_again() {
        let server = MockServer::start().await;
        serve_versions(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&server, dir.path());
        assert!(default_wanted(&ctx.layout), "a true first start");
        ensure_default(&ctx).await.unwrap().unwrap();
        create(&ctx.layout, &InstanceConfig::new("pack", "26.3")).unwrap();
        remove(&ctx.layout, DEFAULT_INSTANCE).unwrap();
        assert_eq!(list(&ctx.layout).unwrap(), ["pack"]);
        assert_eq!(ensure_default(&ctx).await.unwrap(), None);
        remove(&ctx.layout, "pack").unwrap();
        assert_eq!(ensure_default(&ctx).await.unwrap(), None);
        assert!(list(&ctx.layout).unwrap().is_empty());
        assert!(ctx.layout.root().join(DEFAULT_REMOVED_FILE).is_file());

        // Never removed, but other games came first: not made behind the player's back either.
        let other = tempfile::tempdir().unwrap();
        let ctx = self::ctx(&server, other.path());
        create(&ctx.layout, &InstanceConfig::new("pack", "26.3")).unwrap();
        assert!(!default_wanted(&ctx.layout));
        assert_eq!(ensure_default(&ctx).await.unwrap(), None);
        assert_eq!(list(&ctx.layout).unwrap(), ["pack"]);

        // A first start's default, listed but not made yet, is removed by its marker alone.
        let third = tempfile::tempdir().unwrap();
        let layout = Layout::new(third.path());
        assert!(default_wanted(&layout));
        remove(&layout, DEFAULT_INSTANCE).unwrap();
        assert!(default_removed(&layout) && !default_wanted(&layout));
        assert!(remove(&layout, "nothing").is_err());
    }

    #[test]
    fn the_pack_field_is_written_only_when_set() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        create(&layout, &InstanceConfig::new("plain", "26.3")).unwrap();
        let text = fs::read_to_string(layout.instance("plain").unwrap().join(CONFIG_FILE)).unwrap();
        assert!(!text.contains("pack") && !text.contains("title"), "{text}");
        let cfg = InstanceConfig {
            pack: Some("wydajnosc".into()),
            ..InstanceConfig::new("wydajnosc", "26.3")
        };
        create(&layout, &cfg).unwrap();
        assert_eq!(load(&layout, "wydajnosc").unwrap(), cfg);
    }

    #[test]
    fn create_load_list_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        assert!(list(&layout).unwrap().is_empty());

        let plain = InstanceConfig::new("vanilla", "26.3");
        let full = InstanceConfig {
            name: "fabric".into(),
            minecraft: "26.3".into(),
            fabric_loader: Some("0.20.1".into()),
            neoforge: None,
            forge: None,
            loader: LoaderKind::Fabric,
            java_heap_mb: Some(6144),
            extra_jvm_args: vec!["-XX:+UseZGC".into()],
            env: BTreeMap::from([("MANGOHUD".to_string(), "1".to_string())]),
            wrapper: vec!["prime-run".into()],
            gamemode: GameModePref::Off,
            gamescope: GamescopeOpts {
                enabled: true,
                width: 2560,
                height: 1440,
                refresh: 144,
                upscale: Some("fsr".into()),
            },
            pack: None,
            title: Some("Moja paczka".into()),
            java_path: Some(
                if cfg!(windows) {
                    r"C:\jdk-21\bin\javaw.exe"
                } else {
                    "/usr/lib/jvm/java-21/bin/java"
                }
                .into(),
            ),
            game_lang: Some("de_de".into()),
        };
        create(&layout, &plain).unwrap();
        create(&layout, &full).unwrap();
        assert_eq!(load(&layout, "vanilla").unwrap(), plain);
        assert_eq!(load(&layout, "fabric").unwrap(), full);
        assert_eq!(list(&layout).unwrap(), vec!["fabric", "vanilla"]);

        // Exists already.
        let err = create(&layout, &plain).unwrap_err();
        assert!(matches!(err, Error::Config(_)), "{err}");

        // A minimal hand-written file gets defaults.
        let hand = layout.instances().join("hand");
        std::fs::create_dir_all(&hand).unwrap();
        std::fs::write(
            hand.join(CONFIG_FILE),
            "name = \"hand\"\nminecraft = \"26.3\"\n",
        )
        .unwrap();
        assert_eq!(
            load(&layout, "hand").unwrap(),
            InstanceConfig::new("hand", "26.3")
        );

        // Folders that are not instances are not listed; a config naming another
        // instance is refused.
        std::fs::create_dir_all(layout.instances().join("empty")).unwrap();
        std::fs::create_dir_all(layout.instances().join("Bad Name")).unwrap();
        std::fs::write(layout.instances().join("Bad Name").join(CONFIG_FILE), "").unwrap();
        std::fs::write(layout.instances().join("file"), "").unwrap();
        assert_eq!(list(&layout).unwrap(), vec!["fabric", "hand", "vanilla"]);
        let other = layout.instances().join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(
            other.join(CONFIG_FILE),
            "name = \"hand\"\nminecraft = \"26.3\"\n",
        )
        .unwrap();
        assert!(load(&layout, "other").is_err());
        assert!(load(&layout, "missing").is_err());
    }

    #[test]
    fn installed_ignores_missing_or_broken_marker() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        create(&layout, &InstanceConfig::new("a", "26.3")).unwrap();
        assert!(installed(&layout, "a").unwrap().is_none());
        let marker = layout.instance("a").unwrap().join(MARKER_FILE);
        std::fs::write(&marker, "{\"version\": {\"id\": ").unwrap();
        assert!(installed(&layout, "a").unwrap().is_none());
    }

    // ---- install against a mock server ----

    fn ctx(server: &MockServer, root: &Path) -> Ctx {
        Ctx::new(
            Layout::new(root),
            Endpoints::all(&server.uri()),
            ClientOpts { allow_http: true },
        )
        .unwrap()
    }

    fn fabric_cfg() -> InstanceConfig {
        InstanceConfig {
            fabric_loader: Some("0.20.1".into()),
            ..InstanceConfig::new("fab", "26.3")
        }
    }

    fn quilt_cfg() -> InstanceConfig {
        InstanceConfig {
            fabric_loader: Some("0.30.2".into()),
            loader: LoaderKind::Quilt,
            ..InstanceConfig::new("q", "26.3")
        }
    }

    /// Quilt Loader from Quilt's meta and maven: Quilt's entry point and libraries,
    /// the loader jar checked against the sha512 Quilt's meta lists, the others against their published checksum
    /// files; the record says Quilt, and the same game put on Fabric (or the reverse) is an update, never "installed".
    #[tokio::test]
    async fn installs_quilt_from_its_meta_and_a_change_of_loader_is_an_update() {
        let server = MockServer::start().await;
        serve(&server, Faults::default()).await;
        serve_quilt(&server, false).await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&server, dir.path());
        let layout = &ctx.layout;
        assert_eq!(
            resolve_quilt(&ctx, "26.3", "latest").await.unwrap(),
            "0.30.2",
            "the newest stable, not the beta"
        );
        create(layout, &quilt_cfg()).unwrap();
        let text = fs::read_to_string(layout.instance("q").unwrap().join(CONFIG_FILE)).unwrap();
        assert!(text.contains("loader = \"quilt\""), "{text}");
        let got = install(&ctx, "q", |_| {}).await.unwrap();
        assert_eq!(got.loader, LoaderKind::Quilt);
        assert_eq!(got.version.main_class, crate::quilt::MAIN_CLASS);
        let lf = (got.version.libraries.iter())
            .find(|l| l.rel_path == "org/quiltmc/quilt-loader/0.30.2/quilt-loader-0.30.2.jar")
            .unwrap();
        assert_eq!(
            lf.hash,
            Some(Hash::Sha512(crate::testing::sha512_hex(&lib_body(
                &lf.rel_path
            ))))
        );
        assert!(
            (got.version.libraries.iter())
                .any(|l| l.rel_path.starts_with("net/fabricmc/sponge-mixin/"))
        );
        assert!(installed(layout, "q").unwrap().is_some());
        assert!(installed_same_loader(layout, "q"));
        // The same version string on Fabric: another loader, so out of date.
        save(
            layout,
            &InstanceConfig {
                loader: LoaderKind::Fabric,
                ..quilt_cfg()
            },
        )
        .unwrap();
        assert!(installed(layout, "q").unwrap().is_none());
        assert_eq!(
            why_not_installed(layout, "q").unwrap(),
            NotInstalled::OutOfDate
        );
        assert!(!installed_same_loader(layout, "q"));
        // The Quilt Loader jar's provided Fabric version is what our jar's `fabricloader` is judged against; the fake
        // jar is no zip, so the known level stands in.
        assert_eq!(
            quilt_cfg().fabric_level(layout).as_deref(),
            Some(crate::quilt::FABRIC_LEVEL)
        );
        assert_eq!(fabric_cfg().fabric_level(layout).as_deref(), Some("0.20.1"));
    }

    /// A loader jar that is not the one Quilt's meta lists fails the install; Quilt is refused where the launcher does
    /// not offer it (26.4), before any request.
    #[tokio::test]
    async fn a_quilt_jar_unlike_its_meta_fails_and_quilt_is_refused_where_quilt_has_none() {
        let server = MockServer::start().await;
        serve(&server, Faults::default()).await;
        serve_quilt(&server, true).await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&server, dir.path());
        create(&ctx.layout, &quilt_cfg()).unwrap();
        assert!(install(&ctx, "q", |_| {}).await.is_err());
        assert!(installed(&ctx.layout, "q").unwrap().is_none());
        // Quilt's meta decides where Quilt runs: a version it has no loader for is refused.
        assert!(resolve_quilt(&ctx, "26.4", "latest").await.is_err());
    }

    #[tokio::test]
    async fn install_against_mock_server() {
        let server = MockServer::start().await;
        let component = serve(&server, Faults::default()).await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&server, dir.path());
        let layout = &ctx.layout;
        create(layout, &fabric_cfg()).unwrap();

        let seen = std::sync::Mutex::new(Vec::new());
        let got = install(&ctx, "fab", |p| seen.lock().unwrap().push(p))
            .await
            .unwrap();
        let seen = seen.into_inner().unwrap();
        // Phases in order, each ending complete.
        let phases: Vec<Phase> = seen.iter().map(|p| p.phase).collect();
        let mut order = phases.clone();
        order.dedup();
        assert_eq!(
            order,
            [
                Phase::Metadata,
                Phase::Libraries,
                Phase::Assets,
                Phase::Runtime,
                Phase::Finishing
            ]
        );
        let last_of = |ph: Phase| *seen.iter().rev().find(|p| p.phase == ph).unwrap();
        // client + vanilla lib + 7 Fabric libs (the mac lib is skipped); 2 assets; 1 java file.
        for (ph, n) in [
            (Phase::Libraries, 9),
            (Phase::Assets, 2),
            (Phase::Runtime, 1),
            (Phase::Finishing, 1),
        ] {
            let p = last_of(ph);
            assert_eq!((p.done, p.total), (n, n), "{ph:?}");
        }
        assert!(last_of(Phase::Runtime).bytes > 0);

        assert_eq!(got.version.id, "fabric-loader-0.20.1-26.3");
        assert!(
            got.java.starts_with(&format!("{component}/")),
            "{}",
            got.java
        );
        let java = got.java_path(layout).unwrap();
        assert!(java.starts_with(layout.runtimes().join(&component)));
        assert_eq!(std::fs::read(&java).unwrap(), JAVA);
        assert_eq!(
            std::fs::read(layout.versions().join("26.3/26.3.jar")).unwrap(),
            CLIENT
        );
        assert_eq!(
            std::fs::read(layout.libraries().join(VANILLA_LIB)).unwrap(),
            lib_body(VANILLA_LIB)
        );
        assert!(!layout.libraries().join(MAC_LIB).exists());
        let loader = "net/fabricmc/fabric-loader/0.20.1/fabric-loader-0.20.1.jar";
        assert_eq!(
            std::fs::read(layout.libraries().join(loader)).unwrap(),
            lib_body(loader)
        );
        assert!(layout.assets().join("indexes/30.json").is_file());
        for a in ASSETS {
            let h = sha1_hex(a);
            assert_eq!(
                std::fs::read(layout.assets().join("objects").join(&h[..2]).join(&h)).unwrap(),
                a
            );
        }

        // The sidecar checksum was used and is recorded for later checks.
        let lf = got
            .version
            .libraries
            .iter()
            .find(|l| l.rel_path == loader)
            .unwrap();
        assert_eq!(lf.hash, Some(Hash::Sha1(sha1_hex(&lib_body(loader)))));
        assert!(got.version.libraries.iter().all(|l| l.hash.is_some()));

        let marker = layout.instance("fab").unwrap().join(MARKER_FILE);
        assert!(marker.is_file());
        let back = installed(layout, "fab").unwrap().unwrap();
        assert_eq!(back.java_path(layout).unwrap(), java);
        assert_eq!(back.version.id, got.version.id);
        assert_eq!(back.version.libraries, got.version.libraries);
        assert_eq!(back.version.main_class, got.version.main_class);
    }

    #[tokio::test]
    async fn installed_is_none_after_config_changes() {
        let server = MockServer::start().await;
        serve(&server, Faults::default()).await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&server, dir.path());
        let layout = &ctx.layout;
        create(layout, &fabric_cfg()).unwrap();
        assert_eq!(
            why_not_installed(layout, "fab").unwrap(),
            NotInstalled::Never
        );
        assert_eq!(installed_for(layout, "fab"), None);
        let got = install(&ctx, "fab", |_| {}).await.unwrap();
        assert_eq!(got.minecraft, "26.3");
        assert_eq!(got.fabric_loader.as_deref(), Some("0.20.1"));
        assert!(why_not_installed(layout, "../x").is_err());
        // A record that cannot be read is damage, not an update.
        let marker_path = layout.instance("fab").unwrap().join(MARKER_FILE);
        let good = std::fs::read(&marker_path).unwrap();
        std::fs::write(&marker_path, b"{").unwrap();
        assert_eq!(
            why_not_installed(layout, "fab").unwrap(),
            NotInstalled::Broken
        );
        assert_eq!(installed_for(layout, "fab"), None);
        assert_eq!(installed_for(layout, "../x"), None);
        std::fs::write(&marker_path, &good).unwrap();
        let back = installed(layout, "fab").unwrap().unwrap();
        assert_eq!(back.minecraft, "26.3");
        assert_eq!(back.fabric_loader.as_deref(), Some("0.20.1"));

        let toml_path = layout.instance("fab").unwrap().join(CONFIG_FILE);
        let write = |cfg: &InstanceConfig| {
            std::fs::write(&toml_path, toml::to_string(cfg).unwrap()).unwrap();
        };
        // Another Minecraft version.
        write(&InstanceConfig {
            minecraft: "26.2".into(),
            ..fabric_cfg()
        });
        // The record is still there: out of date, not "never installed", and it says
        // what the install on disk is for, whatever the config names now.
        assert_eq!(
            why_not_installed(layout, "fab").unwrap(),
            NotInstalled::OutOfDate
        );
        assert_eq!(
            installed_for(layout, "fab"),
            Some(("26.3".to_string(), Some("0.20.1".to_string())))
        );
        assert!(installed(layout, "fab").unwrap().is_none());
        // Same version, another loader, then no loader.
        write(&InstanceConfig {
            fabric_loader: Some("0.20.0".into()),
            ..fabric_cfg()
        });
        assert!(installed(layout, "fab").unwrap().is_none());
        write(&InstanceConfig::new("fab", "26.3"));
        assert!(installed(layout, "fab").unwrap().is_none());
        // Back to the installed config: the marker counts again.
        write(&fabric_cfg());
        assert!(installed(layout, "fab").unwrap().is_some());
        // Invalid, then missing instance.toml.
        std::fs::write(&toml_path, "not toml [").unwrap();
        assert!(installed(layout, "fab").unwrap().is_none());
        std::fs::remove_file(&toml_path).unwrap();
        assert!(installed(layout, "fab").unwrap().is_none());
    }

    #[tokio::test]
    async fn install_rejects_version_json_with_other_id() {
        let server = MockServer::start().await;
        serve(
            &server,
            Faults {
                wrong_base_id: true,
                ..Faults::default()
            },
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&server, dir.path());
        create(&ctx.layout, &InstanceConfig::new("plain", "26.3")).unwrap();
        let err = install(&ctx, "plain", |_| {}).await.unwrap_err();
        assert!(matches!(err, Error::BadData(_)), "{err}");
        assert!(err.to_string().contains("26.2"), "{err}");
        assert!(installed(&ctx.layout, "plain").unwrap().is_none());
    }

    #[test]
    fn heap_and_upscale_are_validated_at_create_and_load() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        for heap in [511, 65537, 0] {
            let mut c = InstanceConfig::new("h", "26.3");
            c.java_heap_mb = Some(heap);
            assert!(
                matches!(create(&layout, &c), Err(Error::Config(_))),
                "{heap}"
            );
        }
        for heap in [512, 65536] {
            let mut c = InstanceConfig::new(format!("h{heap}"), "26.3");
            c.java_heap_mb = Some(heap);
            create(&layout, &c).unwrap();
        }
        for up in ["fsr", "nis", "linear", "nearest", "pixel"] {
            let mut c = InstanceConfig::new(format!("u-{up}"), "26.3");
            c.gamescope.upscale = Some(up.into());
            create(&layout, &c).unwrap();
        }
        for up in ["", "FSR", "fsr --help", "-x"] {
            let mut c = InstanceConfig::new("bad", "26.3");
            c.gamescope.upscale = Some(up.into());
            assert!(create(&layout, &c).is_err(), "{up:?}");
        }
        // The old default refresh 60 on a gamescope that is off follows the display; with gamescope on it stays.
        let mut c = InstanceConfig::new("old60", "26.3");
        c.gamescope.refresh = 60;
        create(&layout, &c).unwrap();
        assert_eq!(load(&layout, "old60").unwrap().gamescope.refresh, 0);
        c.gamescope.enabled = true;
        save(&layout, &c).unwrap();
        assert_eq!(load(&layout, "old60").unwrap().gamescope.refresh, 60);
        let mut c = InstanceConfig::new("bad", "26.3");
        c.gamescope.width = 0;
        assert!(create(&layout, &c).is_err());
        assert!(!layout.instances().join("bad").exists());

        // A hand-edited file is checked on load too.
        let d = layout.instances().join("edit");
        std::fs::create_dir_all(&d).unwrap();
        for text in [
            "name = \"edit\"\nminecraft = \"26.3\"\njava_heap_mb = 100\n",
            "name = \"edit\"\nminecraft = \"26.3\"\n[gamescope]\nupscale = \"--evil\"\n",
        ] {
            std::fs::write(d.join(CONFIG_FILE), text).unwrap();
            let e = load(&layout, "edit").unwrap_err();
            assert_eq!(e.kind(), crate::ErrorKind::LocalConfig, "{text}");
        }
    }

    #[test]
    fn partial_gamescope_table_gets_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let d = layout.instances().join("gs");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join(CONFIG_FILE),
            "name = \"gs\"\nminecraft = \"26.3\"\n[gamescope]\nenabled = true\n",
        )
        .unwrap();
        let cfg = load(&layout, "gs").unwrap();
        assert_eq!(
            cfg.gamescope,
            GamescopeOpts {
                enabled: true,
                ..GamescopeOpts::default()
            }
        );
    }

    /// An instance.toml an older launcher wrote with gamescope on (Zaawansowane's rows, gone since): it still loads,
    /// its table read as it is, and a save keeps it, so the file stays readable by that older launcher too.
    #[test]
    fn an_old_file_with_gamescope_settings_still_loads() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let d = layout.instances().join("old");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join(CONFIG_FILE),
            "name = \"old\"\nminecraft = \"26.3\"\nfabric_loader = \"0.17.3\"\njava_heap_mb = 4096\n\
             extra_jvm_args = []\ngamemode = \"auto\"\n\n[gamescope]\nenabled = true\nwidth = 1920\n\
             height = 1080\nrefresh = 60\nupscale = \"fsr\"\n",
        )
        .unwrap();
        let cfg = load(&layout, "old").unwrap();
        let want = GamescopeOpts {
            enabled: true,
            width: 1920,
            height: 1080,
            refresh: 60,
            upscale: Some("fsr".into()),
        };
        assert_eq!(cfg.gamescope, want);
        save(&layout, &cfg).unwrap();
        assert_eq!(load(&layout, "old").unwrap().gamescope, want);
    }

    #[tokio::test]
    async fn install_vanilla() {
        let server = MockServer::start().await;
        serve(&server, Faults::default()).await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&server, dir.path());
        create(&ctx.layout, &InstanceConfig::new("plain", "26.3")).unwrap();
        let got = install(&ctx, "plain", |_| {}).await.unwrap();
        assert_eq!(got.version.id, "26.3");
        assert_eq!(got.version.libraries.len(), 1);
        assert!(installed(&ctx.layout, "plain").unwrap().is_some());
    }

    #[tokio::test]
    async fn prepare_installs_once_then_plans_offline() {
        use crate::{auth::Session, host::HostInfo, launch::prepare};
        use std::time::{Duration, SystemTime};
        let server = MockServer::start().await;
        serve(&server, Faults::default()).await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&server, dir.path());
        create(&ctx.layout, &InstanceConfig::new("plain", "26.3")).unwrap();
        let host = HostInfo {
            gaming_mode: false,
            gamemoderun: None,
            mangohud: None,
            gamescope: None,
            is_steam_deck: false,
            total_ram_mb: 16_384,
        };
        let expired = Session::for_tests("Steve", "u", "tok", SystemTime::now());
        let e = prepare(&ctx, "plain", &expired, &host, |_| {})
            .await
            .unwrap_err();
        assert_eq!(e.kind(), crate::ErrorKind::SignInAgain);
        assert_eq!(server.received_requests().await.unwrap().len(), 0);

        let s = Session::for_tests(
            "Steve",
            "u",
            "tok",
            SystemTime::now() + Duration::from_secs(3600),
        );
        let p = prepare(&ctx, "plain", &s, &host, |_| {}).await.unwrap();
        let java = installed(&ctx.layout, "plain").unwrap().unwrap();
        assert_eq!(p.program, java.java_path(&ctx.layout).unwrap());

        // Installed: nothing is fetched the second time but the one ask for Fabric's loaders (a vanilla 26.x
        // game moves onto Fabric at a start; this mock has no loader list, so it stays vanilla and starts).
        server.reset().await;
        prepare(&ctx, "plain", &s, &host, |_| {}).await.unwrap();
        assert_eq!(game_requests(&server).await, 0);
    }

    /// The requests the mock got, without decision 3's ask for Fabric's loader list (`/v2/versions/loader/…`).
    async fn game_requests(server: &MockServer) -> usize {
        let all = server.received_requests().await.unwrap();
        all.iter()
            .filter(|r| !r.url.path().starts_with("/v2/versions/loader/"))
            .count()
    }

    #[tokio::test]
    async fn install_rejects_unknown_version() {
        let server = MockServer::start().await;
        serve(&server, Faults::default()).await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&server, dir.path());
        create(&ctx.layout, &InstanceConfig::new("x", "9.9.9")).unwrap();
        let err = install(&ctx, "x", |_| {}).await.unwrap_err();
        assert!(err.to_string().contains("9.9.9"), "{err}");
    }

    #[tokio::test]
    async fn failed_install_leaves_no_marker() {
        let server = MockServer::start().await;
        serve(
            &server,
            Faults {
                bad_lib: true,
                ..Faults::default()
            },
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&server, dir.path());
        create(&ctx.layout, &fabric_cfg()).unwrap();
        let err = install(&ctx, "fab", |_| {}).await.unwrap_err();
        assert!(matches!(err, Error::HashMismatch { .. }), "{err}");
        assert!(
            !ctx.layout
                .instance("fab")
                .unwrap()
                .join(MARKER_FILE)
                .exists()
        );
        assert!(installed(&ctx.layout, "fab").unwrap().is_none());
        assert!(!ctx.layout.libraries().join(VANILLA_LIB).exists());
    }

    #[tokio::test]
    async fn failed_reinstall_keeps_previous_marker() {
        let server = MockServer::start().await;
        serve(&server, Faults::default()).await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&server, dir.path());
        create(&ctx.layout, &fabric_cfg()).unwrap();
        install(&ctx, "fab", |_| {}).await.unwrap();
        assert!(installed(&ctx.layout, "fab").unwrap().is_some());

        // The library goes missing and the server now serves a wrong one.
        let marker = ctx.layout.instance("fab").unwrap().join(MARKER_FILE);
        let before = std::fs::read(&marker).unwrap();
        std::fs::remove_file(ctx.layout.libraries().join(VANILLA_LIB)).unwrap();
        server.reset().await;
        serve(
            &server,
            Faults {
                bad_lib: true,
                ..Faults::default()
            },
        )
        .await;
        let err = install(&ctx, "fab", |_| {}).await.unwrap_err();
        assert!(matches!(err, Error::HashMismatch { .. }), "{err}");
        // The last good record stays, byte for byte, and its runtime is untouched.
        assert_eq!(std::fs::read(&marker).unwrap(), before);
        let back = installed(&ctx.layout, "fab").unwrap().unwrap();
        assert_eq!(
            std::fs::read(back.java_path(&ctx.layout).unwrap()).unwrap(),
            JAVA
        );
    }

    #[test]
    fn old_marker_with_absolute_java_is_not_installed() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        create(&layout, &InstanceConfig::new("a", "26.3")).unwrap();
        let marker = layout.instance("a").unwrap().join(MARKER_FILE);
        let v: ResolvedVersion = serde_json::from_value(json!({
            "id": "26.3", "kind": "release", "main_class": "M",
            "client": {"rel_path": "26.3/26.3.jar", "url": "u", "hash": null, "size": null},
            "libraries": [],
            "asset_index": {"id": "30", "sha1": "", "size": 0, "url": ""},
            "java": {"component": "c", "majorVersion": 25},
            "jvm_args": [], "game_args": [], "default_user_jvm": []
        }))
        .unwrap();
        let mut rec = Installed {
            minecraft: "26.3".into(),
            fabric_loader: None,
            neoforge: None,
            forge: None,
            loader: LoaderKind::Fabric,
            mmc: None,
            version: v,
            java: layout
                .runtimes()
                .join("c/bin/java")
                .to_str()
                .unwrap()
                .into(),
        };
        std::fs::write(&marker, serde_json::to_vec(&rec).unwrap()).unwrap();
        assert!(installed(&layout, "a").unwrap().is_none());
        let sha = "0123456789abcdef0123456789abcdef01234567";
        complete_runtime_at(&layout, "c", sha);
        rec.java = format!("c/{sha}/{}", crate::java::JAVA_BIN);
        std::fs::write(&marker, serde_json::to_vec(&rec).unwrap()).unwrap();
        assert!(installed(&layout, "a").unwrap().is_some());
    }

    /// A complete runtime folder `runtimes/<comp>/<sha>/` (marker and `bin/java`).
    fn complete_runtime_at(layout: &Layout, comp: &str, sha: &str) {
        let d = layout.runtimes().join(comp).join(sha);
        std::fs::create_dir_all(d.join("bin")).unwrap();
        std::fs::write(d.join(crate::java::JAVA_BIN), JAVA).unwrap();
        std::fs::write(d.join(".pgl-complete"), sha).unwrap();
    }

    #[tokio::test]
    async fn installed_none_when_runtime_folder_gone() {
        let server = MockServer::start().await;
        serve(&server, Faults::default()).await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&server, dir.path());
        create(&ctx.layout, &InstanceConfig::new("plain", "26.3")).unwrap();
        let got = install(&ctx, "plain", |_| {}).await.unwrap();
        let rt = got.java_path(&ctx.layout).unwrap();
        let rt = rt.parent().and_then(Path::parent).unwrap().to_path_buf();
        let completed = rt.join(".pgl-complete");

        // The completion marker goes: not installed (a reinstall, not a spawn error).
        let mark = std::fs::read(&completed).unwrap();
        std::fs::remove_file(&completed).unwrap();
        assert!(installed(&ctx.layout, "plain").unwrap().is_none());
        // The record still names the right versions: damage, not an update.
        assert_eq!(
            why_not_installed(&ctx.layout, "plain").unwrap(),
            NotInstalled::Broken
        );
        std::fs::write(&completed, &mark).unwrap();
        assert!(installed(&ctx.layout, "plain").unwrap().is_some());
        // bin/java goes.
        std::fs::remove_file(rt.join(crate::java::JAVA_BIN)).unwrap();
        assert!(installed(&ctx.layout, "plain").unwrap().is_none());
        // The whole folder goes.
        std::fs::remove_dir_all(&rt).unwrap();
        assert!(installed(&ctx.layout, "plain").unwrap().is_none());
    }

    async fn installed_plain(server: &MockServer, root: &Path) -> (Ctx, Installed) {
        serve(server, Faults::default()).await;
        let ctx = ctx(server, root);
        create(&ctx.layout, &InstanceConfig::new("plain", "26.3")).unwrap();
        let got = install(&ctx, "plain", |_| {}).await.unwrap();
        (ctx, got)
    }

    fn asset_path(layout: &Layout, body: &[u8]) -> PathBuf {
        let h = sha1_hex(body);
        layout.assets().join("objects").join(&h[..2]).join(&h)
    }

    #[tokio::test]
    async fn verify_size_finds_truncated_library() {
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, got) = installed_plain(&server, dir.path()).await;
        let layout = &ctx.layout;
        assert!(verify(layout, &got, Verify::Size).unwrap().is_empty());
        assert!(verify(layout, &got, Verify::Full).unwrap().is_empty());

        let lib = layout.libraries().join(VANILLA_LIB);
        let body = std::fs::read(&lib).unwrap();
        std::fs::write(&lib, &body[..body.len() - 1]).unwrap();
        let gone = asset_path(layout, ASSETS[0]);
        std::fs::remove_file(&gone).unwrap();
        let client = layout.versions().join("26.3/26.3.jar");
        std::fs::remove_file(&client).unwrap();
        let mut want = vec![client.clone(), lib.clone(), gone.clone()];
        want.sort();
        for level in [Verify::Size, Verify::Full] {
            let mut broken = verify(layout, &got, level).unwrap();
            broken.sort();
            assert_eq!(broken, want, "{level:?}");
        }

        // A broken asset index is reported; its objects cannot be listed then.
        let index = layout.assets().join("indexes/30.json");
        std::fs::write(&index, b"{}").unwrap();
        let broken = verify(layout, &got, Verify::Size).unwrap();
        assert!(broken.contains(&index), "{broken:?}");
        assert!(!broken.contains(&gone), "{broken:?}");
    }

    /// A second game "other" whose record names the republished index `body` (what a later install leaves), and the
    /// index file on disk replaced by it: the state after Mojang republished asset index 30.
    fn republish_index(ctx: &Ctx, got: &Installed, body: &[u8]) -> PathBuf {
        let index = ctx.layout.assets().join("indexes/30.json");
        std::fs::write(&index, body).unwrap();
        create(&ctx.layout, &InstanceConfig::new("other", "26.3")).unwrap();
        let mut theirs = got.clone();
        theirs.version.asset_index.sha1 = sha1_hex(body);
        theirs.version.asset_index.size = body.len() as u64;
        let marker = ctx.layout.instance("other").unwrap().join(MARKER_FILE);
        std::fs::write(&marker, serde_json::to_vec(&theirs).unwrap()).unwrap();
        index
    }

    fn republished(old: &Path) -> Vec<u8> {
        let mut body = std::fs::read(old).unwrap();
        body.extend_from_slice(b"\n");
        body
    }

    #[tokio::test]
    async fn republished_index_with_all_objects_starts_offline() {
        use crate::{auth::Session, host::HostInfo, launch::prepare};
        use std::time::{Duration, SystemTime};
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, got) = installed_plain(&server, dir.path()).await;
        let _lock = ctx.layout.lock().unwrap();
        let index = republish_index(
            &ctx,
            &got,
            &republished(&ctx.layout.assets().join("indexes/30.json")),
        );
        let new_sha = sha1_hex(&std::fs::read(&index).unwrap());
        assert_eq!(
            verify(&ctx.layout, &got, Verify::Size).unwrap(),
            vec![index]
        );
        // No network from here on: a reinstall would fail.
        drop(server);
        let host = HostInfo {
            gaming_mode: false,
            gamemoderun: None,
            mangohud: None,
            gamescope: None,
            is_steam_deck: false,
            total_ram_mb: 16_384,
        };
        let s = Session::for_tests(
            "Steve",
            "u",
            "tok",
            SystemTime::now() + Duration::from_secs(3600),
        );
        prepare(&ctx, "plain", &s, &host, |_| {}).await.unwrap();
        let back = installed(&ctx.layout, "plain").unwrap().unwrap();
        assert_eq!(back.version.asset_index.sha1, new_sha);
        assert!(verify(&ctx.layout, &back, Verify::Full).unwrap().is_empty());
    }

    #[tokio::test]
    async fn republished_index_with_a_missing_object_needs_a_reinstall() {
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, got) = installed_plain(&server, dir.path()).await;
        let old = ctx.layout.assets().join("indexes/30.json");
        republish_index(&ctx, &got, &republished(&old));
        std::fs::remove_file(asset_path(&ctx.layout, ASSETS[0])).unwrap();
        assert!(
            adopt_republished_index(&ctx, "plain", &got)
                .await
                .unwrap()
                .is_none()
        );
        let back = installed(&ctx.layout, "plain").unwrap().unwrap();
        assert_eq!(back.version.asset_index.sha1, got.version.asset_index.sha1);
        // A flipped object counts the same.
        let asset = asset_path(&ctx.layout, ASSETS[1]);
        let mut b = std::fs::read(&asset).unwrap();
        b[0] ^= 1;
        std::fs::write(&asset, b).unwrap();
        assert!(
            adopt_republished_index(&ctx, "plain", &got)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn tampered_index_is_refused() {
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, got) = installed_plain(&server, dir.path()).await;
        let old = ctx.layout.assets().join("indexes/30.json");
        let index = republish_index(&ctx, &got, &republished(&old));
        // The file on disk matches neither this game's hash nor the other game's.
        let mut body = std::fs::read(&index).unwrap();
        body.extend_from_slice(b" ");
        std::fs::write(&index, body).unwrap();
        assert!(
            adopt_republished_index(&ctx, "plain", &got)
                .await
                .unwrap()
                .is_none()
        );
        // With no other game holding a different hash there is nothing to adopt either.
        remove(&ctx.layout, "other").unwrap();
        assert!(
            adopt_republished_index(&ctx, "plain", &got)
                .await
                .unwrap()
                .is_none()
        );
        let back = installed(&ctx.layout, "plain").unwrap().unwrap();
        assert_eq!(back.version.asset_index.sha1, got.version.asset_index.sha1);
    }

    #[tokio::test]
    async fn verify_full_finds_flipped_byte() {
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, got) = installed_plain(&server, dir.path()).await;
        let layout = &ctx.layout;
        let flip = |p: &Path| {
            let mut b = std::fs::read(p).unwrap();
            b[0] ^= 0x01;
            std::fs::write(p, b).unwrap();
        };
        let lib = layout.libraries().join(VANILLA_LIB);
        let asset = asset_path(layout, ASSETS[1]);
        let index = layout.assets().join("indexes/30.json");
        for p in [&lib, &asset] {
            flip(p);
        }
        assert!(verify(layout, &got, Verify::Size).unwrap().is_empty());
        let mut broken = verify(layout, &got, Verify::Full).unwrap();
        broken.sort();
        let mut want = vec![lib, asset];
        want.sort();
        assert_eq!(broken, want);
        flip(&index);
        assert!(verify(layout, &got, Verify::Full).unwrap().contains(&index));
    }

    #[tokio::test]
    async fn verify_refuses_paths_outside_the_data_folder() {
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, got) = installed_plain(&server, dir.path()).await;
        let mut bad = got.clone();
        bad.version.libraries[0].rel_path = "../../etc/passwd".into();
        assert!(verify(&ctx.layout, &bad, Verify::Size).is_err());
        let mut bad = got.clone();
        bad.version.client.rel_path = "/etc/passwd".into();
        assert!(verify(&ctx.layout, &bad, Verify::Size).is_err());
        let mut bad = got;
        bad.version.asset_index.id = "../x".into();
        assert!(verify(&ctx.layout, &bad, Verify::Size).is_err());
    }

    #[tokio::test]
    async fn repair_restores_a_flipped_byte() {
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, _) = installed_plain(&server, dir.path()).await;
        let _lock = ctx.layout.lock().unwrap();
        let lib = ctx.layout.libraries().join(VANILLA_LIB);
        let mut b = std::fs::read(&lib).unwrap();
        b[0] ^= 0x01;
        std::fs::write(&lib, b).unwrap();
        let got = repair(&ctx, "plain", |_| {}).await.unwrap();
        assert_eq!(std::fs::read(&lib).unwrap(), lib_body(VANILLA_LIB));
        assert!(verify(&ctx.layout, &got, Verify::Full).unwrap().is_empty());
    }

    fn requests_for(reqs: &[wiremock::Request], p: &str) -> usize {
        reqs.iter().filter(|r| r.url.path() == p).count()
    }

    #[tokio::test]
    async fn prepare_reinstalls_broken_file() {
        use crate::{auth::Session, host::HostInfo, launch::prepare};
        use std::time::{Duration, SystemTime};
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, _) = installed_plain(&server, dir.path()).await;
        let _lock = ctx.layout.lock().unwrap();
        let lib = ctx.layout.libraries().join(VANILLA_LIB);
        let body = std::fs::read(&lib).unwrap();
        std::fs::write(&lib, &body[..3]).unwrap();
        let before = server.received_requests().await.unwrap();
        let host = HostInfo {
            gaming_mode: false,
            gamemoderun: None,
            mangohud: None,
            gamescope: None,
            is_steam_deck: false,
            total_ram_mb: 16_384,
        };
        let s = Session::for_tests(
            "Steve",
            "u",
            "tok",
            SystemTime::now() + Duration::from_secs(3600),
        );
        let p = prepare(&ctx, "plain", &s, &host, |_| {}).await.unwrap();
        let after = server.received_requests().await.unwrap();
        let libp = format!("/libs/{VANILLA_LIB}");
        assert_eq!(
            requests_for(&after, &libp),
            requests_for(&before, &libp) + 1
        );
        assert_eq!(std::fs::read(&lib).unwrap(), lib_body(VANILLA_LIB));
        assert_eq!(
            p.cwd,
            ctx.layout.instance("plain").unwrap().join(".minecraft")
        );
        assert!(p.cwd.is_dir());
        assert!(
            ctx.layout
                .instance("plain")
                .unwrap()
                .join("natives")
                .is_dir()
        );
    }

    /// A marker whose paths `verify` refuses (bad server data, unsafe path) is treated as a
    /// broken install: `prepare` reinstalls and plays.
    #[tokio::test]
    async fn prepare_reinstalls_when_verify_refuses_the_marker() {
        use crate::{auth::Session, host::HostInfo, launch::prepare};
        use std::time::{Duration, SystemTime};
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, got) = installed_plain(&server, dir.path()).await;
        let _lock = ctx.layout.lock().unwrap();
        let marker = ctx.layout.instance("plain").unwrap().join(MARKER_FILE);
        let host = HostInfo {
            gaming_mode: false,
            gamemoderun: None,
            mangohud: None,
            gamescope: None,
            is_steam_deck: false,
            total_ram_mb: 16_384,
        };
        let s = Session::for_tests(
            "Steve",
            "u",
            "tok",
            SystemTime::now() + Duration::from_secs(3600),
        );
        for case in ["path", "index"] {
            let mut bad = got.clone();
            if case == "path" {
                bad.version.libraries[0].rel_path = "../../etc/passwd".into();
            } else {
                // An index that verifies by hash but lists an object hash that is not hex.
                let body = br#"{"objects":{"a":{"hash":"zz","size":1}}}"#;
                let index = ctx.layout.assets().join("indexes/30.json");
                std::fs::write(&index, body).unwrap();
                bad.version.asset_index.sha1 = sha1_hex(body);
                bad.version.asset_index.size = body.len() as u64;
            }
            assert!(installed(&ctx.layout, "plain").unwrap().is_some());
            std::fs::write(&marker, serde_json::to_vec(&bad).unwrap()).unwrap();
            let e = verify(&ctx.layout, &bad, Verify::Size).unwrap_err();
            assert_eq!(e.kind(), crate::ErrorKind::BadServerData, "{case}: {e:?}");
            let p = prepare(&ctx, "plain", &s, &host, |_| {}).await.unwrap();
            assert!(p.cwd.is_dir(), "{case}");
            let back = installed(&ctx.layout, "plain").unwrap().unwrap();
            assert_eq!(back.version.libraries, got.version.libraries, "{case}");
            assert!(verify(&ctx.layout, &back, Verify::Full).unwrap().is_empty());
        }
    }

    #[cfg(unix)]
    /// Other verify errors (here a folder the user cannot read) stay errors.
    #[tokio::test]
    async fn prepare_keeps_local_verify_errors() {
        use crate::os::fs::PermissionsExt;
        use crate::{auth::Session, host::HostInfo, launch::prepare};
        use std::time::{Duration, SystemTime};
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, _) = installed_plain(&server, dir.path()).await;
        let host = HostInfo {
            gaming_mode: false,
            gamemoderun: None,
            mangohud: None,
            gamescope: None,
            is_steam_deck: false,
            total_ram_mb: 16_384,
        };
        let s = Session::for_tests(
            "Steve",
            "u",
            "tok",
            SystemTime::now() + Duration::from_secs(3600),
        );
        if !crate::testing::permissions_enforced() {
            return;
        }
        let libs = ctx.layout.libraries();
        std::fs::set_permissions(&libs, std::fs::Permissions::from_mode(0o000)).unwrap();
        let before = game_requests(&server).await;
        let r = prepare(&ctx, "plain", &s, &host, |_| {}).await;
        std::fs::set_permissions(&libs, std::fs::Permissions::from_mode(0o755)).unwrap();
        let e = r.unwrap_err();
        assert!(matches!(e, Error::Io { .. }), "{e:?}");
        assert_eq!(game_requests(&server).await, before);
    }

    /// Serves a newer runtime (another manifest, so another sha1); `bad_java` serves its
    /// `bin/java` corrupt.
    async fn serve_runtime_v2(server: &MockServer, component: &str, bad_java: bool) -> String {
        let uri = server.uri();
        let java: &[u8] = b"#!/bin/sh\necho java 2\n";
        let rt = json!({"files": {
            "bin": {"type": "directory"},
            "lib": {"type": "directory"},
            crate::java::JAVA_BIN: {"type": "file", "executable": true, "downloads": {"raw": {
                "url": format!("{uri}/java2"), "sha1": sha1_hex(java), "size": java.len()}}}
        }})
        .to_string();
        let all = json!({(if cfg!(windows) { "windows-x64" } else { "linux" }): {component: [{"manifest": {
            "url": format!("{uri}/runtime2.json"), "sha1": sha1_hex(rt.as_bytes()), "size": rt.len()
        }}]}})
        .to_string();
        get(
            server,
            &format!("/{}", crate::java::ALL_JSON),
            all.into_bytes(),
        )
        .await;
        get(server, "/runtime2.json", rt.clone().into_bytes()).await;
        let served = if bad_java {
            b"#!/bin/sh\necho jav4 2\n".to_vec()
        } else {
            java.to_vec()
        };
        get(server, "/java2", served).await;
        sha1_hex(rt.as_bytes())
    }

    #[tokio::test]
    async fn update_java_repoints_marker() {
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, got) = installed_plain(&server, dir.path()).await;
        let _lock = ctx.layout.lock().unwrap();
        let component = got.version.java.component.clone();

        // No install: nothing to update, no request.
        create(&ctx.layout, &InstanceConfig::new("fresh", "26.3")).unwrap();
        server.reset().await;
        assert!(!update_java(&ctx, "fresh", |_| {}).await.unwrap());
        assert!(server.received_requests().await.unwrap().is_empty());

        let sha2 = serve_runtime_v2(&server, &component, false).await;
        assert!(update_java(&ctx, "plain", |_| {}).await.unwrap());
        let back = installed(&ctx.layout, "plain").unwrap().unwrap();
        assert_eq!(
            back.java,
            format!("{component}/{sha2}/{}", crate::java::JAVA_BIN)
        );
        assert_ne!(back.java, got.java);
        assert_eq!(back.version.id, got.version.id);

        // Already current: one index request and nothing else.
        server.reset().await;
        serve_runtime_v2(&server, &component, false).await;
        assert!(!update_java(&ctx, "plain", |_| {}).await.unwrap());
        let reqs = server.received_requests().await.unwrap();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].url.path(), format!("/{}", crate::java::ALL_JSON));
    }

    /// F7, the core half: a failed update leaves the install as it was.
    #[tokio::test]
    async fn java_update_failure_keeps_marker() {
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, got) = installed_plain(&server, dir.path()).await;
        let _lock = ctx.layout.lock().unwrap();
        let marker = ctx.layout.instance("plain").unwrap().join(MARKER_FILE);
        let before = std::fs::read(&marker).unwrap();
        server.reset().await;
        serve_runtime_v2(&server, &got.version.java.component, true).await;
        let err = update_java(&ctx, "plain", |_| {}).await.unwrap_err();
        assert!(matches!(err, Error::HashMismatch { .. }), "{err:?}");
        assert_eq!(std::fs::read(&marker).unwrap(), before);
        assert!(installed(&ctx.layout, "plain").unwrap().is_some());
    }

    #[tokio::test]
    async fn library_without_any_checksum_fails() {
        let server = MockServer::start().await;
        serve(
            &server,
            Faults {
                no_sidecar: true,
                ..Faults::default()
            },
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&server, dir.path());
        create(&ctx.layout, &fabric_cfg()).unwrap();
        let err = install(&ctx, "fab", |_| {}).await.unwrap_err();
        assert!(err.to_string().contains("checksum"), "{err}");
        assert!(
            !ctx.layout
                .libraries()
                .join("net/fabricmc/fabric-loader/0.20.1/fabric-loader-0.20.1.jar")
                .exists()
        );
        assert!(installed(&ctx.layout, "fab").unwrap().is_none());
    }

    #[tokio::test]
    async fn server_urls_off_the_host_list_are_refused() {
        for which in ["version", "index", "library", "fabric"] {
            let server = MockServer::start().await;
            serve(
                &server,
                Faults {
                    foreign: Some(which),
                    ..Faults::default()
                },
            )
            .await;
            let dir = tempfile::tempdir().unwrap();
            let ctx = ctx(&server, dir.path());
            create(&ctx.layout, &fabric_cfg()).unwrap();
            let err = install(&ctx, "fab", |_| {}).await.unwrap_err();
            assert!(matches!(err, Error::BadData(_)), "{which}: {err:?}");
            assert!(err.to_string().contains("127.0.0.1:1/"), "{which}: {err}");
            assert!(installed(&ctx.layout, "fab").unwrap().is_none());
        }
    }

    #[test]
    fn sidecar_parsing() {
        let h1 = "a".repeat(40);
        assert_eq!(parse_sidecar(&format!("{h1}\n"), 40), Some(h1.clone()));
        assert_eq!(
            parse_sidecar(&format!("  {}  file.jar\n", h1.to_uppercase()), 40),
            Some(h1.clone())
        );
        assert_eq!(parse_sidecar(&h1, 64), None);
        assert_eq!(parse_sidecar(&"g".repeat(40), 40), None);
        assert_eq!(parse_sidecar("", 40), None);
        assert_eq!(parse_sidecar("<html>not found</html>", 40), None);
    }

    #[test]
    fn instance_save_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        create(&layout, &InstanceConfig::new("main", "26.3")).unwrap();
        let mut cfg = load(&layout, "main").unwrap();
        cfg.fabric_loader = Some("0.20.1".into());
        cfg.java_heap_mb = Some(4096);
        cfg.gamemode = GameModePref::Off;
        cfg.gamescope.enabled = true;
        cfg.gamescope.upscale = Some("fsr".into());
        save(&layout, &cfg).unwrap();
        assert_eq!(load(&layout, "main").unwrap(), cfg);
        // No temp file left next to it.
        let names: Vec<_> = std::fs::read_dir(layout.instance("main").unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from(CONFIG_FILE)]);
    }

    #[test]
    fn save_rejects_invalid_and_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        create(&layout, &InstanceConfig::new("main", "26.3")).unwrap();
        let path = layout.instance("main").unwrap().join(CONFIG_FILE);
        let before = std::fs::read(&path).unwrap();

        let bad_heap = InstanceConfig {
            java_heap_mb: Some(100),
            ..InstanceConfig::new("main", "26.3")
        };
        assert!(matches!(save(&layout, &bad_heap), Err(Error::Config(_))));
        let not_concrete = InstanceConfig::new("main", "latest");
        assert!(matches!(
            save(&layout, &not_concrete),
            Err(Error::Config(_))
        ));
        assert_eq!(std::fs::read(&path).unwrap(), before);

        assert!(save(&layout, &InstanceConfig::new("other", "26.3")).is_err());
        assert!(!layout.instances().join("other").exists());
        assert!(save(&layout, &InstanceConfig::new("../x", "26.3")).is_err());
    }

    async fn loader_requests(server: &MockServer) -> usize {
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.path().starts_with("/v2/versions/loader"))
            .count()
    }

    /// The shipped scope: `latest` on a version before 1.14 without a released module is vanilla, no loader request
    /// (the CLI's `instance new` default, as the app's new game); every module on (the rig, the dev build) it is
    /// Ornithe's as before, asked of Ornithe's meta.
    #[test]
    fn latest_before_1_14_is_vanilla_unless_its_module_is_released() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let server = rt.block_on(MockServer::start());
        rt.block_on(serve_versions(&server));
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&server, dir.path());
        // 1.8.9: the one pre-1.14 id in the fixture manifest.
        let got = crate::modules::scoped(false, || {
            rt.block_on(resolve_versions(&ctx, "1.8.9", "latest"))
        });
        assert_eq!(got.unwrap(), ("1.8.9".to_string(), None));
        let asked = rt.block_on(server.received_requests()).unwrap_or_default();
        assert!(
            asked
                .iter()
                .all(|r| !r.url.path().contains("/versions/loader/")),
            "no loader list asked for"
        );
        // Every module on: a version our jars list goes to Ornithe's meta (not served here: an error, not vanilla).
        if crate::pad::has_module("1.8.9") {
            assert!(
                rt.block_on(resolve_versions(&ctx, "1.8.9", "latest"))
                    .is_err()
            );
        }
    }

    #[tokio::test]
    async fn resolve_latest_and_none() {
        let server = MockServer::start().await;
        serve_versions(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&server, dir.path());

        assert_eq!(
            resolve_versions(&ctx, "latest", "latest").await.unwrap(),
            ("26.3".to_string(), Some("0.20.1".to_string()))
        );
        assert_eq!(
            resolve_versions(&ctx, "26.3", "0.20.0").await.unwrap(),
            ("26.3".to_string(), Some("0.20.0".to_string()))
        );
        let before = loader_requests(&server).await;
        assert_eq!(
            resolve_versions(&ctx, "latest", "none").await.unwrap(),
            ("26.3".to_string(), None)
        );
        assert_eq!(
            loader_requests(&server).await,
            before,
            "none asks for no loaders"
        );

        let err = resolve_versions(&ctx, "9.9.9", "none").await.unwrap_err();
        assert!(
            matches!(&err, Error::Config(m) if m.contains("not in Mojang's version list")),
            "{err}"
        );
        let err = resolve_versions(&ctx, "26.3", "0.0.1").await.unwrap_err();
        assert!(
            matches!(&err, Error::Config(m) if m.contains("not offered")),
            "{err}"
        );
    }

    #[tokio::test]
    async fn ensure_default_creates_main_once() {
        let server = MockServer::start().await;
        serve_versions(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&server, dir.path());

        let made = ensure_default(&ctx).await.unwrap().unwrap();
        assert_eq!(made.name, DEFAULT_INSTANCE);
        assert_eq!(made.minecraft, "26.3");
        assert_eq!(made.fabric_loader.as_deref(), Some("0.20.1"));
        assert_eq!(load(&ctx.layout, DEFAULT_INSTANCE).unwrap(), made);

        // Once it exists: its own config, no network at all.
        let mut tuned = made.clone();
        tuned.java_heap_mb = Some(2048);
        save(&ctx.layout, &tuned).unwrap();
        let seen = server.received_requests().await.unwrap().len();
        assert_eq!(ensure_default(&ctx).await.unwrap(), Some(tuned));
        assert_eq!(server.received_requests().await.unwrap().len(), seen);
    }

    /// A `main` folder that lost its `instance.toml` (a crash between the two steps of an
    /// old create, a file deleted by hand) is given a new one; what is in the folder stays.
    #[tokio::test]
    async fn ensure_default_recovers_a_folder_without_its_config() {
        let server = MockServer::start().await;
        serve_versions(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&server, dir.path());
        let folder = ctx.layout.instance(DEFAULT_INSTANCE).unwrap();
        fs::create_dir_all(folder.join("saves/world")).unwrap();
        fs::write(folder.join("saves/world/level.dat"), b"kept").unwrap();
        assert!(list(&ctx.layout).unwrap().is_empty());

        let made = ensure_default(&ctx).await.unwrap().unwrap();
        assert_eq!(made.minecraft, "26.3");
        assert_eq!(made.fabric_loader.as_deref(), Some("0.20.1"));
        assert_eq!(load(&ctx.layout, DEFAULT_INSTANCE).unwrap(), made);
        assert_eq!(list(&ctx.layout).unwrap(), [DEFAULT_INSTANCE]);
        assert_eq!(
            fs::read(folder.join("saves/world/level.dat")).unwrap(),
            b"kept"
        );
        // No temporary file is left beside the config.
        let mut names: Vec<String> = fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, [CONFIG_FILE, "saves"]);

        // Something that is not a folder under that name is not ours to replace.
        let other = tempfile::tempdir().unwrap();
        let ctx = self::ctx(&server, other.path());
        fs::create_dir_all(ctx.layout.instances()).unwrap();
        let path = ctx.layout.instance(DEFAULT_INSTANCE).unwrap();
        fs::write(&path, b"a file").unwrap();
        assert!(ensure_default(&ctx).await.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"a file");
    }

    #[tokio::test]
    async fn ensure_default_offline_fails_and_creates_nothing() {
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&server, dir.path());
        assert!(ensure_default(&ctx).await.is_err());
        assert!(list(&ctx.layout).unwrap().is_empty());
    }
}
