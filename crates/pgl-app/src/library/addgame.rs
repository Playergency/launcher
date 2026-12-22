//! „Dodaj grę” (Biblioteka → Moje gry): Modrinth's modpacks as new games, Import from a file or another launcher,
//! a game's `.mrpack` export, and a Modrinth pack's update (`pgl_core::modrinth::mrpack`, `pgl_core::import`).
//! Our ready packs stay the default on Home; this is the rest.
//!
//! A pack or an import becomes a game of the player's own (its name as `title`, Fabric's newest stable loader
//! for its Minecraft so our gamepad mod fits where it can), made with the player's options
//! and servers like „Stwórz własną paczkę”, then filled. Half made is not made: a failure removes the game.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use pgl_core::import::{self, Found};
use pgl_core::modrinth::api::PACK_LOADERS;
use pgl_core::modrinth::mrpack::{self, Installed, PackLoader};
use pgl_core::modrinth::{Modrinth, Target, VersionType};
use pgl_core::{ClientOpts, Endpoints, Layout, instance};

use super::instances::{GameDirs, InstanceStore};
use super::{LangCell, Loader, ModProgress, Outcome, Text, VersionCatalog, packupd};
use crate::i18n::Lang;

/// Hits per search page.
pub const PAGE: u32 = 20;
/// Versions listed on a pack's page (newest first).
pub const VERSIONS_SHOWN: usize = 30;
/// The gallery picture as shown: 16:9.
pub const PICTURE_W: u32 = 384;
pub const PICTURE_H: u32 = 216;
/// The largest gallery picture read.
const PICTURE_MAX: u64 = 2 << 20;
/// The description shown on a pack's page, at most (characters).
const ABOUT_MAX: usize = 420;

/// Where „Dodaj grę” looks for modpacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum PackSource {
    #[default]
    Modrinth,
    /// Only in builds that carry CurseForge's key ([`GameSource::has_curseforge`]).
    CurseForge,
    AtLauncher,
}

/// A file of a pack the player downloads himself (`super::packsrc`): its page, and whether it is in Downloads yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualInfo {
    pub name: String,
    pub file_name: String,
    /// The page to download it from (opened on a desktop, a QR code in gaming mode).
    pub page: String,
    pub found: bool,
}

/// One modpack found on Modrinth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackHit {
    pub id: String,
    pub title: String,
    pub author: String,
    pub description: String,
    /// `None` where the source publishes no count (ATLauncher): the row then shows none, never a 0.
    pub downloads: Option<u64>,
    pub icon: Option<String>,
    /// It has versions on a loader the launcher installs packs for (Fabric, Quilt, NeoForge, Forge).
    pub installable: bool,
    /// The other loaders it names (`LiteLoader`), for the „nieobsługiwana” line.
    pub others: Vec<String>,
    /// The newest game version it has a version for.
    pub newest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PackHits {
    pub hits: Vec<PackHit>,
    pub total: u32,
}

/// One version of a modpack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackVersion {
    pub id: String,
    /// Its number (`3.4`).
    pub number: String,
    pub minecraft: Vec<String>,
    /// A loader the launcher installs packs for (Fabric, NeoForge, Forge) is among its loaders.
    pub installable: bool,
    pub loaders: Vec<String>,
    /// `YYYY-MM-DD`.
    pub date: String,
    pub beta: bool,
}

/// A modpack's page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackPage {
    pub id: String,
    pub title: String,
    /// Its short description and the start of the long one, as plain text.
    pub about: String,
    pub icon: Option<String>,
    pub picture: Option<String>,
    /// Its authors (credited on its page).
    pub author: Option<String>,
    /// Its page on its source (credited and linked on its page).
    pub link: Option<String>,
    pub source: PackSource,
    pub versions: Vec<PackVersion>,
}

/// A decoded gallery picture, [`PICTURE_W`]×[`PICTURE_H`] BGRA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

/// Something Import can take: a file the player picked, or a Prism/MultiMC instance found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportInfo {
    pub path: PathBuf,
    /// What it is („Paczka Modrinth (.mrpack)”, „Instancja Prism Launcher”…).
    pub what: Text,
    pub name: String,
    pub minecraft: Option<String>,
    /// „Fabric 0.20.1”, „bez modów”…
    pub loader: Text,
    /// Why it cannot be imported (another loader), when it cannot.
    pub refused: Option<Text>,
    /// One line of information the confirmation adds (never a refusal): an instance whose own patches replace part
    /// of the game ([`CHANGES_GAME`]).
    pub note: Option<Text>,
}

/// What Import says before it imports an instance whose patches take a library from JitPack or start another main
/// class (`pgl_core::mmc::Changes`), Polish and English.
pub const CHANGES_GAME: (&str, &str) = (
    "Ta instancja podmienia część gry kodem swojego autora.",
    "This instance replaces part of the game with its author's code.",
);

/// A newer version of a game's pack (Modrinth, CurseForge or ATLauncher): the newest release for the game's loader
/// on its Minecraft or a newer one ([`super::packupd`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackUpdate {
    pub instance: String,
    pub version: PackVersion,
    /// The newer Minecraft the update moves the game to (`None`: the game stays on its own).
    pub minecraft: Option<String>,
    /// With a move: the pack's update on the game's own Minecraft, when there is one (the question's other way).
    pub stay: Option<PackVersion>,
}

/// The service behind „Dodaj grę”. Every call but `found` may take long (the network, a zip): the shell serves
/// them off the UI thread.
pub trait GameSource: Send + Sync {
    fn search(
        &self,
        source: PackSource,
        query: &str,
        minecraft: Option<&str>,
        all_loaders: bool,
        offset: u32,
    ) -> Result<PackHits, String>;
    fn page(&self, id: &str) -> Result<PackPage, String>;
    fn picture(&self, url: &str) -> Option<Picture>;
    /// Prism Launcher and MultiMC instances in their usual folders.
    fn found(&self) -> Vec<ImportInfo>;
    fn detect(&self, path: &Path) -> Result<ImportInfo, String>;
    /// Newer versions of the games' Modrinth packs (every game installed from Modrinth).
    fn updates(&self) -> Result<Vec<PackUpdate>, String>;
    /// Version `version` of pack `project` as a new game: its id when made.
    fn install(
        &self,
        project: &str,
        version: &str,
        progress: &dyn Fn(ModProgress),
    ) -> (Option<String>, Outcome);
    fn update(&self, instance: &str, version: &str, progress: &dyn Fn(ModProgress)) -> Outcome;
    /// [`GameSource::update`] for a version on a newer Minecraft than the game's, after the player was told: the
    /// worlds are copied first ([`super::worlds::copy_worlds`]; no copy, no update), then the game moves to the
    /// pack's Minecraft and loader with its content.
    fn update_moving(
        &self,
        instance: &str,
        version: &str,
        progress: &dyn Fn(ModProgress),
    ) -> Outcome {
        self.update(instance, version, progress)
    }
    fn import(&self, path: &Path, progress: &dyn Fn(ModProgress)) -> (Option<String>, Outcome);
    /// Game `instance` as a `.mrpack` in the Downloads folder: `Outcome::Saved(path)`.
    fn export(&self, instance: &str, worlds: bool) -> Outcome;
    /// Modrinth modpack `project`'s own icon as a game's icon: its `icon_url` from Modrinth's file
    /// host, cropped and scaled as an upload is (`instances::logo_from_bytes`). `None`: no icon, not reachable, or a
    /// picture that does not decode (the game keeps the default one).
    fn modpack_icon(&self, _project: &str) -> Option<super::instances::ModrinthIcon> {
        None
    }
    /// What version `version` of Modrinth modpack `project` puts in a game's mods, shader and resource packs, read from
    /// its `.mrpack` before the install: the file is kept for the install, never downloaded twice.
    fn contents(&self, _project: &str, _version: &str) -> Result<Vec<super::PackItem>, String> {
        Ok(Vec::new())
    }
    /// Every game's kept Modrinth icon compared with its project's once it is old enough
    /// ([`super::upstream::ICON_RECHECK`]), in the background; `true` when a game now shows a different picture.
    fn refresh_icons(&self) -> bool {
        false
    }
    /// Game `instance` is about to be removed: what is cached for its Modrinth pack goes with it.
    fn forget(&self, _instance: &str) {}
    /// Whether CurseForge is offered (a build with its key).
    fn has_curseforge(&self) -> bool {
        false
    }
    /// The files of pack `project` version `version` the player downloads, and whether each is in Downloads.
    fn manual(&self, _project: &str, _version: &str) -> Result<Vec<ManualInfo>, String> {
        Ok(Vec::new())
    }
    /// An icon from another source's picture host (a CurseForge logo; Modrinth's are Mody's).
    fn icon(&self, _url: &str) -> Option<super::Icon> {
        None
    }
}

pub(super) fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The Modrinth-side loaders we name for a hit on none the launcher installs packs for (`PACK_LOADERS` are not
/// named: Quilt's packs install).
fn other_loaders(categories: &[String]) -> Vec<String> {
    [
        ("liteloader", "LiteLoader"),
        ("rift", "Rift"),
        ("legacy-fabric", "Legacy Fabric"),
        ("babric", "Babric"),
        ("ornithe", "Ornithe"),
    ]
    .iter()
    .filter(|(k, _)| categories.iter().any(|c| c == k))
    .map(|(_, n)| (*n).to_string())
    .collect()
}

/// Markdown and HTML to plain text, enough for a short description: headings, emphasis, links (their text),
/// images, tables and tags go; whitespace is folded.
pub fn plain_text(md: &str) -> String {
    let mut out = String::new();
    for line in md.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('|') || l.starts_with("![") || l.starts_with("<img") {
            out.push(' ');
            continue;
        }
        let l = l.trim_start_matches(['#', '>', '-', '*', ' ']);
        let mut s = String::new();
        let mut chars = l.chars().peekable();
        let mut in_tag = false;
        while let Some(c) = chars.next() {
            match c {
                '<' => in_tag = true,
                '>' if in_tag => in_tag = false,
                _ if in_tag => {}
                '*' | '_' | '`' => {}
                '!' if chars.peek() == Some(&'[') => {}
                '[' => {}
                ']' if chars.peek() == Some(&'(') => {
                    // A link's address is skipped.
                    for d in chars.by_ref() {
                        if d == ')' {
                            break;
                        }
                    }
                }
                _ => s.push(c),
            }
        }
        out.push_str(&s);
        out.push(' ');
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` cut at a word to at most `max` characters, with an ellipsis when cut.
pub fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max).collect();
    let at = cut.rfind(' ').unwrap_or(cut.len());
    format!("{}…", cut[..at].trim_end_matches([',', '.', ';', ':', ' ']))
}

fn version_of(v: &pgl_core::modrinth::Version) -> PackVersion {
    PackVersion {
        id: v.id.clone(),
        number: v.version_number.clone(),
        minecraft: v.game_versions.clone(),
        installable: (v.loaders.iter()).any(|l| PACK_LOADERS.contains(&l.as_str())),
        loaders: v.loaders.clone(),
        date: v.date_published.chars().take(10).collect(),
        beta: v.version_type != VersionType::Release,
    }
}

/// What a found thing is called, by kind.
/// What Import shows of an instance with patches and jar mods (`pgl_core::mmc`): its own name, its Minecraft, how many
/// jar mods; BTA's updater refused with the way to the instance that runs.
fn custom_info(
    path: &Path,
    name: &str,
    minecraft: Option<String>,
    c: &pgl_core::mmc::Custom,
) -> ImportInfo {
    let refused = c.refused.as_ref().map(|r| match r {
        pgl_core::mmc::Refused::Updater => Text::new(
            "To instalator BTA, który zapisuje do folderów Prism Launchera. Pobierz instancję MultiMC BTA \
             (bta.v….mmc.zip z\u{a0}betterthanadventure.net) i\u{a0}zaimportuj ją.",
            "This is BTA's updater, which writes into Prism Launcher's folders. Download BTA's MultiMC instance \
             (bta.v….mmc.zip from betterthanadventure.net) and import that.",
        ),
        pgl_core::mmc::Refused::Other(why) => Text::new(
            format!("Tej instancji nie da się uruchomić: {why}"),
            format!("This instance cannot run here: {why}"),
        ),
    });
    ImportInfo {
        path: path.to_path_buf(),
        what: Text::new(
            "Instancja MultiMC / Prism z\u{a0}modami w\u{a0}pliku gry",
            "MultiMC / Prism instance with jar mods",
        ),
        name: name.to_string(),
        minecraft,
        // The list row says „nieobsługiwana: <this>” of a refused one: the updater is named as what it is.
        loader: match c.refused {
            Some(pgl_core::mmc::Refused::Updater) => Text::new("instalator BTA", "BTA's updater"),
            _ => Text::new(
                format!("mody w\u{a0}pliku gry ({})", c.jarmods),
                format!("jar mods ({})", c.jarmods),
            ),
        },
        refused,
        note: (c.changes.any() && c.refused.is_none())
            .then(|| Text::new(CHANGES_GAME.0, CHANGES_GAME.1)),
    }
}

/// „plik „<name>” ma niedozwoloną nazwę”: an archive refused whole over one file name, after what was refused and a
/// colon (`RealGames::unsafe_name_text`); `name` as pgl-core made it safe to show.
pub fn unsafe_name_said(lang: Lang, name: &str) -> String {
    match lang {
        Lang::Pl => format!("plik „{name}” ma niedozwoloną nazwę"),
        Lang::En => format!("the file “{name}” has a name the launcher does not allow"),
    }
}

/// A build without CurseForge (the release switch off): what Import and
/// the pack screens say of CurseForge, Polish and English.
pub(super) const CF_SOON: (&str, &str) = (
    "Paczki z CurseForge będą dostępne wkrótce.",
    "CurseForge packs are coming soon.",
);

fn info_of(f: &Found) -> ImportInfo {
    let what = match f.kind {
        import::Kind::Mrpack => Text::new("Paczka Modrinth (.mrpack)", "Modrinth pack (.mrpack)"),
        import::Kind::CurseForge => Text::new("Paczka CurseForge (.zip)", "CurseForge pack (.zip)"),
        import::Kind::Zip { .. } => Text::new("Archiwum zip z grą", "Zip of a game folder"),
        import::Kind::Prism => {
            let multimc = f
                .path
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains("multimc");
            match multimc {
                true => Text::new("Instancja MultiMC", "MultiMC instance"),
                false => Text::new("Instancja Prism Launcher", "Prism Launcher instance"),
            }
        }
        import::Kind::Vanilla => Text::new(
            "Folder .minecraft (światy, paczki zasobów, ustawienia)",
            ".minecraft folder (worlds, resource packs, options)",
        ),
    };
    if let Some(c) = &f.custom {
        return custom_info(&f.path, &f.name, f.minecraft.clone(), c);
    }
    let (loader, refused) = match &f.loader {
        import::Loader::Fabric(v) => (
            Text::new(format!("Fabric {v}"), format!("Fabric {v}")),
            None,
        ),
        import::Loader::NeoForge(v) => (
            Text::new(format!("NeoForge {v}"), format!("NeoForge {v}")),
            None,
        ),
        import::Loader::Forge(v) => (Text::new(format!("Forge {v}"), format!("Forge {v}")), None),
        import::Loader::Vanilla => (Text::new("bez modów", "no mods"), None),
        import::Loader::Unknown if f.has_mods => (Text::new("Fabric", "Fabric"), None),
        import::Loader::Unknown => (Text::new("bez modów", "no mods"), None),
        import::Loader::Other(o) => (
            Text::new(o.clone(), o.clone()),
            Some(Text::new(
                format!("Gier na\u{a0}{o} launcher nie importuje."),
                format!("The launcher does not import games on {o}."),
            )),
        ),
    };
    ImportInfo {
        path: f.path.clone(),
        what,
        name: f.name.clone(),
        minecraft: f.minecraft.clone(),
        loader,
        refused,
        note: None,
    }
}

/// The real service: Modrinth's API, the game folders, the instances and the versions catalogue.
pub struct RealGames {
    pub(super) dirs: GameDirs,
    pub(super) layout: Layout,
    pub(super) api: Modrinth,
    pub(super) rt: tokio::runtime::Runtime,
    pub(super) lang: Arc<LangCell>,
    pub(super) instances: Arc<dyn InstanceStore>,
    pub(super) versions: Arc<dyn VersionCatalog>,
    pub(super) home: Option<PathBuf>,
    /// Where exports go: the Downloads folder, else the data folder's `exports/`.
    pub(super) out_dir: PathBuf,
    /// The packs' version lists, by project, with when each was read (a page, its preview, the install and the
    /// updates share one read for [`super::upstream::VERSIONS_TTL`]).
    versions_cache: Mutex<HashMap<String, (u64, Vec<pgl_core::modrinth::Version>)>>,
    /// The `.mrpack` files kept between a preview and its install.
    cache: super::upstream::MrpackCache,
    pub(super) clock: super::upstream::Clock,
    /// How many bytes a folder's disk still takes (the world copy before a pack's move asks first).
    pub(super) free: FreeProbe,
    /// The last answer to [`GameSource::updates`] with when it was given and what the games had then
    /// ([`RealGames::packs_now`]): given again for [`UPDATES_FLOOR`] while they have the same.
    last_updates: Mutex<Option<(u64, PacksNow, Vec<PackUpdate>)>>,
    /// CurseForge and ATLauncher (`super::packsrc`).
    pub(super) sources: super::packsrc::Sources,
}

/// How soon the games' pack updates are worked out again (each opening of Biblioteka asks; offline every game's
/// source would be tried each time).
/// Every game with its Minecraft and its pack's record (project, version), read from the disk alone.
type PacksNow = Vec<(String, String, Option<String>, Option<String>)>;
pub const UPDATES_FLOOR: std::time::Duration = std::time::Duration::from_secs(120);

/// The free-space probe: [`pgl_core::os::free_bytes`] (`None`: it cannot be asked).
pub type FreeProbe = Arc<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

impl RealGames {
    pub fn new(
        dirs: GameDirs,
        instances: Arc<dyn InstanceStore>,
        versions: Arc<dyn VersionCatalog>,
        lang: Arc<LangCell>,
        home: Option<&Path>,
    ) -> Result<Self, String> {
        let api = Modrinth::new(&Endpoints::default(), ClientOpts::default())
            .map_err(|e| e.to_string())?;
        Ok(Self::with_api(dirs, instances, versions, lang, home, api)?
            .with_sources(super::packsrc::Sources::official()?))
    }

    /// CurseForge's and ATLauncher's clients (tests: mock servers).
    pub fn with_sources(mut self, sources: super::packsrc::Sources) -> Self {
        super::packsrc::sweep(self.layout.root());
        self.sources = sources;
        self
    }

    /// The same with Modrinth's client given (tests: a mock server).
    pub fn with_api(
        dirs: GameDirs,
        instances: Arc<dyn InstanceStore>,
        versions: Arc<dyn VersionCatalog>,
        lang: Arc<LangCell>,
        home: Option<&Path>,
        api: Modrinth,
    ) -> Result<Self, String> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("pgl-addgame")
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let layout = dirs.layout().clone();
        let out_dir = download_dir(home).unwrap_or_else(|| layout.root().join("exports"));
        Ok(Self {
            dirs,
            api,
            rt,
            lang,
            instances,
            versions,
            home: home.map(Path::to_path_buf),
            out_dir,
            versions_cache: Mutex::new(HashMap::new()),
            cache: super::upstream::MrpackCache::new(layout.root()),
            clock: super::upstream::system_clock(),
            free: Arc::new(pgl_core::os::free_bytes),
            last_updates: Mutex::new(None),
            sources: super::packsrc::Sources::new(
                None,
                pgl_core::atlauncher::AtLauncher::new(&Endpoints::default(), ClientOpts::default())
                    .map_err(|e| e.to_string())?,
            ),
            layout,
        })
    }

    pub(super) fn say(&self, pl: &str, en: &str) -> String {
        match self.lang.get() {
            Lang::Pl => pl.into(),
            Lang::En => en.into(),
        }
    }

    fn net(&self, e: impl std::fmt::Display) -> String {
        format!(
            "{}: {e}",
            self.say("Modrinth: nie udało się", "Modrinth: failed")
        )
    }

    pub(super) fn target(&self, id: &str) -> Result<Target, String> {
        let cfg = instance::load(&self.layout, id).map_err(|e| e.to_string())?;
        let game_dir = self.dirs.game(id)?;
        // Beside the game folder, as Mody's records (`ModrinthMods::target`): the dev build's game folder is not
        // under `instances/`.
        let dir = (game_dir.parent())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| game_dir.clone());
        let mut t = Target::new(dir, cfg.minecraft.clone(), false);
        t.game_dir = game_dir;
        t.set_loader(&self.layout, &cfg);
        Ok(t)
    }

    /// The clock the caches read (tests: a fake one).
    pub fn with_clock(mut self, clock: super::upstream::Clock) -> Self {
        self.clock = clock;
        self
    }

    /// Pack `project`'s versions, newest first: the list read less than [`super::upstream::VERSIONS_TTL`] ago, else
    /// read again (the last good list when Modrinth cannot be reached).
    fn all_versions(&self, project: &str) -> Result<Vec<pgl_core::modrinth::Version>, String> {
        let now = (self.clock)();
        let kept = lock(&self.versions_cache).get(project).cloned();
        if let Some((at, v)) = &kept
            && !super::upstream::stale(*at, now, super::upstream::VERSIONS_TTL)
        {
            return Ok(v.clone());
        }
        let list = match self.rt.block_on(self.api.all_versions(project)) {
            Ok(Some(list)) => list,
            Ok(None) => {
                lock(&self.versions_cache).remove(project);
                return Err(self.say(
                    "Tej paczki nie ma na Modrinth.",
                    "That pack is not on Modrinth.",
                ));
            }
            Err(_) if kept.is_some() => return Ok(kept.map(|(_, v)| v).unwrap_or_default()),
            Err(e) => return Err(self.net(e)),
        };
        let mut cache = lock(&self.versions_cache);
        cache.insert(project.to_string(), (now, list.clone()));
        while cache.len() > super::upstream::VERSIONS_KEPT {
            let oldest = (cache.iter())
                .min_by_key(|(_, (at, _))| *at)
                .map(|(k, _)| k.clone());
            match oldest {
                Some(k) => cache.remove(&k),
                None => break,
            };
        }
        Ok(list)
    }

    /// A new game of the player's own named `title` on `minecraft`, Fabric when `fabric` (its newest stable loader).
    pub(super) fn new_game(
        &self,
        title: &str,
        minecraft: &str,
        fabric: bool,
    ) -> Result<String, String> {
        let loader = if fabric {
            Loader::Fabric
        } else {
            Loader::Vanilla
        };
        let resolved = match self.versions.resolve(minecraft, loader) {
            Ok(f) => f,
            Err(_) if fabric && minecraft == pgl_core::pad::MINECRAFT => {
                Some(pgl_core::pad::LOADER.to_string())
            }
            Err(why) => return Err(why),
        };
        if fabric && resolved.is_none() {
            return Err(self.say(
                &format!("Fabric nie ma wersji dla Minecrafta {minecraft}."),
                &format!("Fabric has no loader for Minecraft {minecraft}."),
            ));
        }
        self.instances
            .create_own(title, minecraft, loader, resolved)
    }

    /// A NeoForge pack's game: NeoForge `neoforge` exactly as the pack names it (Modrinth's pack format), on a version
    /// NeoForge numbers (`pgl_core::neoforge::offered`); the install fetches and checks it as any NeoForge game's.
    pub(super) fn new_neoforge_game(
        &self,
        title: &str,
        minecraft: &str,
        neoforge: &str,
    ) -> Result<String, String> {
        if pgl_core::neoforge::offered(minecraft).is_err() {
            return Err(self.say(
                &format!("NeoForge nie jest dostępny dla Minecrafta {minecraft}."),
                &format!("NeoForge is not offered for Minecraft {minecraft}."),
            ));
        }
        self.instances.create_own(
            title,
            minecraft,
            Loader::NeoForge,
            Some(neoforge.to_string()),
        )
    }

    /// A new game for a modpack on `loader` with the loader version the pack names (`want`: the
    /// pack's own version, as Prism starts it, never the newest; `VersionCatalog::pack_loader`). Our pad goes in only
    /// where that loader meets the jar's own `fabricloader` (`pgl_core::pad::applies`, at the sync after the install).
    pub(super) fn new_pack_game(
        &self,
        title: &str,
        minecraft: &str,
        loader: Loader,
        want: Option<&str>,
    ) -> Result<String, String> {
        let want = match (loader, want) {
            (Loader::Vanilla, _) | (_, None) => return self.new_game(title, minecraft, false),
            (_, Some(w)) => w,
        };
        let id = match loader {
            Loader::NeoForge => self.new_neoforge_game(title, minecraft, want),
            Loader::Forge => self.new_forge_game(title, minecraft, want),
            _ => {
                let v = self.versions.pack_loader(minecraft, loader, want)?;
                self.instances.create_own(title, minecraft, loader, Some(v))
            }
        }?;
        // „Wymagana przez paczkę” on Wersja loadera: the version the game was made with is the pack's.
        if let Ok(cfg) = instance::load(&self.layout, &id)
            && let Some((_, v)) = pgl_core::loaderfit::Loader::of(&cfg)
            && let Err(e) = pgl_core::loaderfit::record_pack_version(&self.layout, &id, v)
        {
            eprintln!("pack loader of {id} not recorded: {e}");
        }
        Ok(id)
    }

    /// Game `instance`'s loader version follows a pack update's (`loader`, `want` as the pack names it): saved when it
    /// differs, installed at the next Play. The loader itself never changes here (another loader is a new game).
    #[cfg(test)]
    pub(super) fn follow_pack_loader(
        &self,
        instance: &str,
        loader: Loader,
        want: &str,
    ) -> Result<(), String> {
        let v = self.pack_loader_of(instance, loader, want)?;
        self.save_pack_loader(instance, loader, &v)
    }

    /// The loader version an update of game `instance` will move to (checked now: a version the loader's list lacks
    /// fails before anything changes); saved by [`Self::save_pack_loader`] only once the update is in.
    #[cfg(test)]
    pub(super) fn pack_loader_of(
        &self,
        instance: &str,
        loader: Loader,
        want: &str,
    ) -> Result<String, String> {
        let cfg = instance::load(&self.layout, instance).map_err(|e| e.to_string())?;
        self.versions.pack_loader(&cfg.minecraft, loader, want)
    }

    pub(super) fn save_pack_loader(
        &self,
        instance: &str,
        loader: Loader,
        v: &str,
    ) -> Result<(), String> {
        let v = v.to_string();
        let mut cfg = instance::load(&self.layout, instance).map_err(|e| e.to_string())?;
        let slot = match loader {
            Loader::Vanilla => return Ok(()),
            Loader::NeoForge => &mut cfg.neoforge,
            Loader::Forge => &mut cfg.forge,
            _ => &mut cfg.fabric_loader,
        };
        if pgl_core::loaderfit::pack_version(&self.layout, instance).as_deref() != Some(v.as_str())
        {
            pgl_core::loaderfit::record_pack_version(&self.layout, instance, &v)
                .map_err(|e| e.to_string())?;
        }
        if slot.as_deref() != Some(v.as_str()) {
            *slot = Some(v);
            instance::save(&self.layout, &cfg).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// An instance with patches and jar mods (Better than Adventure's MultiMC zip; `pgl_core::mmc`): a vanilla game of
    /// its Minecraft named as the instance names itself, its files staged for the install (which builds the game from
    /// them at the first Play), its icon, its game folder's worlds and options. Never our pad (no loader).
    fn import_custom(
        &self,
        found: &Found,
        progress: &dyn Fn(ModProgress),
    ) -> (Option<String>, Outcome) {
        let info = info_of(found);
        if let Some(why) = info.refused {
            return (None, Outcome::Failed(why.get(self.lang.get()).to_string()));
        }
        let Some(minecraft) = found.minecraft.clone() else {
            return (None, Outcome::Failed("mmc-pack.json: no Minecraft".into()));
        };
        match self.versions.versions() {
            Ok(list) if list.iter().any(|v| v.id == minecraft) => {}
            Ok(_) => {
                return (
                    None,
                    Outcome::Failed(self.say(
                        &format!("Minecrafta „{minecraft}” nie ma na liście wersji."),
                        &format!("Minecraft “{minecraft}” is not on the version list."),
                    )),
                );
            }
            Err(why) => return (None, Outcome::Failed(why)),
        }
        let id = match self.instances.create_own(
            &clean_name(&found.name),
            &minecraft,
            Loader::Vanilla,
            None,
        ) {
            Ok(id) => id,
            Err(why) => return (None, Outcome::Failed(why)),
        };
        progress(ModProgress { done: 0, total: 1 });
        let done = (|| -> Result<(), String> {
            let t = self.target(&id)?;
            let staged = t.dir.join(pgl_core::mmc::DIR);
            import::stage_custom(found, &staged).map_err(|e| self.import_err(&e))?;
            import::copy_into(found, &t.game_dir).map_err(|e| self.import_err(&e))?;
            let icon = staged.join("icon.png");
            if icon.is_file() {
                // Best effort: a picture that does not decode leaves the default icon.
                let _ = self.instances.set_icon(&id, &super::IconPick::File(icon));
            }
            progress(ModProgress { done: 1, total: 1 });
            Ok(())
        })();
        match done {
            Ok(()) => (Some(id), Outcome::Done),
            Err(why) => {
                let _ = self.instances.remove(&id);
                (None, Outcome::Failed(why))
            }
        }
    }

    /// A new Forge game of Minecraft `minecraft` with Forge `forge` (a build number, as a pack or Prism names it, or a
    /// maven version), resolved against Forge's own list.
    fn new_forge_game(&self, title: &str, minecraft: &str, forge: &str) -> Result<String, String> {
        if pgl_core::forge::offered(minecraft).is_err() {
            return Err(self.say(
                &format!("Forge nie jest dostępny dla Minecrafta {minecraft}."),
                &format!("Forge is not offered for Minecraft {minecraft}."),
            ));
        }
        let full = self.versions.forge_version(minecraft, forge)?;
        self.instances
            .create_own(title, minecraft, Loader::Forge, Some(full))
    }

    /// After a pack or an import is in: its Modrinth files named (best effort), our gamepad mod synced; the note
    /// of another controller mod turned off, when there was one.
    pub(super) fn finish(&self, id: &str, t: &Target) -> Option<String> {
        let _ = self.rt.block_on(mrpack::adopt(&self.api, t));
        let cfg = instance::load(&self.layout, id).ok()?;
        let dir = self.layout.instance(id).ok()?;
        let report = match cfg.neoforge {
            Some(_) => pgl_core::pad::sync_instance(&self.layout, &cfg).ok()?,
            None => {
                pgl_core::pad::sync_for(
                    &t.game_dir.join("mods"),
                    &dir,
                    &cfg.minecraft,
                    cfg.fabric_loader.as_deref(),
                )
                .ok()?
                .0
            }
        };
        report.note().map(|(pl, en)| match self.lang.get() {
            Lang::Pl => pl,
            Lang::En => en,
        })
    }

    /// Installs the pack file `file` as a new game; `origin`: Modrinth's project and version.
    fn install_file(
        &self,
        file: &Path,
        origin: Option<(String, String)>,
        progress: &dyn Fn(ModProgress),
    ) -> (Option<String>, Outcome) {
        let pack = match mrpack::open(file) {
            Ok(p) => p,
            Err(e) => return (None, Outcome::Failed(self.bad_pack(&e))),
        };
        // The loader version the pack names, not the newest.
        let (loader, want) = match pack.index.loader() {
            PackLoader::Fabric(v) => (Loader::Fabric, Some(v)),
            PackLoader::Quilt(v) => (Loader::Quilt, Some(v)),
            PackLoader::NeoForge(v) => (Loader::NeoForge, Some(v)),
            PackLoader::Forge(v) => (Loader::Forge, Some(v)),
            PackLoader::Vanilla => (Loader::Vanilla, None),
            PackLoader::Other(o) => return (None, Outcome::Failed(self.other_loader(&o))),
        };
        let mc = pack.index.minecraft().unwrap_or_default().to_string();
        let made = self.new_pack_game(&clean_name(&pack.index.name), &mc, loader, want.as_deref());
        let id = match made {
            Ok(id) => id,
            Err(why) => return (None, Outcome::Failed(why)),
        };
        let done = (|| -> Result<Option<String>, String> {
            let t = self.target(&id)?;
            let step = |done: usize, total: usize| progress(ModProgress { done, total });
            let mut installed = (self
                .rt
                .block_on(mrpack::install(&self.api, &pack, &t, None, &step)))
            .map_err(|e| self.bad_pack(&e))?;
            if let Some((p, v)) = origin {
                installed.project_id = Some(p);
                installed.version_id = Some(v);
            }
            installed.save(&t.dir).map_err(|e| e.to_string())?;
            Ok(self.finish(&id, &t))
        })();
        match done {
            Ok(note) => (Some(id), note.map_or(Outcome::Done, Outcome::Note)),
            Err(why) => {
                let _ = self.instances.remove(&id);
                (None, Outcome::Failed(why))
            }
        }
    }

    /// Records Modrinth pack `project` version `version` as the origin of the imported game `t`: its `.mrpack`
    /// fetched, the files of it that are in the folder unchanged recorded.
    fn adopt_origin(&self, project: &str, version: &str, t: &Target) -> Result<(), String> {
        let v = self.version(project, version)?;
        let file = self.download(&v)?;
        let done = (|| -> Result<(), String> {
            let pack = mrpack::open(&file).map_err(|e| e.to_string())?;
            let files = mrpack::recorded(&pack, &t.game_dir).map_err(|e| e.to_string())?;
            Installed {
                format: 1,
                source: Default::default(),
                name: pack.index.name.clone(),
                project_id: Some(project.to_string()),
                version_id: Some(version.to_string()),
                version_number: pack.index.version_id.clone(),
                files,
                projects: Default::default(),
            }
            .save(&t.dir)
            .map_err(|e| e.to_string())
        })();
        self.used(&file, done.is_ok());
        done
    }

    /// What Import says of `f`; a CurseForge or Modrinth pack: Quilt installs too (a game folder on Quilt is not
    /// imported); a CurseForge pack without CurseForge in this build: none (its files are named by CurseForge's API
    /// only; the release switch off).
    fn cf_info(&self, f: &Found) -> ImportInfo {
        let mut info = info_of(f);
        let quilt = matches!(&f.loader, import::Loader::Other(o) if o.starts_with("Quilt"));
        match f.kind {
            import::Kind::CurseForge if !self.src_has_curseforge() => {
                info.refused = Some(Text::new(CF_SOON.0, CF_SOON.1));
            }
            import::Kind::CurseForge | import::Kind::Mrpack if quilt => info.refused = None,
            _ => {}
        }
        info
    }

    fn bad_pack(&self, e: &pgl_core::Error) -> String {
        self.bad_pack_text(e)
    }

    pub(super) fn bad_pack_text<E: std::fmt::Display + 'static>(&self, e: &E) -> String {
        let core = (e as &dyn std::any::Any).downcast_ref::<pgl_core::Error>();
        let why = (core.and_then(|e| self.unsafe_name_text(e)))
            .map_or_else(|| e.to_string(), |t| format!("{t}."));
        format!(
            "{}: {why}",
            self.say(
                "Paczki nie da się zainstalować",
                "The pack cannot be installed"
            )
        )
    }

    /// What the player reads of an archive or pack refused whole over one file name (`Error::UnsafeName`), after
    /// what was refused and a colon: that name, already made safe to show by pgl-core. `None` for any other error.
    pub(super) fn unsafe_name_text(&self, e: &pgl_core::Error) -> Option<String> {
        let pgl_core::Error::UnsafeName { name, .. } = e else {
            return None;
        };
        Some(unsafe_name_said(self.lang.get(), name))
    }

    /// An import's error as the player reads it: a refused file name as [`Self::unsafe_name_text`] says it, any
    /// other error in its own text.
    fn import_err(&self, e: &pgl_core::Error) -> String {
        match self.unsafe_name_text(e) {
            Some(t) => format!(
                "{}: {t}.",
                self.say("Tego nie da się zaimportować", "That cannot be imported")
            ),
            None => e.to_string(),
        }
    }

    fn other_loader(&self, o: &str) -> String {
        self.say(
            &format!(
                "Ta paczka jest dla {o} – launcher instaluje paczki modów dla Fabric, NeoForge i\u{a0}Forge."
            ),
            &format!("This pack is for {o} – the launcher installs Fabric, NeoForge and Forge modpacks."),
        )
    }

    /// Version `version`'s `.mrpack`: the one kept since its preview when it still matches the published sha512,
    /// else downloaded (into the cache, `upstream::MrpackCache`).
    fn download(&self, version: &pgl_core::modrinth::Version) -> Result<PathBuf, String> {
        let now = (self.clock)();
        (self.rt.block_on(super::upstream::fetch_mrpack(
            &self.api,
            &self.cache,
            version,
            now,
        )))
        .map_err(|e| self.net(e))
    }

    /// A `.mrpack` used: removed once its game is made or updated (`done`); kept for another try after a failure,
    /// unless it was not a kept file (a published hash we do not keep by).
    fn used(&self, file: &Path, done: bool) {
        let kept = file.extension().is_some_and(|e| e == "mrpack");
        if done || !kept {
            let _ = std::fs::remove_file(file);
        }
    }

    fn version(&self, project: &str, version: &str) -> Result<pgl_core::modrinth::Version, String> {
        (self.all_versions(project)?.into_iter())
            .find(|v| v.id == version)
            .ok_or_else(|| {
                self.say(
                    "Tej wersji paczki nie ma na Modrinth.",
                    "That pack version is not on Modrinth.",
                )
            })
    }

    /// What [`GameSource::updates`] answers from, as it is on the disk now (no network).
    fn packs_now(&self) -> PacksNow {
        let mut out = PacksNow::new();
        for id in instance::list(&self.layout).unwrap_or_default() {
            let Ok(cfg) = instance::load(&self.layout, &id) else {
                continue;
            };
            let record = (self.target(&id).ok()).and_then(|t| Installed::load(&t.dir));
            let (project, version) = record.map_or((None, None), |i| (i.project_id, i.version_id));
            out.push((id, cfg.minecraft, project, version));
        }
        out
    }

    /// Whether `id` is a ready pack's game or the player's copy that follows one: those move with their pack, by
    /// its own rule (`pgl_core::packmove`), never by a pack source's update.
    pub(super) fn follows_ready_pack(&self, id: &str, cfg: &instance::InstanceConfig) -> bool {
        cfg.pack.is_some()
            || (self.layout.instance(id).ok())
                .is_some_and(|d| pgl_core::packmove::Origin::load(&d).is_some())
    }

    /// The free-space probe the world copy asks (tests: a fake one).
    pub fn with_free(mut self, free: FreeProbe) -> Self {
        self.free = free;
        self
    }

    /// What a pack version for Minecraft `to` is to the game `t`: `None` its own Minecraft, the newer one when it
    /// moves the game and the player was told (`moves`), else refused (an older one always: worlds never go back).
    pub(super) fn move_for(
        &self,
        t: &Target,
        to: Option<&str>,
        moves: bool,
    ) -> Result<Option<String>, String> {
        match to {
            Some(to) if to == t.minecraft => Ok(None),
            Some(to) if moves && pgl_core::packmove::newer(to, &t.minecraft) => {
                Ok(Some(to.to_string()))
            }
            _ => Err(self.say(
                "Ta wersja paczki jest dla innego Minecrafta – dodaj ją jako nową grę.",
                "That pack version is for another Minecraft – add it as a new game.",
            )),
        }
    }

    /// Before an update that moves game `instance` to a newer Minecraft: a copy of every world, where „Kopie” keeps
    /// a game's copies ([`super::worlds::copy_worlds`]). No copy: the reason, and the update does not start.
    pub(super) fn copy_worlds_first(
        &self,
        instance: &str,
        t: &Target,
    ) -> Result<super::worlds::WorldCopies, String> {
        use super::worlds::CopyError;
        let to = super::worlds::backups_of(&self.layout, instance);
        let now = std::time::UNIX_EPOCH + std::time::Duration::from_secs((self.clock)());
        let gb = |b: u64| format!("{:.1} GB", b as f64 / 1e9);
        super::worlds::copy_worlds(&t.game_dir, &to, now, &*self.free).map_err(|e| match e {
            CopyError::NoSpace { need, free } => self.say(
                &format!(
                    "Za mało miejsca na kopię światów (potrzeba {}, wolne {}). Paczka nie została zaktualizowana.",
                    gb(need),
                    gb(free)
                ),
                &format!(
                    "Not enough room for the copy of the worlds ({} needed, {} free). The pack was not updated.",
                    gb(need),
                    gb(free)
                ),
            ),
            CopyError::Failed(why) => self.say(
                &format!("Kopia światów się nie udała ({why}). Paczka nie została zaktualizowana."),
                &format!("The copy of the worlds failed ({why}). The pack was not updated."),
            ),
        })
    }

    /// A pack's update with its way back: `change` (the pack's files, its record, the game's versions) goes in whole,
    /// or the content, the pack's record and the game's versions are as they were before it and the error says why.
    /// Without a way back it does not start.
    pub(super) fn update_or_undo<T>(
        &self,
        instance: &str,
        t: &Target,
        old: &Installed,
        change: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let before =
            (instance::load(&self.layout, instance).map_err(|e| e.to_string())).and_then(|cfg| {
                pgl_core::modrinth::snapshot::before_update(t, "modpack update")
                    .map(|undo| (cfg, undo))
                    .map_err(|e| e.to_string())
            });
        let (cfg, undo) = before.map_err(|e| {
            self.say(
                &format!("Nie udało się zapisać stanu gry sprzed aktualizacji ({e}). Paczka nie została zaktualizowana."),
                &format!("The game's state from before the update could not be kept ({e}). The pack was not updated."),
            )
        })?;
        let why = match change() {
            Ok(done) => {
                undo.done();
                return Ok(done);
            }
            Err(why) => why,
        };
        let back = [
            undo.roll_back(t),
            old.save(&t.dir),
            instance::save(&self.layout, &cfg),
        ];
        for e in back.into_iter().filter_map(Result::err) {
            eprintln!("addgame: {instance}: a failed pack update not wholly undone: {e}");
        }
        Err(why)
    }

    /// The game's versions as they are, noted in the content snapshot just taken: „Przywróć stan sprzed
    /// aktualizacji” puts them back with the content ([`pgl_core::modrinth::snapshot::keep_game`]).
    pub(super) fn note_versions(&self, instance: &str, t: &Target) {
        if let Ok(cfg) = instance::load(&self.layout, instance) {
            let _ = pgl_core::modrinth::snapshot::keep_game(
                &t.dir,
                &pgl_core::modrinth::snapshot::GameWas {
                    minecraft: cfg.minecraft,
                    loader: cfg.loader,
                    fabric_loader: cfg.fabric_loader,
                    neoforge: cfg.neoforge,
                    forge: cfg.forge,
                },
            );
        }
    }

    /// The moved game's config: Minecraft `to` and the pack's loader version in one save (the commit of a move; the
    /// game files of the new version are installed at the next Play, as after „Wersja gry”).
    pub(super) fn save_move(
        &self,
        instance: &str,
        to: &str,
        follow: Option<&(Loader, String)>,
    ) -> Result<(), String> {
        let mut cfg = instance::load(&self.layout, instance).map_err(|e| e.to_string())?;
        cfg.minecraft = to.to_string();
        if let Some((loader, v)) = follow {
            let slot = match loader {
                Loader::Vanilla => None,
                Loader::NeoForge => Some(&mut cfg.neoforge),
                Loader::Forge => Some(&mut cfg.forge),
                _ => Some(&mut cfg.fabric_loader),
            };
            if let Some(slot) = slot {
                *slot = Some(v.clone());
                if pgl_core::loaderfit::pack_version(&self.layout, instance).as_deref()
                    != Some(v.as_str())
                {
                    pgl_core::loaderfit::record_pack_version(&self.layout, instance, v)
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        instance::save(&self.layout, &cfg).map_err(|e| e.to_string())?;
        // The earlier files of the mods are the old Minecraft's: never put into the moved game.
        if let Ok(dir) = self.layout.instance(instance) {
            pgl_core::modrinth::snapshot::drop_previous(&dir);
        }
        Ok(())
    }

    /// The records of an update whose files are in: the pack's and, last, the game's versions.
    pub(super) fn save_update(
        &self,
        instance: &str,
        t: &Target,
        installed: &Installed,
        to: Option<&str>,
        follow: Option<&(Loader, String)>,
    ) -> Result<(), String> {
        if to.is_some() {
            // Before the new record is written: the note keeps the old one.
            self.note_versions(instance, t);
        }
        installed.save(&t.dir).map_err(|e| e.to_string())?;
        match (to, follow) {
            (Some(to), _) => self.save_move(instance, to, follow),
            (None, Some((l, v))) => self.save_pack_loader(instance, *l, v),
            (None, None) => Ok(()),
        }
    }

    /// The pad and the records for the Minecraft an updated game is on now, and what the update says.
    pub(super) fn updated_note(
        &self,
        instance: &str,
        t: &Target,
        to: Option<&str>,
        copies: Option<&super::worlds::WorldCopies>,
    ) -> Result<Option<String>, String> {
        Ok(match (to, copies) {
            (Some(to), Some(copies)) => {
                let t = self.target(instance)?;
                Some(self.moved_note(to, copies, self.finish(instance, &t)))
            }
            _ => self.finish(instance, t),
        })
    }

    /// What a finished move says: the game's new Minecraft and where the worlds' copies are, then `note` (the pad's).
    pub(super) fn moved_note(
        &self,
        to: &str,
        copies: &super::worlds::WorldCopies,
        note: Option<String>,
    ) -> String {
        let mut said = if copies.files.is_empty() {
            self.say(
                &format!("Paczka zaktualizowana: gra jest teraz na Minecraft {to}."),
                &format!("The pack is updated: the game is on Minecraft {to} now."),
            )
        } else {
            self.say(
                &format!(
                    "Paczka zaktualizowana: gra jest teraz na Minecraft {to}. Kopie światów sprzed aktualizacji: Światy → Kopie."
                ),
                &format!(
                    "The pack is updated: the game is on Minecraft {to} now. The worlds' copies from before the update: Worlds → Backups."
                ),
            )
        };
        if let Some(n) = note {
            said.push('\n');
            said.push_str(&n);
        }
        said
    }

    /// [`GameSource::update`]; `moves`: the player was told the game moves to a newer Minecraft.
    fn update_as(
        &self,
        instance: &str,
        version: &str,
        moves: bool,
        progress: &dyn Fn(ModProgress),
    ) -> Outcome {
        // The games' offers are worked out anew after this.
        lock(&self.last_updates).take();
        if let Some(old) = (self.target(instance).ok())
            .and_then(|t| Installed::load(&t.dir))
            .filter(|i| !i.source.is_modrinth())
        {
            return self.src_update(instance, old, version, moves, progress);
        }
        let done = (|| -> Result<Option<String>, String> {
            let t = self.target(instance)?;
            let old = Installed::load(&t.dir).ok_or_else(|| {
                self.say(
                    "Ta gra nie jest paczką z Modrinth.",
                    "This game is not a Modrinth pack.",
                )
            })?;
            let project = old.project_id.clone().unwrap_or_default();
            let v = self.version(&project, version)?;
            progress(ModProgress { done: 0, total: 0 });
            let file = self.download(&v)?;
            let result = (|| -> Result<Option<String>, String> {
                let pack = mrpack::open(&file).map_err(|e| self.bad_pack(&e))?;
                let game = instance::load(&self.layout, instance).ok();
                let game_neo = game.as_ref().and_then(|c| c.neoforge.clone());
                let game_forge = game.as_ref().and_then(|c| c.forge.clone());
                let other_loader = || {
                    self.say(
                        "Ta wersja paczki jest dla innego loadera – dodaj ją jako nową grę.",
                        "That pack version is for another loader – add it as a new game.",
                    )
                };
                // Forge: a Forge pack updates a Forge game only.
                match (pack.index.loader(), &game_forge) {
                    (PackLoader::Forge(_), None) => return Err(other_loader()),
                    (PackLoader::Forge(_), Some(_)) => {}
                    (_, Some(_)) => return Err(other_loader()),
                    (_, None) => {}
                }
                match (pack.index.loader(), &game_neo) {
                    (PackLoader::Other(o), _) => return Err(self.other_loader(&o)),
                    (PackLoader::Forge(_), _) => {}
                    // A pack version on the other loader than the game's: a new game, not an update.
                    (PackLoader::NeoForge(_), None)
                    | (PackLoader::Fabric(_), Some(_))
                    | (PackLoader::Quilt(_), Some(_)) => {
                        return Err(other_loader());
                    }
                    _ => {}
                }
                // Quilt and Fabric: a Quilt pack updates a Quilt game only, a Fabric pack never a Quilt game.
                let quilt_game = game.as_ref().map(Loader::of) == Some(Loader::Quilt);
                match pack.index.loader() {
                    PackLoader::Quilt(_) if !quilt_game => return Err(other_loader()),
                    PackLoader::Fabric(_) if quilt_game => return Err(other_loader()),
                    _ => {}
                }
                // The pack's own index says which Minecraft it is for (the list's word is not trusted).
                let to = self.move_for(&t, pack.index.minecraft(), moves)?;
                let minecraft = to.clone().unwrap_or_else(|| t.minecraft.clone());
                // The game's loader version follows the pack's (installed at the next Play): checked now, for the
                // Minecraft the game will be on, saved only once the update is in (a failed update keeps the old
                // loader with the old files).
                let game_loader = game.as_ref().map(Loader::of);
                let follow = match pack.index.loader() {
                    PackLoader::Fabric(v) if game_loader == Some(Loader::Fabric) => {
                        Some((Loader::Fabric, v))
                    }
                    PackLoader::Quilt(v) if game_loader == Some(Loader::Quilt) => {
                        Some((Loader::Quilt, v))
                    }
                    PackLoader::NeoForge(v) => Some((Loader::NeoForge, v)),
                    PackLoader::Forge(v) => Some((Loader::Forge, v)),
                    _ => None,
                };
                let follow = match follow {
                    Some((l, want)) => Some((l, self.versions.pack_loader(&minecraft, l, &want)?)),
                    None => None,
                };
                // A move converts the worlds: their copies first, or nothing changes.
                let copies = match &to {
                    Some(_) => Some(self.copy_worlds_first(instance, &t)?),
                    None => None,
                };
                // The content as it was, for „Przywróć stan sprzed aktualizacji” and a failure.
                self.update_or_undo(instance, &t, &old, || {
                    let step = |done: usize, total: usize| progress(ModProgress { done, total });
                    let mut installed = (self.rt)
                        .block_on(mrpack::install(&self.api, &pack, &t, Some(&old), &step))
                        .map_err(|e| self.bad_pack(&e))?;
                    installed.project_id = Some(project.clone());
                    installed.version_id = Some(v.id.clone());
                    self.save_update(instance, &t, &installed, to.as_deref(), follow.as_ref())
                })?;
                self.updated_note(instance, &t, to.as_deref(), copies.as_ref())
            })();
            self.used(&file, result.is_ok());
            result
        })();
        match done {
            Ok(note) => note.map_or(Outcome::Done, Outcome::Note),
            Err(why) => Outcome::Failed(why),
        }
    }
}

/// A game name from a file or another launcher: control characters out, whitespace folded, at most
/// [`super::GAME_NAME_MAX`] characters, „Minecraft” when nothing is left.
pub fn clean_name(name: &str) -> String {
    let plain: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let folded = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = folded.chars().take(super::GAME_NAME_MAX).collect();
    match cut.trim() {
        "" => "Minecraft".into(),
        s => s.to_string(),
    }
}

/// The player's Downloads folder (`XDG_DOWNLOAD_DIR`, else `Pobrane` or `Downloads` that exist).
pub fn download_dir(home: Option<&Path>) -> Option<PathBuf> {
    let home = home?;
    let dirs = std::fs::read_to_string(home.join(".config/user-dirs.dirs")).unwrap_or_default();
    let xdg = dirs
        .lines()
        .find_map(|l| l.trim().strip_prefix("XDG_DOWNLOAD_DIR")?.strip_prefix('='))
        .map(|v| {
            let v = v.trim().trim_matches('"');
            match v.strip_prefix("$HOME") {
                Some(rest) => home.join(rest.trim_start_matches('/')),
                None => PathBuf::from(v),
            }
        });
    (xdg.into_iter())
        .chain(["Pobrane", "Downloads"].map(|n| home.join(n)))
        .find(|d| d.is_dir() && d != home)
}

/// A file name for an export: the game's name with what a file name cannot hold replaced, `.mrpack`, not taken
/// in `dir` (` (2)`, ` (3)`… when it is).
pub fn export_name(dir: &Path, name: &str) -> PathBuf {
    let base: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let base = base.trim().trim_start_matches('.');
    let base = if base.is_empty() { "gra" } else { base };
    let base: String = base.chars().take(64).collect();
    let mut n = 1;
    loop {
        let file = match n {
            1 => format!("{base}.mrpack"),
            _ => format!("{base} ({n}).mrpack"),
        };
        let p = dir.join(file);
        if std::fs::symlink_metadata(&p).is_err() {
            return p;
        }
        n += 1;
    }
}

impl GameSource for RealGames {
    fn search(
        &self,
        source: PackSource,
        query: &str,
        minecraft: Option<&str>,
        all_loaders: bool,
        offset: u32,
    ) -> Result<PackHits, String> {
        if source != PackSource::Modrinth {
            return self.src_search(source, query, minecraft, all_loaders, offset);
        }
        let page = (self.rt.block_on(self.api.search_modpacks(
            query,
            minecraft,
            !all_loaders,
            offset,
            PAGE,
        )))
        .map_err(|e| self.net(e))?;
        Ok(PackHits {
            total: page.total_hits,
            hits: (page.hits.into_iter())
                .map(|h| PackHit {
                    installable: (h.categories.iter()).any(|c| PACK_LOADERS.contains(&c.as_str())),
                    others: other_loaders(&h.categories),
                    newest: h.versions.last().cloned(),
                    id: h.project_id,
                    title: h.title,
                    author: h.author,
                    description: h.description,
                    downloads: Some(h.downloads),
                    icon: h.icon_url,
                })
                .collect(),
        })
    }

    fn page(&self, id: &str) -> Result<PackPage, String> {
        if let (source @ (PackSource::CurseForge | PackSource::AtLauncher), rest) =
            super::packsrc::split(id)
        {
            return self.src_page(source, rest);
        }
        let p = (self.rt.block_on(self.api.project(id)))
            .map_err(|e| self.net(e))?
            .ok_or_else(|| {
                self.say(
                    "Tej paczki nie ma na Modrinth.",
                    "That pack is not on Modrinth.",
                )
            })?;
        let versions = self.all_versions(&p.id)?;
        let about = format!("{} {}", p.description.trim(), plain_text(&p.body));
        Ok(PackPage {
            about: shorten(about.trim(), ABOUT_MAX),
            picture: p.picture().map(str::to_string),
            icon: p.icon_url.clone(),
            author: None,
            link: Some(format!("https://modrinth.com/modpack/{}", p.slug)),
            source: PackSource::Modrinth,
            id: p.id,
            title: p.title,
            versions: versions
                .iter()
                .take(VERSIONS_SHOWN)
                .map(version_of)
                .collect(),
        })
    }

    fn picture(&self, url: &str) -> Option<Picture> {
        let bytes = match self.rt.block_on(self.api.picture(url, PICTURE_MAX)) {
            Ok(b) => b,
            Err(_) => self.src_picture(url, PICTURE_MAX)?,
        };
        decode_picture(&bytes)
    }

    fn found(&self) -> Vec<ImportInfo> {
        let Some(home) = &self.home else {
            return Vec::new();
        };
        import::find_instances(home).iter().map(info_of).collect()
    }

    fn detect(&self, path: &Path) -> Result<ImportInfo, String> {
        import::detect(path).map(|f| self.cf_info(&f)).map_err(|e| {
            let why =
                (self.unsafe_name_text(&e)).map_or_else(|| e.to_string(), |t| format!("{t}."));
            format!(
                "{}: {why}",
                self.say("Tego nie da się zaimportować", "That cannot be imported")
            )
        })
    }

    fn updates(&self) -> Result<Vec<PackUpdate>, String> {
        // Asked again soon after (Biblioteka opened again): the same answer, no walk and no network.
        // Only while the games have what they had: „Przywróć stan sprzed aktualizacji” puts an older pack back
        // without passing here, and its offer must be back with it (else the card has no mark for two
        // minutes after the way back).
        let now = (self.clock)();
        let have_now = self.packs_now();
        if let Some((at, had, kept)) = &*lock(&self.last_updates)
            && !super::upstream::stale(*at, now, UPDATES_FLOOR)
            && *had == have_now
        {
            return Ok(kept.clone());
        }
        let mut out = Vec::new();
        for id in instance::list(&self.layout).map_err(|e| e.to_string())? {
            let Ok(dir) = self.target(&id).map(|t| t.dir) else {
                continue;
            };
            let Some(Installed {
                source: mrpack::Source::Modrinth,
                project_id: Some(project),
                version_id: Some(have),
                ..
            }) = Installed::load(&dir)
            else {
                continue;
            };
            let Ok(cfg) = instance::load(&self.layout, &id) else {
                continue;
            };
            if self.follows_ready_pack(&id, &cfg) {
                continue;
            }
            // A pack whose list cannot be read is skipped: the other games are still answered.
            let Ok(list) = self.all_versions(&project) else {
                continue;
            };
            // On the game's own loader (Modrinth's word for it): a Forge pack's game updates to Forge versions, a
            // NeoForge one's to NeoForge ones.
            let loader = match (&cfg.forge, &cfg.neoforge) {
                (Some(_), _) => "forge",
                (_, Some(_)) => "neoforge",
                _ if cfg.loader == instance::LoaderKind::Quilt => "quilt",
                _ => "fabric",
            };
            let candidates: Vec<packupd::Candidate> = (list.iter())
                .map(|v| packupd::Candidate {
                    id: v.id.clone(),
                    minecraft: v.game_versions.clone(),
                    date: v.date_published.clone(),
                    release: v.version_type == VersionType::Release,
                    loader: v.loaders.iter().any(|l| l == loader),
                })
                .collect();
            if let Some(o) = packupd::pick(&have, &cfg.minecraft, &candidates) {
                out.push(PackUpdate {
                    instance: id.clone(),
                    version: version_of(&list[o.best]),
                    minecraft: o.moves,
                    stay: o.stay.map(|i| version_of(&list[i])),
                });
            }
        }
        self.src_updates(&mut out);
        *lock(&self.last_updates) = Some((now, have_now, out.clone()));
        Ok(out)
    }

    fn install(
        &self,
        project: &str,
        version: &str,
        progress: &dyn Fn(ModProgress),
    ) -> (Option<String>, Outcome) {
        if super::packsrc::split(project).0 != PackSource::Modrinth {
            return self.src_install(project, version, progress);
        }
        let v = match self.version(project, version) {
            Ok(v) => v,
            Err(why) => return (None, Outcome::Failed(why)),
        };
        progress(ModProgress { done: 0, total: 0 });
        let file = match self.download(&v) {
            Ok(f) => f,
            Err(why) => return (None, Outcome::Failed(why)),
        };
        let r = self.install_file(&file, Some((v.project_id.clone(), v.id.clone())), progress);
        self.used(&file, !matches!(r.1, Outcome::Failed(_)));
        r
    }

    fn update(&self, instance: &str, version: &str, progress: &dyn Fn(ModProgress)) -> Outcome {
        self.update_as(instance, version, false, progress)
    }

    fn update_moving(
        &self,
        instance: &str,
        version: &str,
        progress: &dyn Fn(ModProgress),
    ) -> Outcome {
        self.update_as(instance, version, true, progress)
    }

    fn import(&self, path: &Path, progress: &dyn Fn(ModProgress)) -> (Option<String>, Outcome) {
        let found = match import::detect(path) {
            Ok(f) => f,
            Err(e) => return (None, Outcome::Failed(self.import_err(&e))),
        };
        if found.kind == import::Kind::Mrpack {
            return self.install_file(path, None, progress);
        }
        if found.kind == import::Kind::CurseForge {
            return self.src_import_cf(path, progress);
        }
        if found.custom.is_some() {
            return self.import_custom(&found, progress);
        }
        let fabric = match &found.loader {
            import::Loader::Fabric(_) => true,
            import::Loader::Other(o) => return (None, Outcome::Failed(self.other_loader(o))),
            import::Loader::NeoForge(_) => {
                return (None, Outcome::Failed(self.other_loader("NeoForge")));
            }
            import::Loader::Forge(_) => false,
            import::Loader::Vanilla => false,
            import::Loader::Unknown => found.has_mods,
        };
        // A version the source does not name: the newest release (its worlds open in a newer game).
        let minecraft = match found.minecraft.clone() {
            Some(m) => m,
            None => match self.versions.versions() {
                Ok(list) => match (list.iter()).find(|v| v.kind == super::VersionKind::Release) {
                    Some(v) => v.id.clone(),
                    None => return (None, Outcome::Failed("no release".into())),
                },
                Err(why) => return (None, Outcome::Failed(why)),
            },
        };
        // The source's words are not ours: a version the catalogue lists, a plain name.
        match self.versions.versions() {
            Ok(list) if list.iter().any(|v| v.id == minecraft) => {}
            Ok(_) => {
                return (
                    None,
                    Outcome::Failed(self.say(
                        &format!("Minecrafta „{minecraft}” nie ma na liście wersji."),
                        &format!("Minecraft “{minecraft}” is not on the version list."),
                    )),
                );
            }
            Err(why) => return (None, Outcome::Failed(why)),
        }
        let name = clean_name(&found.name);
        let made = match &found.loader {
            import::Loader::Forge(v) => self.new_forge_game(&name, &minecraft, v),
            _ => self.new_game(&name, &minecraft, fabric),
        };
        let id = match made {
            Ok(id) => id,
            Err(why) => return (None, Outcome::Failed(why)),
        };
        progress(ModProgress { done: 0, total: 1 });
        let done = (|| -> Result<Option<String>, String> {
            let t = self.target(&id)?;
            import::copy_into(&found, &t.game_dir).map_err(|e| self.import_err(&e))?;
            // A pack Prism installed from Modrinth keeps its origin only with the files that version put there (by
            // sha512), so its update knows what to replace; without them (offline, gone) it is a plain own game.
            if let Some((p, v)) = &found.modrinth
                && self.adopt_origin(p, v, &t).is_ok()
                && let Some(icon) = self.modpack_icon(p)
            {
                // The pack's own icon, as for a pack added from Modrinth (best effort).
                let _ = self.instances.keep_modrinth_icon(&id, &icon);
            }
            progress(ModProgress { done: 1, total: 1 });
            Ok(self.finish(&id, &t))
        })();
        match done {
            Ok(note) => (Some(id), note.map_or(Outcome::Done, Outcome::Note)),
            Err(why) => {
                let _ = self.instances.remove(&id);
                (None, Outcome::Failed(why))
            }
        }
    }

    /// Modrinth's icon, or ATLauncher's pack picture; never CurseForge's (its terms: nothing of theirs kept).
    fn modpack_icon(&self, project: &str) -> Option<super::instances::ModrinthIcon> {
        match super::packsrc::split(project).0 {
            PackSource::Modrinth => {}
            PackSource::AtLauncher => return self.atl_icon(project),
            PackSource::CurseForge => return None,
        }
        let now = (self.clock)();
        (self
            .rt
            .block_on(super::upstream::fetch_icon(&self.api, project, now)))
        .ok()?
    }

    fn contents(&self, project: &str, version: &str) -> Result<Vec<super::PackItem>, String> {
        if super::packsrc::split(project).0 != PackSource::Modrinth {
            return self.src_contents(project, version);
        }
        let v = self.version(project, version)?;
        let file = self.download(&v)?;
        (self
            .rt
            .block_on(super::upstream::pack_contents(&self.api, &file)))
        .map_err(|e| {
            let _ = std::fs::remove_file(&file);
            self.bad_pack_text(&e)
        })
    }

    fn refresh_icons(&self) -> bool {
        let now = (self.clock)();
        let mut shown = false;
        for id in instance::list(&self.layout).unwrap_or_default() {
            let Ok(dir) = self.layout.instance(&id) else {
                continue;
            };
            // Where it was installed from (read beside the game folder, as `forget` does: the dev build's game folder
            // is not under `instances/`); the icon is kept in the instance's folder all the same.
            let origin = (self.target(&id).ok())
                .and_then(|t| Installed::load(&t.dir))
                .filter(|i| i.source.is_modrinth())
                .and_then(|i| i.project_id);
            let r = self.rt.block_on(super::upstream::refresh_icon(
                &self.api,
                &dir,
                origin.as_deref(),
                now,
            ));
            shown |= matches!(r, super::upstream::IconRefresh::Replaced { worn: true });
        }
        shown
    }

    fn has_curseforge(&self) -> bool {
        self.src_has_curseforge()
    }

    fn manual(&self, project: &str, version: &str) -> Result<Vec<ManualInfo>, String> {
        self.src_manual(project, version)
    }

    fn icon(&self, url: &str) -> Option<super::Icon> {
        super::modrinth::decode_icon(&self.src_picture(url, pgl_core::modrinth::api::ICON_MAX)?)
    }

    fn forget(&self, instance: &str) {
        if let Ok(t) = self.target(instance)
            && let Some(Installed {
                source: mrpack::Source::Modrinth,
                project_id: Some(project),
                ..
            }) = Installed::load(&t.dir)
        {
            self.cache.forget(&project);
        }
    }

    fn export(&self, instance: &str, worlds: bool) -> Outcome {
        let done = (|| -> Result<PathBuf, String> {
            let t = self.target(instance)?;
            let cfg = instance::load(&self.layout, instance).map_err(|e| e.to_string())?;
            let name = (self.instances.instances().ok())
                .and_then(|l| l.into_iter().find(|i| i.id == instance))
                .map_or_else(
                    || instance.to_string(),
                    |i| i.name.get(self.lang.get()).to_string(),
                );
            let installed = Installed::load(&t.dir);
            let info = mrpack::ExportInfo {
                name: name.clone(),
                version: installed
                    .map(|i| i.version_number)
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(|| "1.0".into()),
                minecraft: cfg.minecraft.clone(),
                fabric_loader: cfg.fabric_loader.clone(),
                neoforge: cfg.neoforge.clone(),
                forge: cfg.forge.clone(),
                worlds,
            };
            std::fs::create_dir_all(&self.out_dir).map_err(|e| e.to_string())?;
            let to = export_name(&self.out_dir, &name);
            (self.rt.block_on(mrpack::export(&self.api, &t, &info, &to))).map_err(|e| {
                format!(
                    "{}: {e}",
                    self.say("Eksport się nie udał", "The export failed")
                )
            })?;
            Ok(to)
        })();
        match done {
            Ok(p) => Outcome::Saved(p),
            Err(why) => Outcome::Failed(why),
        }
    }
}

/// A gallery picture scaled and cropped to [`PICTURE_W`]×[`PICTURE_H`] (BGRA), or `None` when it does not decode.
pub fn decode_picture(bytes: &[u8]) -> Option<Picture> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(128 << 20);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let fit = img
        .resize_to_fill(PICTURE_W, PICTURE_H, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let (w, h) = fit.dimensions();
    let mut bgra = fit.into_raw();
    for px in bgra.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    Some(Picture { w, h, bgra })
}

// ---- the samples (demo, tests, shots) ----

/// Deterministic samples: three packs (one NeoForge only), one page with versions, one Prism instance found.
#[derive(Default)]
pub struct FakeGames {
    made: Mutex<u32>,
    /// What [`GameSource::updates`] answers.
    updates: Vec<PackUpdate>,
}

impl FakeGames {
    /// The games' packs have these newer versions.
    pub fn with_updates(mut self, updates: Vec<PackUpdate>) -> Self {
        self.updates = updates;
        self
    }

    /// The sample pack whose project has an icon ([`GameSource::modpack_icon`]).
    pub const WITH_ICON: &str = "nJ2Rn3SV";

    pub fn hits() -> Vec<PackHit> {
        let hit = |id: &str,
                   title: &str,
                   author: &str,
                   d: &str,
                   n: u64,
                   installable: bool,
                   others: &[&str]| PackHit {
            id: id.into(),
            title: title.into(),
            author: author.into(),
            description: d.into(),
            downloads: Some(n),
            icon: None,
            installable,
            others: others.iter().map(|s| (*s).to_string()).collect(),
            newest: Some("26.3".into()),
        };
        vec![
            hit(
                "1KVo5zza",
                "Fabulously Optimized",
                "robotkoer",
                "Improved performance, beautiful graphics and familiar features.",
                19_716_334,
                true,
                &[],
            ),
            hit(
                "nJ2Rn3SV",
                "FPS Modpack",
                "mirronake",
                "Minimal modpack optimized for improving game performance.",
                1_702_920,
                true,
                &[],
            ),
            hit(
                "create_plus",
                "Create Plus",
                "someone",
                "Create with its add-ons, for LiteLoader.",
                640_211,
                false,
                &["LiteLoader"],
            ),
        ]
    }

    pub fn sample_page() -> PackPage {
        let v = |id: &str, n: &str, mc: &str, date: &str, fabric: bool| PackVersion {
            id: id.into(),
            number: n.into(),
            minecraft: vec![mc.into()],
            installable: fabric,
            loaders: vec![if fabric { "fabric" } else { "liteloader" }.into()],
            date: date.into(),
            beta: false,
        };
        PackPage {
            id: "nJ2Rn3SV".into(),
            title: "FPS Modpack".into(),
            about: "Minimal modpack optimized for improving game performance. Includes only essential mods to boost \
                    FPS and reduce system load: Sodium, Sodium Extra, ImmediatelyFast, C2ME."
                .into(),
            icon: None,
            picture: None,
            author: Some("Fps_Shop".into()),
            link: Some("https://modrinth.com/modpack/fps-modpack".into()),
            source: PackSource::Modrinth,
            versions: vec![
                v("XhA2gbcw", "3.4", "26.3", "2026-09-24", true),
                v("8pWEm3Fu", "3.3", "26.2", "2026-09-24", true),
                v("kedIKix5", "3.2", "26.1.2", "2026-05-31", true),
                v("neo1", "3.2-neo", "26.1.2", "2026-05-30", false),
            ],
        }
    }

    /// A made-up CurseForge pack's file without app downloads and one already in Downloads (no recorded CurseForge
    /// data is kept: its terms).
    pub fn sample_manual() -> Vec<ManualInfo> {
        vec![
            ManualInfo {
                name: "Delta Cull".into(),
                file_name: "delta-cull-fabric-4.0.0-mc26.3.jar".into(),
                page: "https://www.curseforge.com/minecraft/mc-mods/delta-cull/download/200004"
                    .into(),
                found: false,
            },
            ManualInfo {
                name: "Beta Menu".into(),
                file_name: "beta-menu-2.0.0.jar".into(),
                page: "https://www.curseforge.com/minecraft/mc-mods/beta-menu/download/200002"
                    .into(),
                found: true,
            },
        ]
    }

    pub fn sample_found() -> Vec<ImportInfo> {
        vec![
            ImportInfo {
                path: "/home/gracz/.local/share/PrismLauncher/instances/26.3".into(),
                what: Text::new("Instancja Prism Launcher", "Prism Launcher instance"),
                name: "26.3 z modami".into(),
                minecraft: Some("26.3".into()),
                loader: Text::new("Fabric 0.20.1", "Fabric 0.20.1"),
                refused: None,
                note: None,
            },
            ImportInfo {
                path: "/home/gracz/.local/share/PrismLauncher/instances/create".into(),
                what: Text::new("Instancja Prism Launcher", "Prism Launcher instance"),
                name: "Create".into(),
                minecraft: Some("1.20.1".into()),
                loader: Text::new("Quilt", "Quilt"),
                refused: Some(Text::new(
                    "Gier na\u{a0}Quilt launcher nie importuje.",
                    "The launcher does not import games on Quilt.",
                )),
                note: None,
            },
            // Better than Adventure's MultiMC zip in Downloads, and its updater.
            custom_info(
                Path::new("/home/gracz/Pobrane/bta.v8.0.1.mmc.zip"),
                "Better than Adventure! 8_0_1",
                Some("b1.7.3".into()),
                &pgl_core::mmc::Custom {
                    title: "Better than Adventure! 8_0_1".into(),
                    icon: Some("v8_0_1.png".into()),
                    jarmods: 1,
                    refused: None,
                    changes: pgl_core::mmc::Changes {
                        jitpack: true,
                        main_class: false,
                    },
                    prefix: String::new(),
                },
            ),
            custom_info(
                Path::new("/home/gracz/Pobrane/bta.updater.v3.0.mmc.zip"),
                "BTA Updater 3.0",
                Some("b1.7.3".into()),
                &pgl_core::mmc::Custom {
                    title: "BTA Updater 3.0".into(),
                    icon: None,
                    jarmods: 1,
                    refused: Some(pgl_core::mmc::Refused::Updater),
                    changes: Default::default(),
                    prefix: String::new(),
                },
            ),
        ]
    }
}

impl GameSource for FakeGames {
    fn has_curseforge(&self) -> bool {
        true
    }

    /// ATLauncher's rows as its API gives them: no download count (and the last one without a description).
    fn search(
        &self,
        source: PackSource,
        query: &str,
        _: Option<&str>,
        all: bool,
        offset: u32,
    ) -> Result<PackHits, String> {
        let q = query.to_lowercase();
        let mut hits: Vec<PackHit> = (Self::hits().into_iter())
            .filter(|h| all || h.installable)
            .filter(|h| q.is_empty() || h.title.to_lowercase().contains(&q))
            .collect();
        if source == PackSource::AtLauncher {
            for h in &mut hits {
                h.downloads = None;
            }
            if let Some(h) = hits.last_mut() {
                h.description.clear();
            }
        }
        Ok(PackHits {
            total: hits.len() as u32,
            hits: hits
                .into_iter()
                .skip(offset as usize)
                .take(PAGE as usize)
                .collect(),
        })
    }

    fn page(&self, id: &str) -> Result<PackPage, String> {
        let mut p = Self::sample_page();
        if let Some(h) = Self::hits().into_iter().find(|h| h.id == id) {
            p.id = h.id;
            p.title = h.title;
        }
        Ok(p)
    }

    fn picture(&self, _: &str) -> Option<Picture> {
        None
    }

    fn found(&self) -> Vec<ImportInfo> {
        Self::sample_found()
    }

    fn detect(&self, path: &Path) -> Result<ImportInfo, String> {
        Ok(ImportInfo {
            path: path.to_path_buf(),
            what: Text::new("Paczka Modrinth (.mrpack)", "Modrinth pack (.mrpack)"),
            name: path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            minecraft: Some("26.3".into()),
            loader: Text::new("Fabric 0.20.1", "Fabric 0.20.1"),
            refused: None,
            note: None,
        })
    }

    fn updates(&self) -> Result<Vec<PackUpdate>, String> {
        Ok(self.updates.clone())
    }

    fn install(
        &self,
        _: &str,
        _: &str,
        progress: &dyn Fn(ModProgress),
    ) -> (Option<String>, Outcome) {
        progress(ModProgress { done: 1, total: 1 });
        let mut n = lock(&self.made);
        *n += 1;
        (Some(format!("modrinth-{n}")), Outcome::Done)
    }

    fn update(&self, _: &str, _: &str, _: &dyn Fn(ModProgress)) -> Outcome {
        Outcome::Done
    }

    fn import(&self, _: &Path, progress: &dyn Fn(ModProgress)) -> (Option<String>, Outcome) {
        progress(ModProgress { done: 1, total: 1 });
        let mut n = lock(&self.made);
        *n += 1;
        (Some(format!("import-{n}")), Outcome::Done)
    }

    fn export(&self, instance: &str, _: bool) -> Outcome {
        Outcome::Saved(PathBuf::from(format!(
            "/home/gracz/Pobrane/{instance}.mrpack"
        )))
    }

    /// FPS Modpack has an icon (a plain square in its colour); the other samples have none.
    fn modpack_icon(&self, project: &str) -> Option<super::instances::ModrinthIcon> {
        (project == Self::WITH_ICON).then(|| {
            let side = super::ICON_SIDE as usize;
            let px: Vec<u8> = [0x2e, 0x9e, 0x5b, 0xff].repeat(side * side);
            super::instances::ModrinthIcon {
                meta: super::instances::ModrinthIconMeta {
                    project: project.to_string(),
                    url: format!("https://cdn.modrinth.com/data/{project}/icon.png"),
                    digest: String::new(),
                    checked: 0,
                },
                pixels: super::IconPixels(Arc::new(px)),
            }
        })
    }

    /// A sample pack's lists: a few mods, a shader pack and a resource pack, one of them only as a file.
    fn contents(&self, _: &str, _: &str) -> Result<Vec<super::PackItem>, String> {
        let item = |id: &str, name: &str, kind| super::PackItem {
            id: id.into(),
            name: name.into(),
            kind,
            pins: Default::default(),
            beta: false,
            active: None,
            options: Default::default(),
            shader_options: Default::default(),
            settings: Vec::new(),
            remove: Vec::new(),
        };
        use super::ContentKind::{Mod, ResourcePack, Shader};
        Ok(vec![
            item("AANobbMI", "Sodium", Mod),
            item("YL57xq9U", "Iris Shaders", Mod),
            item("P7dR8mSH", "Fabric API", Mod),
            item("mods/own-tweaks.jar", "own-tweaks", Mod),
            item("HVnmMxH1", "Complementary Shaders - Reimagined", Shader),
            item("ZrmwAA9N", "Fresh Animations", ResourcePack),
        ])
    }
}

/// „Dodaj grę” when Modrinth's client could not be made: every call fails with the reason.
impl GameSource for super::Unreachable {
    fn search(
        &self,
        _: PackSource,
        _: &str,
        _: Option<&str>,
        _: bool,
        _: u32,
    ) -> Result<PackHits, String> {
        self.no()
    }
    fn page(&self, _: &str) -> Result<PackPage, String> {
        self.no()
    }
    fn picture(&self, _: &str) -> Option<Picture> {
        None
    }
    fn found(&self) -> Vec<ImportInfo> {
        Vec::new()
    }
    fn detect(&self, _: &Path) -> Result<ImportInfo, String> {
        self.no()
    }
    fn updates(&self) -> Result<Vec<PackUpdate>, String> {
        Ok(Vec::new())
    }
    fn install(&self, _: &str, _: &str, _: &dyn Fn(ModProgress)) -> (Option<String>, Outcome) {
        (None, self.fail())
    }
    fn update(&self, _: &str, _: &str, _: &dyn Fn(ModProgress)) -> Outcome {
        self.fail()
    }
    fn import(&self, _: &Path, _: &dyn Fn(ModProgress)) -> (Option<String>, Outcome) {
        (None, self.fail())
    }
    fn export(&self, _: &str, _: bool) -> Outcome {
        self.fail()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_read_as_plain_text() {
        let md = "### Benchmark\n\n| a | b |\n|---|---|\n![img](https://x/y.png)\nUses **Sodium** and [Iris](https://iris.net) <br> for `speed`.";
        assert_eq!(plain_text(md), "Benchmark Uses Sodium and Iris for speed.");
        assert_eq!(shorten("one two three four", 9), "one two…");
        assert_eq!(shorten("short", 9), "short");
    }

    #[test]
    fn export_names_are_safe_and_never_taken() {
        let d = tempfile::tempdir().unwrap();
        let a = export_name(d.path(), "Moja/gra: 1");
        assert_eq!(a.file_name().unwrap(), "Moja_gra_ 1.mrpack");
        std::fs::write(&a, b"x").unwrap();
        assert_eq!(
            export_name(d.path(), "Moja/gra: 1").file_name().unwrap(),
            "Moja_gra_ 1 (2).mrpack"
        );
        assert_eq!(
            export_name(d.path(), "..").file_name().unwrap(),
            "gra.mrpack"
        );
    }

    #[test]
    fn the_downloads_folder_is_the_players() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(download_dir(Some(d.path())), None);
        std::fs::create_dir_all(d.path().join("Pobrane")).unwrap();
        assert_eq!(download_dir(Some(d.path())), Some(d.path().join("Pobrane")));
        std::fs::create_dir_all(d.path().join(".config")).unwrap();
        std::fs::create_dir_all(d.path().join("DL")).unwrap();
        std::fs::write(
            d.path().join(".config/user-dirs.dirs"),
            "XDG_DOWNLOAD_DIR=\"$HOME/DL\"\n",
        )
        .unwrap();
        assert_eq!(download_dir(Some(d.path())), Some(d.path().join("DL")));
    }

    #[test]
    fn imported_names_are_plain() {
        assert_eq!(clean_name("  Moja\n\tgra\u{7}  "), "Moja gra");
        assert_eq!(clean_name("\n"), "Minecraft");
        assert_eq!(
            clean_name(&"x".repeat(200)).chars().count(),
            super::super::GAME_NAME_MAX
        );
    }

    #[test]
    fn hits_name_other_loaders() {
        let c = |v: &[&str]| v.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        assert_eq!(
            other_loaders(&c(&["forge", "quilt", "liteloader", "technology"])),
            ["LiteLoader"]
        );
        assert!(other_loaders(&c(&["fabric"])).is_empty());
    }
}
