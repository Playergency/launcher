//! The library's screens: mods, servers, worlds, versions, ready modpacks, split screen's page and skins.
//!
//! Three layers, so a real backend plugs in without a change to a screen:
//!
//! - **Traits** ([`ModSource`], [`ServerList`], [`WorldStore`], [`VersionCatalog`],
//!   [`ModpackCatalog`], [`SkinService`]): what each later stage implements. Split screen's setup has no trait
//!   here: its cards read the pads and accounts themselves (`crate::split_setup`).
//!   [`fake`] is the only implementation today (sample data, no network, no auth).
//! - **[`Services`]**: one of each, and [`Services::serve`], which turns a [`Request`] into the
//!   [`Event`]s that answer it. The shell calls it; nothing else does. Today it runs at once on
//!   the UI thread; a real backend may answer later from its own thread, as `Msg::Library`.
//! - **[`LibraryState`]**: the screens' view-model inside `AppState`. It never calls a trait: it
//!   queues requests ([`LibraryState::take_requests`]) and takes events
//!   ([`LibraryState::on_event`]), so every list has a loading, a failed and an empty state.

pub mod addgame;
pub mod dns;
pub mod eras;
pub mod fake;
pub mod instances;
pub mod loaded;
pub mod loaderpick;
pub mod modrinth;
pub mod nbt;
pub mod packs;
pub mod packsrc;
pub mod packupd;
pub mod servers;
pub mod skin3d;
pub mod skins;
#[cfg(test)]
mod tests;
pub mod upstream;
pub mod versions;
pub mod worlds;
pub mod xaero;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::focus::FocusId;
use crate::i18n::{Lang, Str};
use crate::osk::TextEdit;
use crate::state::ToastKind;
use crate::theme;

// ---- data ----

/// A text that comes with the data, in both languages (sample data; a real source gives one
/// language, and the backend puts it in both).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    pub pl: String,
    pub en: String,
}

impl Text {
    pub fn new(pl: impl Into<String>, en: impl Into<String>) -> Self {
        Self {
            pl: pl.into(),
            en: en.into(),
        }
    }

    pub fn get(&self, lang: Lang) -> &str {
        match lang {
            Lang::Pl => &self.pl,
            Lang::En => &self.en,
        }
    }
}

/// The UI's language, shared with the real services so their failures read in it.
#[derive(Debug, Default)]
pub struct LangCell(AtomicBool);

impl LangCell {
    pub fn new(lang: Lang) -> Self {
        Self(AtomicBool::new(lang == Lang::En))
    }
    pub fn get(&self) -> Lang {
        if self.0.load(Ordering::Relaxed) {
            Lang::En
        } else {
            Lang::Pl
        }
    }
    pub fn set(&self, lang: Lang) {
        self.0.store(lang == Lang::En, Ordering::Relaxed);
    }
}

/// How an action ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// Done, and what it made is here (a backup): the toast says where.
    Saved(PathBuf),
    /// Done, with something to say about it (a pack that skipped a project).
    Note(String),
    /// Failed; the text says why, in the UI's language.
    Failed(String),
    /// Not started: the pack names files the player downloads himself (a CurseForge mod whose author allows no app
    /// downloads, an ATLauncher `browser` mod); „Pobierz ręcznie” lists them.
    NeedFiles(Vec<addgame::ManualInfo>),
}

/// What a content entry is: a mod, a shader pack or a resource pack (core's kinds).
pub use pgl_core::modrinth::Kind as ContentKind;

/// A `.jar` gaming mode's „Dodaj plik moda” offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModFile {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
}

impl ModFile {
    pub fn of(path: PathBuf, size: u64) -> Self {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Self { path, name, size }
    }
}

/// One file of the instance's content of one kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledMod {
    /// The file's name (enabled), which names the entry to the service.
    pub id: String,
    pub name: String,
    pub version: String,
    pub enabled: bool,
    pub summary: Text,
    pub kind: ContentKind,
    /// Placed by hand (or changed since): not from Modrinth, never updated.
    pub local: bool,
    /// The project's icon (Modrinth's CDN); `None` for a local file or before it is known.
    pub icon: Option<String>,
    /// A mod made for another game version than the instance's (after a version change): the
    /// row says so; „Aktualizuj” or „Usuń” is the player's choice, nothing is removed.
    pub other_version: bool,
    /// An enabled mod: whether the instance's last game loaded it (`loaded`); `None` when there
    /// is no such game, or it was before this file was written.
    pub loaded: Option<loaded::LoadMark>,
    /// A beta (or alpha): the project has no release for this game (the row says „beta”).
    pub beta: bool,
    /// The version its last update or step back replaced, kept for „Przywróć poprzednią”.
    pub previous: Option<String>,
    /// Switched on in the game (the pack's view says which): the shader pack Iris uses
    /// (`Some(1)`), or a resource pack's place on the game's list counted from the top (`Some(1)` the highest);
    /// `None` for a mod, or a pack the game does not use.
    pub in_use: Option<u32>,
    /// Its Modrinth project, when it is from Modrinth.
    pub project: Option<String>,
    /// On a ready pack's list but not in the game yet (the pack's view lists its items before
    /// the first install, „jeszcze nie zainstalowane”): never switched, updated or removed.
    pub pending: bool,
}

/// A ready pack's view of kind `kind`: what is installed, then the pack's items of that kind that
/// are not (matched by Modrinth project), marked [`InstalledMod::pending`] – all of them before the first install,
/// none once the pack is in. Its pinned beta says „beta”; nothing pending is „in use” yet.
pub fn with_pending(
    installed: Vec<InstalledMod>,
    pack: &Modpack,
    kind: ContentKind,
) -> Vec<InstalledMod> {
    pending_items(installed, &pack.items, kind)
}

/// [`with_pending`] over a list of items (a ready pack's, or a Modrinth modpack's read from its `.mrpack`).
pub fn pending_items(
    mut installed: Vec<InstalledMod>,
    items: &[PackItem],
    kind: ContentKind,
) -> Vec<InstalledMod> {
    let have: std::collections::HashSet<String> = (installed.iter())
        .filter_map(|m| m.project.clone())
        .collect();
    let pending = (items.iter())
        .filter(|i| i.kind == kind && !have.contains(&i.id))
        .map(|i| InstalledMod {
            id: format!("{PENDING_PREFIX}{}", i.id),
            name: i.name.clone(),
            version: String::new(),
            enabled: false,
            summary: Text::new(
                crate::i18n::t(Lang::Pl, Str::LibNotInstalledYet),
                crate::i18n::t(Lang::En, Str::LibNotInstalledYet),
            ),
            kind,
            local: false,
            icon: None,
            other_version: false,
            loaded: None,
            beta: i.beta,
            previous: None,
            in_use: None,
            project: Some(i.id.clone()),
            pending: true,
        })
        .collect::<Vec<_>>();
    installed.extend(pending);
    installed
}

/// The id of a pending entry ([`with_pending`]): never a file name (a file name has no colon on any system we run on).
pub const PENDING_PREFIX: &str = "pending:";

/// A fix of mods that cannot load together, offered before Play (the pre-flight's message): each is a button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModFix {
    /// Mods stepped back (and maybe disabled) by the solver: „Cofnij Sodium do 0.9.2”.
    StepBack(pgl_core::modrinth::solve::Fix),
    /// „Wyłącz <name>”: the file renamed to `.disabled`.
    Disable { file: String, name: String },
    /// „Zainstaluj <name>”: a missing dependency from Modrinth.
    Install { project: String, name: String },
    /// „Przywróć stan sprzed aktualizacji”: the whole content as before the last change (`modrinth::snapshot`).
    Restore,
    /// „Zmień Fabric na 0.16.10”: the game's loader moved to the newest version that fits every mod and keeps our pad
    /// (`pgl_core::loaderfit`); saved in `instance.toml`, installed by the next Play (hash-checked as every install).
    ChangeLoader { loader: String, to: String },
    /// Not a button: no loader version fits every mod, and which two disagree („X wymaga Fabric co najmniej 0.17, a
    /// Y działa tylko do 0.16.14”). The message shows it as a line.
    LoaderConflict(Text),
}

/// A search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModHit {
    /// Modrinth's project id.
    pub id: String,
    pub name: String,
    pub author: String,
    pub downloads: u64,
    pub summary: Text,
    pub installed: bool,
    /// The icon's address on Modrinth's file host.
    pub icon: Option<String>,
}

/// One page of a search.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HitPage {
    pub hits: Vec<ModHit>,
    /// How many there are in all.
    pub total: u32,
}

/// A line of an install plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanLine {
    pub name: String,
    pub version: String,
    /// Required by another item, not chosen.
    pub dependency: bool,
}

/// What installing a project would do, as the question before it says. The service keeps the
/// plan itself under `token`, so accepting it resolves nothing again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModPlan {
    pub token: u64,
    pub name: String,
    pub kind: ContentKind,
    pub items: Vec<PlanLine>,
    /// Required projects there already.
    pub already: Vec<String>,
    /// What stops it (then only „Anuluj” is offered).
    pub problems: Vec<String>,
    /// What „Zainstaluj z Iris” adds (a shader pack on Fabric without Iris).
    pub offer: Option<Vec<PlanLine>>,
}

impl ModPlan {
    pub fn blocked(&self) -> bool {
        !self.problems.is_empty()
    }
}

/// What removing an entry would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveInfo {
    pub id: String,
    pub name: String,
    /// Installed items that need it.
    pub needed_by: Vec<String>,
    /// Dependencies nothing else would need any more.
    pub orphans: Vec<String>,
}

/// A newer version of an installed entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModUpdate {
    pub id: String,
    pub version: String,
    /// Held back, and why (it does not work with the rest of the folder): shown, not offered; checked again on
    /// every visit and offered once it fits.
    pub held: Option<String>,
}

/// How far an install or an update is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModProgress {
    pub done: usize,
    pub total: usize,
}

/// An icon decoded off the UI thread: `size`×`size` BGRA pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Icon {
    pub size: u32,
    pub bgra: Vec<u8>,
}

/// The side of an icon as decoded.
pub const ICON_PX: u32 = 48;

/// One project of a ready pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackItem {
    /// Modrinth's project id.
    pub id: String,
    pub name: String,
    pub kind: ContentKind,
    /// The pack's tested versions (project id → Modrinth version id), its dependencies' too: what installing
    /// this item takes where a pin fits (`packs.toml` `pins`).
    pub pins: std::collections::BTreeMap<String, String>,
    /// Its pinned version is Modrinth's beta (the project has no release for the pack's game:
    /// Simple Voice Chat on 26.3); the preview says „beta” (`packs.toml` `betas`).
    pub beta: bool,
    /// Switched on by the launcher (note 18; `packs.toml` `shader`, `resourcepacks`): the shader
    /// pack Iris uses (`Some(0)`), a resource pack's place in the order (`Some(0)` the top, the
    /// highest priority). `None`: installed only.
    pub active: Option<u8>,
    /// The pack's `options.txt` lines (`packs.toml` `options`, the same on every item, like
    /// `pins`): written once, when the pack's game is first activated (`pgl_core::packact`).
    pub options: std::collections::BTreeMap<String, String>,
    /// The switched-on shader's own settings (`packs.toml` `shader_options`; empty elsewhere).
    pub shader_options: std::collections::BTreeMap<String, String>,
    /// The pack's mods' settings, `(file, dotted key, value)` (`packs.toml` `settings`, the same on every item, like
    /// `pins`; `pgl_core::packact::Activation::settings`).
    pub settings: Vec<(String, String, String)>,
    /// Files of mods that left the pack (`packs.toml` `remove`, the same on every item;
    /// `pgl_core::packact::Activation::remove`).
    pub remove: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub address: String,
    /// A Playergency server: listed first.
    pub pinned: bool,
    /// `None`: no answer to the last ping.
    pub ping_ms: Option<u32>,
    /// Online and maximum, when the server said.
    pub players: Option<(u32, u32)>,
    /// The ping is on its way (`ping_ms` says nothing yet).
    pub pinging: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameMode {
    Survival,
    Creative,
    Adventure,
    Hardcore,
    Spectator,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct World {
    pub id: String,
    pub name: String,
    pub mode: GameMode,
    /// Whole days since it was last played; `None` when never.
    pub last_played_days: Option<u32>,
    pub size_mb: u32,
    /// The Minecraft version it was last played in (`level.dat`'s `Version.Name`; empty before 15w32a).
    pub minecraft: String,
    /// A link in `saves/` to a folder elsewhere: listed, never backed up or deleted here.
    pub linked: bool,
    /// `level.dat`'s storage format (`Data.version`: 19133 Anvil, 19132 McRegion; none in the Alpha format), which
    /// dates a world whose `level.dat` names no version ([`eras::world_version`]).
    pub storage: Option<i64>,
}

/// The kept servers' file: a JSON list of (name, address); unreadable means none.
pub fn read_kept_servers(file: &std::path::Path) -> Vec<(String, String)> {
    (std::fs::read(file).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// A screenshot of a game („Zrzuty ekranu”): a picture directly in its `screenshots/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shot {
    /// Its file name (which names it to the service).
    pub name: String,
    pub size: u64,
    /// When it was taken: its file's time, `YYYY-MM-DD HH:MM` (UTC).
    pub made: String,
}

/// „Zrzuty ekranu”'s thumbnails and its big picture are decoded to fit these (16:9, the game's own shape).
pub const SHOT_THUMB: (u32, u32) = (192, 108);
pub const SHOT_BIG: (u32, u32) = (1280, 720);
/// The newest this many screenshots get a thumbnail.
pub const SHOT_THUMBS: usize = 60;

/// A copy of a world („Kopie”): a zip whose one top folder is the world's folder name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    pub path: PathBuf,
    /// Its file name.
    pub name: String,
    /// The world's folder it holds (the zip's top folder).
    pub world: String,
    pub size: u64,
    /// When it was made: its file's time, as `YYYY-MM-DD HH:MM` (UTC).
    pub made: String,
}

/// A world kept when its pack was removed (note 20): outside `instances/`, restorable into a
/// pack on the same or a newer Minecraft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptWorld {
    /// Its folder's name among the kept worlds.
    pub id: String,
    pub name: String,
    /// The Minecraft version it was last played in (its `level.dat`).
    pub minecraft: String,
}

/// The kinds of content a game of Minecraft `minecraft` has: mods and shader packs always, resource packs from 1.6.1
/// (before it, Beta and Alpha included, the game has texture packs). Edytuj offers an entry for each; a pack's preview
/// steps through them on Mody. An unknown version (none, or a default game not made yet): all three.
pub fn kinds_for(minecraft: Option<&str>) -> Vec<ContentKind> {
    let old = (minecraft.filter(|m| !m.is_empty()))
        .is_some_and(|m| !pgl_core::modrinth::resource_packs_supported(m));
    (ContentKind::ALL.into_iter())
        .filter(|k| !(old && *k == ContentKind::ResourcePack))
        .collect()
}

/// Whether game `i`'s version module is released (`pgl_core::modules`; release 1.0: 26.3 and 26.4): else the game runs
/// vanilla and the launcher hides its pad and split switches and keeps it out of split screen. A default game not made
/// yet (no version read) is the launcher's own, always a released one.
pub fn module_released(i: &Instance) -> bool {
    i.minecraft.is_empty() || pgl_core::modules::released(&i.minecraft)
}

/// One of the player's instances (the default one and those of the ready packs): listed in Moje
/// gry, chosen for the per-instance screens, a place a world can be copied or moved to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    pub id: String,
    pub name: Text,
    /// Its Minecraft version; empty while the default instance is not made yet.
    pub minecraft: String,
    pub loader: Loader,
    /// The enabled mods in its game folder (our gamepad mod not counted).
    pub mods: u32,
    /// When its game last ran (Unix seconds); `None`: never.
    pub last_played: Option<u64>,
    /// The ready pack it was made for.
    pub pack: Option<String>,
    /// A game of the player's own made from a ready pack (`pgl_core::packmove::Origin`): the pack it follows to newer
    /// Minecraft versions.
    pub follows: Option<String>,
    /// A game of the player's own („Stwórz własną paczkę”, named by him): Mody proposes our
    /// mods at the top of its Przeglądaj.
    pub own: bool,
    /// Our gamepad mod in it: `Some(on)` where it fits the game's version and loader, `None`
    /// where it cannot run.
    pub pad: Option<bool>,
    /// A NeoForge game whose NeoForge is a beta (its line says „NeoForge beta”, any version).
    pub neoforge_beta: bool,
    /// Simple Voice Chat is in its `mods/` (D-pad left held talks there, note 11).
    pub voice_chat: bool,
    /// „Podzielony ekran” of a game of the player's own in „Od Playergency”: `Some(on)` where our
    /// gamepad mod fits (the split module is part of it), `None` elsewhere.
    pub split: Option<bool>,
    /// It was a retired ready pack's game, kept as the player's own (packs v2): Moje gry says so
    /// once.
    pub retired_note: bool,
    /// What the pack's last move to a newer Minecraft version did (`pgl_core::packmove`): Moje
    /// gry says it once, as the retired note.
    pub moved_note: Option<Text>,
    /// Its folder is there (the default's is made by its first Play).
    pub made: bool,
    /// The icon of a game that is no ready pack's: the Playergency mark on a colour, the player's
    /// own picture or its Modrinth modpack's icon, or the default colour.
    pub icon: PackIcon,
}

/// The icon of a game of the player's own (the Playergency mark on a colour – the default one by
/// its id, or one picked –, a picture uploaded, or its Modrinth modpack's icon).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PackIcon {
    /// Not chosen: the mark on [`default_colour`] of its id.
    #[default]
    Default,
    /// The mark on one of [`theme::ICON_COLOURS`] (its id).
    Colour(&'static str),
    /// A picture (the player's own or the Modrinth modpack's), cropped and scaled to a square ([`ICON_SIDE`]).
    Custom(IconPixels),
}

/// A logo's pixels: [`ICON_SIDE`]² RGBA, shared (a list of games is cloned often).
#[derive(Clone, PartialEq, Eq)]
pub struct IconPixels(pub Arc<Vec<u8>>);

impl std::fmt::Debug for IconPixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "IconPixels({} bytes)", self.0.len())
    }
}

/// „Ikona”'s colour tiles on a line (the ten colours in two full lines).
pub const LOGO_PER_ROW: usize = 5;

/// The side of a logo the player uploaded, in pixels, as it is kept.
pub const ICON_SIDE: u32 = 128;

/// The colour a game of the player's own wears until one is chosen: picked by its id, the same every time (games
/// side by side look apart).
pub fn default_colour(id: &str) -> &'static theme::IconColour {
    let sum = id
        .bytes()
        .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
    &theme::ICON_COLOURS[sum as usize % theme::ICON_COLOURS.len()]
}

/// The colour game `id`'s tile is drawn in when it wears no picture.
pub fn worn_colour(id: &str, icon: &PackIcon) -> Option<&'static theme::IconColour> {
    match icon {
        PackIcon::Default => Some(default_colour(id)),
        PackIcon::Colour(c) => theme::icon_colour(c).or_else(|| Some(default_colour(id))),
        PackIcon::Custom(_) => None,
    }
}

/// What „Ikona” sets a game's logo to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IconPick {
    /// The mark on one of [`theme::ICON_COLOURS`] (its id).
    Colour(String),
    /// A picture file (PNG, JPEG or WebP), cropped to its middle square and scaled to [`ICON_SIDE`].
    File(PathBuf),
    /// „Ikona z Modrintha”: the Modrinth modpack's own icon kept beside the game
    /// ([`instances::MODRINTH_ICON_PNG`]), worn again in place of the player's pick.
    Modrinth,
}

impl Instance {
    pub fn is_default(&self) -> bool {
        self.id == pgl_core::instance::DEFAULT_INSTANCE
    }

    /// A VR game: made from a VR pack, or the player's own copy that follows one ([`packs::is_vr`]).
    pub fn is_vr(&self) -> bool {
        (self.pack.as_deref().or(self.follows.as_deref())).is_some_and(packs::is_vr)
    }
}

/// Mojang's version types (`old_beta` and `old_alpha` as Beta and Alpha).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionKind {
    Release,
    Snapshot,
    Beta,
    Alpha,
}

impl VersionKind {
    /// In the order of Wersja gry's tabs and Nowa gra's „Rodzaj”.
    pub const ALL: [VersionKind; 4] = [
        VersionKind::Release,
        VersionKind::Snapshot,
        VersionKind::Beta,
        VersionKind::Alpha,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|k| *k == self).unwrap_or(0)
    }

    /// The next (`more`) or the previous kind, round.
    pub fn beside(self, more: bool) -> VersionKind {
        let n = Self::ALL.len();
        Self::ALL[if more {
            (self.index() + 1) % n
        } else {
            (self.index() + n - 1) % n
        }]
    }

    pub fn label(self) -> Str {
        match self {
            VersionKind::Release => Str::LibReleases,
            VersionKind::Snapshot => Str::LibSnapshots,
            VersionKind::Beta => Str::LibBetas,
            VersionKind::Alpha => Str::LibAlphas,
        }
    }
}

/// How many versions LB and RB (and a page of the wheel) jump on Nowa gra's version row.
pub const VERSION_PAGE: usize = 10;

/// A mod loader. Legacy Fabric, Babric and Ornithe join with the old eras. Each loader is offered on
/// every version its own meta lists (Fabric's and Quilt's game lists, NeoForge's maven: [`VersionsInfo::offers`]); our
/// pad jar only where a released module has one (Quilt: `pgl_core::quilt::with_our_mod`, 26.3; NeoForge 26.3 and 26.4,
/// pinned per launcher release, 26.4's a beta: [`neoforge_beta`]). Elsewhere the game runs the loader without our mod.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loader {
    Vanilla,
    Fabric,
    Quilt,
    NeoForge,
    /// Legacy Fabric (1.3–1.13.2): its own mods, never our pad.
    LegacyFabric,
    /// Babric (b1.7.3): its own mods, never our pad.
    Babric,
    /// Forge: every release from 1.6.1 Forge has a build for (`pgl_core::forge`), never with our
    /// pad mod (none is built for Forge).
    Forge,
}

/// Whether the launcher offers Forge for Minecraft `id` (1.6.1 and later releases; whether Forge has a build is its
/// listing's, [`VersionsInfo::offers`]).
pub fn forge_offered(id: &str) -> bool {
    pgl_core::forge::offered(id).is_ok()
}

/// Whether NeoForge numbers its builds by Minecraft `id` (1.20.2 and later releases; whether it has one is NeoForge's
/// listing's, [`VersionsInfo::offers`]).
pub fn neoforge_offered(id: &str) -> bool {
    pgl_core::neoforge::offered(id).is_ok()
}

/// Whether Wersja gry's row of a version says it has no build of the loader shown („bez Fabric”). Only with Fabric
/// shown: Fabric's list holds every version, those without a Fabric build too (a game of one is made vanilla). Quilt,
/// NeoForge, Forge, Legacy Fabric and Babric list only the versions they have a build for ([`LibraryState::shown_versions`],
/// [`VersionsInfo::offers`]), so a row there never lacks its loader; Vanilla needs none.
pub fn lacks_shown_loader(loader: Loader, has_fabric: bool) -> bool {
    loader == Loader::Fabric && !has_fabric
}

/// Whether the NeoForge this launcher release pins for Minecraft `id` is a beta (26.4's): the UI says
/// „beta” beside NeoForge there.
pub fn neoforge_beta(id: &str) -> bool {
    pgl_core::neoforge::pinned(id).is_some_and(pgl_core::neoforge::is_beta)
}

impl Loader {
    /// The loader of a saved game: none, Fabric's, Quilt's or NeoForge.
    pub fn of(cfg: &pgl_core::InstanceConfig) -> Self {
        if cfg.neoforge.is_some() {
            return Loader::NeoForge;
        }
        if cfg.forge.is_some() {
            return Loader::Forge;
        }
        match (&cfg.fabric_loader, cfg.loader) {
            (None, _) => Loader::Vanilla,
            (Some(_), pgl_core::instance::LoaderKind::Fabric) => Loader::Fabric,
            (Some(_), pgl_core::instance::LoaderKind::Quilt) => Loader::Quilt,
            (Some(_), pgl_core::instance::LoaderKind::LegacyFabric) => Loader::LegacyFabric,
            (Some(_), pgl_core::instance::LoaderKind::Babric) => Loader::Babric,
        }
    }

    /// The core's loader kind of a game with a Fabric-type loader (vanilla has none: Fabric's, the default; a NeoForge
    /// game has no `fabric_loader` at all, its version is `InstanceConfig::neoforge`).
    pub fn kind(self) -> pgl_core::instance::LoaderKind {
        match self {
            Loader::Quilt => pgl_core::instance::LoaderKind::Quilt,
            Loader::LegacyFabric => pgl_core::instance::LoaderKind::LegacyFabric,
            Loader::Babric => pgl_core::instance::LoaderKind::Babric,
            Loader::Vanilla | Loader::Fabric | Loader::NeoForge | Loader::Forge => {
                pgl_core::instance::LoaderKind::Fabric
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameVersion {
    pub id: String,
    pub kind: VersionKind,
    /// `YYYY-MM-DD`.
    pub released: String,
}

/// What the versions screen shows: every version, whether Fabric has a loader for it, and
/// what the instance is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionsInfo {
    /// Every version, and whether Fabric (or Ornithe before 1.14) runs it.
    pub versions: Vec<(GameVersion, bool)>,
    pub current: (String, Loader),
    /// The versions Quilt's meta lists.
    pub quilt: std::collections::HashSet<String>,
    /// The versions NeoForge has a build for, and whether the one a new game gets is a beta.
    pub neoforge: std::collections::HashMap<String, bool>,
    /// The versions Legacy Fabric's meta lists (1.3–1.13.2) and Babric's (b1.7.3).
    pub legacy_fabric: std::collections::HashSet<String>,
    pub babric: std::collections::HashSet<String>,
    /// The versions Forge has a build for (its maven's listing, offered versions only).
    pub forge: std::collections::HashSet<String>,
}

impl VersionsInfo {
    /// Whether `loader` runs Minecraft `id` (every loader wherever its own meta lists the version).
    pub fn offers(&self, id: &str, loader: Loader) -> bool {
        match loader {
            Loader::Vanilla => true,
            Loader::Fabric => (self.versions.iter()).any(|(v, f)| *f && v.id == id),
            Loader::Quilt => self.quilt.contains(id),
            Loader::NeoForge => self.neoforge.contains_key(id),
            Loader::LegacyFabric => self.legacy_fabric.contains(id),
            Loader::Babric => self.babric.contains(id),
            Loader::Forge => self.forge.contains(id),
        }
    }

    /// The loaders Minecraft `id` can be played on, in the loader row's order (Fabric, Vanilla, Quilt, Legacy
    /// Fabric, Babric, NeoForge, Forge).
    pub fn loaders_of(&self, id: &str) -> Vec<Loader> {
        [
            Loader::Fabric,
            Loader::Vanilla,
            Loader::Quilt,
            Loader::LegacyFabric,
            Loader::Babric,
            Loader::NeoForge,
            Loader::Forge,
        ]
        .into_iter()
        .filter(|l| self.offers(id, *l))
        .collect()
    }

    /// Whether the NeoForge a new game of `id` gets is a beta: the pinned one where our NeoForge jar is embedded,
    /// else NeoForge's newest (stable, else beta).
    pub fn neoforge_beta(&self, id: &str) -> bool {
        match pgl_core::neoforge::pinned(id) {
            Some(pin) => pgl_core::neoforge::is_beta(pin),
            None => self.neoforge.get(id).copied().unwrap_or(false),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Modpack {
    pub id: String,
    pub title: Text,
    pub description: Text,
    /// The text card's one short line (`packs.toml` `line`; the description where none is given).
    pub line: Text,
    /// A few key items for the text card („Shadery · Mapa · Voxy”).
    pub chips: Vec<Text>,
    pub minecraft: String,
    pub loader: Loader,
    pub mods: u32,
    /// What it adds, in install order.
    pub items: Vec<PackItem>,
    /// Its Modrinth modpack project, when it has one (`packs.toml` `modrinth`): its game wears that project's icon
    /// . None of today's packs has one: they are our own lists of Modrinth projects.
    pub modrinth: Option<String>,
    /// A VR pack (`packs.toml` `vr`, Vivecraft): shown in the Library's VR section only, with „Wsparcie VR” on.
    pub vr: bool,
    /// Why it stays on [`Self::minecraft`] (`packs.toml` `pinned`): set, its games never move to a newer version.
    pub pinned: Option<String>,
}

/// A Modrinth modpack version shown on Mody before its install ([`LibraryState::modrinth_preview`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModrinthPreview {
    pub project: String,
    pub title: String,
    pub version: addgame::PackVersion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkinModel {
    /// Steve's arms, four pixels wide.
    Classic,
    /// Alex's arms, three pixels wide.
    Slim,
}

/// A 64×64 skin texture, row by row, `0xAARRGGBB`; alpha 0 is transparent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkinTexture(pub Vec<u32>);

impl SkinTexture {
    pub const SIZE: usize = 64;

    pub fn blank() -> Self {
        Self(vec![0; Self::SIZE * Self::SIZE])
    }

    pub fn at(&self, x: usize, y: usize) -> u32 {
        self.0.get(y * Self::SIZE + x).copied().unwrap_or(0)
    }

    /// The face as 8×8 ARGB pixels, rows top down: the hat layer over the head's front, where
    /// the hat has a pixel. The one face extractor (skin list, Home's button, Konto's cards).
    pub fn face(&self) -> Vec<u32> {
        (0..64)
            .map(|i| {
                let (x, y) = (i % 8, i / 8);
                let hat = self.at(40 + x, 8 + y);
                if hat >> 24 != 0 {
                    hat
                } else {
                    self.at(8 + x, 8 + y)
                }
            })
            .collect()
    }

    pub fn fill(&mut self, x: usize, y: usize, w: usize, h: usize, argb: u32) {
        for yy in y..(y + h).min(Self::SIZE) {
            for xx in x..(x + w).min(Self::SIZE) {
                self.0[yy * Self::SIZE + xx] = argb;
            }
        }
    }
}

/// A 64×32 cape texture, row by row, `0xAARRGGBB` (Mojang's cape layout: a `10 × 16 × 1` box
/// unwrapped from the corner (0, 0)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapeTexture(pub Vec<u32>);

impl CapeTexture {
    pub const WIDTH: usize = 64;
    pub const HEIGHT: usize = 32;
    /// The outer side, the one seen from behind the player: `(x, y, width, height)`. The tile
    /// shows it and the 3D preview lays it on the cape's back.
    pub const OUTER: (usize, usize, usize, usize) = (1, 1, 10, 16);

    pub fn blank() -> Self {
        Self(vec![0; Self::WIDTH * Self::HEIGHT])
    }

    pub fn at(&self, x: usize, y: usize) -> u32 {
        if x >= Self::WIDTH {
            return 0;
        }
        self.0.get(y * Self::WIDTH + x).copied().unwrap_or(0)
    }

    pub fn fill(&mut self, x: usize, y: usize, w: usize, h: usize, argb: u32) {
        for yy in y..(y + h).min(Self::HEIGHT) {
            for xx in x..(x + w).min(Self::WIDTH) {
                self.0[yy * Self::WIDTH + xx] = argb;
            }
        }
    }

    /// The outer side ([`Self::OUTER`]) as 10×16 ARGB pixels, rows top down: what a cape's tile shows.
    pub fn outer(&self) -> Vec<u32> {
        let (x0, y0, w, h) = Self::OUTER;
        (0..w * h)
            .map(|i| self.at(x0 + i % w, y0 + i / w))
            .collect()
    }
}

/// Where a skin on the list comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkinSource {
    /// One of the game's default skins, read from the installed client jar.
    Game,
    /// A PNG file of the player's, loaded for a look.
    File,
    /// The choice saved with „Zastosuj” (a file's skin: a default one is its own entry).
    Chosen,
    /// The Minecraft profile's active skin („Twoja skórka”), as the backend last read it.
    Profile,
    /// One of the game's default skins whose picture is not here (no game installed, or a
    /// version without it): listed by name without a head, never previewed or applied.
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skin {
    pub id: String,
    pub name: Text,
    pub source: SkinSource,
    /// The model it is drawn for.
    pub model: SkinModel,
    pub texture: Arc<SkinTexture>,
    /// The texture for the other model, where the game has one (its default skins come in both).
    pub alt: Option<Arc<SkinTexture>>,
    /// Its face for the list ([`SkinTexture::face`] of `texture`), taken once when the skin is
    /// read, so drawing the list reads no texture. `None` for a [`SkinSource::Missing`] entry:
    /// no head is drawn (never a stand-in head).
    pub face: Option<Arc<[u32]>>,
}

impl Skin {
    /// A skin of `texture`, its face taken from it.
    pub fn new(
        id: String,
        name: Text,
        source: SkinSource,
        model: SkinModel,
        texture: SkinTexture,
        alt: Option<SkinTexture>,
    ) -> Self {
        Self {
            id,
            name,
            source,
            model,
            face: Some(texture.face().into()),
            texture: Arc::new(texture),
            alt: alt.map(Arc::new),
        }
    }

    /// The texture to show with `model`.
    pub fn texture_for(&self, model: SkinModel) -> &SkinTexture {
        match &self.alt {
            Some(alt) if model != self.model => alt,
            _ => &self.texture,
        }
    }
}

/// A PNG file „Wczytaj z pliku” offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkinFile {
    pub path: PathBuf,
    pub name: String,
    /// The folder it is in, as shown.
    pub folder: String,
    /// Its face ([`SkinTexture::face`]), read when the list is made; `None` for a file that does
    /// not decode (the list then draws no head).
    pub face: Option<Arc<[u32]>>,
}

/// The face Konto draws for an account without a read skin: one plain square.
pub const PLAIN_FACE: [u32; 64] = [0xff3a_4150; 64];

/// The skins screen's data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkinsInfo {
    pub skins: Vec<Skin>,
    /// The id of the skin chosen now.
    pub current: Option<String>,
    /// Whether the game is installed (its default skins come from its files).
    pub game_installed: bool,
    /// The model saved with the choice.
    pub chosen_model: Option<SkinModel>,
}

// ---- the traits the backends implement ----

/// The instance's mods, shader packs and resource packs, and Modrinth to add them from. The calls
/// that may take long (all but the first two on a real source) are served off the UI thread.
pub trait ModSource: Send + Sync {
    fn installed(&self, instance: &str, kind: ContentKind) -> Result<Vec<InstalledMod>, String>;
    /// „Dodaj plik moda”: a `.jar` of the player's into the game's `mods/` (`pgl_core::modfile`).
    fn add_file(&self, _instance: &str, _path: &Path) -> Outcome {
        Outcome::Failed("—".into())
    }
    /// The `.jar` files gaming mode's „Dodaj plik moda” offers: the Downloads folder's.
    fn mod_files(&self) -> Result<Vec<ModFile>, String> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        Ok(addgame::download_dir(home.as_deref())
            .map(|d| pgl_core::modfile::jars_in(&d))
            .unwrap_or_default()
            .into_iter()
            .map(|(path, size)| ModFile::of(path, size))
            .collect())
    }
    fn set_enabled(&self, instance: &str, id: &str, on: bool) -> Outcome;
    /// A switched-on resource pack one place up (higher priority) or down in the game's list.
    fn order_pack(&self, _instance: &str, _id: &str, _up: bool) -> Outcome {
        Outcome::Failed("—".into())
    }
    fn plan_remove(&self, instance: &str, id: &str) -> Result<RemoveInfo, String>;
    fn remove(&self, instance: &str, id: &str, with_orphans: bool) -> Outcome;
    /// Newer versions of what is installed (every kind).
    fn updates(&self, instance: &str) -> Result<Vec<ModUpdate>, String>;
    /// Updates `ids` (all with an update when empty).
    fn update(&self, instance: &str, ids: &[String], progress: &dyn Fn(ModProgress)) -> Outcome;
    fn search(
        &self,
        instance: &str,
        kind: ContentKind,
        query: &str,
        offset: u32,
    ) -> Result<HitPage, String>;
    fn plan(&self, instance: &str, kind: ContentKind, id: &str) -> Result<ModPlan, String>;
    /// Installs the plan kept under `token` (with its offer when `with_offer`).
    fn install(
        &self,
        instance: &str,
        token: u64,
        with_offer: bool,
        progress: &dyn Fn(ModProgress),
    ) -> Outcome;
    /// Adds a ready pack's projects (and their dependencies) to the instance: what is there
    /// already and what has no version for it are skipped (the outcome names those).
    fn install_pack(
        &self,
        instance: &str,
        items: &[PackItem],
        progress: &dyn Fn(ModProgress),
    ) -> Outcome;
    /// Brings a ready pack's game to the pack's tested set before Play: what is missing is
    /// installed and what has an older version than its pin goes to the pin; nothing else
    /// changes (never a version newer than the pin taken back). When everything matches it
    /// reads only the game folder (no network, no restore point).
    fn sync_pack(
        &self,
        instance: &str,
        items: &[PackItem],
        progress: &dyn Fn(ModProgress),
    ) -> Outcome;
    /// A search hit's icon; `None` when there is none to show (the row keeps an empty space).
    fn icon(&self, url: &str) -> Option<Icon>;
    /// The fixes of the first of `findings` (the pre-flight's mod check), each checked to leave a set that loads.
    fn fixes(
        &self,
        _instance: &str,
        _findings: &[pgl_core::modcheck::Finding],
    ) -> Result<Vec<ModFix>, String> {
        Ok(Vec::new())
    }
    /// Applies a fix of [`ModSource::fixes`].
    fn fix(&self, _instance: &str, _fix: &ModFix, _progress: &dyn Fn(ModProgress)) -> Outcome {
        Outcome::Failed("—".into())
    }
    /// „Przywróć poprzednią”: the entry `id` back to the file its last update replaced.
    fn restore_previous(&self, _instance: &str, _id: &str) -> Outcome {
        Outcome::Failed("—".into())
    }
    /// Whether the content as before the last change is kept (for „Przywróć stan sprzed aktualizacji”).
    fn snapshot(&self, _instance: &str) -> bool {
        false
    }
    /// „Przywróć stan sprzed aktualizacji”.
    fn restore_snapshot(&self, _instance: &str) -> Outcome {
        Outcome::Failed("—".into())
    }
    /// Whether ready pack game `instance` was changed by the player (note 17's migration): not
    /// at the pins it was last brought to (extra, other versions, switched off; missing only once
    /// a sync or install was seen to end exactly at its pins). Never for a game not installed.
    fn pack_changed(&self, _instance: &str, _items: &[PackItem]) -> bool {
        false
    }
    /// Game `instance` moved to its pack's newer Minecraft version (`pgl_core::packmove`): a ready
    /// pack's game, or a game made the player's own from one (its origin). `Done` when no move is due or it went
    /// through; `Failed` when one is due and did not go through: the game is as it was and must not be synced to the
    /// new pins.
    fn move_pack(
        &self,
        _instance: &str,
        _packs: &[Modpack],
        _progress: &dyn Fn(ModProgress),
    ) -> Outcome {
        Outcome::Done
    }
    /// A version move a killed launcher left in `instance`, undone or finished (offline, at the start). `false`: it
    /// cannot be undone yet, the game's folder is not whole and says nothing about the game.
    fn recover_move(&self, _instance: &str) -> bool {
        true
    }
}

/// An instance's server list (its `servers.dat`).
pub trait ServerList: Send + Sync {
    fn servers(&self, instance: &str) -> Result<Vec<Server>, String>;
    fn add(&self, instance: &str, name: &str, address: &str) -> Outcome;
    fn edit(&self, instance: &str, id: &str, name: &str, address: &str) -> Outcome;
    fn remove(&self, instance: &str, id: &str) -> Outcome;
    /// Copy (`moving` false) or move server `id` of `instance` to game `target`'s list. A server whose address the
    /// target lists already is not added twice: nothing changes and the answer says so.
    fn send_to(
        &self,
        instance: &str,
        id: &str,
        target: &str,
        target_minecraft: &str,
        moving: bool,
        lang: crate::i18n::Lang,
    ) -> Outcome {
        // A game before b1.8 keeps no server list.
        if !eras::has_server_list(target_minecraft) {
            return Outcome::Failed(crate::i18n::t(lang, Str::LibNoServerList).to_string());
        }
        let list = match self.servers(instance) {
            Ok(list) => list,
            Err(why) => return Outcome::Failed(why),
        };
        let Some(server) = list.into_iter().find(|s| s.id == id) else {
            return Outcome::Failed(crate::i18n::t(lang, Str::LibServerGone).to_string());
        };
        let there = match self.servers(target) {
            Ok(list) => list,
            Err(why) => return Outcome::Failed(why),
        };
        if (there.iter()).any(|s| s.address.eq_ignore_ascii_case(&server.address)) {
            return Outcome::Note(crate::i18n::t(lang, Str::LibServerThereAlready).to_string());
        }
        let done = match self.add_copy(instance, id, target, target_minecraft, &server) {
            Outcome::Done if moving => self.remove(instance, id),
            other => other,
        };
        if done == Outcome::Done {
            // Xaero's waypoints and map of the server go with it (moved unless the list here still has its key).
            self.follow_data(instance, &server.address, target, &server.address);
        }
        done
    }
    /// Server `server` (entry `id` of `instance`) added to `target`'s list, on Minecraft `target_minecraft`: the
    /// real list copies the whole entry with the keys that version reads ([`eras::entry_key_read`]).
    fn add_copy(
        &self,
        _instance: &str,
        _id: &str,
        target: &str,
        _target_minecraft: &str,
        server: &Server,
    ) -> Outcome {
        self.add(target, &server.name, &server.address)
    }
    /// Xaero's map data of server address `old` in `instance` follows it to `address` in `target` (an address
    /// edited, a server copied or moved); nothing where there is no real game folder (a shot, a test's fake).
    fn follow_data(&self, _instance: &str, _old: &str, _target: &str, _address: &str) {}
    /// The server-list ping: latency in ms and players online/max; `None`: no answer. Slow (the
    /// network): served off the UI thread.
    /// Where the servers of removed packs are kept (note 20); `None`: nowhere (a shot).
    fn kept_file(&self) -> Option<std::path::PathBuf> {
        None
    }
    /// Note 20: `instance`'s servers added to the kept ones (one per address).
    fn keep_all(&self, instance: &str) -> Result<usize, String> {
        let Some(file) = self.kept_file() else {
            return Ok(0);
        };
        // A file there that does not read is never written over (review 5): the caller removes
        // nothing.
        let mut kept: Vec<(String, String)> = match std::fs::read(&file) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("{}: {e}", file.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(format!("{}: {e}", file.display())),
        };
        let mut n = 0;
        for s in self.servers(instance)? {
            if !kept.iter().any(|(_, a)| a.eq_ignore_ascii_case(&s.address)) {
                kept.push((s.name, s.address));
                n += 1;
            }
        }
        let text = serde_json::to_vec_pretty(&kept).map_err(|e| e.to_string())?;
        pgl_core::write_atomic(&file, &text, 0o644).map_err(|e| e.to_string())?;
        Ok(n)
    }
    /// The kept servers: (name, address).
    fn kept(&self) -> Vec<(String, String)> {
        self.kept_file()
            .map(|f| read_kept_servers(&f))
            .unwrap_or_default()
    }
    /// „Dodaj z zachowanych”: the kept servers into `instance`'s list, an address already there
    /// skipped; how many were added.
    fn restore_kept(&self, instance: &str) -> Result<usize, String> {
        let have = self.servers(instance)?;
        let mut n = 0;
        for (name, address) in self.kept() {
            if have
                .iter()
                .any(|s| s.address.eq_ignore_ascii_case(&address))
            {
                continue;
            }
            if let Outcome::Failed(why) = self.add(instance, &name, &address) {
                return Err(why);
            }
            n += 1;
        }
        Ok(n)
    }
    fn ping(&self, address: &str) -> Option<(u32, Option<(u32, u32)>)> {
        let _ = address;
        None
    }
    /// Puts our server at the top of the list once per game folder (`servers::seed_default`);
    /// the samples have it already.
    fn seed_default(&self, instance: &str) -> Outcome {
        let _ = instance;
        Outcome::Done
    }
}

/// An instance's worlds (`saves/`).
pub trait WorldStore: Send + Sync {
    fn worlds(&self, instance: &str) -> Result<Vec<World>, String>;
    /// The worlds of account `uuid`'s own game folder in `instance` (a split player who is not the device's primary
    /// account: `<instance>/players/<uuid>/saves`).
    fn player_worlds(&self, _instance: &str, _uuid: &str) -> Result<Vec<World>, String> {
        Ok(Vec::new())
    }
    fn open_folder(&self, instance: &str, id: &str) -> Outcome;
    fn back_up(&self, instance: &str, id: &str) -> Outcome;
    fn delete(&self, instance: &str, id: &str) -> Outcome;
    /// Copies world `id` of `instance` into `target`'s `saves/` (a new name if it is taken).
    fn copy_to(&self, instance: &str, id: &str, target: &str) -> Outcome;
    /// Moves it there: it leaves `instance`.
    fn move_to(&self, instance: &str, id: &str, target: &str) -> Outcome;
    /// Gives world `id` of `instance` the name it shows (its folder keeps its own).
    fn rename(&self, instance: &str, id: &str, name: &str) -> Outcome;
    /// Whether „Otwórz folder” can work here (a desktop with a file manager).
    fn can_open_folders(&self) -> bool {
        true
    }
    /// Note 20: every folder in `instance`'s `saves/` (its own folders, never a link; one with no
    /// readable `level.dat` too) copied whole into the kept worlds outside `instances/`, each
    /// atomically; the kept ids. A failure (a link or special file inside one too) keeps none of
    /// this call's copies, so the caller removes nothing.
    fn keep_all(&self, _instance: &str) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
    /// World `id` of `instance` alone copied whole into the kept worlds (before it is deleted); its kept id.
    fn keep(&self, _instance: &str, _id: &str) -> Result<String, String> {
        Err("—".into())
    }
    /// The kept worlds, newest name first.
    fn kept(&self) -> Vec<KeptWorld> {
        Vec::new()
    }
    /// Kept world `kept` copied into `instance`'s `saves/` (a new name if taken); the kept copy
    /// stays until it is forgotten.
    fn restore_kept(&self, _kept: &str, _instance: &str) -> Outcome {
        Outcome::Failed("—".into())
    }
    /// The kept copy removed („Usuń zachowany”).
    fn forget_kept(&self, _kept: &str) -> Outcome {
        Outcome::Done
    }
    /// The screenshots of `instance` („Zrzuty ekranu”), newest first.
    fn shots(&self, _instance: &str) -> Result<Vec<Shot>, String> {
        Ok(Vec::new())
    }
    /// Screenshot `name` decoded to fit `w`×`h` (a thumbnail or the big one).
    fn shot_picture(
        &self,
        _instance: &str,
        _name: &str,
        _w: u32,
        _h: u32,
    ) -> Option<addgame::Picture> {
        None
    }
    /// Screenshot `name` removed.
    fn delete_shot(&self, _instance: &str, _name: &str) -> Outcome {
        Outcome::Failed("—".into())
    }
    /// The game's `screenshots/` in the desktop's file manager.
    fn open_shots(&self, _instance: &str) -> Outcome {
        Outcome::Failed("—".into())
    }
    /// The game's own folder (its mods/, saves/, config/) in the file manager.
    fn open_game(&self, _instance: &str) -> Outcome {
        Outcome::Failed("—".into())
    }
    /// The copies of world `world` of `instance` („Kopie”), newest first.
    fn backups(&self, _instance: &str, _world: &str) -> Result<Vec<Backup>, String> {
        Ok(Vec::new())
    }
    /// Copy `path` unpacked into `instance`'s `saves/` as a new world (never over one there).
    fn restore_backup(&self, _instance: &str, _path: &Path) -> Outcome {
        Outcome::Failed("—".into())
    }
    /// Copy `path` removed.
    fn delete_backup(&self, _instance: &str, _path: &Path) -> Outcome {
        Outcome::Failed("—".into())
    }
}

/// Minecraft versions (Mojang's manifest) and loaders (Fabric's meta).
pub trait VersionCatalog: Send + Sync {
    fn versions(&self) -> Result<Vec<GameVersion>, String>;
    fn current(&self, instance: &str) -> Result<(String, Loader), String>;
    fn fabric_supports(&self, version: &str) -> bool;
    /// Whether Quilt's meta lists `version`.
    fn quilt_supports(&self, _version: &str) -> bool {
        false
    }
    /// Whether Legacy Fabric's (`babric`: Babric's) meta lists `version`.
    fn old_fabric_supports(&self, _version: &str, _babric: bool) -> bool {
        false
    }
    /// Whether NeoForge has a build for `version`: `Some(beta)` (the one a new game gets is a beta), `None` when not.
    fn neoforge_supports(&self, _version: &str) -> Option<bool> {
        None
    }
    /// Whether Forge has a build for `version` the launcher installs (`pgl_core::forge::available`).
    fn forge_supports(&self, _version: &str) -> bool {
        false
    }
    /// Forge's maven version for Minecraft `version` and `want` (a build a pack or Prism names, a maven version,
    /// `recommended`): `pgl_core::forge::resolve_version`.
    fn forge_version(&self, version: &str, _want: &str) -> Result<String, String> {
        Err(format!("Forge: not offered for {version}"))
    }
    /// The loader version `version` gets with `loader` (Fabric's newest stable one; `None` for
    /// vanilla). Saving it is the backend's (`Cmd::SaveInstance`), so the next Play installs it.
    fn resolve(&self, version: &str, loader: Loader) -> Result<Option<String>, String>;
    /// The loader version a modpack names for Minecraft `version` (a pack always gets the loader
    /// version it requires, as Prism starts it – never the newest): `want` checked against that loader's own list,
    /// a plain error when the list does not have it (never another version instead). Forge's: its maven version.
    fn pack_loader(&self, version: &str, loader: Loader, want: &str) -> Result<String, String> {
        match loader {
            Loader::Forge => self.forge_version(version, want),
            _ => Ok(want.to_string()),
        }
    }
    /// „Wersja loadera”: every version of game `instance`'s loader for its Minecraft (its meta's list, newest first),
    /// each judged against the game's mods and our pad (`pgl_core::loaderfit`).
    fn loader_list(&self, _instance: &str) -> Result<loaderpick::LoaderList, String> {
        Err("no loader list".into())
    }
    /// What game `instance`'s mods need of its loader's version that its version does not give (the pre-flight's
    /// loader findings, read from its folder): asked after a mod is installed on Mody.
    fn loader_findings(&self, _instance: &str) -> Vec<pgl_core::modcheck::Finding> {
        Vec::new()
    }
}

/// Ready packs; installing one makes an instance of its own (`instances::InstanceStore`).
pub trait ModpackCatalog: Send + Sync {
    fn packs(&self) -> Result<Vec<Modpack>, String>;
}

/// The player's skin: the game's default ones and files, the choice saved locally and the profile's
/// skin as the backend cached it. Uploads and resets are the backend's (`Cmd::SkinUpload`,
/// `Cmd::SkinReset`): it holds the sign-in.
pub trait SkinService: Send + Sync {
    fn skins(&self) -> Result<SkinsInfo, String>;
    /// The PNG files „Wczytaj z pliku” offers.
    fn files(&self) -> Result<Vec<SkinFile>, String>;
    fn load_file(&self, path: &std::path::Path) -> Result<Skin, String>;
    fn apply(&self, skin: &Skin, model: SkinModel) -> Outcome;
}

// ---- requests and their answers ----

/// An action the screens ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// „Wersja loadera”: game `instance` moved to `version` of its loader (`loader`, on Minecraft `minecraft`): saved
    /// as Wersja gry saves a version (`Effect::SaveVersion`), installed by the next Play.
    SetLoader {
        instance: String,
        minecraft: String,
        loader: Loader,
        version: String,
    },
    /// Screenshot `name` of `instance` removed.
    DeleteShot {
        instance: String,
        name: String,
    },
    /// The game's screenshots folder in the file manager.
    OpenShots {
        instance: String,
    },
    /// A game's own folder in the file manager (its menu's „Otwórz folder”).
    OpenGameFolder {
        instance: String,
    },
    /// „Wczytaj z pliku”'s first folder (Pobrane) in the file manager: where a skin file is put.
    OpenSkinFolder {
        path: PathBuf,
    },
    /// „Przywróć” on a copy: unpacked as a new world of `instance`.
    RestoreBackup {
        instance: String,
        path: PathBuf,
    },
    /// A copy removed.
    DeleteBackup {
        instance: String,
        path: PathBuf,
    },
    /// „Dodaj plik moda”: `path` copied into `instance`'s `mods/` (checked against its loader).
    AddModFile {
        instance: String,
        path: PathBuf,
    },
    ToggleMod {
        instance: String,
        id: String,
        on: bool,
    },
    /// A switched-on resource pack one place up (higher priority) or down in the game's list.
    OrderPack {
        instance: String,
        id: String,
        up: bool,
    },
    RemoveMod {
        instance: String,
        id: String,
        with_orphans: bool,
    },
    /// Installs the plan the service keeps under `token`.
    InstallMod {
        instance: String,
        token: u64,
        with_offer: bool,
    },
    /// Updates `ids` (every entry with an update when empty).
    UpdateMods {
        instance: String,
        ids: Vec<String>,
    },
    /// A fix the pre-flight's message offered; Play starts again once it is done.
    FixMods {
        instance: String,
        fix: ModFix,
    },
    /// „Przywróć poprzednią” of the entry `id`.
    RestoreMod {
        instance: String,
        id: String,
    },
    /// „Przywróć stan sprzed aktualizacji”: the whole content as before the last change.
    RestoreSnapshot {
        instance: String,
    },
    /// A ready pack's projects into its own instance again: what is missing installed, what has
    /// a newer version updated (the pack's update and repair).
    /// A ready pack's game brought to the pack's tested set by itself, right before it is
    /// played (ready packs update by themselves; own packs never do).
    SyncPack {
        instance: String,
        pack: String,
        items: Vec<PackItem>,
    },
    /// A game of a ready pack (or the player's copy that follows one) moved to the pack's newer Minecraft version by
    /// itself, when the launcher starts or the Library opens, not only at Play: only the move
    /// (`pgl_core::packmove`: the worlds copied first, staged, one switch), never a Play after it; refused like any
    /// write while a game runs or a Play is on its way; a failure (no network) leaves the game as it was, quietly,
    /// and Play's own [`Act::SyncPack`] tries again.
    MovePack {
        instance: String,
    },
    /// A ready pack as a new instance of its own (its version from the pack, a copy of the
    /// player's options and servers), then its projects installed there.
    NewPackInstance {
        /// Boxed: a pack is far bigger than any other request.
        pack: Box<Modpack>,
    },
    /// A game of the player's own („Stwórz własną paczkę”): his name for it, a release with
    /// Fabric; answered after [`Event::OwnInstance`] with its id.
    NewOwnInstance {
        title: String,
        minecraft: String,
        /// Nowa gra's loader row: Fabric, Vanilla, Quilt or NeoForge, each where the version runs it.
        loader: Loader,
    },
    /// „Wsparcie pada” for every game (the Library's switch; packs v2).
    SetPadSupport {
        on: bool,
    },
    /// „Gra w sieci LAN” for every game (the Library's switch).
    SetLanSupport {
        on: bool,
    },
    /// „Podzielony ekran” of a game of the player's own („Od Playergency”).
    SetSplit {
        instance: String,
        on: bool,
    },
    /// Moje gry showed the one-time notes of games kept from retired packs: they go.
    ForgetRetiredNotes,
    /// Our gamepad mod into a game of the player's own (`on`) or out of it.
    SetPad {
        instance: String,
        on: bool,
    },
    /// „Zrób z tego swoją grę”: an own copy of a ready pack's game, which becomes the current
    /// one; answered after [`Event::Copied`], with the copy's id.
    OwnCopy {
        instance: String,
    },
    /// „Duplikuj” (batch B): a copy of `instance` as a game of the player's own, its worlds only when `worlds`;
    /// the copy is listed, the current game stays.
    Duplicate {
        instance: String,
        worlds: bool,
    },
    /// „Ikona” of a game of the player's own: the mark on a colour, a picture of his own or the Modrinth icon.
    SetIcon {
        instance: String,
        icon: IconPick,
    },
    /// Removes an instance with its worlds and mods (never the default one); its worlds and
    /// servers kept first when asked (note 20): if keeping fails, nothing is removed.
    RemoveInstance {
        id: String,
        keep_worlds: bool,
        keep_servers: bool,
    },
    /// Odinstaluj's other way (note 19): the ready pack's game becomes the player's own in place.
    MakeOwn {
        instance: String,
    },
    /// A kept world into `instance` (note 20).
    RestoreKeptWorld {
        kept: String,
        instance: String,
    },
    /// „Nowa paczka z tym światem”: an own pack on the kept world's Minecraft with the world in
    /// it, which becomes the current one; answered after [`Event::Made`].
    NewPackWithWorld {
        kept: String,
    },
    /// „Usuń zachowany”: the kept copy goes.
    ForgetKeptWorld {
        kept: String,
    },
    /// „Dodaj z zachowanych”: the kept servers into `instance`'s list.
    RestoreKeptServers {
        instance: String,
    },
    RemoveServer {
        instance: String,
        id: String,
    },
    /// Our server at the top of the list, once per game folder (asked when the shell starts and
    /// when Serwery opens, until it went through; refused like every write while a game runs).
    SeedServer {
        instance: String,
    },
    AddServer {
        instance: String,
        name: String,
        address: String,
    },
    EditServer {
        instance: String,
        id: String,
        name: String,
        address: String,
    },
    OpenWorld {
        instance: String,
        id: String,
    },
    BackUpWorld {
        instance: String,
        id: String,
    },
    DeleteWorld {
        instance: String,
        id: String,
        /// A copy kept first in „Zachowane światy” („Zachowaj i\u{a0}usuń”, restorable into any game from Światy):
        /// a copy that fails deletes nothing.
        keep: bool,
    },
    /// The name a world shows (its `level.dat`'s LevelName; the folder keeps its name).
    RenameWorld {
        instance: String,
        id: String,
        name: String,
    },
    /// Copy (`moving` false) or move a server to another instance's list.
    SendServer {
        instance: String,
        id: String,
        target: String,
        moving: bool,
    },
    /// Copy (`moving` false) or move a world to another instance.
    SendWorld {
        instance: String,
        id: String,
        target: String,
        moving: bool,
    },
    SetVersion {
        instance: String,
        version: String,
        loader: Loader,
    },
    ApplySkin {
        skin: Box<Skin>,
        model: SkinModel,
    },
    /// „Dodaj grę” → Modrinth: version `version` of modpack `project` as a new game of the player's own, which
    /// becomes the chosen one; answered after [`Event::Made`].
    NewModpack {
        project: String,
        version: String,
    },
    /// A game's pack (Modrinth, CurseForge, ATLauncher) moved to `version` (worlds, options and changed files kept).
    /// `moves`: that version is for a newer Minecraft and the player was told – the worlds are copied first and the
    /// game moves to it ([`addgame::GameSource::update_moving`]).
    UpdateModpack {
        instance: String,
        version: String,
        moves: bool,
    },
    /// „Dodaj grę” → Import: a `.mrpack`, a zip or a folder (Prism, MultiMC, `.minecraft`) as a new game; answered
    /// after [`Event::Made`].
    Import {
        path: PathBuf,
    },
    /// „Pobierz ręcznie”: a file's page in the desktop's browser (`https` only; a desktop, `pgl_core::os::open`).
    OpenLink {
        url: String,
    },
    /// A game as a `.mrpack` in the Downloads folder (its worlds when `worlds`).
    Export {
        instance: String,
        worlds: bool,
    },
}

impl Request {
    /// The game whose files it reads or writes, when it is about one game.
    pub fn game(&self) -> Option<&str> {
        match self {
            Request::Mods { instance, .. }
            | Request::Updates { instance }
            | Request::Snapshot { instance }
            | Request::Servers { instance }
            | Request::Worlds { instance } => Some(instance),
            Request::Act(act) => act.game(),
            _ => None,
        }
    }
}

impl Act {
    /// The game whose files a change of one game writes (not a removal, a copy or a pack's own
    /// steps: those find their game themselves).
    pub fn game(&self) -> Option<&str> {
        match self {
            Act::SetPad { instance, .. }
            | Act::SetIcon { instance, .. }
            | Act::SetSplit { instance, .. }
            | Act::RestoreKeptWorld { instance, .. }
            | Act::RestoreKeptServers { instance }
            | Act::RemoveServer { instance, .. }
            | Act::SeedServer { instance }
            | Act::AddServer { instance, .. }
            | Act::EditServer { instance, .. }
            | Act::OpenWorld { instance, .. }
            | Act::BackUpWorld { instance, .. }
            | Act::DeleteWorld { instance, .. }
            | Act::RenameWorld { instance, .. }
            | Act::SendWorld { instance, .. }
            | Act::SendServer { instance, .. }
            | Act::UpdateModpack { instance, .. }
            | Act::Export { instance, .. }
            | Act::SetVersion { instance, .. }
            | Act::SetLoader { instance, .. }
            | Act::AddModFile { instance, .. }
            | Act::RestoreBackup { instance, .. } => Some(instance),
            _ => self.instance(),
        }
    }

    /// Whether it changes a game's mods, shader or resource packs (on a ready pack's game: in an
    /// own copy instead, note 17).
    pub fn changes_mods(&self) -> bool {
        matches!(
            self,
            Act::ToggleMod { .. }
                | Act::OrderPack { .. }
                | Act::RemoveMod { .. }
                | Act::InstallMod { .. }
                | Act::UpdateMods { .. }
                | Act::FixMods { .. }
                | Act::RestoreMod { .. }
                | Act::RestoreSnapshot { .. }
        )
    }

    /// The game a change of [`Act::changes_mods`] is for.
    pub fn instance(&self) -> Option<&str> {
        match self {
            Act::ToggleMod { instance, .. }
            | Act::OrderPack { instance, .. }
            | Act::RemoveMod { instance, .. }
            | Act::InstallMod { instance, .. }
            | Act::UpdateMods { instance, .. }
            | Act::FixMods { instance, .. }
            | Act::RestoreMod { instance, .. }
            | Act::RestoreSnapshot { instance } => Some(instance),
            _ => None,
        }
    }

    /// The same change for game `to`.
    pub fn on(mut self, to: &str) -> Self {
        match &mut self {
            Act::ToggleMod { instance, .. }
            | Act::OrderPack { instance, .. }
            | Act::RemoveMod { instance, .. }
            | Act::InstallMod { instance, .. }
            | Act::UpdateMods { instance, .. }
            | Act::FixMods { instance, .. }
            | Act::RestoreMod { instance, .. }
            | Act::RestoreSnapshot { instance } => *instance = to.to_string(),
            _ => {}
        }
        self
    }

    /// Whether it changes files the running game uses too (its server list, its worlds).
    pub fn writes_game_files(&self) -> bool {
        matches!(
            self,
            Act::RemoveServer { .. }
                | Act::SendServer { .. }
                | Act::SeedServer { .. }
                | Act::NewPackInstance { .. }
                | Act::NewOwnInstance { .. }
                | Act::SetPad { .. }
                | Act::RemoveInstance { .. }
                | Act::OwnCopy { .. }
                | Act::Duplicate { .. }
                | Act::MakeOwn { .. }
                | Act::RestoreKeptWorld { .. }
                | Act::NewPackWithWorld { .. }
                | Act::RestoreKeptServers { .. }
                | Act::AddServer { .. }
                | Act::EditServer { .. }
                | Act::DeleteWorld { .. }
                | Act::RenameWorld { .. }
                | Act::BackUpWorld { .. }
                | Act::RestoreBackup { .. }
                | Act::SendWorld { .. }
                | Act::ToggleMod { .. }
                | Act::OrderPack { .. }
                | Act::RemoveMod { .. }
                | Act::InstallMod { .. }
                | Act::UpdateMods { .. }
                | Act::FixMods { .. }
                | Act::RestoreMod { .. }
                | Act::RestoreSnapshot { .. }
                | Act::AddModFile { .. }
                | Act::SyncPack { .. }
                | Act::MovePack { .. }
                | Act::NewModpack { .. }
                | Act::UpdateModpack { .. }
                | Act::Import { .. }
        )
    }
}

/// What the screens ask the services for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// The kept worlds (note 20).
    KeptWorlds,
    /// How many servers are kept (note 20).
    KeptServers,
    Mods {
        instance: String,
        kind: ContentKind,
    },
    Search {
        instance: String,
        kind: ContentKind,
        query: String,
        offset: u32,
    },
    /// Newer versions of the installed content (the network).
    Updates {
        instance: String,
    },
    /// Whether the content as before the last change is kept.
    Snapshot {
        instance: String,
    },
    PlanInstall {
        instance: String,
        kind: ContentKind,
        id: String,
    },
    PlanRemove {
        instance: String,
        id: String,
    },
    /// A search hit's icon (the network).
    Icon {
        url: String,
    },
    /// The fixes of mods that cannot load together (the network: the solver downloads versions to read them).
    ModFixes {
        instance: String,
        findings: Vec<pgl_core::modcheck::Finding>,
    },
    Servers {
        instance: String,
    },
    /// [`LibraryState::split_player_worlds`].
    PlayerWorlds {
        instance: String,
        uuid: String,
    },
    Worlds {
        instance: String,
    },
    /// Every instance (Moje gry, the chooser, where a world can go).
    Instances,
    Versions {
        instance: String,
    },
    /// „Wersja loadera”'s list of game `instance`.
    LoaderVersions {
        instance: String,
    },
    /// After an install on Mody: does a mod of game `instance` need another loader version?
    LoaderCheck {
        instance: String,
    },
    Packs,
    Skins,
    /// The files „Wczytaj z pliku” offers.
    SkinFiles,
    /// The `.jar` files „Plik moda” offers.
    ModFiles,
    /// The screenshots of `instance`.
    Shots {
        instance: String,
    },
    /// Screenshot `name` of `instance`, a thumbnail or (`big`) the one shown.
    ShotPicture {
        instance: String,
        name: String,
        big: bool,
    },
    /// The copies of world `world` of `instance`.
    Backups {
        instance: String,
        world: String,
    },
    LoadSkin {
        path: PathBuf,
    },
    /// The server-list ping of one address (slow).
    Ping {
        address: String,
    },
    /// „Dodaj grę” → Modrinth, CurseForge or ATLauncher: modpacks (`minecraft`: only with a version for it; `all`:
    /// every loader).
    PackSearch {
        source: addgame::PackSource,
        query: String,
        minecraft: Option<String>,
        all: bool,
        /// The hits already listed (0: a new search; else the next page of the same one).
        offset: u32,
    },
    /// A modpack's page.
    PackPage {
        id: String,
    },
    /// A gallery picture (the network).
    Picture {
        url: String,
    },
    /// Prism Launcher and MultiMC instances found in their usual folders.
    Found,
    /// What a picked file or folder is.
    Detect {
        path: PathBuf,
    },
    /// Newer versions of the games' Modrinth packs (the network).
    PackUpdates,
    /// A Modrinth modpack version's mods, shader and resource packs before its install (its `.mrpack`, kept for the
    /// install).
    PackContents {
        project: String,
        version: String,
    },
    /// Game `instance`'s kept Modrinth icon, for „Ikona z Modrintha”.
    ModrinthIcon {
        instance: String,
    },
    Act(Act),
}

/// The services' answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Mods {
        kind: ContentKind,
        result: Result<Vec<InstalledMod>, String>,
    },
    /// A page of a search; it belongs to the search with that kind, text and offset.
    Hits {
        kind: ContentKind,
        query: String,
        offset: u32,
        result: Result<HitPage, String>,
    },
    Updates(Result<Vec<ModUpdate>, String>),
    Snapshot(bool),
    ModFixes {
        instance: String,
        result: Result<Vec<ModFix>, String>,
    },
    Plan(Result<ModPlan, String>),
    RemovePlan(Result<RemoveInfo, String>),
    /// An install or an update going on.
    Progress(ModProgress),
    Icon {
        url: String,
        icon: Option<std::sync::Arc<Icon>>,
    },
    /// The version chosen on Wersja gry for `instance` with its loader version: the state saves it.
    VersionChosen {
        instance: String,
        /// The loader asked for (Vanilla, Fabric or Quilt).
        loader: Loader,
        result: Result<(String, Option<String>), String>,
    },
    /// Game `instance`'s servers (Serwery lists every game's; the chosen game's are also `LibraryState::servers`).
    Servers {
        instance: String,
        result: Result<Vec<Server>, String>,
    },
    /// Game `instance`'s worlds (as [`Event::Servers`]).
    Worlds {
        instance: String,
        result: Result<Vec<World>, String>,
    },
    /// [`Request::PlayerWorlds`]' answer.
    PlayerWorlds {
        instance: String,
        uuid: String,
        result: Result<Vec<World>, String>,
    },
    Instances(Result<Vec<Instance>, String>),
    /// A game of the player's own was made with this id (its [`Act::NewOwnInstance`]'s answer
    /// follows).
    OwnInstance(String),
    /// A pack was made for the player (a kept world's new pack): it is the chosen game.
    Made(String),
    /// The kept worlds (note 20).
    KeptWorlds(Vec<KeptWorld>),
    /// How many servers are kept (note 20).
    KeptServers(usize),
    /// Game `from` (a ready pack's) was copied into the player's own game `to` (its
    /// [`Act::OwnCopy`] or the change that made it comes next): the screens move to the copy.
    Copied {
        from: String,
        to: String,
    },
    Versions(Result<VersionsInfo, String>),
    LoaderVersions(Result<loaderpick::LoaderList, String>),
    LoaderCheck {
        instance: String,
        findings: Vec<pgl_core::modcheck::Finding>,
    },
    Packs(Result<Vec<Modpack>, String>),
    Skins(Result<SkinsInfo, String>),
    SkinFiles(Result<Vec<SkinFile>, String>),
    ModFiles(Result<Vec<ModFile>, String>),
    Backups(Result<Vec<Backup>, String>),
    Shots(Result<Vec<Shot>, String>),
    ShotPicture {
        instance: String,
        name: String,
        big: bool,
        picture: Option<Arc<addgame::Picture>>,
    },
    /// The desktop's chooser answered „Dodaj plik moda” (`None`: nothing chosen).
    ModFilePicked(Option<PathBuf>),
    SkinLoaded(Result<Skin, String>),
    Ping {
        address: String,
        answer: Option<(u32, Option<(u32, u32)>)>,
    },
    /// Modpacks found for this search.
    PackHits {
        source: addgame::PackSource,
        query: String,
        /// The search's filters, so a late page of an older filter is dropped.
        minecraft: Option<String>,
        all: bool,
        offset: u32,
        result: Result<addgame::PackHits, String>,
    },
    PackPage(Result<addgame::PackPage, String>),
    Picture {
        url: String,
        picture: Option<Arc<addgame::Picture>>,
    },
    /// The instances found in other launchers, and whether CurseForge is offered (a build with its key).
    Found {
        list: Vec<addgame::ImportInfo>,
        curseforge: bool,
    },
    Detected(Result<addgame::ImportInfo, String>),
    PackUpdates(Vec<addgame::PackUpdate>),
    /// [`Request::PackContents`]'s answer: the pack's items (ids are Modrinth projects, else paths).
    PackContents {
        project: String,
        version: String,
        result: Result<Vec<PackItem>, String>,
    },
    /// [`Request::ModrinthIcon`]'s answer: the kept icon and whether the game wears it.
    ModrinthIcon {
        instance: String,
        icon: Option<(IconPixels, bool)>,
    },
    /// The desktop's file chooser answered (`None`: closed without a choice). From the shell, not the services.
    Picked(Option<PathBuf>),
    /// The file chooser could not open (no desktop portal): why.
    PickFailed(String),
    /// The file chooser of „Ikona” answered (`None`: closed without a choice). From the shell.
    LogoPicked(Option<PathBuf>),
    Answer(Act, Outcome),
}

/// Mody and Wersja gry when their client could not be made: every list fails and every action
/// fails with the reason (in both languages: the service cannot know the UI's).
pub struct Unreachable(String);

impl Unreachable {
    pub fn new(why: &str) -> Self {
        Self(format!(
            "Nie można połączyć się z\u{a0}serwisem / The service cannot be reached: {why}"
        ))
    }
    fn no<T>(&self) -> Result<T, String> {
        Err(self.0.clone())
    }
    fn fail(&self) -> Outcome {
        Outcome::Failed(self.0.clone())
    }
}

impl ModSource for Unreachable {
    fn installed(&self, _: &str, _: ContentKind) -> Result<Vec<InstalledMod>, String> {
        self.no()
    }
    fn set_enabled(&self, _: &str, _: &str, _: bool) -> Outcome {
        self.fail()
    }
    fn plan_remove(&self, _: &str, _: &str) -> Result<RemoveInfo, String> {
        self.no()
    }
    fn remove(&self, _: &str, _: &str, _: bool) -> Outcome {
        self.fail()
    }
    fn updates(&self, _: &str) -> Result<Vec<ModUpdate>, String> {
        self.no()
    }
    fn update(&self, _: &str, _: &[String], _: &dyn Fn(ModProgress)) -> Outcome {
        self.fail()
    }
    fn search(&self, _: &str, _: ContentKind, _: &str, _: u32) -> Result<HitPage, String> {
        self.no()
    }
    fn plan(&self, _: &str, _: ContentKind, _: &str) -> Result<ModPlan, String> {
        self.no()
    }
    fn install(&self, _: &str, _: u64, _: bool, _: &dyn Fn(ModProgress)) -> Outcome {
        self.fail()
    }
    fn sync_pack(&self, _: &str, _: &[PackItem], _: &dyn Fn(ModProgress)) -> Outcome {
        self.fail()
    }
    fn install_pack(&self, _: &str, _: &[PackItem], _: &dyn Fn(ModProgress)) -> Outcome {
        self.fail()
    }
    fn icon(&self, _: &str) -> Option<Icon> {
        None
    }
}

impl VersionCatalog for Unreachable {
    fn versions(&self) -> Result<Vec<GameVersion>, String> {
        self.no()
    }
    fn current(&self, _: &str) -> Result<(String, Loader), String> {
        self.no()
    }
    fn fabric_supports(&self, _: &str) -> bool {
        false
    }
    fn resolve(&self, _: &str, _: Loader) -> Result<Option<String>, String> {
        self.no()
    }
}

/// One service of each kind.
#[derive(Clone)]
pub struct Services {
    pub mods: Arc<dyn ModSource>,
    pub servers: Arc<dyn ServerList>,
    pub worlds: Arc<dyn WorldStore>,
    pub versions: Arc<dyn VersionCatalog>,
    pub packs: Arc<dyn ModpackCatalog>,
    pub skins: Arc<dyn SkinService>,
    pub instances: Arc<dyn instances::InstanceStore>,
    /// „Dodaj grę”: Modrinth's modpacks, Import, export.
    pub games: Arc<dyn addgame::GameSource>,
    /// The language the real services' texts are in (the shell keeps it current).
    pub lang: Arc<LangCell>,
    /// Whether slow requests ([`Services::slow`]) are served off the UI thread: the real
    /// services; the samples answer at once.
    pub background: bool,
    /// The folders „Wczytaj z pliku” lists, as shown.
    pub import_dirs: Vec<String>,
    /// Note 17's start migration ran in this run (it runs once, before the first listing of the
    /// games and before any ready pack's sync).
    pub migrated: Arc<Mutex<bool>>,
    /// When this run started: an own-pack copy's temp folder older than that was left by a run
    /// that stopped half way (review 7).
    pub started: std::time::SystemTime,
}

impl std::fmt::Debug for Services {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Services")
    }
}

impl Services {
    /// Game `id`'s Minecraft version as the games' store has it (empty when it is not listed: a game not made yet).
    fn minecraft_of(&self, id: &str) -> String {
        (self.instances.instances().ok().into_iter().flatten())
            .find(|i| i.id == id)
            .map(|i| i.minecraft)
            .unwrap_or_default()
    }

    /// Whether game `id` keeps a server list ([`eras::has_server_list`]).
    fn has_server_list(&self, id: &str) -> bool {
        eras::has_server_list(&self.minecraft_of(id))
    }

    /// The samples a demo shows ([`fake`]), with the real skin service over a made-up jar
    /// ([`skins::demo_jar`]) in the demo's throw-away folder `scratch`, so Skórka lists skins with
    /// their heads. Without the jar (it could not be written) the plain samples.
    pub fn demo(scratch: &Path) -> Self {
        let svc = Self::fake();
        let jar = scratch.join("demo-skins.jar");
        if skins::demo_jar(&jar).is_err() {
            return svc;
        }
        let skins = skins::GameSkins::new(
            Arc::new(move || Some(jar.clone())),
            scratch,
            Vec::new(),
            svc.lang.clone(),
        );
        Self {
            skins: Arc::new(skins),
            ..svc
        }
    }

    /// The sample services of [`fake`].
    pub fn fake() -> Self {
        Self {
            mods: Arc::new(fake::FakeMods::default()),
            servers: Arc::new(fake::FakeServers::default()),
            worlds: Arc::new(fake::FakeWorlds::default()),
            versions: Arc::new(fake::FakeVersions::default()),
            packs: Arc::new(packs::ReadyPacks),
            skins: Arc::new(fake::FakeSkins),
            instances: Arc::new(fake::FakeInstances::default()),
            games: Arc::new(addgame::FakeGames::default()),
            lang: Arc::new(LangCell::default()),
            background: false,
            import_dirs: Vec::new(),
            migrated: Arc::new(Mutex::new(false)),
            started: std::time::SystemTime::now(),
        }
    }

    /// The real services (instances, servers, worlds, skins, Mody, Wersja gry; the ready packs
    /// are built in) on each instance's game folder (`dirs`), the samples for split screen.
    /// `jar`: the installed client jar, asked each time.
    pub fn real(
        game_dirs: instances::GameDirs,
        jar: skins::JarPath,
        open_folders: bool,
        home: Option<&std::path::Path>,
    ) -> Self {
        let lang = Arc::new(LangCell::default());
        let layout = &game_dirs.layout().clone();
        let data_dir = layout.root();
        let dirs = skins::import_dirs(home, data_dir);
        let fake = Self::fake();
        let ep = pgl_core::Endpoints::default();
        // Without a runtime or a client (never seen) the pages say so: never the samples as if
        // they were the player's.
        let mods: Arc<dyn ModSource> = match modrinth::ModrinthMods::new(
            game_dirs.clone(),
            &ep,
            pgl_core::ClientOpts::default(),
            lang.clone(),
        ) {
            Ok(m) => Arc::new(m),
            Err(why) => Arc::new(Unreachable::new(&why)),
        };
        let versions: Arc<dyn VersionCatalog> =
            match versions::GameVersions::new(layout.clone(), ep, lang.clone()) {
                Ok(v) => Arc::new(v.with_dirs(game_dirs.clone())),
                Err(why) => Arc::new(Unreachable::new(&why)),
            };
        let instances: Arc<dyn instances::InstanceStore> = Arc::new(instances::GameInstances::new(
            game_dirs.clone(),
            lang.clone(),
        ));
        let games: Arc<dyn addgame::GameSource> = match addgame::RealGames::new(
            game_dirs.clone(),
            instances.clone(),
            versions.clone(),
            lang.clone(),
            home,
        ) {
            Ok(g) => Arc::new(g),
            Err(why) => Arc::new(Unreachable::new(&why)),
        };
        Self {
            import_dirs: dirs.iter().map(|d| d.display().to_string()).collect(),
            servers: Arc::new(servers::DatServers::of(game_dirs.clone(), lang.clone())),
            worlds: Arc::new(worlds::SavesFolder::of(
                game_dirs.clone(),
                lang.clone(),
                open_folders,
            )),
            instances,
            games,
            skins: Arc::new(skins::GameSkins::new(jar, data_dir, dirs, lang.clone())),
            mods,
            versions,
            lang,
            background: true,
            ..fake
        }
    }

    /// Whether `request` may take long (the network, a walk of a world's files, a zip, a scan
    /// that hashes the mods): the shell serves it off the UI thread when
    /// [`Services::background`] says so.
    pub fn slow(request: &Request) -> bool {
        matches!(
            request,
            Request::Ping { .. }
                | Request::Servers { .. }
                | Request::Instances
                | Request::Worlds { .. }
                | Request::PlayerWorlds { .. }
                | Request::Versions { .. }
                | Request::LoaderVersions { .. }
                | Request::LoaderCheck { .. }
                | Request::Mods { .. }
                | Request::Search { .. }
                | Request::Updates { .. }
                | Request::PlanInstall { .. }
                | Request::PlanRemove { .. }
                | Request::Icon { .. }
                | Request::ModFixes { .. }
                | Request::Snapshot { .. }
                | Request::KeptWorlds
                | Request::KeptServers
                | Request::PackSearch { .. }
                | Request::PackPage { .. }
                | Request::Picture { .. }
                | Request::Found
                | Request::Detect { .. }
                | Request::PackUpdates
                | Request::PackContents { .. }
                | Request::Act(
                    Act::NewModpack { .. }
                        | Act::UpdateModpack { .. }
                        | Act::Import { .. }
                        | Act::Export { .. }
                )
                | Request::Act(
                    Act::FixMods { .. } | Act::RestoreMod { .. } | Act::RestoreSnapshot { .. }
                )
                | Request::Skins
                | Request::SkinFiles
                | Request::ModFiles
                | Request::Backups { .. }
                | Request::Shots { .. }
                | Request::ShotPicture { .. }
                | Request::LoadSkin { .. }
                | Request::Act(
                    Act::BackUpWorld { .. }
                        | Act::DeleteWorld { .. }
                        | Act::RenameWorld { .. }
                        | Act::ApplySkin { .. }
                        | Act::AddServer { .. }
                        | Act::EditServer { .. }
                        | Act::RemoveServer { .. }
                        | Act::SendServer { .. }
                        | Act::ToggleMod { .. }
                        | Act::OrderPack { .. }
                        | Act::AddModFile { .. }
                        | Act::RestoreBackup { .. }
                        | Act::DeleteBackup { .. }
                        | Act::RemoveMod { .. }
                        | Act::InstallMod { .. }
                        | Act::UpdateMods { .. }
                        | Act::SyncPack { .. }
                        | Act::MovePack { .. }
                        | Act::NewPackInstance { .. }
                        | Act::NewOwnInstance { .. }
                        | Act::SetPad { .. }
                        | Act::SetPadSupport { .. }
                        | Act::SetLanSupport { .. }
                        | Act::RemoveInstance { .. }
                        | Act::OwnCopy { .. }
                        | Act::Duplicate { .. }
                        | Act::MakeOwn { .. }
                        | Act::RestoreKeptWorld { .. }
                        | Act::NewPackWithWorld { .. }
                        | Act::ForgetKeptWorld { .. }
                        | Act::RestoreKeptServers { .. }
                        | Act::SendWorld { .. }
                        | Act::SetVersion { .. }
                        | Act::SetLoader { .. }
                )
        )
    }

    /// A ready pack into an instance of its own: the Fabric loader for the pack's version (the
    /// newest stable one), the instance made with the player's options and servers, then the
    /// pack's projects installed there. A failure before the instance is made leaves none; one
    /// during the install leaves the instance listed with what was installed, and installing the
    /// pack again („Aktualizuj i napraw”) completes it.
    fn new_pack_instance(&self, pack: &Modpack, progress: &dyn Fn(ModProgress)) -> Outcome {
        let fabric = match self.versions.resolve(&pack.minecraft, pack.loader) {
            Ok(f) => f,
            Err(why) => return Outcome::Failed(why),
        };
        let id = match self.instances.create(pack, fabric) {
            Ok(id) => id,
            Err(why) => return Outcome::Failed(why),
        };
        if let Some(project) = &pack.modrinth {
            self.wear_modpack_icon(&id, project);
        }
        self.mods.install_pack(&id, &pack.items, progress)
    }

    /// The ready pack game `id` was made for, as this launcher ships it (`None`: no such pack, or an own game).
    fn ready_pack_of(&self, id: &str) -> Option<Modpack> {
        let pack = self.instances.pack_of(id)?;
        (self.packs.packs().ok()?.into_iter()).find(|p| p.id == pack)
    }

    /// Game `id`, made from Modrinth modpack `project`, wears the pack's own icon, kept apart from
    /// any pick of the player's own (`instances::MODRINTH_ICON_PNG`). Best effort: no
    /// icon, no network or a picture that does not decode leaves the default one, and the game is made all the same.
    fn wear_modpack_icon(&self, id: &str, project: &str) {
        if let Some(icon) = self.games.modpack_icon(project) {
            let _ = self.instances.keep_modrinth_icon(id, &icon);
        }
    }

    /// A game of the player's own: Fabric's newest stable loader for the version (never a pin to the loader our gamepad mod was built with – the mod's own
    /// `fabricloader >=…` decides where it fits, `pgl_core::pad::applies`); then the instance with
    /// the player's options and servers and our mod. Its id, when it was made.
    ///
    /// Before 1.14 the loader is Ornithe's (the launcher picks it, no choice for the player), with
    /// the pad jar where one is built; the seven ids Ornithe has no jar of (rd-*, c0.0.11a, c0.0.13a) get it too, on our
    /// own intermediary (`pgl_core::ornithe::OwnGame`). When Fabric's
    /// list cannot be read on the pad's own version, the loader the pad was built with stands in
    /// (B2 review: a network failure made no game at all).
    ///
    /// Quilt or NeoForge (Nowa gra's loader row): the game is made with the loader's version in its `instance.toml`,
    /// as Wersja gry saves one. Never made vanilla and saved later: Mody opens on the new game at once and would
    /// browse a vanilla game: its list stayed empty until the first Play.
    fn new_own_instance(
        &self,
        title: &str,
        minecraft: &str,
        chosen: Loader,
    ) -> (Option<String>, Outcome) {
        if matches!(
            chosen,
            Loader::Quilt
                | Loader::NeoForge
                | Loader::Forge
                | Loader::LegacyFabric
                | Loader::Babric
        ) {
            let v = match self.versions.resolve(minecraft, chosen) {
                Ok(Some(v)) => v,
                Ok(None) => return (None, Outcome::Failed(format!("{chosen:?}: no version"))),
                Err(why) => return (None, Outcome::Failed(why)),
            };
            return match self.instances.create_own(title, minecraft, chosen, Some(v)) {
                Ok(id) => (Some(id), Outcome::Done),
                Err(why) => (None, Outcome::Failed(why)),
            };
        }
        self.new_fabric_instance(title, minecraft, chosen)
    }

    /// [`Self::new_own_instance`] on Fabric (where it runs) or vanilla (`chosen` Vanilla).
    fn new_fabric_instance(
        &self,
        title: &str,
        minecraft: &str,
        chosen: Loader,
    ) -> (Option<String>, Outcome) {
        let ours = minecraft == pgl_core::pad::MINECRAFT;
        let loader =
            if chosen != Loader::Vanilla && (ours || self.versions.fabric_supports(minecraft)) {
                Loader::Fabric
            } else {
                Loader::Vanilla
            };
        let fabric = match self.versions.resolve(minecraft, loader) {
            Ok(f) => f,
            Err(_) if ours => Some(pgl_core::pad::LOADER.to_string()),
            Err(why) => return (None, Outcome::Failed(why)),
        };
        match self.instances.create_own(title, minecraft, loader, fabric) {
            Ok(id) => (Some(id), Outcome::Done),
            Err(why) => (None, Outcome::Failed(why)),
        }
    }

    /// What an action does, by the service it belongs to.
    fn run(&self, act: &Act, progress: &dyn Fn(ModProgress)) -> Outcome {
        match act {
            Act::ToggleMod { instance, id, on } => self.mods.set_enabled(instance, id, *on),
            Act::OrderPack { instance, id, up } => self.mods.order_pack(instance, id, *up),
            Act::RemoveMod {
                instance,
                id,
                with_orphans,
            } => self.mods.remove(instance, id, *with_orphans),
            Act::InstallMod {
                instance,
                token,
                with_offer,
            } => self.mods.install(instance, *token, *with_offer, progress),
            Act::UpdateMods { instance, ids } => self.mods.update(instance, ids, progress),
            Act::FixMods { instance, fix } => self.mods.fix(instance, fix, progress),
            Act::RestoreMod { instance, id } => self.mods.restore_previous(instance, id),
            Act::RestoreSnapshot { instance } => self.mods.restore_snapshot(instance),
            // A move to the pack's newer Minecraft version first; a ready pack's game is synced only on the pack's
            // version (a move that did not go through leaves it as it was for this Play). A game of the player's own
            // (`pack` empty) only follows its pack's version.
            Act::SyncPack {
                instance,
                pack,
                items,
            } => {
                let packs = self.packs.packs().unwrap_or_default();
                match self.mods.move_pack(instance, &packs, progress) {
                    Outcome::Failed(why) => Outcome::Failed(why),
                    _ if pack.is_empty() => Outcome::Done,
                    _ => self.mods.sync_pack(instance, items, progress),
                }
            }
            Act::MovePack { instance } => {
                let packs = self.packs.packs().unwrap_or_default();
                self.mods.move_pack(instance, &packs, progress)
            }
            Act::NewPackInstance { pack } => self.new_pack_instance(pack, progress),
            // Answered above, with the new id first.
            Act::NewOwnInstance { .. } => Outcome::Done,
            // Answered in `serve_into`, with the copy's id first.
            Act::OwnCopy { .. } => Outcome::Done,
            Act::Duplicate { instance, worlds } => {
                match self.instances.duplicate(instance, *worlds) {
                    Ok(_) => Outcome::Done,
                    Err(why) => Outcome::Failed(why),
                }
            }
            Act::SetPad { instance, on } => self.instances.set_pad(instance, *on),
            Act::SetPadSupport { on } => self.instances.set_pad_support(*on),
            Act::SetLanSupport { on } => self.instances.set_lan_support(*on),
            Act::SetSplit { instance, on } => self.instances.set_split(instance, *on),
            Act::SetIcon { instance, icon } => self.instances.set_icon(instance, icon),
            Act::ForgetRetiredNotes => {
                self.instances.forget_retired_notes();
                Outcome::Done
            }
            Act::RemoveInstance {
                id,
                keep_worlds,
                keep_servers,
            } => self.remove_instance(id, *keep_worlds, *keep_servers),
            Act::MakeOwn { instance } => self.instances.make_own(instance),
            Act::RestoreKeptWorld { kept, instance } => self.restore_kept_world(kept, instance),
            // Answered in `serve_into`, with the new pack's id first.
            Act::NewPackWithWorld { .. } => Outcome::Done,
            Act::ForgetKeptWorld { kept } => self.worlds.forget_kept(kept),
            Act::RestoreKeptServers { instance } => match self.servers.restore_kept(instance) {
                Ok(0) => Outcome::Note(self.say_lang(
                    "Te serwery już są na liście.",
                    "Those servers are on the list already.",
                )),
                Ok(_) => Outcome::Done,
                Err(why) => Outcome::Failed(why),
            },
            Act::RemoveServer { instance, id } => self.servers.remove(instance, id),
            // No list to put our server on before b1.8.
            Act::SeedServer { instance } if !self.has_server_list(instance) => Outcome::Done,
            Act::SeedServer { instance } => self.servers.seed_default(instance),
            Act::AddServer {
                instance,
                name,
                address,
            } => self.servers.add(instance, name, address),
            Act::EditServer {
                instance,
                id,
                name,
                address,
            } => self.servers.edit(instance, id, name, address),
            Act::OpenWorld { instance, id } => self.worlds.open_folder(instance, id),
            Act::BackUpWorld { instance, id } => self.worlds.back_up(instance, id),
            Act::AddModFile { instance, path } => self.mods.add_file(instance, path),
            Act::RestoreBackup { instance, path } => self.worlds.restore_backup(instance, path),
            Act::DeleteShot { instance, name } => self.worlds.delete_shot(instance, name),
            Act::OpenShots { instance } => self.worlds.open_shots(instance),
            Act::OpenSkinFolder { path } => worlds::open_dir(path),
            Act::OpenGameFolder { instance } => self.worlds.open_game(instance),
            Act::DeleteBackup { instance, path } => self.worlds.delete_backup(instance, path),
            Act::DeleteWorld { instance, id, keep } => {
                if *keep && let Err(why) = self.worlds.keep(instance, id) {
                    return Outcome::Failed(why);
                }
                self.worlds.delete(instance, id)
            }
            Act::RenameWorld { instance, id, name } => self.worlds.rename(instance, id, name),
            Act::SendServer {
                instance,
                id,
                target,
                moving,
            } => self.servers.send_to(
                instance,
                id,
                target,
                &self.minecraft_of(target),
                *moving,
                self.lang.get(),
            ),
            Act::SendWorld {
                instance,
                id,
                target,
                moving: false,
            } => self.worlds.copy_to(instance, id, target),
            Act::SendWorld {
                instance,
                id,
                target,
                moving: true,
            } => self.worlds.move_to(instance, id, target),
            Act::SetVersion { .. } | Act::SetLoader { .. } => Outcome::Done,
            Act::ApplySkin { skin, model } => self.skins.apply(skin, *model),
            // Answered in `serve_into`, with the new game's id first.
            Act::NewModpack { .. } | Act::Import { .. } => Outcome::Done,
            Act::UpdateModpack {
                instance,
                version,
                moves: false,
            } => self.games.update(instance, version, progress),
            Act::UpdateModpack {
                instance,
                version,
                moves: true,
            } => self.games.update_moving(instance, version, progress),
            Act::Export { instance, worlds } => self.games.export(instance, *worlds),
            Act::OpenLink { url } => packsrc::open_link(url),
        }
    }

    fn say_lang(&self, pl: &str, en: &str) -> String {
        match self.lang.get() {
            Lang::Pl => pl.into(),
            Lang::En => en.into(),
        }
    }

    /// Note 20: the worlds and servers kept first when asked; a failure there removes nothing.
    fn remove_instance(&self, id: &str, keep_worlds: bool, keep_servers: bool) -> Outcome {
        let nothing = self.say_lang("Nic nie zostało usunięte.", "Nothing was removed.");
        let kept = match keep_worlds {
            true => match self.worlds.keep_all(id) {
                Ok(kept) => kept,
                Err(why) => return Outcome::Failed(format!("{why} {nothing}")),
            },
            false => Vec::new(),
        };
        if keep_servers && let Err(why) = self.servers.keep_all(id) {
            // This attempt's kept worlds go again (review 6): a retry keeps them once, never
            // „(2)” beside them. Only before the removal was tried.
            for k in &kept {
                let _ = self.worlds.forget_kept(k);
            }
            let servers = self.say_lang(
                "Nie udało się zachować serwerów:",
                "The servers could not be kept:",
            );
            return Outcome::Failed(format!("{servers} {why} {nothing}"));
        }
        // What is cached for its Modrinth pack goes with it (its kept icon is in its folder).
        self.games.forget(id);
        self.instances.remove(id)
    }

    /// A kept world into game `instance` only where it fits (review 8: the service holds the
    /// rule too, whatever the screen asked).
    fn restore_kept_world(&self, kept: &str, instance: &str) -> Outcome {
        let world = self.worlds.kept().into_iter().find(|w| w.id == kept);
        let game = (self.instances.instances().unwrap_or_default().into_iter())
            .find(|i| i.id == instance)
            .map(|i| i.minecraft);
        match (world, game) {
            (Some(w), Some(g)) if !world_fits(&g, &w.minecraft) => {
                Outcome::Failed(match self.lang.get() {
                    Lang::Pl => format!(
                        "Ten świat jest z Minecrafta „{}”, a ta gra jest na {g}: nie pasuje.",
                        w.minecraft
                    ),
                    Lang::En => format!(
                        "This world is from Minecraft “{}” and this game is on {g}: it does not fit.",
                        w.minecraft
                    ),
                })
            }
            _ => self.worlds.restore_kept(kept, instance),
        }
    }

    /// „Nowa paczka z tym światem”: an own pack named after the kept world, on its Minecraft, the
    /// world copied in (a failed copy leaves the new pack, empty, listed); its id. Only on a
    /// version the list has (review 8).
    fn new_pack_with_world(&self, kept: &str) -> (Option<String>, Outcome) {
        let Some(w) = self.worlds.kept().into_iter().find(|w| w.id == kept) else {
            return (
                None,
                Outcome::Failed(self.say_lang(
                    "Tego zachowanego świata już nie ma.",
                    "That kept world is gone.",
                )),
            );
        };
        match self.versions.versions() {
            Ok(list) if (list.iter()).any(|v| v.id == w.minecraft) => {}
            Ok(_) => {
                let v = &w.minecraft;
                return (
                    None,
                    Outcome::Failed(match self.lang.get() {
                        Lang::Pl => format!(
                            "Minecrafta „{v}” nie ma na liście wersji: ten świat potrzebuje najpierw gry na swojej wersji."
                        ),
                        Lang::En => format!(
                            "Minecraft “{v}” is not on the version list: this world needs a game on its version installed first."
                        ),
                    }),
                );
            }
            Err(why) => return (None, Outcome::Failed(why)),
        }
        let (id, made) = self.new_fabric_instance(&w.name, &w.minecraft, Loader::Fabric);
        let Some(id) = id else {
            return (None, made);
        };
        (Some(id.clone()), self.worlds.restore_kept(kept, &id))
    }

    /// The one sentence a change to a ready pack ends with: it went into the player's copy.
    fn copied_note(&self, to: &str) -> String {
        let name = (self.instances.instances().ok())
            .and_then(|l| l.into_iter().find(|i| i.id == to))
            .map(|i| i.name)
            .unwrap_or_else(|| Text::new(to, to));
        match self.lang.get() {
            Lang::Pl => format!(
                "Gotowa paczka zostaje taka, jak ją zaplanowaliśmy: zmiana trafiła do Twojej kopii „{}”.",
                name.pl
            ),
            Lang::En => format!(
                "The ready pack stays as we planned it: the change went into your copy “{}”.",
                name.en
            ),
        }
    }

    /// Note 17's migration, once per run: a ready pack's game the player changed (not at its
    /// pins) becomes his own pack in place – same folder and id (the favourite stays on it),
    /// named „<name> (moja)”, the pack's picture, everything in it kept; the ready pack then
    /// installs clean when chosen. Runs before the first listing of the games and before any
    /// sync, so a quick Play can never strip what is the player's.
    fn migrate_once(&self) {
        let mut done = self.migrated.lock().unwrap_or_else(PoisonError::into_inner);
        if *done {
            return;
        }
        *done = true;
        self.instances.clean_orphans(self.started);
        let packs = self.packs.packs().unwrap_or_default();
        let retired = packs::retired();
        for inst in self.instances.instances().unwrap_or_default() {
            // A version move a killed launcher left: undone or finished before anything reads the folder.
            // One that cannot be undone yet (a program holds its folder): half a folder is no change of the player's.
            if !self.mods.recover_move(&inst.id) {
                continue;
            }
            // Packs v2: a retired pack's game becomes the player's own, keeping its title (no
            // pins to sync to, so also one installed before sync memos existed).
            if let Some((_, title)) = (inst.pack.as_ref())
                .filter(|p| !packs.iter().any(|x| &x.id == *p))
                .and_then(|p| retired.iter().find(|(r, _)| r == p))
            {
                if let Outcome::Failed(why) =
                    (self.instances).make_retired(&inst.id, title.get(self.lang.get()))
                {
                    eprintln!("library: {} kept as a retired pack's game: {why}", inst.id);
                }
                continue;
            }
            let Some(items) = (inst.pack.as_ref())
                .and_then(|p| packs.iter().find(|x| &x.id == p))
                .map(|p| &p.items)
            else {
                continue;
            };
            if self.mods.pack_changed(&inst.id, items)
                && let Outcome::Failed(why) = self.instances.make_own(&inst.id)
            {
                eprintln!("library: {} kept as a ready pack: {why}", inst.id);
            }
        }
    }

    /// The answers to one request.
    pub fn serve(&self, request: Request) -> Vec<Event> {
        let mut out = Vec::new();
        self.serve_into(request, &mut |e| out.push(e));
        out
    }

    /// The answers to one request, each handed to `emit` as it comes (an install's progress
    /// before its answer).
    /// The answer to a request about a game that is not there: empty lists, nothing written (a
    /// change says to choose a game; the start-up's server seed is done quietly).
    fn no_game(&self, request: Request) -> Result<Event, Box<Request>> {
        Ok(match request {
            Request::Mods { kind, .. } => Event::Mods {
                kind,
                result: Ok(Vec::new()),
            },
            Request::Updates { .. } => Event::Updates(Ok(Vec::new())),
            Request::Snapshot { .. } => Event::Snapshot(false),
            Request::Servers { instance } => Event::Servers {
                instance,
                result: Ok(Vec::new()),
            },
            Request::Worlds { instance } => Event::Worlds {
                instance,
                result: Ok(Vec::new()),
            },
            Request::PlayerWorlds { instance, uuid } => Event::PlayerWorlds {
                instance,
                uuid,
                result: Ok(Vec::new()),
            },
            Request::Act(act @ Act::SeedServer { .. }) => Event::Answer(act, Outcome::Done),
            Request::Act(act) => {
                let said = self.say_lang(
                    "Nie masz żadnej gry – wybierz ją w Bibliotece.",
                    "You have no game – choose one in the Library.",
                );
                Event::Answer(act, Outcome::Note(said))
            }
            other => return Err(Box::new(other)),
        })
    }

    pub fn serve_into(&self, request: Request, emit: &mut dyn FnMut(Event)) {
        let emit = std::cell::RefCell::new(emit);
        let progress = |p: ModProgress| (*emit.borrow_mut())(Event::Progress(p));
        if matches!(
            request,
            Request::Instances
                | Request::Act(
                    Act::SyncPack { .. } | Act::MovePack { .. } | Act::NewPackInstance { .. }
                )
        ) {
            self.migrate_once();
        }
        // A game that is not there (every game removed, „Moja gra” too): its files are never
        // read into being nor written; the screens say to choose a game in Biblioteka.
        let request = match request.game() {
            Some(game) if !self.instances.exists(game) => match self.no_game(request) {
                Ok(event) => {
                    (*emit.borrow_mut())(event);
                    return;
                }
                Err(request) => *request,
            },
            _ => request,
        };
        let event = match request {
            Request::Mods { instance, kind } => Event::Mods {
                kind,
                result: self.mods.installed(&instance, kind).map(|list| {
                    // A ready pack's game lists the pack's items not in it yet.
                    match self.ready_pack_of(&instance) {
                        Some(pack) => with_pending(list, &pack, kind),
                        None => list,
                    }
                }),
            },
            Request::Search {
                instance,
                kind,
                query,
                offset,
            } => Event::Hits {
                result: self.mods.search(&instance, kind, &query, offset),
                kind,
                query,
                offset,
            },
            Request::Updates { instance } => Event::Updates(self.mods.updates(&instance)),
            Request::Snapshot { instance } => Event::Snapshot(self.mods.snapshot(&instance)),
            Request::PlanInstall { instance, kind, id } => {
                Event::Plan(self.mods.plan(&instance, kind, &id))
            }
            Request::PlanRemove { instance, id } => {
                Event::RemovePlan(self.mods.plan_remove(&instance, &id))
            }
            // Modrinth's icons are Mody's (its client refuses every other host before any request); a pack hit of
            // CurseForge or ATLauncher is drawn from its own source's checked picture.
            Request::Icon { url } => Event::Icon {
                icon: (self.mods.icon(&url).or_else(|| self.games.icon(&url)))
                    .map(std::sync::Arc::new),
                url,
            },
            Request::ModFixes { instance, findings } => Event::ModFixes {
                result: self.mods.fixes(&instance, &findings),
                instance,
            },
            Request::Servers { instance } => Event::Servers {
                result: self.servers.servers(&instance),
                instance,
            },
            Request::Worlds { instance } => Event::Worlds {
                result: self.worlds.worlds(&instance),
                instance,
            },
            Request::PlayerWorlds { instance, uuid } => Event::PlayerWorlds {
                result: self.worlds.player_worlds(&instance, &uuid),
                instance,
                uuid,
            },
            Request::Instances => Event::Instances(self.instances.instances()),
            Request::LoaderVersions { instance } => {
                Event::LoaderVersions(self.versions.loader_list(&instance))
            }
            Request::LoaderCheck { instance } => Event::LoaderCheck {
                findings: self.versions.loader_findings(&instance),
                instance,
            },
            Request::Versions { instance } => Event::Versions(
                self.versions
                    .versions()
                    .and_then(|list| Ok((list, self.versions.current(&instance)?)))
                    .map(|(list, current)| VersionsInfo {
                        quilt: (list.iter())
                            .filter(|v| self.versions.quilt_supports(&v.id))
                            .map(|v| v.id.clone())
                            .collect(),
                        neoforge: (list.iter())
                            .filter_map(|v| {
                                (self.versions.neoforge_supports(&v.id)).map(|b| (v.id.clone(), b))
                            })
                            .collect(),
                        legacy_fabric: (list.iter())
                            .filter(|v| self.versions.old_fabric_supports(&v.id, false))
                            .map(|v| v.id.clone())
                            .collect(),
                        babric: (list.iter())
                            .filter(|v| self.versions.old_fabric_supports(&v.id, true))
                            .map(|v| v.id.clone())
                            .collect(),
                        forge: (list.iter())
                            .filter(|v| self.versions.forge_supports(&v.id))
                            .map(|v| v.id.clone())
                            .collect(),
                        versions: list
                            .into_iter()
                            .map(|v| {
                                let fabric = self.versions.fabric_supports(&v.id);
                                (v, fabric)
                            })
                            .collect(),
                        current,
                    }),
            ),
            Request::Packs => Event::Packs(self.packs.packs()),
            Request::Skins => Event::Skins(self.skins.skins()),
            Request::SkinFiles => Event::SkinFiles(self.skins.files()),
            Request::ModFiles => Event::ModFiles(self.mods.mod_files()),
            Request::Shots { instance } => Event::Shots(self.worlds.shots(&instance)),
            Request::ShotPicture {
                instance,
                name,
                big,
            } => {
                let (w, h) = if big { SHOT_BIG } else { SHOT_THUMB };
                Event::ShotPicture {
                    picture: self
                        .worlds
                        .shot_picture(&instance, &name, w, h)
                        .map(Arc::new),
                    instance,
                    name,
                    big,
                }
            }
            Request::Backups { instance, world } => {
                Event::Backups(self.worlds.backups(&instance, &world))
            }
            Request::LoadSkin { path } => Event::SkinLoaded(self.skins.load_file(&path)),
            Request::Ping { address } => Event::Ping {
                answer: self.servers.ping(&address),
                address,
            },
            Request::Act(Act::SetVersion {
                instance,
                version,
                loader,
            }) => Event::VersionChosen {
                instance,
                loader,
                result: self
                    .versions
                    .resolve(&version, loader)
                    .map(|fabric| (version, fabric)),
            },
            Request::Act(Act::NewOwnInstance {
                title,
                minecraft,
                loader,
            }) => {
                let (id, outcome) = self.new_own_instance(&title, &minecraft, loader);
                if let Some(id) = id {
                    (*emit.borrow_mut())(Event::OwnInstance(id));
                }
                Event::Answer(
                    Act::NewOwnInstance {
                        title,
                        minecraft,
                        loader,
                    },
                    outcome,
                )
            }
            // A change to a ready pack's mods lands in an own copy of it (a
            // ready pack stays as planned): the copy is made first, said in one sentence, and
            // the change is made there; the screens move to the copy before the answer.
            Request::Act(act)
                if act.changes_mods()
                    && (act.instance()).is_some_and(|i| self.instances.pack_of(i).is_some()) =>
            {
                let from = act.instance().unwrap_or_default().to_string();
                match self.instances.copy_own(&from) {
                    Err(why) => Event::Answer(act, Outcome::Failed(why)),
                    Ok(to) => {
                        (*emit.borrow_mut())(Event::Copied {
                            from,
                            to: to.clone(),
                        });
                        let act = act.on(&to);
                        let said = self.copied_note(&to);
                        let outcome = match self.run(&act, &progress) {
                            Outcome::Done => Outcome::Note(said),
                            Outcome::Note(n) => Outcome::Note(format!("{said}\n{n}")),
                            Outcome::Failed(why) => Outcome::Failed(format!("{said}\n{why}")),
                            other => other,
                        };
                        Event::Answer(act, outcome)
                    }
                }
            }
            Request::Act(Act::NewPackWithWorld { kept }) => {
                let (id, outcome) = self.new_pack_with_world(&kept);
                if let Some(id) = id {
                    (*emit.borrow_mut())(Event::Made(id));
                }
                Event::Answer(Act::NewPackWithWorld { kept }, outcome)
            }
            Request::PackSearch {
                source,
                query,
                minecraft,
                all,
                offset,
            } => Event::PackHits {
                result: self
                    .games
                    .search(source, &query, minecraft.as_deref(), all, offset),
                source,
                query,
                minecraft,
                all,
                offset,
            },
            Request::PackPage { id } => Event::PackPage(self.games.page(&id)),
            Request::Picture { url } => Event::Picture {
                picture: self.games.picture(&url).map(Arc::new),
                url,
            },
            Request::Found => Event::Found {
                list: self.games.found(),
                curseforge: self.games.has_curseforge(),
            },
            Request::Detect { path } => Event::Detected(self.games.detect(&path)),
            Request::PackUpdates => {
                let updates = self.games.updates().unwrap_or_default();
                // The kept Modrinth icons compared with Modrinth's once they are old enough; a
                // game that shows a new one is listed again.
                if self.games.refresh_icons() {
                    (*emit.borrow_mut())(Event::Instances(self.instances.instances()));
                }
                Event::PackUpdates(updates)
            }
            Request::PackContents { project, version } => Event::PackContents {
                result: self.games.contents(&project, &version),
                project,
                version,
            },
            Request::ModrinthIcon { instance } => Event::ModrinthIcon {
                icon: self.instances.modrinth_icon(&instance),
                instance,
            },
            Request::Act(act @ (Act::NewModpack { .. } | Act::Import { .. })) => {
                let (id, outcome) = match &act {
                    Act::NewModpack { project, version } => {
                        let made = self.games.install(project, version, &progress);
                        if let (Some(id), false) = (&made.0, matches!(made.1, Outcome::Failed(_))) {
                            self.wear_modpack_icon(id, project);
                        }
                        made
                    }
                    Act::Import { path } => self.games.import(path, &progress),
                    _ => (None, Outcome::Done),
                };
                if let Some(id) = id {
                    (*emit.borrow_mut())(Event::Made(id));
                }
                Event::Answer(act, outcome)
            }
            Request::KeptWorlds => Event::KeptWorlds(self.worlds.kept()),
            Request::KeptServers => Event::KeptServers(self.servers.kept().len()),
            Request::Act(Act::OwnCopy { instance }) => match self.instances.copy_own(&instance) {
                Err(why) => Event::Answer(Act::OwnCopy { instance }, Outcome::Failed(why)),
                Ok(to) => {
                    (*emit.borrow_mut())(Event::Copied {
                        from: instance,
                        to: to.clone(),
                    });
                    Event::Answer(Act::OwnCopy { instance: to }, Outcome::Done)
                }
            },
            Request::Act(act) => {
                let outcome = self.run(&act, &progress);
                Event::Answer(act, outcome)
            }
        };
        (*emit.borrow_mut())(event);
    }
}

// ---- the screens' view-model ----

/// The shell screens, under `Screen::Library`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    /// The hub: one row per screen below. Shown on Home's Biblioteka tab, not as a screen of
    /// its own.
    Hub,
    Mods,
    Servers,
    Worlds,
    Versions,
    Split,
    Skins,
    /// „Kopiuj lub przenieś”: the instances a world of Światy can go to.
    WorldTarget,
    /// „Dodaj serwer” / „Edytuj serwer”: a server's name and address.
    ServerForm,
    /// „Wczytaj z pliku”: the PNG files a skin can be loaded from.
    SkinFiles,
    /// „Moje gry”: every instance, each with Graj, the favourite's star and Usuń.
    Instances,
    /// „Nowa gra”: a game of the player's own (its name and version), from Moje gry.
    NewGame,
    /// „Dodaj grę”: Modrinth's modpacks, Import from a file or another launcher (Moje gry).
    AddGame,
    /// „Paczki z Modrinth”: the modpack search.
    Modpacks,
    /// One modpack: its description, picture and versions.
    ModpackPage,
    /// „Pobierz ręcznie”: files of a pack the launcher may not download (their authors allow no app downloads):
    /// each with its page (a link on a desktop, a QR code in gaming mode), then the install again.
    ManualFiles,
    /// „Sterowanie padem”: the pad mod's controls picture, its four views as tabs; from the
    /// pad's row on Mody and from Ustawienia.
    PadControls,
    /// „Ikona”: a game of the player's own's logo: a picture of his own (on a desktop) or one of
    /// the ten colour tiles.
    Logo,
    /// „Zrzuty ekranu”: the screenshots of one game (`LibraryState::shots_game`, from Zaawansowane), each with a
    /// thumbnail and „Usuń”; A shows one big beside the list.
    Screenshots,
    /// „Kopie świata”: the copies of one world of Światy (`LibraryState::backups_world`), „Zrób kopię” on top.
    Backups,
    /// „Plik moda”: gaming mode's „Dodaj plik moda” (no file chooser there): the `.jar` files of the Downloads folder.
    ModFiles,
    /// „Opcje uruchamiania”: the JVM arguments, variables and launch command of the game Zaawansowane shows, typed
    /// (`pgl_core::launchopts` checks them); opened from Zaawansowane's rows, saved into its draft.
    LaunchOpts,
    /// „Wersja loadera”: every version of the game's loader for its Minecraft, newest first, each marked (stable or
    /// beta, fits the mods or which mod refuses it, the pack's, our pad); from Wersja gry's „Wersja loadera” row.
    LoaderVersions,
}

impl Page {
    pub const ALL: [Page; 23] = [
        Page::Hub,
        Page::Instances,
        Page::NewGame,
        Page::AddGame,
        Page::Modpacks,
        Page::ModpackPage,
        Page::ManualFiles,
        Page::Mods,
        Page::Servers,
        Page::Worlds,
        Page::WorldTarget,
        Page::ServerForm,
        Page::Versions,
        Page::Split,
        Page::Skins,
        Page::SkinFiles,
        Page::PadControls,
        Page::Logo,
        Page::LaunchOpts,
        Page::LoaderVersions,
        Page::ModFiles,
        Page::Backups,
        Page::Screenshots,
    ];

    pub fn title(self) -> Str {
        match self {
            Page::Hub => Str::LibTitle,
            Page::Mods => Str::LibMods,
            Page::Servers => Str::LibServers,
            Page::Worlds => Str::LibWorlds,
            Page::Versions => Str::LibVersions,
            Page::Split => Str::LibSplit,
            Page::Skins => Str::LibSkins,
            Page::WorldTarget => Str::LibSendTitle,
            Page::ServerForm => Str::LibAddServer,
            Page::SkinFiles => Str::LibSkinFile,
            Page::PadControls => Str::PadControls,
            Page::Logo => Str::LibIcon,
            Page::Instances => Str::LibInstances,
            Page::NewGame => Str::LibNewGame,
            Page::AddGame => Str::LibAddGame,
            Page::Modpacks => Str::LibModpacks,
            Page::ModpackPage => Str::LibModpackTitle,
            Page::LaunchOpts => Str::AdvLaunchTitle,
            Page::LoaderVersions => Str::LibLoaderVersions,
            Page::ModFiles => Str::LibModFiles,
            Page::Backups => Str::LibBackups,
            Page::Screenshots => Str::LibShots,
            Page::ManualFiles => Str::LibManualTitle,
        }
    }

    /// Whether the page is where an instance is chosen for what it and the pages under it show:
    /// the chooser („Gra”) at its top, while there is more than one instance. (Mody and Wersja
    /// gry are opened from the hub under it and name the chosen one in their title.)
    pub fn per_instance(self) -> bool {
        matches!(self, Page::Servers | Page::Worlds)
    }

    /// Whether the page's title names the chosen instance.
    pub fn names_instance(self) -> bool {
        matches!(self, Page::Mods | Page::Versions | Page::LoaderVersions)
    }
}

/// Whether `id` is one of the three support switches („Wsparcie pada”, „Podzielony ekran”, „Gra w sieci LAN”), which
/// Ustawienia shows and the library keeps the logic of (`activate` and `accept_label` on
/// [`Page::Hub`]).
pub fn is_support_switch(id: FocusId) -> bool {
    matches!(
        id,
        ids::PAD_SUPPORT | ids::SPLIT_SUPPORT | ids::LAN_SUPPORT | ids::VR_SUPPORT
    )
}

/// Whether `id` is one of Home's Biblioteka items (a tile's „Wybierz” or „Edytuj”, „Nowa gra”, „Dodaj grę”).
pub fn is_tile_item(id: FocusId) -> bool {
    matches!(id.name, "tile-set" | "tile-edit") || id == ids::NEW_GAME || id == ids::ADD_GAME
}

/// Whether `page` is shown as one of Home's tabs (inside Home, not as a screen of its own).
pub fn is_home_tab(page: Page) -> bool {
    matches!(page, Page::Servers | Page::Worlds | Page::Split)
}

/// Players on one screen.
pub const MAX_PLAYERS: u8 = 4;

/// The first release whose own start takes a server (`--server`/`--port` to `Main`: 1.6.1); before it only Fabric's
/// applet launcher passes one on ([`LibraryState::joins_server_in`]).
pub const SERVER_AT_START_SINCE: &str = "1.6.1";

/// Whether the item named `name` (a focus id's name) needs an account: it starts a game,
/// installs one, or writes what a game holds or how it runs (every [`Act::writes_game_files`]:
/// its mods, servers, worlds and their backups; its version, split screen, skin). Signed out
/// these stay on screen and in the focus rows, drawn muted, and A on them opens the sign-in
/// (`AppState::locked`). Browsing stays open: the hub, the tabs, the chooser, Mody's kind and
/// search, Sterowanie padem, a world's folder, the favourite and the hub's two switches (the launcher's
/// own choices).
pub fn needs_account(name: &str) -> bool {
    matches!(
        name,
        "slide"
            | "tile-set"
            | "tile-edit"
            | "open-skins"
            | "inst"
            | "inst-remove"
            | "inst-dup"
            | "new-game"
            | "new-create"
            | "mod"
            | "mod-remove"
            | "mod-up"
            | "mod-down"
            | "mod-update"
            | "mod-restore"
            | "mod-restore-snapshot"
            | "mod-update-all"
            | "mod-add-file"
            | "mod-file"
            | "shot-delete"
            | "backup-make"
            | "backup"
            | "backup-delete"
            | "mod-own-copy"
            | "mod-preview-install"
            | "hit"
            | "our-pad"
            | "our-split"
            | "server-add"
            | "server"
            | "server-join"
            | "server-remove"
            | "server-edit"
            | "server-send"
            | "servers-kept"
            | "server-save"
            | "world-backup"
            | "world-lan"
            | "lan-game"
            | "world-send"
            | "world-delete"
            | "world-edit"
            | "kept-world"
            | "kept-forget"
            | "target"
            | "target-move"
            | "version"
            | "loader"
            | "players"
            | "skin-model"
            | "skin"
            | "skin-file"
            | "skin-file-at"
            | "skin-apply"
            | "cape"
            | "cape-apply"
            | "skin-reset"
    )
}

/// The focusable items of the shell screens.
pub mod ids {
    use crate::focus::FocusId;

    /// Konto's button that opens the skins.
    pub const OPEN_SKINS: FocusId = FocusId::new("open-skins");
    pub const SEARCH: FocusId = FocusId::new("mod-search");
    /// Mody's kind: Mody, Shadery, Paczki zasobów (a choice).
    pub const KIND: FocusId = FocusId::new("mod-kind");
    pub const UPDATE_ALL: FocusId = FocusId::new("mod-update-all");
    /// „Przywróć stan sprzed aktualizacji” on Mody (while a snapshot is kept).
    pub const RESTORE_SNAPSHOT: FocusId = FocusId::new("mod-restore-snapshot");
    pub const SERVER_ADD: FocusId = FocusId::new("server-add");

    /// „Dodaj serwer” under game `g` (an index into `LibraryState::instance_list`; [`SERVER_ADD`] is the first game's).
    pub const fn server_add(g: usize) -> FocusId {
        FocusId::at("server-add", g as u32)
    }

    /// „Dodaj z zachowanych” beside game `g`'s „Dodaj serwer”.
    pub const fn servers_kept(g: usize) -> FocusId {
        FocusId::at("servers-kept", g as u32)
    }
    /// Serwery's „Dodaj z zachowanych” (note 20), while servers are kept.
    pub const SERVERS_KEPT: FocusId = FocusId::new("servers-kept");
    /// The server form's fields and its button.
    pub const SERVER_NAME: FocusId = FocusId::new("server-name");
    pub const SERVER_ADDRESS: FocusId = FocusId::new("server-address");
    pub const SERVER_SAVE: FocusId = FocusId::new("server-save");
    /// „Opcje uruchamiania”'s three fields and its two buttons.
    pub const LAUNCH_JVM: FocusId = FocusId::new("launch-jvm");
    pub const LAUNCH_ENV: FocusId = FocusId::new("launch-env");
    pub const LAUNCH_WRAPPER: FocusId = FocusId::new("launch-wrapper");
    pub const LAUNCH_SAVE: FocusId = FocusId::new("launch-save");
    pub const LAUNCH_RESET: FocusId = FocusId::new("launch-reset");
    pub const LOADER: FocusId = FocusId::new("loader");
    /// Wersja gry's „Wersja loadera” (opens [`super::Page::LoaderVersions`]).
    pub const LOADER_VERSION: FocusId = FocusId::new("loader-version");

    /// „Wersja loadera”'s version `i` (an index into its list).
    pub const fn loader_row(i: usize) -> FocusId {
        FocusId::at("loader-row", i as u32)
    }
    pub const PLAYERS: FocusId = FocusId::new("players");
    pub const SPLIT_START: FocusId = FocusId::new("split-start");
    /// „Układ” (two players: top and bottom or side by side).
    pub const SPLIT_LAYOUT: FocusId = FocusId::new("split-layout");
    /// „Rozdzielczość gry” of player 1's game, in Steam's gaming mode only.
    pub const SPLIT_RES: FocusId = FocusId::new("split-res");
    pub const SKIN_MODEL: FocusId = FocusId::new("skin-model");
    pub const SKIN_FILE: FocusId = FocusId::new("skin-file");
    pub const SKIN_APPLY: FocusId = FocusId::new("skin-apply");
    /// Skórka's „Peleryna”: „Zastosuj” for the cape in the preview.
    pub const CAPE_APPLY: FocusId = FocusId::new("cape-apply");
    /// Skórka's cape rows: 0 is „Brak peleryny”, `i + 1` the `i`-th owned cape ([`super::LibraryState::capes`]).
    pub const fn cape(i: usize) -> FocusId {
        FocusId::at("cape", i as u32)
    }
    /// „Przywróć domyślną” (while the profile's skin is known: signed in).
    pub const SKIN_RESET: FocusId = FocusId::new("skin-reset");
    /// The chooser of the instance the page is about („Gra: …”, a choice).
    pub const INSTANCE: FocusId = FocusId::new("instance");

    /// Moje gry's „Stwórz własną paczkę” (opens Nowa gra).
    pub const NEW_GAME: FocusId = FocusId::new("new-game");
    /// Nowa gra's name, version (a choice) and „Utwórz”.
    pub const NEW_NAME: FocusId = FocusId::new("new-name");
    pub const NEW_KIND: FocusId = FocusId::new("new-kind");
    pub const NEW_VERSION: FocusId = FocusId::new("new-version");
    /// Nowa gra's loader row.
    pub const NEW_LOADER: FocusId = FocusId::new("new-loader");
    /// A version of „Wybierz wersję” (Nowa gra's version list).
    pub const fn pick_version(i: usize) -> FocusId {
        FocusId::at("pick-version", i as u32)
    }
    pub const NEW_CREATE: FocusId = FocusId::new("new-create");
    /// „Ikona”: „Wgraj własną ikonę” (a desktop's file chooser).
    pub const LOGO_UPLOAD: FocusId = FocusId::new("logo-upload");
    /// „Ikona”: „Ikona z Modrintha”, the Modrinth modpack's own icon kept beside the game.
    pub const LOGO_MODRINTH: FocusId = FocusId::new("logo-modrinth");
    /// „Ikona”: colour tile `i` (`theme::ICON_COLOURS`).
    pub const fn logo(i: usize) -> FocusId {
        FocusId::at("logo", i as u32)
    }
    /// Moje gry → „Dodaj grę”, and its entries.
    pub const ADD_GAME: FocusId = FocusId::new("add-game");
    pub const ADD_MODRINTH: FocusId = FocusId::new("add-modrinth");
    pub const ADD_CURSEFORGE: FocusId = FocusId::new("add-curseforge");
    pub const ADD_ATLAUNCHER: FocusId = FocusId::new("add-atlauncher");
    /// „Pobierz ręcznie”: a file to download, and „Sprawdź Pobrane i zainstaluj”.
    pub fn manual_file(i: usize) -> FocusId {
        FocusId::at("manual-file", i as u32)
    }
    pub const MANUAL_RETRY: FocusId = FocusId::new("manual-retry");
    pub const ADD_FILE: FocusId = FocusId::new("add-file");
    pub const ADD_FOLDER: FocusId = FocusId::new("add-folder");
    /// Paczki z Modrinth: the search field and the two filters.
    pub const PACK_SEARCH: FocusId = FocusId::new("pack-search");
    pub const PACK_MC: FocusId = FocusId::new("pack-mc");
    pub const PACK_LOADER: FocusId = FocusId::new("pack-loader");
    /// Mody → Zainstalowane of a ready pack's game: „Zrób z tego swoją grę” (note 17).
    pub const OWN_COPY: FocusId = FocusId::new("mod-own-copy");
    /// A ready pack's Mody before its install: „Zainstaluj”.
    pub const PREVIEW_INSTALL: FocusId = FocusId::new("mod-preview-install");
    /// Mody → Przeglądaj of a game of the player's own: our gamepad mod („Od Playergency”).
    pub const OUR_PAD: FocusId = FocusId::new("our-pad");
    /// Mody → Zainstalowane while „Wsparcie pada” is on: our gamepad mod, „od Playergency”, no Usuń (follow-up
    /// batch 1).
    pub const PAD_INSTALLED: FocusId = FocusId::new("pad-installed");
    /// „Podzielony ekran” in „Od Playergency” (a game of the player's own; packs v2).
    pub const OUR_SPLIT: FocusId = FocusId::new("our-split");
    /// The Library hub's „Wsparcie pada” and „Podzielony ekran” (packs v2).
    pub const PAD_SUPPORT: FocusId = FocusId::new("pad-support");
    pub const SPLIT_SUPPORT: FocusId = FocusId::new("split-support");
    pub const LAN_SUPPORT: FocusId = FocusId::new("lan-support");
    /// Ustawienia's „Wsparcie VR” (off by default): the Library's VR section.
    pub const VR_SUPPORT: FocusId = FocusId::new("vr-support");
    /// „Sterowanie” beside the pad's row: the controls picture.
    pub const PAD_CONTROLS: FocusId = FocusId::new("pad-controls");

    /// A tile of the Library (`LibraryState::tiles`): „Wybierz” makes its game the
    /// one Graj starts (a ready pack not installed: „Zainstaluj”).
    pub const fn tile_set(i: usize) -> FocusId {
        FocusId::at("tile-set", i as u32)
    }
    /// Its „Edytuj”: the game's menu (Mody, Wersja gry, Duplikuj, Eksportuj, Usuń).
    pub const fn tile_edit(i: usize) -> FocusId {
        FocusId::at("tile-edit", i as u32)
    }

    /// An instance in Moje gry: A plays it.
    pub const fn inst(i: usize) -> FocusId {
        FocusId::at("inst", i as u32)
    }
    /// Its star: the favourite Home's Play starts.
    pub const fn inst_fav(i: usize) -> FocusId {
        FocusId::at("inst-fav", i as u32)
    }
    pub const fn inst_remove(i: usize) -> FocusId {
        FocusId::at("inst-remove", i as u32)
    }
    /// „Duplikuj” (batch B).
    pub const fn inst_duplicate(i: usize) -> FocusId {
        FocusId::at("inst-dup", i as u32)
    }

    /// A Prism/MultiMC instance found (Dodaj grę).
    pub const fn found(i: usize) -> FocusId {
        FocusId::at("found", i as u32)
    }
    /// A modpack of the search.
    pub const fn pack_hit(i: usize) -> FocusId {
        FocusId::at("pack-hit", i as u32)
    }
    /// A version on a modpack's page.
    pub const fn pack_version(i: usize) -> FocusId {
        FocusId::at("pack-version", i as u32)
    }
    pub const fn tab(i: usize) -> FocusId {
        FocusId::at("lib-tab", i as u32)
    }
    pub const fn installed(i: usize) -> FocusId {
        FocusId::at("mod", i as u32)
    }
    pub const fn mod_update(i: usize) -> FocusId {
        FocusId::at("mod-update", i as u32)
    }
    /// „Przywróć poprzednią” of an entry whose last update or step back left its previous file.
    pub const fn mod_restore(i: usize) -> FocusId {
        FocusId::at("mod-restore", i as u32)
    }
    /// A switched-on resource pack one place up in the game's list (higher priority).
    pub const fn mod_up(i: usize) -> FocusId {
        FocusId::at("mod-up", i as u32)
    }
    pub const fn mod_down(i: usize) -> FocusId {
        FocusId::at("mod-down", i as u32)
    }
    pub const fn mod_remove(i: usize) -> FocusId {
        FocusId::at("mod-remove", i as u32)
    }
    pub const fn hit(i: usize) -> FocusId {
        FocusId::at("hit", i as u32)
    }
    pub const fn server(i: usize) -> FocusId {
        FocusId::at("server", i as u32)
    }
    pub const fn server_remove(i: usize) -> FocusId {
        FocusId::at("server-remove", i as u32)
    }
    /// „Dołącz” beside a server: its game started straight into it (A on the server does the same where the game can
    /// be; elsewhere A there edits it, as „Edytuj”).
    pub const fn server_join(i: usize) -> FocusId {
        FocusId::at("server-join", i as u32)
    }
    /// „Edytuj” beside a server.
    pub const fn server_edit(i: usize) -> FocusId {
        FocusId::at("server-edit", i as u32)
    }
    /// „Kopiuj/przenieś” beside a server: to another game's list.
    pub const fn server_send(i: usize) -> FocusId {
        FocusId::at("server-send", i as u32)
    }
    /// A kept world under Światy (note 20): A restores it here, or offers a new pack.
    pub const fn kept_world(i: usize) -> FocusId {
        FocusId::at("kept-world", i as u32)
    }
    /// Its „Usuń zachowany”.
    pub const fn kept_forget(i: usize) -> FocusId {
        FocusId::at("kept-forget", i as u32)
    }
    pub const fn world(i: usize) -> FocusId {
        FocusId::at("world", i as u32)
    }
    /// „Otwórz na LAN” of a world of a pre-1.3 game (alpha8).
    pub const fn world_lan(i: usize) -> FocusId {
        FocusId::at("world-lan", i as u32)
    }
    /// A pre-1.3 game of this instance's version another launcher announced on the LAN (alpha8): A joins it.
    pub const fn lan_game(i: usize) -> FocusId {
        FocusId::at("lan-game", i as u32)
    }
    pub const fn world_backup(i: usize) -> FocusId {
        FocusId::at("world-backup", i as u32)
    }
    pub const fn world_delete(i: usize) -> FocusId {
        FocusId::at("world-delete", i as u32)
    }
    pub const fn world_send(i: usize) -> FocusId {
        FocusId::at("world-send", i as u32)
    }
    /// „Edytuj” beside a world: its name.
    pub const fn world_edit(i: usize) -> FocusId {
        FocusId::at("world-edit", i as u32)
    }
    /// A target instance: A copies the world there.
    pub const fn target(i: usize) -> FocusId {
        FocusId::at("target", i as u32)
    }
    /// The button beside it that moves the world there.
    pub const fn target_move(i: usize) -> FocusId {
        FocusId::at("target-move", i as u32)
    }
    pub const fn version(i: usize) -> FocusId {
        FocusId::at("version", i as u32)
    }
    /// Card `i` of the packs slider ([`super::LibraryState::slides`]): on Home's Graj tab and
    /// under the Library's hub.
    pub const fn slide(i: usize) -> FocusId {
        FocusId::at("slide", i as u32)
    }
    pub const fn skin(i: usize) -> FocusId {
        FocusId::at("skin", i as u32)
    }
    /// A file „Wczytaj z pliku” offers.
    pub const fn skin_file(i: usize) -> FocusId {
        FocusId::at("skin-file-at", i as u32)
    }

    /// „Zrzuty ekranu”: „Otwórz folder”, the `i`-th screenshot and its „Usuń”.
    pub const SHOTS_FOLDER: FocusId = FocusId::new("shots-folder");
    /// „Wczytaj z pliku”: „Otwórz folder” (the first folder it reads), where the files go (review: its empty page
    /// told the player to save a file there and offered no way to the folder).
    pub const SKIN_FOLDER: FocusId = FocusId::new("skin-folder");
    pub const fn shot(i: usize) -> FocusId {
        FocusId::at("shot", i as u32)
    }
    pub const fn shot_delete(i: usize) -> FocusId {
        FocusId::at("shot-delete", i as u32)
    }

    /// „Kopie świata”: „Zrób kopię”, the `i`-th copy („Przywróć”) and its „Usuń”.
    pub const BACKUP_MAKE: FocusId = FocusId::new("backup-make");
    pub const fn backup(i: usize) -> FocusId {
        FocusId::at("backup", i as u32)
    }
    pub const fn backup_delete(i: usize) -> FocusId {
        FocusId::at("backup-delete", i as u32)
    }

    /// Mody's „Dodaj plik moda”, and „Plik moda”'s `i`-th file.
    pub const ADD_MOD_FILE: FocusId = FocusId::new("mod-add-file");
    pub const fn mod_file(i: usize) -> FocusId {
        FocusId::at("mod-file", i as u32)
    }
}

/// The longest search, in characters.
pub const SEARCH_MAX: usize = 64;
/// The longest name of a game of the player's own, in characters.
pub const GAME_NAME_MAX: usize = 64;

/// Nowa gra: the name typed and the version chosen (`None`: the default, [`LibraryState::new_game_version`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewGameForm {
    pub name: TextEdit,
    /// Which of Mojang's kinds the version row steps through (Wydania first).
    pub kind: VersionKind,
    pub version: Option<String>,
    /// The loader row's choice; kept across versions where each runs it ([`LibraryState::new_game_loader`]).
    pub loader: Option<Loader>,
    /// „Utwórz” was sent and not answered yet: a second A does nothing.
    pub creating: bool,
}

impl Default for NewGameForm {
    fn default() -> Self {
        Self {
            name: TextEdit::line(GAME_NAME_MAX),
            kind: VersionKind::Release,
            version: None,
            loader: None,
            creating: false,
        }
    }
}
/// The longest server name, in characters (Minecraft's own list allows about as much).
pub const SERVER_NAME_MAX: usize = 64;
/// The longest address: a host name of 253 characters and a port.
pub const SERVER_ADDRESS_MAX: usize = 259;

/// The server form: a new server, or the one being edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerForm {
    /// The server edited; `None`: a new one.
    pub editing: Option<String>,
    /// The world renamed (its id): the same form with the name only (Edytuj on a world).
    pub world: Option<String>,
    pub name: TextEdit,
    pub address: TextEdit,
}

/// „Opcje uruchamiania”: three lines of text, read and checked at „Zapisz” (`pgl_core::launchopts`).
#[derive(Debug, Clone, PartialEq)]
pub struct LaunchForm {
    pub jvm: TextEdit,
    pub env: TextEdit,
    pub wrapper: TextEdit,
}

/// A line of „Opcje uruchamiania” holds at most this many characters.
pub const LAUNCH_LINE_MAX: usize = 2048;

impl Default for LaunchForm {
    fn default() -> Self {
        Self {
            jvm: TextEdit::line(LAUNCH_LINE_MAX),
            env: TextEdit::line(LAUNCH_LINE_MAX),
            wrapper: TextEdit::line(LAUNCH_LINE_MAX),
        }
    }
}

impl LaunchForm {
    /// The form with a game's values.
    pub fn of(
        jvm: &[String],
        env: &std::collections::BTreeMap<String, String>,
        wrapper: &[String],
    ) -> Self {
        let mut form = Self::default();
        form.jvm.set_text(&jvm.join(" "));
        form.env.set_text(&pgl_core::launchopts::env_line(env));
        form.wrapper.set_text(&wrapper.join(" "));
        form
    }

    /// The three values as typed, checked: the first refused one as a text with one `{}` and what fills it. The
    /// wrapper's program is looked for on `path` (the `PATH`).
    pub fn read(&self, path: Option<&std::ffi::OsStr>) -> Result<Effect, (Str, String)> {
        use crate::i18n::launch_why;
        use pgl_core::launchopts as lo;
        let jvm = lo::parse_words(self.jvm.text());
        lo::check_jvm_args(&jvm).map_err(|(what, why)| (launch_why(why), what))?;
        let env = lo::parse_env(self.env.text()).map_err(|w| (Str::LaunchWhyEnvShape, w))?;
        lo::check_envs(&env).map_err(|(what, why)| (launch_why(why), what))?;
        let wrapper = lo::parse_words(self.wrapper.text());
        let program = wrapper.first().cloned().unwrap_or_default();
        lo::resolve_wrapper(&wrapper, path).map_err(|why| (launch_why(why), program))?;
        Ok(Effect::LaunchOpts { jvm, env, wrapper })
    }
}

impl Default for ServerForm {
    fn default() -> Self {
        Self {
            editing: None,
            world: None,
            name: TextEdit::line(SERVER_NAME_MAX),
            address: TextEdit::line(SERVER_ADDRESS_MAX),
        }
    }
}

impl ServerForm {
    fn editing(s: &Server) -> Self {
        let mut form = Self {
            editing: Some(s.id.clone()),
            ..Self::default()
        };
        form.name.set_text(&s.name);
        form.address.set_text(&s.address);
        form
    }

    fn renaming(w: &World) -> Self {
        let mut form = Self {
            world: Some(w.id.clone()),
            ..Self::default()
        };
        form.name.set_text(&w.name);
        form
    }
}

/// A list as the screen knows it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Load<T> {
    #[default]
    Loading,
    Ready(T),
    Failed(String),
}

impl<T> Load<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Load::Ready(t) => Some(t),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkinTab {
    /// The skins: the model, each skin, „Wczytaj z pliku”, „Zastosuj”.
    Skin,
    /// The account's capes: „Brak peleryny”, each cape, „Zastosuj”.
    Cape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModsTab {
    #[default]
    Installed,
    Browse,
}

/// A card of the packs slider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Slide {
    /// A game (an instance) by id: Graj.
    Game(String),
    /// Ready pack `k` of the catalogue, not installed: Zainstaluj.
    Ready(usize),
}

/// A server address as two lists compare it: no spaces, any case, the default port left out (`Play.Example.com` is
/// `play.example.com:25565`).
pub fn server_key(address: &str) -> String {
    let a = address.trim().trim_end_matches('.').to_lowercase();
    a.strip_suffix(":25565").map(str::to_string).unwrap_or(a)
}

/// Whether a server list has `address` already ([`server_key`]): a copy there would be the same server twice.
pub fn servers_hold(list: &[Server], address: &str) -> bool {
    let key = server_key(address);
    !key.is_empty() && list.iter().any(|s| server_key(&s.address) == key)
}

/// Whether a game's worlds have `world` already: the same folder (a copy would be put beside it as „<folder> (2)”)
/// or the same name on screen (`level.dat`'s LevelName, any case: the player could not tell them apart).
pub fn worlds_hold(list: &[World], world: &World) -> bool {
    let name = world.name.trim().to_lowercase();
    list.iter()
        .any(|w| w.id == world.id || (!name.is_empty() && w.name.trim().to_lowercase() == name))
}

/// A game's Minecraft version as the launcher shows it: our ready packs always follow the newest
/// Minecraft, so a game of one (or the player's copy that follows it, [`Instance::follows`]) is marked „Najnowsza”, and
/// while its move to the pack's newer version is pending the target is shown, never the old version.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShownVersion {
    pub minecraft: String,
    /// On (or moving to) our pack's version, the newest.
    pub latest: bool,
    /// The game is still on an older version: its move to `minecraft` has not happened yet.
    pub pending: bool,
}

/// [`ShownVersion`] of a game on `game` that follows a ready pack on `pack` (`None`: no pack; its own version as it
/// is). A game newer than its pack, or a version that is no plain release number, is shown as it is, unmarked.
pub fn shown_version(game: &str, pack: Option<&str>) -> ShownVersion {
    match pack {
        Some(p) if !game.is_empty() && pgl_core::packmove::newer(p, game) => ShownVersion {
            minecraft: p.to_string(),
            latest: true,
            pending: true,
        },
        Some(p) => ShownVersion {
            minecraft: game.to_string(),
            latest: p == game,
            pending: false,
        },
        None => ShownVersion {
            minecraft: game.to_string(),
            ..ShownVersion::default()
        },
    }
}

/// A tile of the Library: Polecamy's ready packs first (installed or not), then
/// every other installed game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tile {
    /// Ready pack `k` of the catalogue.
    Pack(usize),
    /// A game (an instance) by id that is no ready pack's.
    Game(String),
}

/// The Library's tiles in a row (Polecamy is one row of the three ready packs).
pub const TILES_PER_ROW: usize = 3;

/// What a ready pack's card says about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackState {
    NotInstalled,
    /// Its install runs: how far (`total` 0 while it is planned).
    Installing(ModProgress),
    /// It has its game (an instance made for it).
    Installed,
}

/// A question asked before something that cannot be undone (or that creates something).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirm {
    RemoveMod(RemoveInfo),
    /// „Wersja loadera”: a pick that warns first (away from the pack's version, a mod refuses it, our pad would stop):
    /// the lines of `warn`, then the pick as [`Act::SetLoader`].
    LoaderPick {
        instance: String,
        minecraft: String,
        loader: Loader,
        version: String,
        warn: Text,
    },
    /// The plan of an install: what comes, what stops it, the offer beside it.
    Install(ModPlan),
    /// A ready pack as a new instance of its own.
    InstallPack(Modpack),
    /// Removing an instance with its worlds and mods (`ready`: Odinstaluj of a ready pack's game,
    /// whose other way is „Zrób z tego swoją grę”); its worlds and servers kept first when
    /// chosen (note 20, both on at first).
    RemoveInstance {
        id: String,
        name: Text,
        ready: bool,
        keep_worlds: bool,
        keep_servers: bool,
    },
    /// „Duplikuj” of game `id`: whether its worlds come along (a switch in the question, off at first).
    Duplicate {
        id: String,
        name: Text,
        worlds: bool,
    },
    /// No installed pack has a Minecraft new enough for kept world `kept`: a new own pack on its
    /// version, with the world (note 20).
    NewPackWithWorld {
        kept: String,
        name: String,
        minecraft: String,
    },
    RemoveServer {
        id: String,
        name: String,
    },
    DeleteWorld {
        id: String,
        name: String,
    },
    /// A screenshot („Usuń” on „Zrzuty ekranu”).
    DeleteShot {
        name: String,
    },
    /// A world's copy („Usuń” on „Kopie świata”).
    DeleteBackup {
        path: PathBuf,
        name: String,
    },
    /// Version `version` of modpack `project` (named `title`) as a new game.
    InstallModpack {
        project: String,
        title: String,
        version: addgame::PackVersion,
    },
    /// A file, a folder or a found instance into a new game (only „Anuluj” when it names why it cannot).
    Import(addgame::ImportInfo),
    /// Game `instance`'s pack to a newer version. `moves`: that version is for a newer Minecraft (from, to) – the
    /// question says what that means for the worlds; `stay`: the update on the game's own Minecraft instead (the
    /// third answer).
    UpdateModpack {
        instance: String,
        name: Text,
        version: addgame::PackVersion,
        moves: Option<Box<(String, String)>>,
        stay: Option<Box<addgame::PackVersion>>,
    },
    /// Game `id` as a `.mrpack` (a switch for its worlds, off at first).
    Export {
        id: String,
        name: Text,
        worlds: bool,
    },
    /// Copying or moving a world to a game whose version cannot be compared with the world's (an id the launcher does
    /// not know): it might be older, which breaks the world. (An older one is never offered.)
    OlderTarget {
        world: String,
        target: String,
        moving: bool,
    },
    /// Copying or moving a world to a game that has it already ([`worlds_hold`]): never over it – the copy goes beside
    /// it as a second world („<folder> (2)”), the one there untouched; the default answer is Anuluj. `fit`, `from`, `to`: how it fits the game, so a move to a newer or unknown game still warns.
    WorldThere {
        world: String,
        game: Text,
        target: String,
        moving: bool,
        fit: TargetFit,
        from: String,
        to: String,
    },
    /// Moving a world to a newer game: the game upgrades it when it loads it, and the version it
    /// came from does not open it after that („Kopiuj” keeps the world here as it is).
    UpgradeTarget {
        world: String,
        target: String,
        from: String,
        to: String,
    },
}

/// How a world fits a game it could be sent to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetFit {
    /// The same version.
    Same,
    /// Newer: the game upgrades the world (moving it asks first).
    Newer,
    /// The versions cannot be compared: sending it asks first.
    Unknown,
}

/// A slider card's menu (: Y, keyboard Delete, a right click): what can
/// be done to that game without going to Moje gry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardMenu {
    pub instance: String,
    pub name: Text,
    pub items: Vec<CardItem>,
    /// Biblioteka's „Edytuj” (titled „Edytuj: <game>”), not a slider card's menu (titled with the game's name).
    pub edit: bool,
}

impl CardMenu {
    /// The menu's items as drawn (review 1.0 item 14: nine equal buttons in a ragged grid, „Usuń” beside „Anuluj”):
    /// one line per kind of thing (play, the game's content, the game itself, its copies), at most
    /// [`CARD_MENU_PER_LINE`] to a line, as indexes into `items`; and the item that removes the game, which stands
    /// apart on the last line, across from „Anuluj”.
    pub fn lines(&self) -> (Vec<Vec<usize>>, Option<usize>) {
        let group = |item: &CardItem| match item {
            CardItem::Play | CardItem::Favourite(_) => Some(0),
            CardItem::Mods | CardItem::Shaders | CardItem::ResourcePacks => Some(1),
            CardItem::Version | CardItem::Logo => Some(2),
            // A line of its own: its label names the version it leads to.
            CardItem::UpdatePack => Some(3),
            CardItem::Duplicate | CardItem::Export | CardItem::Folder => Some(4),
            CardItem::Remove | CardItem::Uninstall => None,
        };
        let mut lines = Vec::new();
        for g in 0..5 {
            let of: Vec<usize> = (self.items.iter().enumerate())
                .filter(|(_, item)| group(item) == Some(g))
                .map(|(at, _)| at)
                .collect();
            lines.extend(of.chunks(CARD_MENU_PER_LINE).map(<[_]>::to_vec));
        }
        let remove = self.items.iter().position(|item| group(item).is_none());
        (lines, remove)
    }
}

/// The most buttons on one line of a card's menu.
pub const CARD_MENU_PER_LINE: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardItem {
    Play,
    /// „Mody”: the game's Mody (the Library's „Edytuj”).
    Mods,
    /// „Shadery”: the same page on the game's shader packs (where the game offers them: [`kinds_for`]).
    Shaders,
    /// „Paczki zasobów”: the same page on the game's resource packs (1.6.1 on: [`kinds_for`]).
    ResourcePacks,
    /// „Wersja gry”: its version and loader (a game of the player's own).
    Version,
    /// „Ikona”: a game of the player's own's logo.
    Logo,
    /// The star on (`false`: it is on, the item takes it off).
    Favourite(bool),
    /// An own game: removed (asks first).
    Remove,
    /// A ready pack's game: uninstalled (asks first, offers making it the player's own).
    Uninstall,
    /// „Duplikuj”: a copy as a game of the player's own (asks whether its worlds come along).
    Duplicate,
    /// A newer version of its Modrinth pack (asks first).
    UpdatePack,
    /// „Eksportuj (.mrpack)”: into the Downloads folder (asks whether its worlds go in).
    Export,
    /// „Otwórz folder”: the game's own folder in the file manager (where folders open).
    Folder,
}

/// What an input on a shell screen asks of the app around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Mods of game `instance` need another loader version (after an install on Mody): the pre-flight's message with
    /// its fixes, which do not start the game.
    LoaderNeeded {
        instance: String,
        findings: Vec<pgl_core::modcheck::Finding>,
    },
    Nothing,
    /// „Dalej” on Podzielony ekran: the setup's cards (`AppState::split_begin`).
    SplitNext,
    /// „Układ” changed: saved in `launcher.toml` (kept per device).
    SplitLayout,
    Open(Page),
    /// „Opcje uruchamiania” saved (checked): into Zaawansowane's draft, and back there.
    LaunchOpts {
        jvm: Vec<String>,
        env: std::collections::BTreeMap<String, String>,
        wrapper: Vec<String>,
    },
    /// A game's menu over the screen (the Library's „Edytuj”).
    Menu(CardMenu),
    Ask(Confirm),
    Toast(ToastKind, Str),
    /// A toast whose text has `{}` places, filled in order.
    ToastFill(ToastKind, Str, Vec<String>),
    Say(ToastKind, String),
    /// Move the focus here (a list that just arrived).
    Focus(FocusId),
    /// Close `page` if it is the screen shown (its work is done) and say `Str` in a toast.
    Leave(Page, Str),
    /// „Wybierz wersję” over Nowa gra: its versions of the kind chosen in one scrollable list (stepping through hundreds of versions one by one was no way to find one; a modal over the form).
    PickVersion,
    /// A backup was made: the toast says where.
    Saved(PathBuf),
    /// A version was chosen on Wersja gry (with its loader version): `instance` is saved.
    SaveVersion {
        instance: String,
        version: String,
        fabric: Option<String>,
        loader: Loader,
    },
    /// Graj on an instance of Moje gry.
    Play(String),
    /// „Otwórz na LAN” on world `world` of `instance` (alpha8): Play with our server for it, open to the LAN.
    PlayLan {
        instance: String,
        world: String,
    },
    /// A LAN game of `instance`'s version at `address` (alpha8): Play straight into it.
    JoinLan {
        instance: String,
        address: String,
    },
    /// „Dołącz” on a server of `instance`'s list: Play of that game straight into `address`.
    JoinServer {
        instance: String,
        address: String,
    },
    /// A ready pack's game was brought to its tested set before Play (`failed`: why not; the
    /// game starts either way, on what it has).
    PackSynced {
        instance: String,
        failed: Option<String>,
    },
    /// A move by itself ([`Act::MovePack`]) is over; `moved`: the game is on its pack's version now (Home's tile reads
    /// it again). A Play that waited for it goes on.
    PackMoved {
        moved: bool,
    },
    /// The star was moved (`None`: taken off): saved in `launcher.toml`.
    Favourite(Option<String>),
    /// A switch of the hub changed („Wsparcie pada”, „Podzielony ekran”): the app saves its
    /// settings (and leaves a tab that is hidden now).
    Switched,
    /// An instance was made or removed: the backend works out what Home's Play starts again,
    /// the favourite is saved, and the toast says `Str`.
    InstancesChanged(Str),
    /// [`Effect::InstancesChanged`] with its own words (a new game with a note: another controller mod turned off).
    InstancesSaid(String),
    /// The favourite is not an instance any more: saved without it, nothing said.
    FavouriteGone,
    /// A game of the player's own was made and is the chosen one: Nowa gra gives way to its
    /// Mody on Przeglądaj (our mods at the top), and what [`Effect::InstancesChanged`] does.
    NewGameMade,
    /// „Zastosuj” saved the skin here: with an account the backend uploads it (PNG, arms).
    UploadSkin {
        png: Vec<u8>,
        slim: bool,
    },
    /// „Przywróć domyślną”: the backend puts the profile on the default skin.
    ResetSkin,
    /// Skórka's „Peleryna”, „Zastosuj”: wear cape `id` on the account (`None`: no cape).
    WearCape {
        id: Option<String>,
    },
}

/// What Mody's icons are as far as the screen knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IconState {
    Asked,
    Ready(Arc<Icon>),
    /// None to show: the row keeps an empty space (no square).
    Missing,
}

/// Icons kept at most; more and the oldest go (they are asked again when shown).
pub const ICONS_KEPT: usize = 400;

/// How the Library finds an OpenVR runtime ([`LibraryState::vr_runtime`]): `pgl_core::vr::detect`, or a test's own.
/// Every probe compares equal (it is how, not what, the state knows).
#[derive(Clone, Copy)]
pub struct VrProbe(pub fn() -> bool);

impl PartialEq for VrProbe {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for VrProbe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VrProbe")
    }
}

/// The shell screens' state: what was loaded and what is chosen on them.
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryState {
    /// The instance the per-instance screens are about (the chooser „Gra”).
    pub instance: String,
    /// The game Graj starts (`AppState::home_target`, mirrored here): „Dołącz” on Serwery starts it, whichever
    /// game's heading the server is listed under.
    pub target: String,
    /// A game the player's own act made the current one – a Play of it, a game made or installed, a player's copy of
    /// the set game: saved as the favourite once it is listed (`AppState::follow_current`). Nothing else moves the
    /// favourite: a page or a row choosing [`Self::instance`] to show or act on a game (Serwery's and Światy's rows,
    /// Edytuj's pages, the chooser „Gra”, a game gone and its fallback) never does.
    pub made_current: Option<String>,
    /// The worlds kept from removed packs (note 20), listed under Światy.
    pub kept_worlds: Vec<KeptWorld>,
    /// How many servers are kept (note 20): Serwery offers „Dodaj z zachowanych”.
    pub kept_servers: usize,
    /// Every game's servers and worlds by game id: Serwery and Światy list each game with its own under it (no screen of their own). The chosen game's are also `servers` and `worlds`.
    pub game_servers: std::collections::HashMap<String, Load<Vec<Server>>>,
    pub game_worlds: std::collections::HashMap<String, Load<Vec<World>>>,
    /// Pre-1.3 games other launchers announce on the LAN (`BackendEvent::LanGames`, alpha8): Serwery lists those of
    /// the chosen game's version.
    pub lan_games: Vec<pgl_core::lan::Game>,
    /// The favourite instance (the star; Home's Play starts it). Kept by the app's settings.
    pub favourite: Option<String>,
    /// „Wsparcie pada” on the hub (packs v2; `AppSettings::pad`).
    pub pad_support: bool,
    /// „Podzielony ekran” on the hub (`AppSettings::split`; counts with the pad's on: [`Self::split_on`]).
    pub split_support: bool,
    /// „Gra w sieci LAN” on the hub (`AppSettings::lan`): our jar for LAN even with
    /// the pad off; off, the launcher's own LAN rows (Otwórz na LAN, Gry w sieci LAN) are hidden.
    pub lan_support: bool,
    /// „Wsparcie VR” (`AppSettings::vr`, off by default): on, the Library has its VR section; off, no VR game is
    /// listed anywhere ([`Self::instances`] leaves them out).
    pub vr_support: bool,
    /// An OpenVR runtime (SteamVR) was found here (`pgl_core::vr::detect`, through [`Self::vr_probe`]), read when the
    /// switch goes on and when the Library opens: without one the VR section shows „Potrzebny SteamVR” instead of the
    /// VR pack.
    pub vr_runtime: bool,
    /// How [`Self::vr_runtime`] is found (tests put their own).
    pub vr_probe: VrProbe,
    /// Every game as the backend listed it; [`Self::instances`] is this without the VR games while
    /// [`Self::vr_support`] is off.
    instances_all: Load<Vec<Instance>>,
    /// A pack's instance being made: chosen when the list that has it arrives.
    pending_pack: Option<String>,
    /// The first start's VR step switched VR on before anyone signed in: the VR pack installs at the sign-in
    /// ([`Self::signed_in_now`]), since nothing installs signed out ([`needs_account`]). Saved
    /// (`AppSettings::vr_pack_waits`): a quit before the sign-in does not forget it.
    pub vr_pack_waits: bool,
    /// A ready pack not installed yet whose Mody is on screen (its tile's „Edytuj”): the list is
    /// the pack's own, every item „jeszcze nie zainstalowane”, with „Zainstaluj” in place of „Zrób z tego swoją
    /// paczkę”; nothing is asked of the services for it. Cleared by any other page or game chosen.
    pub preview: Option<String>,
    /// A Modrinth modpack version whose Mody is on screen before its install (its version on the pack's page): as [`Self::preview`], the list read from its `.mrpack` ([`Request::PackContents`],
    /// [`Self::preview_items`]), „Zainstaluj” asking the pack's usual question.
    pub modrinth_preview: Option<ModrinthPreview>,
    /// [`Self::modrinth_preview`]'s items as they came.
    pub preview_items: Load<Vec<PackItem>>,
    /// Ikona's page: the game's kept Modrinth icon and whether it wears it („Ikona z Modrintha”).
    pub logo_modrinth: Option<(IconPixels, bool)>,
    /// The ready pack being installed or repaired: only its card says how far.
    pub busy_pack: Option<String>,
    /// The game whose move to its pack's newer Minecraft version runs by itself ([`Act::MovePack`]).
    pub moving: Option<String>,
    /// The games whose move was tried since the launcher started or the Library last opened: a failed one (no
    /// network) is not tried again in a loop; Play's own sync and the next opening try again.
    move_tried: std::collections::HashSet<String>,
    pub mods: Load<Vec<InstalledMod>>,
    pub hits: Load<Vec<ModHit>>,
    pub mods_tab: ModsTab,
    /// The view Sterowanie padem shows (`padpic::VIEWS` tabs: in game, in menus, in inventories, keyboard).
    pub pad_view: usize,
    /// What Mody lists: mods, shader packs or resource packs.
    pub mods_kind: ContentKind,
    /// How many hits the search has in all, and whether the next page is on its way.
    pub hits_total: u32,
    pub hits_more: bool,
    /// Newer versions of installed entries (every kind).
    pub updates: Vec<ModUpdate>,
    /// The content as before the last change is kept („Przywróć stan sprzed aktualizacji” on Mody).
    pub snapshot: bool,
    /// An install or update going on: how far (`total` 0 while it is planned).
    pub mods_busy: Option<ModProgress>,
    /// The search hits' icons by address.
    pub icons: std::collections::HashMap<String, IconState>,
    /// What the browse tab searched for (empty: the most popular).
    pub query: String,
    /// The search field as it is being typed (searched on its Enter or Done).
    pub search: TextEdit,
    pub servers: Load<Vec<Server>>,
    /// The server form's fields.
    pub server_form: ServerForm,
    /// „Opcje uruchamiania” (filled by Zaawansowane as it opens the page).
    pub launch_form: LaunchForm,
    /// Nowa gra's fields.
    pub new_game: NewGameForm,
    pub worlds: Load<Vec<World>>,
    /// Split player 1's worlds when player 1 is not the device's primary account: (game, account, the list).
    pub player_worlds: Option<(String, String, Load<Vec<World>>)>,
    /// The world „Kopiuj lub przenieś” is about.
    pub sending: Option<World>,
    /// The world „Kopie świata” shows, and its copies.
    pub backups_world: Option<World>,
    /// „Zrzuty ekranu”: whose, the list, the pictures by (name, big) and the one shown big.
    pub shots_game: String,
    pub shots: Load<Vec<Shot>>,
    pub shot_pics: std::collections::HashMap<(String, bool), Option<Arc<addgame::Picture>>>,
    pub shot_at: Option<usize>,
    pub backups: Load<Vec<Backup>>,
    /// The server it is about instead (Serwery's „Kopiuj/przenieś”).
    pub sending_server: Option<Server>,
    /// Where it can go: every instance but the one it is in.
    pub instances: Load<Vec<Instance>>,
    pub versions: Load<VersionsInfo>,
    /// „Wersja loadera”'s list of the game shown.
    pub loader_list: Load<loaderpick::LoaderList>,
    pub kind: VersionKind,
    /// The loader chosen on the versions screen; `None`: the instance's own.
    pub loader: Option<Loader>,
    pub packs: Load<Vec<Modpack>>,
    pub players: u8,
    /// „Układ” for two players: side by side (kept per device in `launcher.toml`).
    pub split_side_by_side: bool,
    pub skins: Load<SkinsInfo>,
    /// The instances whose list got our server this run ([`Act::SeedServer`] answered done).
    server_seeded: std::collections::HashSet<String>,
    /// Serwery's list was asked for this run: a seed's answer reads it again.
    servers_asked: bool,
    /// The files „Wczytaj z pliku” offers.
    pub skin_files: Load<Vec<SkinFile>>,
    /// Whether „Otwórz folder” is offered (the services say where it works).
    pub open_folders: bool,
    /// Nobody is signed in (`AppState::signed_out`, kept in step by the reducer): Home's
    /// slider lists every pack, and what [`needs_account`] names neither steps nor has a menu.
    pub signed_out: bool,
    /// The folders „Wczytaj z pliku” lists, as shown.
    pub import_dirs: Vec<String>,
    /// The skin shown in the preview; `None`: the one worn now.
    pub skin_pick: Option<usize>,
    /// Which of Skórka's two lists is shown under its tabs.
    pub skin_tab: SkinTab,
    /// The primary account's owned capes as cached (`BackendEvent::Capes`); `None` while not read.
    pub capes: Option<Vec<skins::OwnedCape>>,
    /// The cape row shown in the preview (0: „Brak peleryny”, `i + 1`: cape `i`); `None`: what the account wears.
    pub cape_pick: Option<usize>,
    /// A cape change was sent and has not answered: further presses are dropped (one call at a time; Mojang limits
    /// profile changes).
    pub cape_busy: bool,
    /// „Plik moda”'s files.
    pub mod_files: Load<Vec<ModFile>>,
    /// The desktop's chooser for „Dodaj plik moda” is to open (the shell takes it).
    pub pick_mod: bool,
    /// The model chosen; `None`: the previewed skin's own.
    pub skin_model: Option<SkinModel>,
    /// How the 3D preview is turned.
    pub skin_view: skin3d::SkinView,
    /// Paczki z Modrinth: the hits, what was searched, the field, the Minecraft filter (`None`: any) and every
    /// loader shown (`false`: Fabric only).
    pub pack_hits: Load<Vec<addgame::PackHit>>,
    /// How many hits the search has in all, and whether its next page was asked for (the last hit reached).
    pub pack_total: u32,
    pub pack_more: bool,
    pub pack_query: String,
    pub pack_search: TextEdit,
    pub pack_mc: Option<String>,
    pub pack_all: bool,
    /// Which source „Dodaj grę” searches (Modrinth, CurseForge, ATLauncher).
    pub pack_source: addgame::PackSource,
    /// Whether CurseForge is offered: a build with its key (`pgl_core::curseforge::key`, told with the instances
    /// found); elsewhere it is simply not listed.
    pub curseforge: bool,
    /// „Pobierz ręcznie”: the files a pack's install waits for, and the install (or update) that runs again.
    pub manual_files: Vec<addgame::ManualInfo>,
    pub manual_act: Option<Act>,
    /// The modpack page shown, and the project it is of.
    pub pack_page: Load<addgame::PackPage>,
    pub pack_open: String,
    /// Gallery pictures by address (`None`: none to show).
    pub pictures: std::collections::HashMap<String, Option<Arc<addgame::Picture>>>,
    /// Prism/MultiMC instances found (Dodaj grę).
    pub found: Load<Vec<addgame::ImportInfo>>,
    /// Newer versions of the games' Modrinth packs (asked once a run, with the first list of games).
    pub pack_updates: Vec<addgame::PackUpdate>,
    /// The packs' updates are being asked for (one question at a time).
    pack_updates_asking: bool,
    /// Gaming mode: no file chooser opens there (Dodaj grę lists the instances found instead).
    pub gaming: bool,
    /// The gaming-mode screen's size in device pixels, `None` outside gaming mode („Rozdzielczość gry”).
    pub game_screen: Option<(u32, u32)>,
    /// „Rozdzielczość gry” by the game's id (`AppSettings::game_height`): the height it is drawn at in gaming mode.
    pub game_height: std::collections::BTreeMap<String, u32>,
    /// The file chooser the shell is to open (`Some(true)`: a folder), taken by the shell.
    pub pick: Option<bool>,
    /// „Wgraj własną ikonę”: the file chooser for a picture, taken by the shell.
    pub pick_logo: bool,
    /// Addresses waiting for their ping, those whose ping is out ([`MAX_PINGS`] at most) and how many.
    ping_queue: Vec<String>,
    pings_flying: std::collections::HashSet<String>,
    pings_out: usize,
    /// The last answer per address: a list read again within [`PING_FRESH`] shows it again
    /// instead of pinging (a tab switch reads the list each time).
    ping_cache: std::collections::HashMap<String, (std::time::Instant, Option<PingAnswer>)>,
    requests: Vec<Request>,
}

/// A ping's answer: the latency in ms and the players online and allowed, when it said.
pub type PingAnswer = (u32, Option<(u32, u32)>);
/// Pings out at once: each holds a thread of the background pool for up to its deadline.
pub const MAX_PINGS: usize = 4;
/// How long a ping's answer stands for a list read again.
pub const PING_FRESH: std::time::Duration = std::time::Duration::from_secs(60);

/// Items per game in a focus index of Serwery's and Światy's rows: game `g`'s item `i` is `g * PER_GAME + i`, so a
/// row keeps its id while the other games' lists arrive.
pub const PER_GAME: usize = 100_000;

/// The focus index of game `g`'s item `i` (`g` an index into `LibraryState::instance_list`).
pub const fn game_item(g: usize, i: usize) -> usize {
    g * PER_GAME + i
}

/// [`game_item`] back: (game, item).
pub const fn split_item(index: usize) -> (usize, usize) {
    (index / PER_GAME, index % PER_GAME)
}

impl LibraryState {
    pub fn new(instance: impl Into<String>) -> Self {
        let instance: String = instance.into();
        Self {
            kept_worlds: Vec::new(),
            kept_servers: 0,
            game_servers: Default::default(),
            game_worlds: Default::default(),
            lan_games: Vec::new(),
            target: instance.clone(),
            instance,
            made_current: None,
            favourite: None,
            pad_support: true,
            split_support: true,
            lan_support: true,
            vr_support: false,
            vr_runtime: false,
            vr_probe: VrProbe(|| pgl_core::vr::detect().is_some()),
            instances_all: Load::Loading,
            pending_pack: None,
            vr_pack_waits: false,
            preview: None,
            modrinth_preview: None,
            preview_items: Load::Loading,
            logo_modrinth: None,
            busy_pack: None,
            moving: None,
            move_tried: Default::default(),
            mods: Load::Loading,
            hits: Load::Loading,
            mods_tab: ModsTab::Installed,
            pad_view: 0,
            mods_kind: ContentKind::Mod,
            hits_total: 0,
            hits_more: false,
            updates: Vec::new(),
            snapshot: false,
            mods_busy: None,
            icons: Default::default(),
            query: String::new(),
            search: TextEdit::line(SEARCH_MAX),
            servers: Load::Loading,
            server_form: ServerForm::default(),
            launch_form: LaunchForm::default(),
            new_game: NewGameForm::default(),
            worlds: Load::Loading,
            player_worlds: None,
            sending: None,
            backups_world: None,
            shots_game: String::new(),
            shots: Load::Loading,
            shot_pics: std::collections::HashMap::new(),
            shot_at: None,
            backups: Load::Loading,
            sending_server: None,
            instances: Load::Loading,
            versions: Load::Loading,
            loader_list: Load::Loading,
            kind: VersionKind::Release,
            loader: None,
            packs: Load::Loading,
            players: 2,
            split_side_by_side: false,
            game_screen: None,
            game_height: Default::default(),
            skins: Load::Loading,
            server_seeded: Default::default(),
            servers_asked: false,
            skin_files: Load::Loading,
            open_folders: true,
            signed_out: false,
            import_dirs: Vec::new(),
            skin_pick: None,
            skin_tab: SkinTab::Skin,
            capes: None,
            cape_pick: None,
            cape_busy: false,
            mod_files: Load::Loading,
            pick_mod: false,
            skin_model: None,
            skin_view: skin3d::SkinView::default(),
            pack_hits: Load::Loading,
            pack_total: 0,
            pack_more: false,
            pack_query: String::new(),
            pack_search: TextEdit::line(SEARCH_MAX),
            pack_mc: Some(packs::PACKS_MINECRAFT.to_string()),
            pack_all: false,
            pack_source: addgame::PackSource::Modrinth,
            curseforge: false,
            manual_files: Vec::new(),
            manual_act: None,
            pack_page: Load::Loading,
            pack_open: String::new(),
            pictures: Default::default(),
            found: Load::Loading,
            pack_updates: Vec::new(),
            pack_updates_asking: false,
            gaming: false,
            pick: None,
            pick_logo: false,
            ping_queue: Vec::new(),
            pings_flying: Default::default(),
            pings_out: 0,
            ping_cache: Default::default(),
            requests: Vec::new(),
        }
    }

    /// Asks for the ready packs (Home's slider lists them while nobody is signed in).
    pub fn ask_packs(&mut self) {
        self.ask(Request::Packs);
    }

    /// Asks whether the games' packs have newer versions (their cards mark it, Edytuj offers it): when the launcher
    /// starts and each time Biblioteka opens, one question at a time, off the UI thread. The service keeps each
    /// source's answer for a while ([`upstream::VERSIONS_TTL`], [`packsrc::OFFERS_TTL`]), so a question soon after
    /// another costs no network; a source that cannot be reached keeps the marks as they were.
    pub fn ask_pack_updates(&mut self) {
        if !self.pack_updates_asking {
            self.pack_updates_asking = true;
            self.ask(Request::PackUpdates);
        }
    }

    /// The newer version of game `id`'s pack, when it has one.
    pub fn pack_update_of(&self, id: &str) -> Option<&addgame::PackUpdate> {
        self.pack_updates.iter().find(|u| u.instance == id)
    }

    /// Asks for the skins (Home's tile shows the chosen one).
    pub fn ask_skins(&mut self) {
        self.ask(Request::Skins);
    }

    /// Asks for our server on the chosen game's list ([`Act::SeedServer`]) until it went through once this run.
    pub fn seed_servers(&mut self) {
        let instance = self.instance.clone();
        self.seed_server(&instance);
    }

    /// Asks for our server on game `instance`'s list until it went through once this run.
    fn seed_server(&mut self, instance: &str) {
        if !self.server_seeded.contains(instance) && self.has_server_list_in(instance) {
            let instance = instance.to_string();
            self.act(Act::SeedServer { instance });
        }
    }

    /// Asks for the fixes of mods that cannot load together (the pre-flight's message).
    pub fn ask_fixes(&mut self, instance: String, findings: Vec<pgl_core::modcheck::Finding>) {
        self.ask(Request::ModFixes { instance, findings });
    }

    /// Sends an action that is not a shell screen's own (a fix the pre-flight's message offered).
    pub fn ask_act(&mut self, act: Act) {
        self.ask(Request::Act(act));
    }

    /// Asks for the instances (Home's tile names the one it starts, the chooser steps through them).
    pub fn ask_instances(&mut self) {
        self.ask(Request::Instances);
    }

    /// Whether `page` shows the instance chooser: a page where one is chosen, with more than
    /// one instance to choose from (one alone is no choice: nothing is shown that does nothing).
    ///
    /// None does today: Serwery and Światy list every game with its own under it, Mody and
    /// Wersja gry open for the game Biblioteka's card was edited from.
    pub fn chooser(&self, _page: Page) -> bool {
        false
    }

    /// Serwery's and Światy's games (`page`), as indices into [`Self::instance_list`]: those with servers (worlds)
    /// first, in the games' order otherwise.
    pub fn overview(&self, page: Page) -> Vec<usize> {
        let mut games: Vec<usize> = (0..self.instance_list().len()).collect();
        games.sort_by_key(|&g| self.game_count(page, g) == 0);
        games
    }

    /// How many servers (`Page::Servers`) or worlds game `g` (an index into [`Self::instance_list`]) has as read so
    /// far (0 until its list came).
    pub fn game_count(&self, page: Page, g: usize) -> usize {
        let Some(id) = self.instance_list().get(g).map(|i| i.id.as_str()) else {
            return 0;
        };
        if page == Page::Servers {
            (self.game_servers.get(id))
                .and_then(Load::ready)
                .map_or(0, Vec::len)
        } else {
            (self.game_worlds.get(id))
                .and_then(Load::ready)
                .map_or(0, Vec::len)
        }
    }

    /// Game `g`'s id (an index into [`Self::instance_list`]).
    pub fn game_id(&self, g: usize) -> Option<&str> {
        self.instance_list().get(g).map(|i| i.id.as_str())
    }

    /// Game `g`'s servers, as read so far.
    pub fn servers_of(&self, g: usize) -> Option<&Load<Vec<Server>>> {
        self.game_servers.get(self.game_id(g)?)
    }

    /// Game `g`'s worlds, as read so far.
    pub fn worlds_of(&self, g: usize) -> Option<&Load<Vec<World>>> {
        self.game_worlds.get(self.game_id(g)?)
    }

    /// The server a row's focus index names (`ids::server(game_item(g, i))`).
    pub fn server_at(&self, index: usize) -> Option<&Server> {
        let (g, i) = split_item(index);
        self.servers_of(g)?.ready()?.get(i)
    }

    /// The world a row's focus index names (`ids::world(game_item(g, i))`).
    pub fn world_at(&self, index: usize) -> Option<&World> {
        let (g, i) = split_item(index);
        self.worlds_of(g)?.ready()?.get(i)
    }

    /// Reads every listed game's servers (`Page::Servers`) or worlds again, our server put on each game's list
    /// first (once a run, [`Self::seed_servers`]). `missing`: only the games not read yet (a list of games that
    /// arrived later).
    fn ask_overview(&mut self, page: Page, missing: bool) {
        let ids: Vec<String> = (self.instance_list().iter())
            .map(|i| i.id.clone())
            .collect();
        for instance in ids {
            if page == Page::Servers {
                if missing && self.game_servers.contains_key(&instance) {
                    continue;
                }
                // No list before b1.8: nothing to read (its LAN games are still listed).
                if !self.has_server_list_in(&instance) {
                    self.game_servers.insert(instance, Load::Ready(Vec::new()));
                    continue;
                }
                self.game_servers
                    .entry(instance.clone())
                    .or_insert(Load::Loading);
                self.seed_server(&instance);
                self.ask(Request::Servers { instance });
            } else {
                if missing && self.game_worlds.contains_key(&instance) {
                    continue;
                }
                self.game_worlds
                    .entry(instance.clone())
                    .or_insert(Load::Loading);
                self.ask(Request::Worlds { instance });
            }
        }
    }

    /// The chosen instance's name for a page title, while there is more than one; a pack's own before its install.
    pub fn chosen_name(&self, lang: Lang) -> Option<String> {
        // A pack's Mody before its install is about the pack, not the game chosen before.
        if let Some(p) = self.preview_pack() {
            return Some(p.title.get(lang).to_string());
        }
        if let Some(m) = &self.modrinth_preview {
            return Some(m.title.clone());
        }
        if self.instance_list().len() < 2 {
            return None;
        }
        Some(match self.instance_of(&self.instance) {
            Some(i) => i.name.get(lang).to_string(),
            None => self.instance.clone(),
        })
    }

    /// The instances as known, default first.
    pub fn instance_list(&self) -> &[Instance] {
        self.instances
            .ready()
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// The game to fall back to when the chosen one is gone (`except`: the one going): the
    /// favourite, else the first listed. With no game at all the default's id, which nothing
    /// plays (Home's tile then leads to Biblioteka, `AppState::hero`).
    pub fn fallback_instance(&self, except: &str) -> String {
        let listed = |id: &str| id != except && self.instance_of(id).is_some();
        (self.favourite.clone().filter(|f| listed(f)))
            .or_else(|| {
                (self.instance_list().iter())
                    .find(|i| i.id != except)
                    .map(|i| i.id.clone())
            })
            .unwrap_or_else(|| pgl_core::instance::DEFAULT_INSTANCE.to_string())
    }

    /// Whether the list is known and holds no game at all (the default removed, nothing else
    /// made): Home's tile leads to Biblioteka instead of a Play that cannot start.
    pub fn no_games(&self) -> bool {
        self.instances.ready().is_some_and(Vec::is_empty)
    }

    /// Whether `page` is about one game's files and there is no game at all.
    pub fn no_game_for(&self, page: Page) -> bool {
        !(page == Page::Mods && self.previewing())
            && self.no_games()
            && matches!(
                page,
                Page::Mods | Page::Servers | Page::Worlds | Page::Versions
            )
    }

    /// The instance `id` as listed.
    pub fn instance_of(&self, id: &str) -> Option<&Instance> {
        self.instance_list().iter().find(|i| i.id == id)
    }

    /// Serwery's games that keep no server list and have no LAN game to list (so no row): each named under the last
    /// row with a line saying so.
    pub fn games_without_server_list(&self) -> Vec<usize> {
        (self.overview(Page::Servers).into_iter())
            .filter(|&g| {
                self.game_id(g).is_some_and(|id| {
                    !self.has_server_list_in(id) && self.lan_games_in(id).is_empty()
                })
            })
            .collect()
    }

    /// Whether game `id` keeps a server list (none before b1.8, [`eras::has_server_list`]); a
    /// game not listed yet is taken to have one.
    pub fn has_server_list_in(&self, id: &str) -> bool {
        self.instance_of(id)
            .is_none_or(|i| eras::has_server_list(&i.minecraft))
    }

    /// Whether the chosen game's worlds offer „Otwórz na LAN” (alpha8): a pre-1.3 game the launcher hosts on a
    /// server (`pgl_core::legacyserver::lan_hostable`; the backend checks the join mod again).
    pub fn lan_hostable(&self) -> bool {
        self.lan_hostable_in(&self.instance)
    }

    /// Whether game `id`'s worlds offer „Otwórz na LAN” (as [`Self::lan_hostable`]).
    pub fn lan_hostable_in(&self, id: &str) -> bool {
        // „Gra w sieci LAN” off in the Library: the launcher's own LAN is not offered.
        self.lan_support
            && self
                .instance_of(id)
                .is_some_and(|i| pgl_core::support::old_lan_hostable(&i.minecraft))
    }

    /// The LAN games Serwery lists (alpha8): those of the chosen game's version, and only for a game that plays on
    /// such a server.
    pub fn lan_games_here(&self) -> Vec<&pgl_core::lan::Game> {
        self.lan_games_in(&self.instance)
    }

    /// Whether game `id` can be started straight into a server („Dołącz”): the way its version takes a server at
    /// start (`pgl_core::split::join_args`): quick play from 1.20, `--server` 1.6–1.19, and for a game that crashes
    /// when it connects that early (1.14–1.19, `split::connects_too_early`) only our Fabric jar's late join, so only
    /// with our jar in that game. Before 1.6 Mojang's own start (LaunchWrapper's tweakers) does not hand `--server` to
    /// the game; Fabric's applet launcher (Ornithe, Legacy Fabric) turns it into the applet's `server`/`port`, which
    /// those games read at start (proven on 1.2.5), so only on a Fabric loader. The backend checks the arguments and
    /// the late join again.
    pub fn joins_server_in(&self, id: &str) -> bool {
        let Some(inst) = self.instance_of(id) else {
            return false;
        };
        let mc = inst.minecraft.trim();
        // A game not made yet gets the newest release.
        if mc.is_empty() {
            return true;
        }
        if pgl_core::split::connects_too_early(mc) {
            // Our jar goes in with the pad's support or with LAN play on (`pad::wanted`); `Some(false)` with the pad
            // on everywhere is the game taken out of it.
            let fabric = matches!(inst.loader, Loader::Fabric | Loader::Quilt);
            return fabric
                && match inst.pad {
                    Some(true) => true,
                    Some(false) => !self.pad_support && self.lan_support,
                    None => false,
                };
        }
        if pgl_core::split::has_quick_play(mc) || eras::at_least(mc, SERVER_AT_START_SINCE) {
            return true;
        }
        matches!(
            inst.loader,
            Loader::Fabric | Loader::Quilt | Loader::LegacyFabric
        )
    }

    /// Whether „Dołącz” starts the game Graj starts ([`Self::target`]) into a server: that game can
    /// ([`Self::joins_server_in`]), whichever game's heading the server is under.
    pub fn target_joins(&self) -> bool {
        self.joins_server_in(&self.target)
    }

    /// Whether the server a row's focus index names can be joined from here („Dołącz”): the game Graj starts can
    /// ([`Self::target_joins`]) and the server's address is one a game may be started into.
    pub fn joins_server_at(&self, index: usize) -> bool {
        self.target_joins()
            && self
                .server_at(index)
                .is_some_and(|s| pgl_core::split::valid_server_address(s.address.trim()))
    }

    /// The LAN games Serwery lists under game `id` (as [`Self::lan_games_here`]).
    pub fn lan_games_in(&self, id: &str) -> Vec<&pgl_core::lan::Game> {
        if !self.lan_support {
            return Vec::new();
        }
        let Some(mc) = self.instance_of(id).map(|i| i.minecraft.as_str()) else {
            return Vec::new();
        };
        if !pgl_core::support::old_lan_hostable(mc) {
            return Vec::new();
        }
        self.lan_games
            .iter()
            .filter(|g| g.minecraft == mc)
            .collect()
    }

    /// Graj's packs slider (Graj shows the game it starts and our three ready
    /// packs): one card per ready pack, its game's (Graj) when it is installed, else the pack itself
    /// (Zainstaluj). The Library has no slider any more (its tiles: [`Self::tiles`]).
    pub fn slides(&self) -> Vec<Slide> {
        (self
            .packs
            .ready()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter())
        .enumerate()
        // A VR pack only where the Library shows its tile („Wsparcie VR” on and SteamVR found).
        .filter(|(_, p)| !p.vr || (self.vr_support && self.vr_runtime))
        .map(|(k, p)| match self.pack_instance(&p.id) {
            Some(game) => Slide::Game(game.id.clone()),
            None => Slide::Ready(k),
        })
        .collect()
    }

    /// The slider's focus row (none while there is no card).
    pub fn slider_row(&self) -> Option<Vec<FocusId>> {
        let n = self.slides().len();
        (n > 0).then(|| (0..n).map(ids::slide).collect())
    }

    /// What ready pack `i`'s card says: not installed, being installed (how far: only the pack
    /// being installed, never every card), installed (it has its game).
    pub fn pack_state(&self, i: usize) -> PackState {
        let Some(pack) = self.packs.ready().and_then(|p| p.get(i)) else {
            return PackState::NotInstalled;
        };
        if self.busy_pack.as_deref() == Some(pack.id.as_str()) {
            return PackState::Installing(self.mods_busy.clone().unwrap_or_default());
        }
        match self.pack_instance(&pack.id) {
            Some(_) => PackState::Installed,
            None => PackState::NotInstalled,
        }
    }

    /// Before Play of a ready pack's game: asks for it to be brought to the pack's tested set
    /// (answered as [`Effect::PackSynced`]). False when `instance` is no ready pack's game
    /// (the default, a game of the player's own, a pack this launcher no longer has): its Play
    /// goes on at once.
    pub fn sync_pack(&mut self, instance: &str) -> bool {
        // A game of the player's own: the backend moves it with the pack it came from, if any (its origin file).
        if self
            .instance_of(instance)
            .is_some_and(|i| i.own && i.pack.is_none())
        {
            self.start_busy(Act::SyncPack {
                instance: instance.to_string(),
                pack: String::new(),
                items: Vec::new(),
            });
            return true;
        }
        let Some(pack) = self
            .instance_of(instance)
            .and_then(|i| i.pack.clone())
            .and_then(|id| packs::ready().ok()?.into_iter().find(|p| p.id == id))
        else {
            return false;
        };
        self.busy_pack = Some(pack.id.clone());
        self.start_busy(Act::SyncPack {
            instance: instance.to_string(),
            pack: pack.id,
            items: pack.items,
        });
        true
    }

    /// The ready pack game `inst` follows to newer Minecraft versions: its own pack, or for a game of the player's own
    /// made from one, that pack ([`Instance::follows`]).
    pub fn followed_pack(&self, inst: &Instance) -> Option<&Modpack> {
        let id = inst.pack.as_deref().or(inst.follows.as_deref())?;
        self.packs.ready()?.iter().find(|p| p.id == id)
    }

    /// Game `inst`'s version as the cards and Home show it ([`shown_version`]).
    pub fn game_version(&self, inst: &Instance) -> ShownVersion {
        match self.followed_pack(inst) {
            // A pinned pack (the VR pack on 26.3) is not on the newest version and never moves: its game shows its
            // own version, unmarked, with no move pending.
            Some(p) if p.pinned.is_some() => shown_version(&inst.minecraft, None),
            p => shown_version(&inst.minecraft, p.map(|p| p.minecraft.as_str())),
        }
    }

    /// The games whose move to their pack's newer Minecraft version is pending, in the list's order.
    pub fn pending_moves(&self) -> Vec<String> {
        (self.instance_list().iter())
            .filter(|i| i.made && self.game_version(i).pending)
            .map(|i| i.id.clone())
            .collect()
    }

    /// Starts the next pending move ([`Act::MovePack`]), one at a time and each once until the Library opens again,
    /// while nothing else of the packs or mods runs. The shell refuses it while a game runs or a Play is on its way
    /// (the answer is then quiet, as a failure is).
    fn start_moves(&mut self) {
        if self.moving.is_some() || self.mods_busy.is_some() || self.busy_pack.is_some() {
            return;
        }
        let Some(id) = (self.pending_moves().into_iter()).find(|i| !self.move_tried.contains(i))
        else {
            return;
        };
        self.move_tried.insert(id.clone());
        // Its card says how far, as an install's does (a ready pack's own card; a copy has none).
        self.busy_pack = (self.instance_of(&id)).and_then(|i| i.pack.clone());
        self.moving = Some(id.clone());
        self.start_busy(Act::MovePack { instance: id });
    }

    /// The verb on ready pack `i`'s card (its pill and the hint's A).
    pub fn pack_verb(&self, i: usize) -> Str {
        match self.pack_state(i) {
            PackState::Installed => Str::Play,
            _ => Str::VerbInstall,
        }
    }

    /// The instance of a ready pack, when it is there.
    pub fn pack_instance(&self, pack: &str) -> Option<&Instance> {
        (self.instance_list().iter()).find(|i| i.pack.as_deref() == Some(pack))
    }

    /// The Library's tiles: the ready packs (Polecamy), then every installed game that is no ready pack's („Moja
    /// gra”, the player's own, imports, packs this launcher no longer ships).
    ///
    /// With „Wsparcie VR” on, the VR section comes between them: the VR packs (only where an OpenVR runtime was found,
    /// [`Self::vr_runtime`]; else „Potrzebny SteamVR” stands in their place) and the VR games (a VR pack's own game
    /// whose pack tile is not shown, the player's copies of one). Off, no VR pack or game is a tile.
    pub fn tiles(&self) -> Vec<Tile> {
        let packs = self.packs.ready().map(Vec::as_slice).unwrap_or_default();
        let vr_packs_shown = self.vr_support && self.vr_runtime;
        let shown = |p: &Modpack| !p.vr || vr_packs_shown;
        let has_tile = |id: &str| packs.iter().any(|p| p.id == id && shown(p));
        let games = |vr: bool| {
            (self.instance_list().iter())
                .filter(move |i| i.is_vr() == vr && !i.pack.as_deref().is_some_and(has_tile))
                .map(|i| Tile::Game(i.id.clone()))
        };
        let packs_of = |vr: bool| {
            (packs.iter().enumerate())
                .filter(move |(_, p)| p.vr == vr && shown(p))
                .map(|(k, _)| Tile::Pack(k))
        };
        packs_of(false)
            .chain(packs_of(true))
            .chain(games(true).filter(|_| self.vr_support))
            .chain(games(false))
            .collect()
    }

    /// How many of [`Self::tiles`] are Polecamy's (the first row): the ready packs that are no VR packs.
    pub fn recommended_count(&self) -> usize {
        self.packs
            .ready()
            .map_or(0, |p| p.iter().filter(|p| !p.vr).count())
    }

    /// How many of [`Self::tiles`] after Polecamy's are the VR section's (0 with „Wsparcie VR” off).
    pub fn vr_count(&self) -> usize {
        let rec = self.recommended_count();
        let tiles = self.tiles();
        (tiles.iter().skip(rec))
            .take_while(|t| match t {
                Tile::Pack(_) => true,
                Tile::Game(id) => self.instance_of(id).is_some_and(Instance::is_vr),
            })
            .count()
    }

    /// The VR section is shown: „Wsparcie VR” on.
    pub fn vr_section(&self) -> bool {
        self.vr_support
    }

    /// „Potrzebny SteamVR” in the VR section: the switch on and no OpenVR runtime found (the VR pack is not offered).
    pub fn vr_needs_runtime(&self) -> bool {
        self.vr_support && !self.vr_runtime
    }

    /// „Wsparcie VR” switched (Ustawienia): the runtime is looked for again when it goes on, and the games list
    /// shows or hides the VR games at once. Installed VR games stay on disk either way.
    pub fn set_vr_support(&mut self, on: bool) {
        self.vr_support = on;
        // VR off (Ustawienia's switch too): the VR pack no longer waits for a sign-in.
        self.vr_pack_waits &= on;
        if on {
            self.vr_runtime = (self.vr_probe.0)();
        }
        self.show_instances();
    }

    /// The first start's VR step switched „Wsparcie VR” on (the player's own act, as „Ustaw”): the VR pack's game
    /// becomes the set game at once; a VR pack not installed yet installs now, as „Ustaw” on its tile installs it,
    /// and is set as soon as it is listed (`made_current`). Nothing where the pack is not offered (no runtime) or
    /// another install is under way. Signed out (`signed_in` false: the VR step comes before the account step) the
    /// install waits for the sign-in ([`Self::signed_in_now`]): nothing installs signed out.
    pub fn set_vr_pack(&mut self, signed_in: bool) {
        let Some(pack) = (self.packs.ready())
            .and_then(|p| p.iter().find(|p| p.vr))
            .cloned()
        else {
            return;
        };
        match self.pack_instance(&pack.id).map(|i| i.id.clone()) {
            Some(id) => {
                self.favourite = Some(id);
                self.made_current = None;
            }
            None if self.vr_runtime && !signed_in => self.vr_pack_waits = true,
            None if self.vr_runtime && self.mods_busy.is_none() => {
                self.pending_pack = Some(pack.id.clone());
                self.busy_pack = Some(pack.id.clone());
                self.start_busy(Act::NewPackInstance {
                    pack: Box::new(pack),
                });
            }
            None => {}
        }
    }

    /// Someone is signed in: a VR pack the first start's VR step left waiting installs now (VR still on). It keeps
    /// waiting until the packs and the games are listed and no other install runs (after a restart the account can
    /// come first: the pack is neither dropped nor installed beside the game it already has). `true` when the wait
    /// ended, so the settings are saved without it.
    pub fn signed_in_now(&mut self) -> bool {
        if !self.vr_pack_waits {
            return false;
        }
        if self.vr_support
            && (self.packs.ready().is_none()
                || self.instances_all.ready().is_none()
                || self.mods_busy.is_some())
        {
            return false;
        }
        self.vr_pack_waits = false;
        if self.vr_support {
            self.set_vr_pack(true);
        }
        true
    }

    /// The VR step switched „Wsparcie VR” off again: the set game is `before` again (`None`: the step's switch-on was
    /// before a quit, so only a VR game set is dropped), and a VR pack still installing is not set when it is listed
    /// (its game stays, hidden with VR off).
    pub fn unset_vr_pack(&mut self, before: Option<Option<String>>) {
        self.vr_pack_waits = false;
        let vr_pack =
            |p: &str| (self.packs.ready()).is_some_and(|l| l.iter().any(|k| k.vr && k.id == p));
        if self.pending_pack.as_deref().is_some_and(vr_pack) {
            self.pending_pack = None;
        }
        let vr_game = |id: &str| {
            (self.instances_all.ready())
                .and_then(|l| l.iter().find(|i| i.id == id))
                .is_some_and(Instance::is_vr)
        };
        if self.made_current.as_deref().is_some_and(vr_game) {
            self.made_current = None;
        }
        self.favourite = match before {
            Some(before) => before,
            None => self.favourite.take().filter(|f| !vr_game(f)),
        };
    }

    /// [`Self::instances`] from every game listed: the VR games only with „Wsparcie VR” on.
    fn show_instances(&mut self) {
        self.instances = match &self.instances_all {
            Load::Ready(all) => Load::Ready(
                (all.iter())
                    .filter(|i| self.vr_support || !i.is_vr())
                    .cloned()
                    .collect(),
            ),
            other => other.clone(),
        };
    }

    /// The game of tile `i`: its instance, a ready pack's when it is installed.
    pub fn tile_game(&self, i: usize) -> Option<&Instance> {
        match self.tiles().get(i)? {
            Tile::Pack(k) => {
                let id = &self.packs.ready()?.get(*k)?.id;
                self.pack_instance(id)
            }
            Tile::Game(id) => self.instance_of(id),
        }
    }

    /// Tile `i`'s focus items: „Wybierz” and „Edytuj” for a game, „Zainstaluj” and „Edytuj” (its list before the
    /// install) for a ready pack not installed.
    fn tile_ids(&self, i: usize) -> Vec<FocusId> {
        vec![ids::tile_set(i), ids::tile_edit(i)]
    }

    /// The Library's focus rows (Home's Biblioteka): Polecamy's tiles, the VR section's, then „Nowa gra” and „Dodaj
    /// grę” beside the heading of the player's games (review 1.0 item 1: under the last game they were below the
    /// fold), then those games three to a row.
    pub fn tile_rows(&self) -> Vec<Vec<FocusId>> {
        let n = self.tiles().len();
        let rec = self.recommended_count().min(n);
        let vr = self.vr_count().min(n - rec);
        let first = (rec > 0).then(|| (0..rec).flat_map(|i| self.tile_ids(i)).collect());
        let vr_rows: Vec<usize> = (rec..rec + vr).collect();
        let others: Vec<usize> = (rec + vr..n).collect();
        let row = |c: &[usize]| c.iter().flat_map(|&i| self.tile_ids(i)).collect();
        first
            .into_iter()
            .chain(vr_rows.chunks(TILES_PER_ROW).map(row))
            .chain([vec![ids::NEW_GAME, ids::ADD_GAME]])
            .chain(others.chunks(TILES_PER_ROW).map(row))
            .collect()
    }

    /// „Edytuj” of a game: Mody, Shadery and Paczki zasobów (each kind the game has, [`kinds_for`]; a ready pack's
    /// lists read-only), Wersja gry (a game of the player's own; a ready pack's version is the pack's), a newer
    /// Modrinth version, Duplikuj, Eksportuj, Usuń or Odinstaluj. No Graj: the Library sets, Graj plays.
    pub fn edit_menu(&self, id: &str) -> Option<CardMenu> {
        if self.signed_out {
            return None;
        }
        let inst = self.instance_of(id)?.clone();
        let ready = inst.pack.is_some();
        let update =
            (self.pack_updates.iter().any(|u| u.instance == id)).then_some(CardItem::UpdatePack);
        let kinds = kinds_for(Some(&inst.minecraft));
        let kind = |k: ContentKind, item: CardItem| kinds.contains(&k).then_some(item);
        let items = [
            Some(CardItem::Mods),
            kind(ContentKind::Shader, CardItem::Shaders),
            kind(ContentKind::ResourcePack, CardItem::ResourcePacks),
            (!ready).then_some(CardItem::Version),
            (!ready).then_some(CardItem::Logo),
            update,
            Some(CardItem::Duplicate),
            Some(CardItem::Export),
            self.open_folders.then_some(CardItem::Folder),
            Some(if ready {
                CardItem::Uninstall
            } else {
                CardItem::Remove
            }),
        ]
        .into_iter()
        .flatten()
        .collect();
        Some(CardMenu {
            instance: id.to_string(),
            name: inst.name,
            items,
            edit: true,
        })
    }

    /// Makes `id` the instance the per-instance screens are about; what `page` shows is read
    /// again for it.
    pub fn choose(&mut self, id: &str, page: Option<Page>) {
        // A pack's preview on Mody (a Modrinth modpack just installed from it): Mody lists the game's own again.
        let previewed = self.previewing();
        self.end_preview();
        if self.instance == id {
            if previewed && page.is_none() {
                self.ask_mods();
            }
            return;
        }
        self.instance = id.to_string();
        self.updates.clear();
        self.loader = None;
        match page {
            Some(page) => self.open(page),
            None if previewed => self.ask_mods(),
            None => {}
        }
    }

    /// Player 1 of the split setup picked game `id`: it becomes the chosen game, and its worlds and servers
    /// (player 1's list) are read again.
    pub fn split_host(&mut self, id: &str) {
        if self.instance == id {
            return;
        }
        self.choose(id, None);
        self.worlds = Load::Loading;
        self.servers = Load::Loading;
        self.ask(Request::Worlds {
            instance: id.to_string(),
        });
        self.ask(Request::Servers {
            instance: id.to_string(),
        });
    }

    /// Split player 1 plays game `instance` as account `uuid`, not the device's primary: that
    /// account's own worlds in the game are read (once per game and account).
    pub fn split_player_worlds(&mut self, instance: &str, uuid: &str) {
        if (self.player_worlds.as_ref()).is_some_and(|(i, u, _)| i == instance && u == uuid) {
            return;
        }
        self.player_worlds = Some((instance.to_string(), uuid.to_string(), Load::Loading));
        self.ask(Request::PlayerWorlds {
            instance: instance.to_string(),
            uuid: uuid.to_string(),
        });
    }

    /// A split start installs ready pack `pack` before it runs: the same install as the pack card's
    /// „Zainstaluj”, its progress in `mods_busy`.
    pub fn split_install(&mut self, pack: Modpack) {
        self.busy_pack = Some(pack.id.clone());
        self.start_busy(Act::NewPackInstance {
            pack: Box::new(pack),
        });
    }

    /// The requests queued since the last call, oldest first.
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    fn ask(&mut self, request: Request) {
        self.requests.push(request);
    }

    fn act(&mut self, act: Act) {
        self.ask(Request::Act(act));
    }

    /// „Kopie świata”'s list read again (for the world it shows, if any).
    fn ask_backups(&mut self) {
        if let Some(w) = &self.backups_world {
            let (instance, world) = (self.instance.clone(), w.id.clone());
            self.ask(Request::Backups { instance, world });
        }
    }

    /// A page was opened: what it shows is asked for again (a page always shows fresh data),
    /// and what was only chosen on it starts over.
    pub fn open(&mut self, page: Page) {
        if page != Page::Mods {
            self.end_preview();
        }
        // A ready pack's Mody before its install: its own list, nothing asked (a Modrinth modpack's: its `.mrpack`'s).
        if page == Page::Mods && self.previewing() {
            self.mods_tab = ModsTab::Installed;
            if let Some(m) = &self.modrinth_preview
                && !matches!(self.preview_items, Load::Ready(_))
            {
                self.preview_items = Load::Loading;
                self.ask(Request::PackContents {
                    project: m.project.clone(),
                    version: m.version.id.clone(),
                });
            }
            self.fill_preview();
            return;
        }
        let instance = self.instance.clone();
        // What the page lists is read again; until it comes the page says so. (The hub keeps
        // its counts meanwhile.)
        match page {
            // The Library opens: a pack whose move failed before (no network then) is tried again, once.
            Page::Hub => {
                if self.moving.is_none() {
                    self.move_tried.clear();
                }
                // SteamVR installed (or removed) while the launcher ran shows the next time the Library opens.
                if self.vr_support {
                    self.vr_runtime = (self.vr_probe.0)();
                }
                self.start_moves();
                self.ask_pack_updates();
            }
            Page::Mods => (self.mods, self.hits) = (Load::Loading, Load::Loading),
            // Each game's list stays shown until its new one comes.
            Page::Servers | Page::Worlds => {}
            Page::WorldTarget | Page::Instances => {
                (self.instances, self.instances_all) = (Load::Loading, Load::Loading)
            }
            Page::ServerForm | Page::LaunchOpts => {}
            Page::LoaderVersions => self.loader_list = Load::Loading,
            Page::Versions | Page::NewGame => self.versions = Load::Loading,
            Page::Split => {}
            Page::Skins => {
                self.skins = Load::Loading;
                // Every visit starts three quarters from the front.
                self.skin_view = skin3d::SkinView::default();
            }
            Page::SkinFiles => self.skin_files = Load::Loading,
            Page::ModFiles => self.mod_files = Load::Loading,
            Page::Backups => self.backups = Load::Loading,
            Page::Screenshots => {
                self.shots = Load::Loading;
                self.shot_at = None;
                self.shot_pics.clear();
            }
            // Every visit starts in game; the list it reads stays shown meanwhile.
            Page::PadControls => self.pad_view = 0,
            Page::Logo => {}
            Page::AddGame => self.found = Load::Loading,
            Page::Modpacks => self.pack_hits = Load::Loading,
            Page::ModpackPage => self.pack_page = Load::Loading,
            Page::ManualFiles => {}
        }
        match page {
            Page::Hub => {
                self.ask(Request::Mods {
                    instance: instance.clone(),
                    kind: self.mods_kind,
                });
                self.ask(Request::Worlds {
                    instance: instance.clone(),
                });
                self.ask(Request::Versions {
                    instance: instance.clone(),
                });
                self.ask(Request::Servers { instance });
                self.ask(Request::Packs);
                self.ask(Request::Instances);
            }
            Page::Instances => self.ask(Request::Instances),
            // The releases with Fabric to choose from (what Wersja gry lists).
            Page::NewGame => self.ask(Request::Versions { instance }),
            Page::Mods => {
                self.ask(Request::Instances);
                self.ask_mods();
                self.ask(Request::Snapshot {
                    instance: instance.clone(),
                });
                self.ask(Request::Updates { instance });
            }
            // Every game with its servers (worlds) under it: each game's list is read again (the old one stays shown
            // meanwhile), and a game listed later is read as the games arrive.
            Page::Servers => {
                self.servers_asked = true;
                self.ask(Request::KeptServers);
                self.ask(Request::Instances);
                self.ask_overview(Page::Servers, false);
            }
            Page::Worlds => {
                self.ask(Request::KeptWorlds);
                // Where a world could go: „Kopiuj/przenieś” shows only when there is somewhere.
                self.ask(Request::Instances);
                self.ask_overview(Page::Worlds, false);
            }
            Page::WorldTarget => self.ask(Request::Instances),
            Page::ServerForm | Page::LaunchOpts => {}
            Page::LoaderVersions => self.ask(Request::LoaderVersions { instance }),
            Page::Versions => {
                self.loader = None;
                self.ask(Request::Instances);
                self.ask(Request::Versions { instance });
            }
            Page::Split => {
                // The games a card can play.
                self.ask(Request::Instances);
                // Player 1's world list in the setup: the instance's worlds and servers.
                self.ask(Request::Worlds {
                    instance: instance.clone(),
                });
                self.ask(Request::Servers { instance });
            }
            Page::Skins => {
                self.skin_pick = None;
                self.skin_model = None;
                // Left on the capes, the model stood with its back turned.
                if self.skin_tab == SkinTab::Cape {
                    self.skin_view = skin3d::SkinView::default();
                }
                self.skin_tab = SkinTab::Skin;
                self.cape_pick = None;
                self.ask(Request::Skins);
            }
            Page::SkinFiles => self.ask(Request::SkinFiles),
            Page::ModFiles => self.ask(Request::ModFiles),
            Page::Backups => self.ask_backups(),
            Page::Screenshots => {
                let instance = self.shots_game.clone();
                self.ask(Request::Shots { instance });
            }
            // Whether the chosen game has Simple Voice Chat (D-pad left's words).
            Page::PadControls => self.ask(Request::Instances),
            // Ikona: the games (what is worn) and the kept Modrinth icon („Ikona z Modrintha”).
            Page::Logo => {
                self.logo_modrinth = None;
                self.ask(Request::Instances);
                let instance = self.instance.clone();
                self.ask(Request::ModrinthIcon { instance });
            }
            Page::AddGame => self.ask(Request::Found),
            Page::Modpacks => {
                // The Minecraft versions the filter steps through.
                if self.versions.ready().is_none() {
                    self.ask(Request::Versions { instance });
                }
                self.run_pack_search();
            }
            // The pack of the hit chosen.
            Page::ModpackPage => self.ask(Request::PackPage {
                id: self.pack_open.clone(),
            }),
            // Opened by an install that waits for the player's files: the list is the answer's.
            Page::ManualFiles => {}
        }
    }

    /// Asks for Mody's two lists of the kind shown: what is installed, and the search's first
    /// page.
    fn ask_mods(&mut self) {
        if self.previewing() {
            self.fill_preview();
            return;
        }
        let instance = self.instance.clone();
        self.mods = Load::Loading;
        self.hits = Load::Loading;
        self.hits_more = false;
        self.ask(Request::Mods {
            instance: instance.clone(),
            kind: self.mods_kind,
        });
        self.ask(Request::Search {
            instance,
            kind: self.mods_kind,
            query: self.query.clone(),
            offset: 0,
        });
    }

    /// The ready pack shown on Mody before its install ([`Self::preview`]).
    pub fn preview_pack(&self) -> Option<&Modpack> {
        let id = self.preview.as_deref()?;
        (self.packs.ready()?.iter()).find(|p| p.id == id)
    }

    /// Whether Mody shows a pack before its install (a ready pack's or a Modrinth modpack's).
    pub fn previewing(&self) -> bool {
        self.preview.is_some() || self.modrinth_preview.is_some()
    }

    /// Mody shows a game's own lists again.
    fn end_preview(&mut self) {
        self.preview = None;
        self.modrinth_preview = None;
    }

    /// Mody's list for [`Self::preview`]: the pack's items of the kind shown, each „jeszcze nie zainstalowane” (a
    /// Modrinth modpack's while its `.mrpack` is read: loading, or why it could not be).
    fn fill_preview(&mut self) {
        if self.modrinth_preview.is_some() {
            self.mods = match &self.preview_items {
                Load::Ready(items) => Load::Ready(pending_items(Vec::new(), items, self.mods_kind)),
                Load::Loading => Load::Loading,
                Load::Failed(why) => Load::Failed(why.clone()),
            };
        } else {
            let list = (self.preview_pack()).map(|p| with_pending(Vec::new(), p, self.mods_kind));
            self.mods = Load::Ready(list.unwrap_or_default());
        }
        self.hits = Load::Ready(Vec::new());
        self.hits_more = false;
        self.updates.clear();
        self.snapshot = false;
    }

    /// The update of installed entry `id`, if there is one.
    pub fn update_of(&self, id: &str) -> Option<&ModUpdate> {
        self.updates.iter().find(|u| u.id == id)
    }

    /// Whether some entry of the kind shown has an update.
    fn kind_has_updates(&self) -> bool {
        (self.mods.ready().into_iter().flatten())
            .any(|m| self.update_of(&m.id).is_some_and(|u| u.held.is_none()))
    }

    /// The focus came to `id`: the last hit asks for the next page of the search.
    pub fn reached(&mut self, page: Page, id: FocusId) {
        if page == Page::Modpacks && id.name == ids::pack_hit(0).name {
            let n = self.pack_hits.ready().map_or(0, Vec::len);
            if n > 0
                && id.index as usize + 1 == n
                && (n as u32) < self.pack_total
                && !self.pack_more
            {
                self.pack_more = true;
                self.ask(Request::PackSearch {
                    source: self.pack_source,
                    query: self.pack_query.clone(),
                    minecraft: self.pack_mc.clone(),
                    all: self.pack_all,
                    offset: n as u32,
                });
            }
            return;
        }
        if page != Page::Mods || self.mods_tab != ModsTab::Browse || id.name != "hit" {
            return;
        }
        let Some(n) = self.hits.ready().map(Vec::len) else {
            return;
        };
        if id.index as usize + 1 == n && (n as u32) < self.hits_total && !self.hits_more {
            self.hits_more = true;
            self.ask(Request::Search {
                instance: self.instance.clone(),
                kind: self.mods_kind,
                query: self.query.clone(),
                offset: n as u32,
            });
        }
    }

    /// Whether `page`'s list is still on its way.
    pub fn loading(&self, page: Page) -> bool {
        match page {
            // The hub's rows are there from the start; their counts follow.
            Page::Hub => false,
            // Its cards are there from the start (the setup reads the pads and accounts itself).
            Page::Split => false,
            Page::Mods => match self.mods_tab {
                ModsTab::Installed => matches!(self.mods, Load::Loading),
                ModsTab::Browse => matches!(self.hits, Load::Loading),
            },
            // Every game's list on its way (each game also says so on its own line).
            Page::Servers | Page::Worlds => {
                let waiting = |id: &str| {
                    if page == Page::Servers {
                        (self.game_servers.get(id)).is_none_or(|l| matches!(l, Load::Loading))
                    } else {
                        (self.game_worlds.get(id)).is_none_or(|l| matches!(l, Load::Loading))
                    }
                };
                matches!(self.instances, Load::Loading)
                    || (self.instance_list().iter()).any(|i| waiting(&i.id))
            }
            Page::WorldTarget | Page::Instances => matches!(self.instances, Load::Loading),
            Page::ServerForm | Page::PadControls | Page::Logo | Page::LaunchOpts => false,
            Page::LoaderVersions => matches!(self.loader_list, Load::Loading),
            Page::Versions | Page::NewGame => matches!(self.versions, Load::Loading),
            Page::Skins => matches!(self.skins, Load::Loading),
            Page::SkinFiles => matches!(self.skin_files, Load::Loading),
            Page::ModFiles => matches!(self.mod_files, Load::Loading),
            Page::Backups => self.backups_world.is_some() && matches!(self.backups, Load::Loading),
            Page::Screenshots => matches!(self.shots, Load::Loading),
            Page::AddGame => matches!(self.found, Load::Loading),
            Page::Modpacks => matches!(self.pack_hits, Load::Loading),
            Page::ModpackPage => matches!(self.pack_page, Load::Loading),
            Page::ManualFiles => false,
        }
    }

    /// Why `page`'s list is not there, when it failed to load.
    pub fn failure(&self, page: Page) -> Option<String> {
        match page {
            Page::Hub => None,
            Page::Mods => match self.mods_tab {
                ModsTab::Installed => failed_text(&self.mods),
                ModsTab::Browse => failed_text(&self.hits),
            },
            Page::Servers | Page::Worlds | Page::WorldTarget | Page::Instances => {
                failed_text(&self.instances)
            }
            Page::ServerForm | Page::PadControls | Page::Logo | Page::LaunchOpts => None,
            Page::LoaderVersions => failed_text(&self.loader_list),
            Page::Versions | Page::NewGame => failed_text(&self.versions),
            Page::Split => None,
            Page::Skins => failed_text(&self.skins),
            Page::SkinFiles => failed_text(&self.skin_files),
            Page::ModFiles => failed_text(&self.mod_files),
            Page::Backups => failed_text(&self.backups),
            Page::Screenshots => failed_text(&self.shots),
            Page::AddGame => None,
            Page::Modpacks => failed_text(&self.pack_hits),
            Page::ModpackPage => failed_text(&self.pack_page),
            Page::ManualFiles => None,
        }
    }

    /// The versions the filter lets through, newest first.
    pub fn shown_versions(&self) -> Vec<&(GameVersion, bool)> {
        let Some(info) = self.versions.ready() else {
            return Vec::new();
        };
        // Quilt and NeoForge: only the versions each runs (VersionsInfo::offers).
        let loader = self.shown_loader();
        let mut shown: Vec<_> = (info.versions.iter())
            .filter(|(v, _)| v.kind == self.kind)
            .filter(|(v, _)| {
                !matches!(
                    loader,
                    Loader::Quilt
                        | Loader::NeoForge
                        | Loader::Forge
                        | Loader::LegacyFabric
                        | Loader::Babric
                ) || info.offers(&v.id, loader)
            })
            .collect();
        shown.sort_by(|a, b| b.0.released.cmp(&a.0.released));
        shown
    }

    /// The versions a game of the player's own can be made on: every version of the kind chosen
    /// („Rodzaj”), newest first. One without Fabric is made vanilla.
    pub fn new_game_versions(&self) -> Vec<&str> {
        let Some(info) = self.versions.ready() else {
            return Vec::new();
        };
        let mut shown: Vec<_> = (info.versions.iter())
            .filter(|(v, _)| v.kind == self.new_game.kind)
            .collect();
        shown.sort_by(|a, b| b.0.released.cmp(&a.0.released));
        shown.into_iter().map(|(v, _)| v.id.as_str()).collect()
    }

    /// Why our gamepad mod is not in `instance`: a broken game says so; another names the versions it runs on and the
    /// game's (no „wkrótce”).
    fn pad_refusal(&self, instance: &str) -> Effect {
        let Some(inst) = self.instance_of(instance) else {
            return Effect::Nothing;
        };
        if pgl_core::pad::game_fault(&inst.minecraft) {
            return Effect::Toast(ToastKind::Info, Str::LibPadGameFault);
        }
        Effect::ToastFill(
            ToastKind::Warning,
            Str::LibPadOtherVersion,
            vec![pgl_core::pad::minecraft_wanted(), inst.minecraft.clone()],
        )
    }

    /// The kinds Mody steps through for the game shown: before 1.6.1 (Beta, Alpha included) the game
    /// has texture packs, so Paczki zasobów is left out.
    pub fn mods_kinds(&self) -> Vec<ContentKind> {
        let modrinth = (self.modrinth_preview.as_ref())
            .and_then(|m| m.version.minecraft.first())
            .map(String::as_str);
        let minecraft = match self.preview_pack() {
            Some(p) => Some(p.minecraft.as_str()),
            None if modrinth.is_some() => modrinth,
            None => self
                .instance_of(&self.instance)
                .map(|i| i.minecraft.as_str()),
        };
        kinds_for(minecraft)
    }

    /// `page`'s title; Mody's is the kind it shows („Mody”, „Shadery”, „Paczki zasobów”), as the Edytuj entry that
    /// opened it says.
    pub fn page_title(&self, page: Page) -> Str {
        match (page, self.mods_kind) {
            (Page::Mods, ContentKind::Shader) => Str::LibKindShaders,
            (Page::Mods, ContentKind::ResourcePack) => Str::LibKindPacks,
            _ => page.title(),
        }
    }

    /// Whether Fabric has a loader for `version` (as Wersja gry's list says).
    /// The loaders Nowa gra offers for its version (Fabric, Vanilla, Quilt, NeoForge, each where the version runs it).
    pub fn new_game_loaders(&self) -> Vec<Loader> {
        match (self.versions.ready(), self.new_game_version()) {
            (Some(info), Some(v)) => info.loaders_of(v),
            _ => Vec::new(),
        }
    }

    /// Nowa gra's loader: the one chosen where the version runs it, else the first offered (Fabric, else vanilla).
    pub fn new_game_loader(&self) -> Loader {
        let all = self.new_game_loaders();
        (self.new_game.loader.filter(|l| all.contains(l)))
            .or_else(|| all.first().copied())
            .unwrap_or(Loader::Vanilla)
    }

    pub fn has_fabric(&self, version: &str) -> bool {
        (self.versions.ready())
            .is_some_and(|i| i.versions.iter().any(|(v, f)| *f && v.id == version))
    }

    /// „Wybierz wersję”: the `i`th version of the list chosen for Nowa gra. `false` past the list.
    pub fn choose_new_game_version(&mut self, i: usize) -> bool {
        match self.new_game_versions().get(i).map(|v| (*v).to_string()) {
            Some(v) => {
                self.new_game.version = Some(v);
                true
            }
            None => false,
        }
    }

    /// LB (`more` false) or RB on a row that pages: Nowa gra's version jumps [`VERSION_PAGE`]
    /// versions (not round: it stops at the newest and the oldest). `false` where `id` does not page.
    pub fn page(&mut self, page: Page, id: FocusId, more: bool) -> bool {
        if (page, id) != (Page::NewGame, ids::NEW_VERSION) {
            return false;
        }
        let list: Vec<String> = (self.new_game_versions().into_iter())
            .map(str::to_string)
            .collect();
        if list.is_empty() {
            return true;
        }
        let at = (self.new_game_version())
            .and_then(|c| list.iter().position(|v| v == c))
            .unwrap_or(0);
        let to = if more {
            (at + VERSION_PAGE).min(list.len() - 1)
        } else {
            at.saturating_sub(VERSION_PAGE)
        };
        self.new_game.version = Some(list[to].clone());
        true
    }

    /// The version Nowa gra makes the game on: the one chosen, else the newest one our packs
    /// follow ([`packs::PACKS_MINECRAFT`], „Najnowsza”), else the newest listed.
    pub fn new_game_version(&self) -> Option<&str> {
        let list = self.new_game_versions();
        let chosen = self.new_game.version.as_deref();
        (chosen.and_then(|c| list.iter().copied().find(|v| *v == c)))
            .or_else(|| list.iter().copied().find(|v| *v == packs::PACKS_MINECRAFT))
            .or_else(|| list.first().copied())
    }

    /// Whether Mody → Przeglądaj shows „Od Playergency” (our mods first): mods of a game of the
    /// player's own or of a ready pack's (our mods in every pack, said at the top; Zainstalowane hides the pad jar). The default game keeps the pad without the row.
    /// The menu of slider card `i` (`home`: Home's slider): an installed ready pack „Graj ·
    /// Odinstaluj”, a game of the player's own „Graj · Obrazek · Ulubiona · Usuń” („Moja gra”
    /// too); a ready pack not installed has none (its one action is A's Zainstaluj).
    pub fn card_menu(&self, i: usize) -> Option<CardMenu> {
        // Signed out a card's one way is A's sign-in.
        if self.signed_out {
            return None;
        }
        let Some(Slide::Game(id)) = self.slides().get(i).cloned() else {
            return None;
        };
        let inst = self.instance_of(&id)?.clone();
        let fav = self.favourite.as_deref() != Some(id.as_str());
        let update =
            (self.pack_updates.iter().any(|u| u.instance == id)).then_some(CardItem::UpdatePack);
        let folder = self.open_folders.then_some(CardItem::Folder);
        let items = if inst.pack.is_some() {
            [
                Some(CardItem::Play),
                Some(CardItem::Duplicate),
                Some(CardItem::Export),
                folder,
                Some(CardItem::Uninstall),
            ]
            .into_iter()
            .flatten()
            .collect()
        } else {
            [
                Some(CardItem::Play),
                update,
                Some(CardItem::Favourite(fav)),
                Some(CardItem::Duplicate),
                Some(CardItem::Export),
                folder,
                Some(CardItem::Remove),
            ]
            .into_iter()
            .flatten()
            .collect()
        };
        Some(CardMenu {
            instance: id,
            name: inst.name,
            items,
            edit: false,
        })
    }

    /// An item of a card's menu chosen.
    pub fn card_chosen(&mut self, menu: &CardMenu, item: CardItem) -> Effect {
        let Some(inst) = self.instance_of(&menu.instance).cloned() else {
            return Effect::Nothing;
        };
        match item {
            CardItem::Play => Effect::Play(inst.id),
            // Each kind its own entry: the page opens on that kind, on Zainstalowane (what the game has, then
            // Przeglądaj beside it searches the same kind).
            CardItem::Mods | CardItem::Shaders | CardItem::ResourcePacks => {
                self.choose(&inst.id, None);
                let kind = match item {
                    CardItem::Shaders => ContentKind::Shader,
                    CardItem::ResourcePacks => ContentKind::ResourcePack,
                    _ => ContentKind::Mod,
                };
                // A search typed for another kind would find nothing of this one: it starts empty.
                if kind != self.mods_kind {
                    self.mods_kind = kind;
                    self.query.clear();
                    self.search = TextEdit::line(SEARCH_MAX);
                }
                self.mods_tab = ModsTab::Installed;
                Effect::Open(Page::Mods)
            }
            CardItem::Version => {
                self.choose(&inst.id, None);
                Effect::Open(Page::Versions)
            }
            CardItem::Logo => {
                self.choose(&inst.id, None);
                Effect::Open(Page::Logo)
            }
            CardItem::Favourite(on) => {
                self.favourite = on.then_some(inst.id);
                self.made_current = None;
                Effect::Favourite(self.favourite.clone())
            }
            CardItem::Duplicate => Effect::Ask(Confirm::Duplicate {
                id: inst.id,
                name: inst.name,
                worlds: false,
            }),
            CardItem::Export => Effect::Ask(Confirm::Export {
                id: inst.id,
                name: inst.name,
                worlds: false,
            }),
            CardItem::UpdatePack => {
                match self.pack_updates.iter().find(|u| u.instance == inst.id) {
                    Some(u) => Effect::Ask(Confirm::UpdateModpack {
                        moves: (u.minecraft.clone())
                            .map(|to| Box::new((inst.minecraft.clone(), to))),
                        stay: u.stay.clone().map(Box::new),
                        instance: inst.id,
                        name: inst.name,
                        version: u.version.clone(),
                    }),
                    None => Effect::Nothing,
                }
            }
            CardItem::Folder => {
                self.act(Act::OpenGameFolder { instance: inst.id });
                Effect::Nothing
            }
            CardItem::Remove | CardItem::Uninstall => Effect::Ask(Confirm::RemoveInstance {
                ready: inst.pack.is_some(),
                keep_worlds: true,
                keep_servers: true,
                id: inst.id,
                name: inst.name,
            }),
        }
    }

    fn fits_world(inst: &Instance, minecraft: &str) -> bool {
        world_fits(&inst.minecraft, minecraft)
    }

    /// A kept world chosen: into the chosen game where its Minecraft is new enough; else the
    /// player is told which games fit; with none, a new pack on the world's version is offered.
    pub fn kept_world_chosen(&mut self, w: &KeptWorld) -> Effect {
        let here = self.instance_of(&self.instance).cloned();
        if here
            .as_ref()
            .is_some_and(|i| Self::fits_world(i, &w.minecraft))
        {
            self.act(Act::RestoreKeptWorld {
                kept: w.id.clone(),
                instance: self.instance.clone(),
            });
            return Effect::Nothing;
        }
        if w.minecraft.trim().is_empty() {
            return Effect::Toast(ToastKind::Warning, Str::LibKeptNoVersion);
        }
        if (self.instance_list().iter()).any(|i| Self::fits_world(i, &w.minecraft)) {
            let exact = compare_versions(&w.minecraft, &w.minecraft).is_none();
            return Effect::ToastFill(
                ToastKind::Warning,
                match exact {
                    true => Str::LibKeptChooseExact,
                    false => Str::LibKeptChooseGame,
                },
                vec![w.minecraft.clone()],
            );
        }
        // A new pack only on a version the list has (review 8); the service checks it too, as
        // the list may not be read yet.
        if let Load::Ready(v) = &self.versions
            && !(v.versions.iter()).any(|(g, _)| g.id == w.minecraft)
        {
            return Effect::ToastFill(
                ToastKind::Warning,
                Str::LibKeptInstallFirst,
                vec![w.minecraft.clone()],
            );
        }
        Effect::Ask(Confirm::NewPackWithWorld {
            kept: w.id.clone(),
            name: w.name.clone(),
            minecraft: w.minecraft.clone(),
        })
    }

    /// How many resource packs the game has switched on, on Mody's resource pack list (the order buttons are shown
    /// from two).
    pub fn packs_in_order(&self) -> usize {
        if self.mods_kind != ContentKind::ResourcePack {
            return 0;
        }
        (self.mods.ready().into_iter().flatten())
            .filter(|m| m.in_use.is_some())
            .count()
    }

    /// The chosen game is a ready pack's: its Mody list is read-only (note 17), its packs too (the pack's own
    /// choice is applied at every update, `pgl_core::packact`).
    pub fn ready_pack_shown(&self) -> bool {
        self.previewing() || (self.instance_of(&self.instance)).is_some_and(|i| i.pack.is_some())
    }

    /// Whether split screen is offered: its switch on and the pad's (split needs the pad).
    pub fn split_on(&self) -> bool {
        self.split_support && self.pad_support
    }

    /// Whether Mody → Zainstalowane lists our gamepad mod („od Playergency”, never removable): mods shown,
    /// „Wsparcie pada” on and the pad in this game.
    pub fn pad_installed_shown(&self) -> bool {
        !self.previewing()
            && self.mods_kind == ContentKind::Mod
            && self.pad_support
            && (self.instance_of(&self.instance)).is_some_and(|i| i.pad == Some(true))
    }

    /// „Od Playergency” (our pad and split rows) on Mody: in a game of the player's own or a pack's, and never in a game
    /// of a version whose module is not released (`pgl_core::modules`: it runs vanilla, its switches are hidden).
    pub fn our_mods_shown(&self) -> bool {
        self.mods_kind == ContentKind::Mod
            && (self.instance_of(&self.instance))
                .is_some_and(|i| (i.own || i.pack.is_some()) && module_released(i))
    }

    /// „Utwórz” on Nowa gra: a name is needed, and a version.
    fn create_new_game(&mut self) -> Effect {
        if self.new_game.creating {
            return Effect::Nothing;
        }
        let title = self.new_game.name.text().trim().to_string();
        if title.is_empty() {
            return Effect::Toast(ToastKind::Warning, Str::LibGameNeedsName);
        }
        let Some(minecraft) = self.new_game_version().map(str::to_string) else {
            return Effect::Toast(ToastKind::Warning, Str::LibLoading);
        };
        self.new_game.creating = true;
        let loader = self.new_game_loader();
        self.act(Act::NewOwnInstance {
            title,
            minecraft,
            loader,
        });
        Effect::Nothing
    }

    /// The loader the versions screen shows: the chosen one, else the instance's.
    pub fn shown_loader(&self) -> Loader {
        self.loader
            .or_else(|| self.versions.ready().map(|v| v.current.1))
            .unwrap_or(Loader::Fabric)
    }

    /// The games what is being sent can go to, in the backend's order: all but its own, and a
    /// server only to a game that keeps a server list ([`eras::has_server_list`]), a world only to a game at least
    /// as new as the version it was last played in (an older game cannot load it and may break it).
    pub fn targets(&self) -> Vec<&Instance> {
        let from = self
            .instance_of(&self.instance)
            .map(|i| i.minecraft.clone());
        (self.instances.ready().into_iter().flatten())
            .filter(|i| i.id != self.instance || self.sending_external())
            .filter(|t| {
                if self.sending_server.is_some() {
                    eras::has_server_list(&t.minecraft)
                } else if let Some(w) = &self.sending {
                    Self::target_fit(w, from.as_deref().unwrap_or_default(), t).is_some()
                } else {
                    true
                }
            })
            .collect()
    }

    /// How world `world` of a game on Minecraft `from` fits game `target`; `None`: the target is older than the
    /// version the world was last played in, so it is not offered. A game not made yet (no version) gets the newest
    /// release: newer.
    pub fn target_fit(world: &World, from: &str, target: &Instance) -> Option<TargetFit> {
        use std::cmp::Ordering::{Equal, Greater, Less};
        let version = eras::world_version(&world.minecraft, world.storage, from);
        if target.minecraft.trim().is_empty() {
            return Some(TargetFit::Newer);
        }
        match eras::compare(&target.minecraft, &version) {
            Some(Less) => None,
            Some(Equal) => Some(TargetFit::Same),
            Some(Greater) => Some(TargetFit::Newer),
            None => Some(TargetFit::Unknown),
        }
    }

    /// Whether what is being sent is in game `target` already ([`servers_hold`], [`worlds_hold`]); `false` while its
    /// list is not read.
    /// A server that is in no game's list (a linking method's): the chooser of „Kopiuj lub przenieś serwer” opens with
    /// it, every game is a target, and the entry is added (never moved).
    pub fn send_external_server(&mut self, name: &str, address: &str) -> Effect {
        self.sending = None;
        self.sending_server = Some(Server {
            id: String::new(),
            name: name.to_string(),
            address: address.to_string(),
            pinned: false,
            ping_ms: None,
            players: None,
            pinging: false,
        });
        Effect::Open(Page::WorldTarget)
    }

    /// The server being sent comes from no list ([`Self::send_external_server`]).
    fn sending_external(&self) -> bool {
        self.sending_server
            .as_ref()
            .is_some_and(|s| s.id.is_empty())
    }

    pub fn already_there(&self, target: &str) -> bool {
        if let Some(server) = &self.sending_server {
            (self.game_servers.get(target).and_then(Load::ready))
                .is_some_and(|list| servers_hold(list, &server.address))
        } else if let Some(world) = &self.sending {
            (self.game_worlds.get(target).and_then(Load::ready))
                .is_some_and(|list| worlds_hold(list, world))
        } else {
            false
        }
    }

    /// The targets' server lists or world lists, each read once while the picker is open (no server seeded: only
    /// read), so their rows can say „Już tu jest”.
    fn ask_target_lists(&mut self) {
        let ids: Vec<String> = self.targets().iter().map(|t| t.id.clone()).collect();
        for instance in ids {
            if self.sending_server.is_some() {
                if !self.game_servers.contains_key(&instance) {
                    self.game_servers.insert(instance.clone(), Load::Loading);
                    self.ask(Request::Servers { instance });
                }
            } else if self.sending.is_some() && !self.game_worlds.contains_key(&instance) {
                self.game_worlds.insert(instance.clone(), Load::Loading);
                self.ask(Request::Worlds { instance });
            }
        }
    }

    /// The version world `world` (of the game being looked at) was last played in, as the launcher dates it.
    pub fn world_version(&self, world: &World) -> String {
        let from = self
            .instance_of(&self.instance)
            .map(|i| i.minecraft.as_str());
        eras::world_version(&world.minecraft, world.storage, from.unwrap_or_default())
    }

    /// The skin in the preview: the picked one, else the one worn now, else the first.
    pub fn previewed_skin(&self) -> Option<&Skin> {
        let info = self.skins.ready()?;
        let worn = || {
            let id = info.current.as_deref()?;
            info.skins.iter().find(|s| s.id == id)
        };
        self.skin_pick
            .and_then(|i| info.skins.get(i))
            .or_else(worn)
            .or_else(|| info.skins.first())
            .filter(|s| s.source != SkinSource::Missing)
    }

    /// Skórka's cape rows: „Brak peleryny” and each owned cape; none until the capes were read, none for an
    /// account without capes (one line says so instead).
    pub fn cape_rows(&self) -> usize {
        match &self.capes {
            Some(c) if !c.is_empty() => c.len() + 1,
            _ => 0,
        }
    }

    /// The cape row the preview shows: the picked one, else the worn cape's (0, „Brak peleryny”, when none is
    /// worn).
    pub fn shown_cape_row(&self) -> usize {
        let worn = || {
            let capes = self.capes.as_ref()?;
            capes.iter().position(|c| c.active).map(|i| i + 1)
        };
        (self.cape_pick.filter(|i| *i < self.cape_rows()))
            .or_else(worn)
            .unwrap_or(0)
    }

    /// The cape the preview's figure wears: the picked one, else the one worn now; `None`: no cape.
    pub fn shown_cape(&self) -> Option<&skins::OwnedCape> {
        let row = self.shown_cape_row().checked_sub(1)?;
        self.capes.as_ref()?.get(row)
    }

    /// The model in the preview: the one chosen here, else the saved choice's for the worn skin,
    /// else the skin's own.
    pub fn shown_model(&self) -> SkinModel {
        let worn = self.skins.ready().and_then(|info| {
            let skin = self.previewed_skin()?;
            (self.skin_pick.is_none() && info.current.as_deref() == Some(skin.id.as_str()))
                .then_some(info.chosen_model)
                .flatten()
        });
        self.skin_model
            .or(worn)
            .or_else(|| self.previewed_skin().map(|s| s.model))
            .unwrap_or(SkinModel::Classic)
    }

    /// The skin chosen now and its model, for Home's tile.
    pub fn chosen_skin(&self) -> Option<(&Skin, SkinModel)> {
        let info = self.skins.ready()?;
        let id = info.current.as_deref()?;
        let skin = info.skins.iter().find(|s| s.id == id)?;
        Some((skin, info.chosen_model.unwrap_or(skin.model)))
    }

    /// The skin Profil's card draws as a figure, with its model: the one worn now, else (nothing chosen yet) the
    /// first there is, as Skórka's preview opens; `None` while no skin's picture is here.
    pub fn worn_skin(&self) -> Option<(&Skin, SkinModel)> {
        let first = || {
            let skin = self.skins.ready()?.skins.first()?;
            Some((skin, skin.model))
        };
        (self.chosen_skin().or_else(first)).filter(|(s, _)| s.source != SkinSource::Missing)
    }

    /// The face drawn before a row of the skin lists (8×8 ARGB): a skin's own on Skórka, a
    /// file's on „Wczytaj z pliku”. `None` – no head, the name alone in its place – for a
    /// default skin whose picture is not installed, a file that does not decode, and any other
    /// row.
    pub fn list_face(&self, id: FocusId) -> Option<&[u32]> {
        let i = id.index as usize;
        match id.name {
            "skin" => self.skins.ready()?.skins.get(i)?.face.as_deref(),
            "skin-file-at" => self.skin_files.ready()?.get(i)?.face.as_deref(),
            _ => None,
        }
    }

    /// Whether A on `id` does something (a pack's install and a folder that cannot open do not:
    /// the hint bar promises nothing there).
    pub fn accepts(&self, page: Page, id: FocusId) -> bool {
        match (page, id.name) {
            (Page::Worlds, "world") => self.open_folders,
            // A game plays whenever; a ready pack installs one at a time.
            (Page::Hub, "slide") => match self.slides().get(id.index as usize) {
                Some(Slide::Game(_)) => true,
                Some(Slide::Ready(_)) => self.mods_busy.is_none(),
                None => false,
            },
            // A ready pack not installed installs one at a time.
            (Page::Hub, "tile-set") => {
                self.tile_game(id.index as usize).is_some() || self.mods_busy.is_none()
            }
            (Page::Mods, "hit" | "mod-update" | "mod-update-all") => self.mods_busy.is_none(),
            // Up from the top or down from the bottom has nothing to do.
            (Page::Mods, "mod-up" | "mod-down") => {
                let place = (self.mods.ready().and_then(|m| m.get(id.index as usize)))
                    .and_then(|m| m.in_use)
                    .unwrap_or(0);
                match id.name {
                    "mod-up" => place > 1,
                    _ => place >= 1 && (place as usize) < self.packs_in_order(),
                }
            }
            // A Modrinth modpack's „Zainstaluj” once its list is read (the install takes the same file).
            (Page::Mods, "mod-preview-install") => {
                self.mods_busy.is_none()
                    && (self.modrinth_preview.is_none()
                        || matches!(self.preview_items, Load::Ready(_)))
            }
            // A ready pack's mods are shown, never switched (note 17).
            (Page::Mods, "mod") => !self.ready_pack_shown(),
            // One game at a time.
            (Page::NewGame, "new-create") => !self.new_game.creating,
            // One install at a time.
            (Page::ModpackPage, "pack-version") | (Page::AddGame, "found") => {
                self.mods_busy.is_none()
            }
            _ => true,
        }
    }

    /// The page's focus rows; the way back (`back`) is always the last.
    pub fn rows(&self, page: Page, back: FocusId) -> Vec<Vec<FocusId>> {
        let mut rows: Vec<Vec<FocusId>> = Vec::new();
        // No game at all: a game's page has nothing to offer but the way back (its line says to
        // choose a game in Biblioteka).
        if self.no_game_for(page) {
            rows.push(vec![back]);
            return rows;
        }
        // The chooser of the instance a per-instance page is about, at its top.
        if self.chooser(page) {
            rows.push(vec![ids::INSTANCE]);
        }
        match page {
            Page::Hub => rows.extend(self.tile_rows()),
            Page::Instances => {
                rows.push(vec![ids::NEW_GAME]);
                rows.push(vec![ids::ADD_GAME]);
                rows.extend(self.instance_list().iter().enumerate().map(|(i, _)| {
                    [
                        Some(ids::inst(i)),
                        Some(ids::inst_fav(i)),
                        Some(ids::inst_duplicate(i)),
                        Some(ids::inst_remove(i)),
                    ]
                    .into_iter()
                    .flatten()
                    .collect()
                }));
            }
            Page::Mods => {
                // A pack not installed has nothing to browse for yet: Zainstalowane alone.
                match self.previewing() {
                    true => rows.push(vec![ids::tab(0)]),
                    false => rows.push(vec![ids::tab(0), ids::tab(1)]),
                }
                // A game's own kinds each open from Edytuj (the title names the one shown); a pack before its install
                // has no Edytuj, so its kind is chosen here, under the tabs.
                if self.previewing() {
                    rows.push(vec![ids::KIND]);
                }
                match self.mods_tab {
                    // A ready pack's list is read-only, with one way to change it (note 17).
                    ModsTab::Installed if self.ready_pack_shown() => {
                        rows.push(vec![match self.previewing() {
                            true => ids::PREVIEW_INSTALL,
                            false => ids::OWN_COPY,
                        }]);
                        let n = self.mods.ready().map_or(0, Vec::len);
                        rows.extend((0..n).map(|i| vec![ids::installed(i)]));
                        // Ours last: the focus still starts on the pack's first mod.
                        if self.pad_installed_shown() {
                            rows.push(vec![ids::PAD_INSTALLED]);
                        }
                    }
                    ModsTab::Installed => {
                        if self.kind_has_updates() {
                            rows.push(vec![ids::UPDATE_ALL]);
                        }
                        if self.snapshot {
                            rows.push(vec![ids::RESTORE_SNAPSHOT]);
                        }
                        let list = self.mods.ready().map(Vec::as_slice).unwrap_or_default();
                        let order = self.packs_in_order() >= 2;
                        rows.extend(list.iter().enumerate().map(|(i, m)| {
                            [
                                Some(ids::installed(i)),
                                (self.update_of(&m.id))
                                    .filter(|u| u.held.is_none())
                                    .map(|_| ids::mod_update(i)),
                                m.previous.as_ref().map(|_| ids::mod_restore(i)),
                                // The order of the switched-on resource packs, when there are two or more: both
                                // buttons on every such row (the one with nothing to do is off), so the columns and the
                                // focus stay where they are as a pack moves.
                                order.then(|| m.in_use.map(|_| ids::mod_up(i))).flatten(),
                                order.then(|| m.in_use.map(|_| ids::mod_down(i))).flatten(),
                                Some(ids::mod_remove(i)),
                            ]
                            .into_iter()
                            .flatten()
                            .collect()
                        }));
                        // „Dodaj plik moda” under the list (the focus still starts on the first mod): a mod of the
                        // player's own (never in a ready pack's game: above).
                        if self.mods_kind == ContentKind::Mod && self.mods.ready().is_some() {
                            rows.push(vec![ids::ADD_MOD_FILE]);
                        }
                        // Ours last, with no Usuń: the focus still starts on the player's first mod.
                        if self.pad_installed_shown() {
                            rows.push(vec![ids::PAD_INSTALLED]);
                        }
                    }
                    ModsTab::Browse => {
                        // The search of the kind the page shows („Szukaj shaderów” on Shadery).
                        rows.push(vec![ids::SEARCH]);
                        // „Od Playergency” under the search field: our gamepad mod; the split-screen slot beside
                        // it is drawn, never focused (in preparation).
                        if self.our_mods_shown() {
                            rows.push(vec![ids::OUR_PAD, ids::PAD_CONTROLS]);
                            if self.instance_of(&self.instance).is_some_and(|i| i.own) {
                                rows.push(vec![ids::OUR_SPLIT]);
                            }
                        }
                        let n = self.hits.ready().map_or(0, Vec::len);
                        rows.extend((0..n).map(|i| vec![ids::hit(i)]));
                    }
                }
            }
            // Every game a heading (drawn in its first row) with its own under it: „Dodaj serwer” (and „Dodaj z
            // zachowanych”), the LAN games of its version, its servers each with „Usuń” (no
            // screen of their own). Ids keep the game in their index (`game_item`), so a row stays itself while the
            // other games' lists arrive.
            Page::Servers => {
                // „Kopiuj/przenieś” only where there is another instance to send to.
                let send = self.instance_list().len() > 1;
                for g in self.overview(Page::Servers) {
                    let Some(id) = self.game_id(g).map(str::to_string) else {
                        continue;
                    };
                    // A game before b1.8 has no list: only its LAN games, and a line under
                    // the last row saying so.
                    let list = self.has_server_list_in(&id);
                    if list {
                        let mut add = vec![ids::server_add(g)];
                        if self.kept_servers > 0 {
                            add.push(ids::servers_kept(g));
                        }
                        rows.push(add);
                    }
                    let lan = self.lan_games_in(&id).len();
                    rows.extend((0..lan).map(|i| vec![ids::lan_game(game_item(g, i))]));
                    let n = self.servers_of(g).and_then(Load::ready).map_or(0, Vec::len);
                    rows.extend((0..n).map(|i| {
                        let k = game_item(g, i);
                        [
                            Some(ids::server(k)),
                            self.joins_server_at(k).then_some(ids::server_join(k)),
                            Some(ids::server_edit(k)),
                            send.then_some(ids::server_send(k)),
                            Some(ids::server_remove(k)),
                        ]
                        .into_iter()
                        .flatten()
                        .collect()
                    }));
                }
            }
            // The games with worlds, each a heading (drawn in its first world's row) with its worlds under it; the
            // games without any are named under the last row (no focus: nothing to do there).
            Page::Worlds => {
                // „Kopiuj/przenieś” only where there is another instance to send to.
                let send = self.instance_list().len() > 1;
                for g in self.overview(Page::Worlds) {
                    let Some(id) = self.game_id(g).map(str::to_string) else {
                        continue;
                    };
                    let lan = self.lan_hostable_in(&id);
                    let list = (self.worlds_of(g).and_then(Load::ready))
                        .map(Vec::as_slice)
                        .unwrap_or_default();
                    rows.extend(list.iter().enumerate().map(|(i, w)| {
                        let k = game_item(g, i);
                        let own = !w.linked;
                        [
                            Some(ids::world(k)),
                            own.then_some(ids::world_edit(k)),
                            (lan && own).then_some(ids::world_lan(k)),
                            own.then_some(ids::world_backup(k)),
                            (send && own).then_some(ids::world_send(k)),
                            own.then_some(ids::world_delete(k)),
                        ]
                        .into_iter()
                        .flatten()
                        .collect()
                    }));
                }
                rows.extend(
                    (0..self.kept_worlds.len())
                        .map(|i| vec![ids::kept_world(i), ids::kept_forget(i)]),
                );
            }
            Page::NewGame => {
                rows.push(vec![ids::NEW_NAME]);
                if self.versions.ready().is_some() {
                    rows.push(vec![ids::NEW_KIND]);
                }
                if !self.new_game_versions().is_empty() {
                    rows.push(vec![ids::NEW_VERSION]);
                    if self.new_game_loaders().len() > 1 {
                        rows.push(vec![ids::NEW_LOADER]);
                    }
                    rows.push(vec![ids::NEW_CREATE]);
                }
            }
            Page::ServerForm => {
                rows.push(vec![ids::SERVER_NAME]);
                // A world's form has its name only.
                if self.server_form.world.is_none() {
                    rows.push(vec![ids::SERVER_ADDRESS]);
                }
                rows.push(vec![ids::SERVER_SAVE]);
            }
            Page::LaunchOpts => {
                rows.push(vec![ids::LAUNCH_JVM]);
                rows.push(vec![ids::LAUNCH_ENV]);
                rows.push(vec![ids::LAUNCH_WRAPPER]);
                rows.push(vec![ids::LAUNCH_SAVE, ids::LAUNCH_RESET]);
            }
            Page::WorldTarget => {
                let n = self.targets().len();
                let external = self.sending_external();
                rows.extend((0..n).map(|i| {
                    if external {
                        vec![ids::target(i)]
                    } else {
                        vec![ids::target(i), ids::target_move(i)]
                    }
                }));
            }
            Page::LoaderVersions => {
                let n = self.loader_list.ready().map_or(0, |l| l.rows.len());
                rows.extend((0..n).map(|i| vec![ids::loader_row(i)]));
            }
            Page::Versions => {
                rows.push(vec![ids::tab(0), ids::tab(1)]);
                if let Some(info) = self.versions.ready() {
                    rows.push(vec![ids::LOADER]);
                    // The game's loader's own versions, for a game with a loader.
                    if info.current.1 != Loader::Vanilla {
                        rows.push(vec![ids::LOADER_VERSION]);
                    }
                    let n = self.shown_versions().len();
                    rows.extend((0..n).map(|i| vec![ids::version(i)]));
                }
            }
            Page::Split => {
                // „Gracze”, „Układ” for two, „Dalej” (the cards: crate::split_setup).
                rows.push(vec![ids::PLAYERS]);
                if self.players == 2 {
                    rows.push(vec![ids::SPLIT_LAYOUT]);
                }
                if self.offers_game_size() && self.split_seed().is_some() {
                    rows.push(vec![ids::SPLIT_RES]);
                }
                rows.push(vec![ids::SPLIT_START]);
            }
            // „Skórka” and „Peleryna” on top (LB and RB switch them), then the list of the one shown.
            Page::Skins if self.skin_tab == SkinTab::Cape => {
                rows.push(vec![ids::tab(0), ids::tab(1)]);
                let n = self.cape_rows();
                rows.extend((0..n).map(|i| vec![ids::cape(i)]));
                if n > 0 {
                    rows.push(vec![ids::CAPE_APPLY]);
                }
            }
            Page::Skins => {
                rows.push(vec![ids::tab(0), ids::tab(1)]);
                if let Some(info) = self.skins.ready() {
                    if !info.skins.is_empty() {
                        // The model only for a skin there is to look at.
                        if self.previewed_skin().is_some() {
                            rows.push(vec![ids::SKIN_MODEL]);
                        }
                        rows.extend((0..info.skins.len()).map(|i| vec![ids::skin(i)]));
                    }
                    // „Zastosuj” only with a skin to apply; the file always.
                    let apply = self.previewed_skin().is_some().then_some(ids::SKIN_APPLY);
                    let reset = (info.skins.iter())
                        .any(|s| s.source == SkinSource::Profile)
                        .then_some(ids::SKIN_RESET);
                    rows.push(
                        [Some(ids::SKIN_FILE), apply, reset]
                            .into_iter()
                            .flatten()
                            .collect(),
                    );
                }
            }
            Page::Screenshots => {
                if self.open_folders {
                    rows.push(vec![ids::SHOTS_FOLDER]);
                }
                let n = self.shots.ready().map_or(0, Vec::len);
                rows.extend((0..n).map(|i| vec![ids::shot(i), ids::shot_delete(i)]));
            }
            Page::Backups => {
                if self.backups_world.is_some() {
                    rows.push(vec![ids::BACKUP_MAKE]);
                }
                let n = self.backups.ready().map_or(0, Vec::len);
                rows.extend((0..n).map(|i| vec![ids::backup(i), ids::backup_delete(i)]));
            }
            Page::ModFiles => {
                let n = self.mod_files.ready().map_or(0, Vec::len);
                rows.extend((0..n).map(|i| vec![ids::mod_file(i)]));
            }
            Page::SkinFiles => {
                if self.open_folders && !self.import_dirs.is_empty() {
                    rows.push(vec![ids::SKIN_FOLDER]);
                }
                let n = self.skin_files.ready().map_or(0, Vec::len);
                rows.extend((0..n).map(|i| vec![ids::skin_file(i)]));
            }
            Page::PadControls => rows.push((0..crate::padpic::VIEWS).map(ids::tab).collect()),
            // A picture of his own first (a desktop: gaming mode has no file chooser), then the colour tiles, five
            // to a line as drawn.
            Page::Logo => {
                if !self.gaming {
                    rows.push(vec![ids::LOGO_UPLOAD]);
                }
                // The pack's icon from Modrinth, in gaming mode too (nothing to choose a file with).
                if self.logo_modrinth.is_some() {
                    rows.push(vec![ids::LOGO_MODRINTH]);
                }
                let all: Vec<FocusId> = (0..theme::ICON_COLOURS.len()).map(ids::logo).collect();
                rows.extend(all.chunks(LOGO_PER_ROW).map(<[_]>::to_vec));
            }
            Page::AddGame => {
                rows.push(vec![ids::ADD_MODRINTH]);
                if self.curseforge {
                    rows.push(vec![ids::ADD_CURSEFORGE]);
                }
                rows.push(vec![ids::ADD_ATLAUNCHER]);
                // A file chooser only on a desktop; gaming mode lists what was found.
                if !self.gaming {
                    rows.push(vec![ids::ADD_FILE, ids::ADD_FOLDER]);
                }
                let n = self.found.ready().map_or(0, Vec::len);
                rows.extend((0..n).map(|i| vec![ids::found(i)]));
            }
            Page::Modpacks => {
                rows.push(vec![ids::PACK_SEARCH]);
                // ATLauncher's list names no Minecraft or loader: its search is by name only.
                if self.pack_source != addgame::PackSource::AtLauncher {
                    rows.push(vec![ids::PACK_MC]);
                    rows.push(vec![ids::PACK_LOADER]);
                }
                let n = self.pack_hits.ready().map_or(0, Vec::len);
                rows.extend((0..n).map(|i| vec![ids::pack_hit(i)]));
            }
            Page::ModpackPage => {
                let n = self.pack_page.ready().map_or(0, |p| p.versions.len());
                rows.extend((0..n).map(|i| vec![ids::pack_version(i)]));
            }
            Page::ManualFiles => {
                rows.extend((0..self.manual_files.len()).map(|i| vec![ids::manual_file(i)]));
                if self.manual_act.is_some() {
                    rows.push(vec![ids::MANUAL_RETRY]);
                }
            }
        }
        rows.push(vec![back]);
        rows
    }

    /// The first item of the page's list proper (below its tabs), where the focus goes when
    /// the list arrives.
    fn first_item(&self, page: Page, back: FocusId) -> FocusId {
        // A game with none of the kind yet („Ta gra nie ma shaderów”): Przeglądaj, where they are found, not Wstecz.
        if page == Page::Mods
            && self.mods_tab == ModsTab::Installed
            && !self.ready_pack_shown()
            && self.mods.ready().is_some_and(Vec::is_empty)
        {
            return ids::tab(1);
        }
        let rows = self.rows(page, back);
        let skip = match page {
            Page::Mods if self.mods_tab == ModsTab::Installed => 1 + usize::from(self.previewing()),
            Page::Mods => 1,
            Page::Modpacks if self.pack_source == addgame::PackSource::AtLauncher => 1,
            Page::Modpacks => 3,
            Page::Versions | Page::Skins => 1,
            _ => 0,
        } + usize::from(self.chooser(page));
        rows.get(skip)
            .and_then(|r| r.first())
            .copied()
            .unwrap_or(back)
    }

    /// Whether Left and Right change the value of `id` (a choice row).
    pub fn steps(&self, page: Page, id: FocusId) -> bool {
        if self.signed_out && needs_account(id.name) {
            return false;
        }
        if id == ids::INSTANCE {
            return self.chooser(page);
        }
        match (page, id) {
            (Page::Versions, ids::LOADER) => true,
            (Page::NewGame, ids::NEW_KIND) => true,
            (Page::NewGame, ids::NEW_VERSION) => self.new_game_versions().len() > 1,
            (Page::NewGame, ids::NEW_LOADER) => self.new_game_loaders().len() > 1,
            (Page::Mods, ids::KIND) => self.previewing(),
            (Page::Split, ids::PLAYERS | ids::SPLIT_LAYOUT | ids::SPLIT_RES) => true,
            (Page::Skins, ids::SKIN_MODEL) => true,
            (Page::Modpacks, ids::PACK_MC | ids::PACK_LOADER) => true,
            // Left and Right on Sterowanie padem's tabs and on Skórka's switch show the view beside (the focus
            // follows).
            (Page::PadControls | Page::Skins, id) => id.name == ids::tab(0).name,
            _ => false,
        }
    }

    /// Whether „Rozdzielczość gry” has anything to offer: Steam's gaming mode, on a screen with smaller sizes.
    pub fn offers_game_size(&self) -> bool {
        (self.game_screen).is_some_and(|s| !pgl_core::gameres::offered(s).is_empty())
    }

    /// The size game `id` is drawn at in gaming mode when it is smaller than the screen; `None`: the screen's own.
    pub fn game_size(&self, id: &str) -> Option<(u32, u32)> {
        pgl_core::gameres::size_at(self.game_height.get(id).copied(), self.game_screen?)
    }

    /// Keeps game `id`'s „Rozdzielczość gry” (`None`: the screen's own).
    pub fn set_game_height(&mut self, id: &str, height: Option<u32>) {
        match height {
            Some(h) => self.game_height.insert(id.to_string(), h),
            None => self.game_height.remove(id),
        };
    }

    /// The game player 1 starts the split setup on (`AppState::split_begin`): the Library's, where a split can play
    /// it, else the first that can.
    pub fn split_seed(&self) -> Option<&Instance> {
        let list = self.instance_list();
        let can = |i: &&Instance| i.split != Some(false);
        (list.iter().filter(can).find(|i| i.id == self.instance)).or_else(|| list.iter().find(can))
    }

    /// One step of the split page's „Rozdzielczość gry”: player 1's game and its new height.
    pub fn split_height_step(&self, more: bool) -> Option<(String, Option<u32>)> {
        let id = &self.split_seed()?.id;
        let height = self.game_height.get(id).copied();
        let next = pgl_core::gameres::step(height, self.game_screen?, more)?;
        Some((id.clone(), next))
    }

    /// Left (`more` false) or Right on a choice row.
    pub fn adjust(&mut self, page: Page, id: FocusId, more: bool) {
        if self.signed_out && needs_account(id.name) {
            return;
        }
        if page == Page::PadControls && id.name == ids::tab(0).name {
            self.tab(page, more);
            return;
        }
        // Skórka's switch stops at its ends too: Left is „Skórka”, Right „Peleryna”.
        if page == Page::Skins && id.name == ids::tab(0).name {
            if more != (self.skin_tab == SkinTab::Cape) {
                self.tab(page, more);
            }
            return;
        }
        if id == ids::INSTANCE {
            let list: Vec<String> = self.instance_list().iter().map(|i| i.id.clone()).collect();
            let n = list.len();
            if n > 1 {
                let at = list.iter().position(|i| *i == self.instance).unwrap_or(0);
                let next = list[if more { (at + 1) % n } else { (at + n - 1) % n }].clone();
                self.choose(&next, Some(page));
            }
            return;
        }
        match (page, id) {
            (Page::NewGame, ids::NEW_KIND) => {
                self.new_game.kind = self.new_game.kind.beside(more);
                self.new_game.version = None;
            }
            (Page::NewGame, ids::NEW_LOADER) => {
                let all = self.new_game_loaders();
                let n = all.len();
                if n > 1 {
                    let at = all
                        .iter()
                        .position(|l| *l == self.new_game_loader())
                        .unwrap_or(0);
                    self.new_game.loader =
                        Some(all[if more { (at + 1) % n } else { (at + n - 1) % n }]);
                }
            }
            (Page::NewGame, ids::NEW_VERSION) => {
                let list: Vec<String> = (self.new_game_versions().into_iter())
                    .map(str::to_string)
                    .collect();
                let n = list.len();
                if n > 0 {
                    let at = (self.new_game_version())
                        .and_then(|c| list.iter().position(|v| v == c))
                        .unwrap_or(0);
                    // The list is newest first: Right goes to an older one.
                    self.new_game.version =
                        Some(list[if more { (at + 1) % n } else { (at + n - 1) % n }].clone());
                }
            }
            (Page::Mods, ids::KIND) => {
                let all = self.mods_kinds();
                let at = all.iter().position(|k| *k == self.mods_kind).unwrap_or(0);
                let n = all.len();
                self.mods_kind = all[if more { (at + 1) % n } else { (at + n - 1) % n }];
                self.ask_mods();
            }
            (Page::Versions, ids::LOADER) => {
                // Fabric, Vanilla, Quilt, Legacy Fabric, Babric, NeoForge, Forge (each where a listed version offers it);
                // Right forward, Left back.
                let offers = |l: Loader| {
                    (self.versions.ready()).is_some_and(|info| {
                        (info.versions.iter()).any(|(v, _)| info.offers(&v.id, l))
                    })
                };
                let mut all = vec![Loader::Fabric, Loader::Vanilla];
                if offers(Loader::Quilt) {
                    all.push(Loader::Quilt);
                }
                for l in [
                    Loader::LegacyFabric,
                    Loader::Babric,
                    Loader::NeoForge,
                    Loader::Forge,
                ] {
                    if offers(l) {
                        all.push(l);
                    }
                }
                let at = (all.iter())
                    .position(|l| *l == self.shown_loader())
                    .unwrap_or(0);
                let n = all.len();
                self.loader = Some(all[if more { (at + 1) % n } else { (at + n - 1) % n }]);
            }
            (Page::Split, ids::PLAYERS) => {
                self.players = if more {
                    (self.players + 1).min(MAX_PLAYERS)
                } else {
                    self.players.saturating_sub(1).max(2)
                };
            }
            (Page::Split, ids::SPLIT_LAYOUT) => self.split_side_by_side = !self.split_side_by_side,
            (Page::Split, ids::SPLIT_RES) => {
                if let Some((game, height)) = self.split_height_step(more) {
                    self.set_game_height(&game, height);
                }
            }
            (Page::Modpacks, ids::PACK_MC) => {
                let list = self.pack_mc_choices();
                let n = list.len();
                let at = list.iter().position(|v| *v == self.pack_mc).unwrap_or(0);
                self.pack_mc = list[if more { (at + 1) % n } else { (at + n - 1) % n }].clone();
                self.run_pack_search();
            }
            (Page::Modpacks, ids::PACK_LOADER) => {
                self.pack_all = !self.pack_all;
                self.run_pack_search();
            }
            (Page::Skins, ids::SKIN_MODEL) => {
                self.skin_model = Some(match self.shown_model() {
                    SkinModel::Classic => SkinModel::Slim,
                    SkinModel::Slim => SkinModel::Classic,
                });
            }
            _ => {}
        }
    }

    /// LB (`next` false) or RB: the page's other tab. The focus goes to the tab that is now
    /// shown; `None` where the page has no tabs.
    pub fn tab(&mut self, page: Page, next: bool) -> Option<FocusId> {
        match page {
            // A ready pack not installed has Zainstalowane alone.
            Page::Mods if self.previewing() => Some(ids::tab(0)),
            Page::Mods => {
                self.mods_tab = match self.mods_tab {
                    ModsTab::Installed => ModsTab::Browse,
                    ModsTab::Browse => ModsTab::Installed,
                };
                Some(ids::tab(self.tab_index(page)))
            }
            Page::Versions => {
                self.kind = self.kind.beside(next);
                Some(ids::tab(self.tab_index(page)))
            }
            Page::Skins => {
                self.skin_tab = match self.skin_tab {
                    SkinTab::Skin => SkinTab::Cape,
                    SkinTab::Cape => SkinTab::Skin,
                };
                // The cape hangs on the back: its list shows the model from behind, the skins from the front again.
                self.skin_view = skin3d::SkinView::default();
                if self.skin_tab == SkinTab::Cape {
                    self.skin_view.yaw = skin3d::CAPE_YAW;
                }
                Some(ids::tab(self.tab_index(page)))
            }
            // The four views stop at the ends, as Home's tabs do.
            Page::PadControls => {
                self.pad_view = if next {
                    (self.pad_view + 1).min(crate::padpic::VIEWS - 1)
                } else {
                    self.pad_view.saturating_sub(1)
                };
                Some(ids::tab(self.pad_view))
            }
            _ => None,
        }
    }

    /// Which tab is shown (0 or 1).
    pub fn tab_index(&self, page: Page) -> usize {
        match page {
            Page::Mods => usize::from(self.mods_tab == ModsTab::Browse),
            Page::Versions => self.kind.index(),
            Page::PadControls => self.pad_view,
            Page::Skins => usize::from(self.skin_tab == SkinTab::Cape),
            _ => 0,
        }
    }

    pub fn has_tabs(page: Page) -> bool {
        matches!(
            page,
            Page::Mods | Page::Versions | Page::PadControls | Page::Skins
        )
    }

    /// What the hint bar says A does on `id`, where „Wybierz” would not say it.
    pub fn accept_label(&self, page: Page, id: FocusId) -> Option<Str> {
        let i = id.index as usize;
        // A ready pack's mod row does nothing (the pack's own, „W paczce”): no verb.
        if (page, id.name) == (Page::Mods, "mod") && self.ready_pack_shown() {
            return None;
        }
        Some(match (page, id.name) {
            (Page::Mods, "mod") => match self.mods.ready().and_then(|m| m.get(i)) {
                Some(m) if m.enabled => Str::LibTurnOff,
                _ => Str::LibTurnOn,
            },
            (Page::Mods, "hit") => Str::VerbInstall,
            (Page::Mods, "our-pad") => match self.instance_of(&self.instance).and_then(|i| i.pad) {
                Some(true) if !self.pad_support => Str::LibTurnOff,
                Some(false) if self.pad_support => Str::LibTurnOn,
                _ => return None,
            },
            (Page::Mods, "our-split") => {
                match self.instance_of(&self.instance).and_then(|i| i.split) {
                    Some(true) if self.split_on() => Str::LibTurnOff,
                    Some(false) if self.split_on() => Str::LibTurnOn,
                    _ => return None,
                }
            }
            (Page::Hub, "pad-support") => match self.pad_support {
                true => Str::LibTurnOff,
                false => Str::LibTurnOn,
            },
            (Page::Hub, "split-support") if self.pad_support => match self.split_support {
                true => Str::LibTurnOff,
                false => Str::LibTurnOn,
            },
            (Page::Hub, "lan-support") => match self.lan_support {
                true => Str::LibTurnOff,
                false => Str::LibTurnOn,
            },
            (Page::Hub, "vr-support") => match self.vr_support {
                true => Str::LibTurnOff,
                false => Str::LibTurnOn,
            },
            (Page::Instances, "new-game") => Str::LibNewGameOpen,
            (Page::Instances, "add-game") => Str::LibAddGame,
            (Page::AddGame, "add-file" | "add-folder") => Str::LibPick,
            (Page::AddGame, "found") => Str::LibImport,
            (Page::Modpacks, "pack-hit") => Str::LibShow,
            (Page::ModpackPage, "pack-version") => Str::VerbInstall,
            (Page::NewGame, "new-create") => Str::LibCreate,
            (Page::Mods, "mod-update") => Str::LibUpdate,
            (Page::Mods, "mod-restore") => Str::LibRestorePrevious,
            (Page::Mods, "mod-up") => Str::LibPackUp,
            (Page::Mods, "mod-down") => Str::LibPackDown,
            (Page::Mods, "mod-restore-snapshot") => Str::LibRestoreSnapshot,
            (Page::Mods, "mod-update-all") => Str::LibUpdateAll,
            (Page::Mods, "mod-own-copy") => Str::LibMakeOwn,
            (Page::Mods, "mod-preview-install") => Str::VerbInstall,
            (Page::Worlds, "kept-world") => Str::LibKeptRestore,
            (Page::Worlds, "kept-forget") => Str::LibKeptForget,
            (Page::Servers, "servers-kept") => Str::LibKeptServers,
            (Page::Hub, "slide") => match self.slides().get(i) {
                Some(Slide::Ready(k)) => self.pack_verb(*k),
                _ => Str::Play,
            },
            (Page::Hub, "tile-set") => match self.tile_game(i) {
                Some(_) => Str::LibSet,
                None => Str::VerbInstall,
            },
            (Page::Hub, "tile-edit") => Str::LibEdit,
            (Page::Hub, "new-game") => Str::LibNewGameOpen,
            (Page::Hub, "add-game") => Str::LibAddGame,
            (Page::Instances, "inst") => Str::Play,
            (Page::Instances, "inst-fav") => match self.instance_list().get(i) {
                Some(inst) if self.favourite.as_deref() == Some(inst.id.as_str()) => {
                    Str::LibUnfavourite
                }
                _ => Str::LibFavourite,
            },
            (Page::Mods, "mod-search")
            | (Page::ServerForm, "server-name" | "server-address")
            | (Page::NewGame, "new-name")
            | (Page::Modpacks, "pack-search") => Str::OskType,
            (Page::Servers, "server") if self.joins_server_at(id.index as usize) => Str::LibJoin,
            (Page::Servers, "server-join") => Str::LibJoin,
            (Page::Servers, "server" | "server-edit") => Str::LibEdit,
            (Page::Servers, "server-send") => Str::LibSend,
            (Page::Servers, "lan-game") => Str::LibLanJoin,
            (Page::Worlds, "world") if self.open_folders => Str::LibOpenFolder,
            (Page::WorldTarget, "target") => Str::LibCopy,
            (Page::Skins, "skin" | "cape") => Str::LibPreview,
            (Page::SkinFiles, "skin-file-at") => Str::LibPreview,
            _ => return None,
        })
    }

    /// The search field's name for the kind shown: „Szukaj modów”, „Szukaj shaderów”, „Szukaj
    /// paczek zasobów”.
    pub fn search_label(&self) -> Str {
        match self.mods_kind {
            ContentKind::Mod => Str::LibSearch,
            ContentKind::Shader => Str::LibSearchShaders,
            ContentKind::ResourcePack => Str::LibSearchResourcePacks,
        }
    }

    /// The text field `id` on `page`, if it is one.
    pub fn field(&self, page: Page, id: FocusId) -> Option<&TextEdit> {
        match (page, id) {
            (Page::Mods, ids::SEARCH) => Some(&self.search),
            (Page::ServerForm, ids::SERVER_NAME) => Some(&self.server_form.name),
            (Page::ServerForm, ids::SERVER_ADDRESS) => Some(&self.server_form.address),
            (Page::NewGame, ids::NEW_NAME) => Some(&self.new_game.name),
            (Page::Modpacks, ids::PACK_SEARCH) => Some(&self.pack_search),
            (Page::LaunchOpts, ids::LAUNCH_JVM) => Some(&self.launch_form.jvm),
            (Page::LaunchOpts, ids::LAUNCH_ENV) => Some(&self.launch_form.env),
            (Page::LaunchOpts, ids::LAUNCH_WRAPPER) => Some(&self.launch_form.wrapper),
            _ => None,
        }
    }

    pub fn field_mut(&mut self, page: Page, id: FocusId) -> Option<&mut TextEdit> {
        match (page, id) {
            (Page::Mods, ids::SEARCH) => Some(&mut self.search),
            (Page::ServerForm, ids::SERVER_NAME) => Some(&mut self.server_form.name),
            (Page::ServerForm, ids::SERVER_ADDRESS) => Some(&mut self.server_form.address),
            (Page::NewGame, ids::NEW_NAME) => Some(&mut self.new_game.name),
            (Page::Modpacks, ids::PACK_SEARCH) => Some(&mut self.pack_search),
            (Page::LaunchOpts, ids::LAUNCH_JVM) => Some(&mut self.launch_form.jvm),
            (Page::LaunchOpts, ids::LAUNCH_ENV) => Some(&mut self.launch_form.env),
            (Page::LaunchOpts, ids::LAUNCH_WRAPPER) => Some(&mut self.launch_form.wrapper),
            _ => None,
        }
    }

    /// A field's own Enter (the physical Enter on it, the keyboard's Enter key): the search
    /// runs, the name goes on to the address, the address saves the form.
    pub fn submit(&mut self, page: Page, id: FocusId) -> Effect {
        match (page, id) {
            (Page::Mods, ids::SEARCH) => {
                self.run_search();
                Effect::Nothing
            }
            (Page::Modpacks, ids::PACK_SEARCH) => {
                self.run_pack_search();
                Effect::Nothing
            }
            (Page::ServerForm, ids::SERVER_NAME) if self.server_form.world.is_some() => {
                self.save_server()
            }
            (Page::ServerForm, ids::SERVER_NAME) => Effect::Focus(ids::SERVER_ADDRESS),
            (Page::ServerForm, ids::SERVER_ADDRESS) => self.save_server(),
            // The name typed: on to the version, or made at once when there is no choice.
            (Page::NewGame, ids::NEW_NAME) if self.steps(page, ids::NEW_VERSION) => {
                Effect::Focus(ids::NEW_VERSION)
            }
            (Page::NewGame, ids::NEW_NAME) => self.create_new_game(),
            (Page::LaunchOpts, ids::LAUNCH_JVM) => Effect::Focus(ids::LAUNCH_ENV),
            (Page::LaunchOpts, ids::LAUNCH_ENV) => Effect::Focus(ids::LAUNCH_WRAPPER),
            (Page::LaunchOpts, ids::LAUNCH_WRAPPER) => self.save_launch(),
            _ => Effect::Nothing,
        }
    }

    /// Done (Start) on a field: the search runs; a form's field keeps its text.
    pub fn finish(&mut self, page: Page, id: FocusId) -> Effect {
        if (page, id) == (Page::Mods, ids::SEARCH) {
            self.run_search();
        }
        if (page, id) == (Page::Modpacks, ids::PACK_SEARCH) {
            self.run_pack_search();
        }
        Effect::Nothing
    }

    /// Paczki z Modrinth's search, with the field's text and the filters.
    fn run_pack_search(&mut self) {
        let query = self.pack_search.text().trim().to_string();
        self.pack_query = query.clone();
        self.pack_hits = Load::Loading;
        self.pack_more = false;
        self.ask(Request::PackSearch {
            source: self.pack_source,
            query,
            minecraft: self.pack_mc.clone(),
            all: self.pack_all,
            offset: 0,
        });
    }

    /// What Paczki z Modrinth's Minecraft filter steps through: any version, then the releases newest first (the
    /// one our gamepad mod runs on among them even before the list came).
    pub fn pack_mc_choices(&self) -> Vec<Option<String>> {
        let mut out: Vec<Option<String>> = vec![None];
        let mut releases: Vec<&GameVersion> = (self.versions.ready().into_iter())
            .flat_map(|i| i.versions.iter().map(|(v, _)| v))
            .filter(|v| v.kind == VersionKind::Release)
            .collect();
        releases.sort_by(|a, b| b.released.cmp(&a.released));
        out.extend(releases.into_iter().take(40).map(|v| Some(v.id.clone())));
        if let Some(mc) = &self.pack_mc
            && !out.contains(&Some(mc.clone()))
        {
            out.insert(1, Some(mc.clone()));
        }
        out
    }

    fn run_search(&mut self) {
        let query = self.search.text().trim().to_string();
        self.query = query.clone();
        self.hits = Load::Loading;
        self.hits_more = false;
        self.ask(Request::Search {
            instance: self.instance.clone(),
            kind: self.mods_kind,
            query,
            offset: 0,
        });
    }

    /// Whether `id` is a row of one game on Serwery's or Światy's list (its index names the game).
    fn per_game_row(&self, page: Page, id: FocusId) -> bool {
        match page {
            Page::Servers => matches!(
                id.name,
                "server-add"
                    | "servers-kept"
                    | "server"
                    | "server-join"
                    | "server-edit"
                    | "server-send"
                    | "server-remove"
                    | "lan-game"
            ),
            Page::Worlds => id.name.starts_with("world"),
            _ => false,
        }
    }

    /// „Zapisz” on the server form: an address is needed; a server without a name is called
    /// by its address.
    /// „Zapisz” on „Opcje uruchamiania”: the values into Zaawansowane's draft, or a toast with why not.
    fn save_launch(&mut self) -> Effect {
        let path = std::env::var_os("PATH");
        match self.launch_form.read(path.as_deref()) {
            Ok(effect) => effect,
            Err((why, what)) => Effect::ToastFill(ToastKind::Warning, why, vec![what]),
        }
    }

    fn save_server(&mut self) -> Effect {
        let form = &self.server_form;
        if let Some(id) = form.world.clone() {
            let name = form.name.text().trim().to_string();
            if name.is_empty() {
                return Effect::Toast(ToastKind::Warning, Str::LibWorldNeedsName);
            }
            let instance = self.instance.clone();
            self.act(Act::RenameWorld { instance, id, name });
            return Effect::Nothing;
        }
        let address = form.address.text().trim().to_string();
        if address.is_empty() {
            return Effect::Toast(ToastKind::Warning, Str::LibServerNeedsAddress);
        }
        let name = match form.name.text().trim() {
            "" => address.clone(),
            name => name.to_string(),
        };
        let instance = self.instance.clone();
        let act = match &form.editing {
            Some(id) => Act::EditServer {
                instance,
                id: id.clone(),
                name,
                address,
            },
            None => Act::AddServer {
                instance,
                name,
                address,
            },
        };
        self.act(act);
        Effect::Nothing
    }

    /// A (or a click) on `id`.
    pub fn activate(&mut self, page: Page, id: FocusId) -> Effect {
        let mut i = id.index as usize;
        // „Dołącz” (and A on a server that joins): the game Graj starts, into the row's server, whichever game's
        // heading it is under; nothing is chosen (Graj's game stays the set one).
        if page == Page::Servers
            && matches!(id.name, "server" | "server-join")
            && self.joins_server_at(i)
        {
            return match self.server_at(i) {
                Some(s) => Effect::JoinServer {
                    instance: self.target.clone(),
                    address: s.address.trim().to_string(),
                },
                None => Effect::Nothing,
            };
        }
        // A row of Serwery's or Światy's games: its game becomes the chosen one for the row's action (what follows –
        // the question, the form, the copy's targets, the list read again – is about it), never the saved favourite
        // (`made_current`); its item index is the game's own.
        if self.per_game_row(page, id) {
            let (g, item) = match id.name {
                "server-add" | "servers-kept" => (i, 0),
                _ => split_item(i),
            };
            let Some(game) = self.game_id(g).map(str::to_string) else {
                return Effect::Nothing;
            };
            self.choose(&game, None);
            if let Some(list) = self.game_servers.get(&game) {
                self.servers = list.clone();
            }
            if let Some(list) = self.game_worlds.get(&game) {
                self.worlds = list.clone();
            }
            i = item;
        }
        let instance = self.instance.clone();
        match (page, id.name) {
            // A (or a click, the mouse's way) steps on and wraps.
            (_, "instance") => {
                self.adjust(page, id, true);
                Effect::Nothing
            }
            (Page::Hub | Page::Instances, "new-game") => {
                self.new_game = NewGameForm::default();
                Effect::Open(Page::NewGame)
            }
            (Page::Hub | Page::Instances, "add-game") => Effect::Open(Page::AddGame),
            // „Wybierz”: the game becomes the one Graj starts (the favourite, which the backend's target follows); a
            // ready pack not installed installs first (the question says so).
            (Page::Hub, "tile-set") => match (self.tile_game(i).cloned(), self.tiles().get(i)) {
                (Some(inst), _) => {
                    self.favourite = Some(inst.id);
                    // The player's own choice wins over a game made current before it was listed.
                    self.made_current = None;
                    Effect::Favourite(self.favourite.clone())
                }
                (None, Some(Tile::Pack(k))) if self.mods_busy.is_none() => {
                    match self.packs.ready().and_then(|p| p.get(*k)) {
                        Some(p) => Effect::Ask(Confirm::InstallPack(p.clone())),
                        None => Effect::Nothing,
                    }
                }
                _ => Effect::Nothing,
            },
            (Page::Hub, "tile-edit") => {
                match (self.tile_game(i).map(|g| g.id.clone()), self.tiles().get(i)) {
                    (Some(id), _) => self.edit_menu(&id).map_or(Effect::Nothing, Effect::Menu),
                    // A ready pack not installed: its Mody straight away, the pack's own list.
                    (None, Some(Tile::Pack(k))) => match self.packs.ready().and_then(|p| p.get(*k))
                    {
                        Some(p) => {
                            self.preview = Some(p.id.clone());
                            self.mods_kind = ContentKind::Mod;
                            Effect::Open(Page::Mods)
                        }
                        None => Effect::Nothing,
                    },
                    _ => Effect::Nothing,
                }
            }
            (Page::AddGame, "add-modrinth" | "add-curseforge" | "add-atlauncher") => {
                let source = match id.name {
                    "add-curseforge" => addgame::PackSource::CurseForge,
                    "add-atlauncher" => addgame::PackSource::AtLauncher,
                    _ => addgame::PackSource::Modrinth,
                };
                if source != self.pack_source {
                    // Another source: its own search from the start.
                    self.pack_source = source;
                    self.pack_hits = Load::Loading;
                    self.pack_query = String::new();
                    self.pack_search = TextEdit::line(SEARCH_MAX);
                    self.pack_total = 0;
                }
                Effect::Open(Page::Modpacks)
            }
            (Page::ManualFiles, "manual-file") => match self.manual_files.get(i) {
                // A desktop opens the page in the browser; elsewhere the QR code beside the list is the way.
                Some(f) if self.open_folders && !self.gaming && f.page.starts_with("https://") => {
                    self.act(Act::OpenLink {
                        url: f.page.clone(),
                    });
                    Effect::Nothing
                }
                _ => Effect::Nothing,
            },
            (Page::ManualFiles, "manual-retry") => match self.manual_act.clone() {
                Some(act) if self.mods_busy.is_none() => {
                    self.start_busy(act);
                    Effect::Nothing
                }
                _ => Effect::Nothing,
            },
            (Page::AddGame, "add-file" | "add-folder") => {
                self.pick = Some(id.name == "add-folder");
                Effect::Nothing
            }
            (Page::AddGame, "found") => match self.found.ready().and_then(|f| f.get(i)) {
                Some(info) => Effect::Ask(Confirm::Import(info.clone())),
                None => Effect::Nothing,
            },
            (Page::Modpacks, "pack-search") => Effect::Nothing,
            (Page::Modpacks, "pack-mc" | "pack-loader") => {
                self.adjust(page, id, true);
                Effect::Nothing
            }
            (Page::Modpacks, "pack-hit") => match self.pack_hits.ready().and_then(|h| h.get(i)) {
                Some(h) if !h.installable => Effect::Toast(ToastKind::Info, Str::LibPackNotFabric),
                Some(h) => {
                    self.pack_open = h.id.clone();
                    Effect::Open(Page::ModpackPage)
                }
                None => Effect::Nothing,
            },
            (Page::ModpackPage, "pack-version") => {
                let Some(p) = self.pack_page.ready() else {
                    return Effect::Nothing;
                };
                // Its lists first, „Zainstaluj” there (what a modpack brings is shown before the
                // install; its `.mrpack` is read once and kept for the install).
                match p.versions.get(i) {
                    Some(v) if !v.installable => {
                        Effect::Toast(ToastKind::Info, Str::LibPackNotFabric)
                    }
                    Some(_) if self.mods_busy.is_some() => Effect::Nothing,
                    Some(v) => {
                        let same = (self.modrinth_preview.as_ref())
                            .is_some_and(|m| m.project == p.id && m.version.id == v.id);
                        if !same {
                            self.preview_items = Load::Loading;
                        }
                        self.preview = None;
                        self.modrinth_preview = Some(ModrinthPreview {
                            project: p.id.clone(),
                            title: p.title.clone(),
                            version: v.clone(),
                        });
                        self.mods_kind = ContentKind::Mod;
                        Effect::Open(Page::Mods)
                    }
                    None => Effect::Nothing,
                }
            }
            // The list to pick from, over the form (Left and Right still step it on the row).
            (Page::NewGame, "new-version") if !self.new_game_versions().is_empty() => {
                Effect::PickVersion
            }
            // A on the loader row steps it, as Right does.
            (Page::NewGame, "new-loader") => {
                self.adjust(Page::NewGame, ids::NEW_LOADER, true);
                Effect::Nothing
            }
            (Page::NewGame, "new-create") => self.create_new_game(),
            (Page::Logo, "logo-upload") => {
                self.pick_logo = true;
                Effect::Nothing
            }
            (Page::Logo, "logo-modrinth") => {
                let instance = self.instance.clone();
                self.act(Act::SetIcon {
                    instance,
                    icon: IconPick::Modrinth,
                });
                Effect::Nothing
            }
            (Page::Logo, "logo") => match theme::ICON_COLOURS.get(i) {
                Some(colour) => {
                    let instance = self.instance.clone();
                    self.act(Act::SetIcon {
                        instance,
                        icon: IconPick::Colour(colour.id.to_string()),
                    });
                    Effect::Nothing
                }
                None => Effect::Nothing,
            },
            (Page::NewGame, "new-name") => Effect::Nothing,
            (Page::Hub, "pad-support") => {
                self.pad_support = !self.pad_support;
                self.act(Act::SetPadSupport {
                    on: self.pad_support,
                });
                Effect::Switched
            }
            (Page::Hub, "split-support") => {
                if !self.pad_support {
                    return Effect::Toast(ToastKind::Info, Str::LibSplitNeedsPad);
                }
                self.split_support = !self.split_support;
                Effect::Switched
            }
            (Page::Hub, "vr-support") => {
                self.set_vr_support(!self.vr_support);
                Effect::Switched
            }
            (Page::Hub, "lan-support") => {
                self.lan_support = !self.lan_support;
                self.act(Act::SetLanSupport {
                    on: self.lan_support,
                });
                Effect::Switched
            }
            (Page::Mods, "our-pad") if !self.pad_support => {
                Effect::Toast(ToastKind::Info, Str::LibPadSupportOff)
            }
            // „Wsparcie pada” on: the pad stays in every game it runs in; only the Library's switch takes it out.
            (Page::Mods, "our-pad" | "pad-installed")
                if self.instance_of(&instance).and_then(|i| i.pad) == Some(true) =>
            {
                Effect::Toast(ToastKind::Info, Str::LibPadFixed)
            }
            (Page::Mods, "our-split") if !self.split_on() => Effect::Toast(
                ToastKind::Info,
                if self.pad_support {
                    Str::LibSplitSupportOff
                } else {
                    Str::LibSplitNeedsPad
                },
            ),
            (Page::Mods, "our-split") => match self.instance_of(&instance).map(|i| i.split) {
                Some(Some(on)) => {
                    self.act(Act::SetSplit { instance, on: !on });
                    Effect::Nothing
                }
                Some(None) => self.pad_refusal(&instance),
                None => Effect::Nothing,
            },
            (Page::Mods, "our-pad") => match self.instance_of(&instance).map(|i| i.pad) {
                Some(Some(on)) => {
                    self.act(Act::SetPad { instance, on: !on });
                    Effect::Nothing
                }
                // Not for this game's version: said, nothing changed. A version Fabric does not run on
                // gets the pad later (pad support for every version).
                Some(None) => self.pad_refusal(&instance),
                None => Effect::Nothing,
            },
            (Page::Instances, name) => {
                let Some(inst) = self.instance_list().get(i).cloned() else {
                    return Effect::Nothing;
                };
                match name {
                    "inst" => Effect::Play(inst.id),
                    "inst-fav" => {
                        let on = self.favourite.as_deref() != Some(inst.id.as_str());
                        self.favourite = on.then_some(inst.id);
                        Effect::Favourite(self.favourite.clone())
                    }
                    "inst-dup" => Effect::Ask(Confirm::Duplicate {
                        id: inst.id,
                        name: inst.name,
                        worlds: false,
                    }),
                    "inst-remove" => Effect::Ask(Confirm::RemoveInstance {
                        ready: inst.pack.is_some(),
                        keep_worlds: true,
                        keep_servers: true,
                        id: inst.id,
                        name: inst.name,
                    }),
                    _ => Effect::Nothing,
                }
            }
            (Page::PadControls, "lib-tab") => {
                self.pad_view = i.min(crate::padpic::VIEWS - 1);
                Effect::Nothing
            }
            (Page::Mods, "pad-controls") => Effect::Open(Page::PadControls),
            (Page::Skins, "cape") => {
                if i < self.cape_rows() {
                    self.cape_pick = Some(i);
                }
                Effect::Nothing
            }
            // The cape in the preview goes onto the account: nothing for the one worn now, and one change at a
            // time (the answer frees it).
            (Page::Skins, "cape-apply") => {
                let (Some(capes), false) = (&self.capes, self.cape_busy) else {
                    return Effect::Nothing;
                };
                let worn = capes.iter().find(|c| c.active).map(|c| c.id.clone());
                let id = self.shown_cape().map(|c| c.id.clone());
                if id == worn {
                    let said = match id {
                        Some(_) => Str::CapeAlreadyWorn,
                        None => Str::CapeAlreadyNone,
                    };
                    return Effect::Toast(ToastKind::Info, said);
                }
                Effect::WearCape { id }
            }
            (Page::Mods | Page::Versions | Page::Skins, "lib-tab") => {
                if self.tab_index(page) != i {
                    self.tab(page, i == 1);
                }
                Effect::Nothing
            }
            (Page::Servers, "servers-kept") => {
                self.act(Act::RestoreKeptServers { instance });
                Effect::Nothing
            }
            (Page::Worlds, "kept-forget") => {
                if let Some(w) = self.kept_worlds.get(i) {
                    let kept = w.id.clone();
                    self.act(Act::ForgetKeptWorld { kept });
                }
                Effect::Nothing
            }
            (Page::Worlds, "kept-world") => {
                let Some(w) = self.kept_worlds.get(i).cloned() else {
                    return Effect::Nothing;
                };
                self.kept_world_chosen(&w)
            }
            (Page::Mods, "mod-own-copy") => {
                self.act(Act::OwnCopy { instance });
                Effect::Nothing
            }
            // The pack previewed installs as from its tile (the question first); its game is chosen when listed.
            (Page::Mods, "mod-preview-install") if self.mods_busy.is_some() => Effect::Nothing,
            (Page::Mods, "mod-preview-install") => {
                match (&self.modrinth_preview, self.preview_pack()) {
                    (Some(m), _) => Effect::Ask(Confirm::InstallModpack {
                        project: m.project.clone(),
                        title: m.title.clone(),
                        version: m.version.clone(),
                    }),
                    (None, Some(p)) => Effect::Ask(Confirm::InstallPack(p.clone())),
                    _ => Effect::Nothing,
                }
            }
            (Page::Mods, "mod") if self.ready_pack_shown() => Effect::Nothing,
            (Page::Mods, "mod") => match self.mods.ready().and_then(|m| m.get(i)) {
                Some(m) => {
                    let act = Act::ToggleMod {
                        instance,
                        id: m.id.clone(),
                        on: !m.enabled,
                    };
                    self.act(act);
                    Effect::Nothing
                }
                None => Effect::Nothing,
            },
            (Page::Mods, "mod-up" | "mod-down") => {
                if let Some(m) = self.mods.ready().and_then(|m| m.get(i)) {
                    let act = Act::OrderPack {
                        instance,
                        id: m.id.clone(),
                        up: id.name == "mod-up",
                    };
                    self.act(act);
                }
                Effect::Nothing
            }
            // What removing it would do comes first (who needs it, what it leaves behind).
            (Page::Mods, "mod-remove") => {
                if let Some(m) = self.mods.ready().and_then(|m| m.get(i)) {
                    let id = m.id.clone();
                    self.ask(Request::PlanRemove { instance, id });
                }
                Effect::Nothing
            }
            (Page::Mods, "mod-update") => {
                if self.mods_busy.is_none()
                    && let Some(m) = self.mods.ready().and_then(|m| m.get(i))
                {
                    let ids = vec![m.id.clone()];
                    self.start_busy(Act::UpdateMods { instance, ids });
                }
                Effect::Nothing
            }
            (Page::Mods, "mod-restore") => {
                if let Some(m) = self.mods.ready().and_then(|m| m.get(i)) {
                    let id = m.id.clone();
                    self.act(Act::RestoreMod { instance, id });
                }
                Effect::Nothing
            }
            (Page::Mods, "mod-restore-snapshot") => {
                self.act(Act::RestoreSnapshot { instance });
                Effect::Nothing
            }
            (Page::Mods, "mod-update-all") => {
                if self.mods_busy.is_none() {
                    self.start_busy(Act::UpdateMods {
                        instance,
                        ids: Vec::new(),
                    });
                }
                Effect::Nothing
            }
            // A field: the app opens the keyboard over it, or the physical keyboard's Enter
            // submits it (`submit`).
            (Page::Mods, "mod-search") | (Page::ServerForm, "server-name" | "server-address") => {
                Effect::Nothing
            }
            (Page::Servers, "server-add") => {
                self.server_form = ServerForm::default();
                Effect::Open(Page::ServerForm)
            }
            (Page::Servers, "server" | "server-edit") => {
                match self.servers.ready().and_then(|s| s.get(i)) {
                    Some(s) => {
                        self.server_form = ServerForm::editing(s);
                        Effect::Open(Page::ServerForm)
                    }
                    None => Effect::Nothing,
                }
            }
            (Page::ServerForm, "server-save") => self.save_server(),
            (Page::LaunchOpts, "launch-save") => self.save_launch(),
            (Page::LaunchOpts, "launch-reset") => {
                self.launch_form = LaunchForm::default();
                Effect::Nothing
            }
            (Page::Mods, "hit") => match self.hits.ready().and_then(|h| h.get(i)) {
                Some(hit) if hit.installed => {
                    Effect::Toast(ToastKind::Info, Str::LibInstalledAlready)
                }
                // The plan first: the question shows what comes with it.
                Some(_) if self.mods_busy.is_some() => Effect::Nothing,
                Some(hit) => {
                    let request = Request::PlanInstall {
                        instance,
                        kind: self.mods_kind,
                        id: hit.id.clone(),
                    };
                    self.ask(request);
                    Effect::Nothing
                }
                None => Effect::Nothing,
            },
            (Page::Servers, "lan-game") => match self.lan_games_here().get(i) {
                Some(g) => Effect::JoinLan {
                    instance,
                    address: g.address.clone(),
                },
                None => Effect::Nothing,
            },
            (Page::Servers, "server-send") => match self.servers.ready().and_then(|s| s.get(i)) {
                Some(s) => {
                    self.sending = None;
                    self.sending_server = Some(s.clone());
                    Effect::Open(Page::WorldTarget)
                }
                None => Effect::Nothing,
            },
            (Page::Servers, "server-remove") => match self.servers.ready().and_then(|s| s.get(i)) {
                Some(s) => Effect::Ask(Confirm::RemoveServer {
                    id: s.id.clone(),
                    name: s.name.clone(),
                }),
                None => Effect::Nothing,
            },
            (Page::Worlds, name) => {
                let Some(w) = self.worlds.ready().and_then(|w| w.get(i)).cloned() else {
                    return Effect::Nothing;
                };
                match name {
                    "world" if self.open_folders => self.act(Act::OpenWorld { instance, id: w.id }),
                    "world-lan" if self.lan_hostable() => {
                        return Effect::PlayLan {
                            instance,
                            world: w.id,
                        };
                    }
                    // „Kopie”: the world's copies, „Zrób kopię” on top.
                    "world-backup" => {
                        self.backups_world = Some(w);
                        return Effect::Open(Page::Backups);
                    }
                    "world-edit" => {
                        self.server_form = ServerForm::renaming(&w);
                        return Effect::Open(Page::ServerForm);
                    }
                    "world-send" => {
                        self.sending_server = None;
                        self.sending = Some(w);
                        return Effect::Open(Page::WorldTarget);
                    }
                    "world-delete" => {
                        return Effect::Ask(Confirm::DeleteWorld {
                            id: w.id,
                            name: w.name,
                        });
                    }
                    _ => {}
                }
                Effect::Nothing
            }
            // A server to another game's list (no version question: a server list has none).
            (Page::WorldTarget, "target" | "target-move") if self.sending_server.is_some() => {
                let moving = id.name == "target-move";
                let (Some(server), Some(target)) = (
                    self.sending_server.clone(),
                    self.targets().get(i).map(|t| t.id.clone()),
                ) else {
                    return Effect::Nothing;
                };
                // On its list already: nothing to add (the row says so; the backend would refuse a second one too).
                if self.already_there(&target) {
                    return Effect::Toast(ToastKind::Info, Str::LibServerThere);
                }
                if server.id.is_empty() {
                    self.act(Act::AddServer {
                        instance: target,
                        name: server.name,
                        address: server.address,
                    });
                    return Effect::Nothing;
                }
                self.act(Act::SendServer {
                    instance,
                    id: server.id,
                    target,
                    moving,
                });
                Effect::Nothing
            }
            (Page::WorldTarget, "target" | "target-move") => {
                let moving = id.name == "target-move";
                let (Some(world), Some(target)) = (
                    self.sending.clone(),
                    self.targets().get(i).map(|t| (*t).clone()),
                ) else {
                    return Effect::Nothing;
                };
                let from = self.instance_of(&instance).map(|i| i.minecraft.clone());
                let fit = Self::target_fit(&world, from.as_deref().unwrap_or_default(), &target);
                // There already: asked, never over it (a second world beside it, or nothing).
                if let Some(fit) = fit
                    && self.already_there(&target.id)
                {
                    return Effect::Ask(Confirm::WorldThere {
                        from: self.world_version(&world),
                        world: world.name,
                        game: target.name.clone(),
                        to: target.minecraft.clone(),
                        target: target.id,
                        moving,
                        fit,
                    });
                }
                match fit {
                    // Not offered; a stale row does nothing.
                    None => return Effect::Nothing,
                    Some(TargetFit::Unknown) => {
                        return Effect::Ask(Confirm::OlderTarget {
                            world: world.name,
                            target: target.id,
                            moving,
                        });
                    }
                    // A copy leaves the world here as it is (its row says the game upgrades the copy); a move asks.
                    Some(TargetFit::Newer) if moving => {
                        return Effect::Ask(Confirm::UpgradeTarget {
                            from: self.world_version(&world),
                            to: target.minecraft.clone(),
                            world: world.name,
                            target: target.id,
                        });
                    }
                    Some(_) => {}
                }
                self.act(Act::SendWorld {
                    instance,
                    id: world.id,
                    target: target.id,
                    moving,
                });
                Effect::Nothing
            }
            (Page::Versions, "loader-version") => Effect::Open(Page::LoaderVersions),
            (Page::LoaderVersions, "loader-row") => self.pick_loader(i),
            (Page::Versions, "loader") | (Page::Mods, "mod-kind") => {
                self.adjust(page, id, true);
                Effect::Nothing
            }
            (Page::Versions, "version") => {
                let loader = self.shown_loader();
                let Some((v, fabric)) = self.shown_versions().get(i).map(|v| (*v).clone()) else {
                    return Effect::Nothing;
                };
                // No loader for it (`fabric` false): the game is vanilla, as the row says („bez Fabric”). Before 1.14
                // Ornithe's (on our own intermediary for the seven ids Ornithe lacks), whatever „Loader” says (`resolve`).
                // Legacy Fabric and Babric list only the versions their meta offers (`shown_versions`), Fabric's flag
                // says nothing of them.
                let old = matches!(loader, Loader::LegacyFabric | Loader::Babric);
                let loader = if fabric || old {
                    loader
                } else {
                    Loader::Vanilla
                };
                self.act(Act::SetVersion {
                    instance,
                    version: v.id,
                    loader,
                });
                Effect::Nothing
            }
            // A game plays; a ready pack not installed becomes a game of its own (the question
            // says so), never a second copy.
            (Page::Hub, "slide") => match self.slides().get(i) {
                Some(Slide::Game(id)) => Effect::Play(id.clone()),
                Some(Slide::Ready(k)) if self.mods_busy.is_none() => {
                    match self.packs.ready().and_then(|p| p.get(*k)) {
                        Some(p) => Effect::Ask(Confirm::InstallPack(p.clone())),
                        None => Effect::Nothing,
                    }
                }
                _ => Effect::Nothing,
            },
            // A (or a click, the mouse's only way here) counts on and wraps from four to one, so
            // every count is reachable without Left.
            (Page::Split, "players") => {
                self.players = if self.players >= MAX_PLAYERS {
                    2
                } else {
                    self.players + 1
                };
                Effect::Nothing
            }
            (Page::Split, "split-layout") => {
                self.split_side_by_side = !self.split_side_by_side;
                Effect::SplitLayout
            }
            // A (or a click) goes on to the next smaller size, from the smallest back to the screen's own.
            (Page::Split, "split-res") => {
                if let Some(game) = self.split_seed().map(|g| g.id.clone()) {
                    let next = self.split_height_step(false).and_then(|(_, h)| h);
                    self.set_game_height(&game, next);
                }
                Effect::SplitLayout
            }
            (Page::Split, "split-start") => Effect::SplitNext,
            (Page::Skins, "skin-model") => {
                self.adjust(page, id, true);
                Effect::Nothing
            }
            (Page::Skins, "skin") => {
                let model = self
                    .skins
                    .ready()
                    .and_then(|s| s.skins.get(i))
                    .map(|s| s.model);
                if model.is_some() {
                    self.skin_pick = Some(i);
                    self.skin_model = model;
                }
                Effect::Nothing
            }
            (Page::Skins, "skin-file") => Effect::Open(Page::SkinFiles),
            // A desktop opens its file chooser; gaming mode (no chooser) lists the Downloads folder's jars.
            (Page::Mods, "mod-add-file") if self.gaming => Effect::Open(Page::ModFiles),
            (Page::Mods, "mod-add-file") => {
                self.pick_mod = true;
                Effect::Nothing
            }
            (Page::Screenshots, "shots-folder") => {
                let instance = self.shots_game.clone();
                self.act(Act::OpenShots { instance });
                Effect::Nothing
            }
            (Page::Screenshots, "shot") => {
                let Some(name) = (self.shots.ready())
                    .and_then(|s| s.get(i))
                    .map(|s| s.name.clone())
                else {
                    return Effect::Nothing;
                };
                self.shot_at = Some(i);
                if let std::collections::hash_map::Entry::Vacant(e) =
                    self.shot_pics.entry((name.clone(), true))
                {
                    e.insert(None);
                    let instance = self.shots_game.clone();
                    self.ask(Request::ShotPicture {
                        instance,
                        name,
                        big: true,
                    });
                }
                Effect::Nothing
            }
            (Page::Screenshots, "shot-delete") => match self.shots.ready().and_then(|s| s.get(i)) {
                Some(s) => Effect::Ask(Confirm::DeleteShot {
                    name: s.name.clone(),
                }),
                None => Effect::Nothing,
            },
            (Page::Backups, "backup-make") => match &self.backups_world {
                Some(w) => {
                    let id = w.id.clone();
                    self.act(Act::BackUpWorld { instance, id });
                    Effect::Nothing
                }
                None => Effect::Nothing,
            },
            (Page::Backups, "backup") => match self.backups.ready().and_then(|b| b.get(i)) {
                Some(b) => {
                    let path = b.path.clone();
                    self.act(Act::RestoreBackup { instance, path });
                    Effect::Nothing
                }
                None => Effect::Nothing,
            },
            (Page::Backups, "backup-delete") => match self.backups.ready().and_then(|b| b.get(i)) {
                Some(b) => Effect::Ask(Confirm::DeleteBackup {
                    path: b.path.clone(),
                    name: b.name.clone(),
                }),
                None => Effect::Nothing,
            },
            (Page::ModFiles, "mod-file") => match self.mod_files.ready().and_then(|f| f.get(i)) {
                Some(f) => {
                    let (instance, path) = (self.instance.clone(), f.path.clone());
                    self.act(Act::AddModFile { instance, path });
                    Effect::Nothing
                }
                None => Effect::Nothing,
            },
            (Page::SkinFiles, "skin-folder") => {
                if let Some(dir) = self.import_dirs.first() {
                    let path = PathBuf::from(dir);
                    self.act(Act::OpenSkinFolder { path });
                }
                Effect::Nothing
            }
            (Page::SkinFiles, "skin-file-at") => {
                if let Some(f) = self.skin_files.ready().and_then(|f| f.get(i)) {
                    let path = f.path.clone();
                    self.ask(Request::LoadSkin { path });
                }
                Effect::Nothing
            }
            (Page::Skins, "skin-reset") => Effect::ResetSkin,
            (Page::Skins, "skin-apply") => {
                let Some(skin) = self.previewed_skin().cloned() else {
                    return Effect::Nothing;
                };
                let act = Act::ApplySkin {
                    skin: Box::new(skin),
                    model: self.shown_model(),
                };
                self.act(act);
                Effect::Nothing
            }
            _ => Effect::Nothing,
        }
    }

    /// Sends an install or update and shows it going on.
    fn start_busy(&mut self, act: Act) {
        self.mods_busy = Some(ModProgress::default());
        self.act(act);
    }

    /// The question's second way (its third button): „Usuń z zależnościami”, „Zainstaluj z
    /// Iris”.
    /// A version of „Wersja loadera” chosen: saved at once, or asked first when it warns (away from the pack's
    /// version, a mod refuses it, our pad would stop on it). The game's own version: nothing.
    fn pick_loader(&mut self, i: usize) -> Effect {
        let Some(l) = self.loader_list.ready() else {
            return Effect::Nothing;
        };
        let Some(r) = l.rows.get(i) else {
            return Effect::Nothing;
        };
        if r.current {
            return Effect::Nothing;
        }
        let (name, v) = (l.loader.as_str(), r.version.as_str());
        let mut pl: Vec<String> = Vec::new();
        let mut en: Vec<String> = Vec::new();
        let mut say = |s: Str, parts: &[&str]| {
            pl.push(crate::i18n::fill(crate::i18n::t(Lang::Pl, s), parts));
            en.push(crate::i18n::fill(crate::i18n::t(Lang::En, s), parts));
        };
        if let Some(p) = l.pack.as_deref().filter(|p| *p != v) {
            say(Str::LibLoaderWarnPack, &[name, p]);
        }
        if let Some(m) = &r.refused_by {
            say(Str::LibLoaderWarnMods, &[m, name, v]);
        }
        if r.drops_pad {
            say(Str::LibLoaderWarnPad, &[name, v]);
        }
        let (instance, minecraft, loader, version) = (
            l.instance.clone(),
            l.minecraft.clone(),
            l.kind,
            r.version.clone(),
        );
        if pl.is_empty() {
            self.act(Act::SetLoader {
                instance,
                minecraft,
                loader,
                version,
            });
            return Effect::Nothing;
        }
        Effect::Ask(Confirm::LoaderPick {
            instance,
            minecraft,
            loader,
            version,
            warn: Text::new(pl.join("\n"), en.join("\n")),
        })
    }

    pub fn confirmed_alt(&mut self, confirm: &Confirm) {
        let instance = self.instance.clone();
        match confirm.clone() {
            Confirm::RemoveInstance {
                id, ready: true, ..
            } => self.act(Act::MakeOwn { instance: id }),
            Confirm::RemoveMod(info) => self.act(Act::RemoveMod {
                instance,
                id: info.id,
                with_orphans: true,
            }),
            Confirm::Install(plan) if !plan.blocked() && plan.offer.is_some() => {
                self.start_busy(Act::InstallMod {
                    instance,
                    token: plan.token,
                    with_offer: true,
                })
            }
            // „Zachowaj i\u{a0}usuń”: the text advises a copy, so the dialog makes one where the player finds it again
            // (Zachowane światy on Światy; a world's backups are reached only from its own row, gone with it).
            Confirm::DeleteWorld { id, .. } => self.act(Act::DeleteWorld {
                instance,
                id,
                keep: true,
            }),
            // „Zostań na tej wersji gry”: the pack's update on the game's own Minecraft.
            Confirm::UpdateModpack {
                instance,
                stay: Some(version),
                ..
            } => self.start_busy(Act::UpdateModpack {
                instance,
                version: version.id,
                moves: false,
            }),
            _ => {}
        }
    }

    /// Whether the question has a second way (its third button).
    pub fn has_alt(confirm: &Confirm) -> bool {
        match confirm {
            Confirm::DeleteWorld { .. } => true,
            Confirm::RemoveMod(info) => !info.orphans.is_empty(),
            Confirm::Install(plan) => !plan.blocked() && plan.offer.is_some(),
            // Odinstaluj: „Zrób z tego swoją grę” instead (note 19).
            Confirm::RemoveInstance { ready, .. } => *ready,
            Confirm::UpdateModpack { stay, .. } => stay.is_some(),
            _ => false,
        }
    }

    /// Whether the question offers only „Anuluj” (a blocked plan).
    pub fn only_cancel(confirm: &Confirm) -> bool {
        matches!(confirm, Confirm::Install(plan) if plan.blocked())
            || matches!(confirm, Confirm::Import(info) if info.refused.is_some())
    }

    /// „Tak” on a question this module asked.
    pub fn confirmed(&mut self, confirm: &Confirm) {
        let instance = self.instance.clone();
        let act = match confirm.clone() {
            Confirm::LoaderPick {
                instance,
                minecraft,
                loader,
                version,
                ..
            } => Act::SetLoader {
                instance,
                minecraft,
                loader,
                version,
            },
            Confirm::RemoveMod(info) => Act::RemoveMod {
                instance,
                id: info.id,
                with_orphans: false,
            },
            Confirm::Install(plan) => {
                if !plan.blocked() {
                    self.start_busy(Act::InstallMod {
                        instance,
                        token: plan.token,
                        with_offer: false,
                    });
                }
                return;
            }
            Confirm::InstallPack(pack) => {
                self.pending_pack = Some(pack.id.clone());
                self.busy_pack = Some(pack.id.clone());
                self.start_busy(Act::NewPackInstance {
                    pack: Box::new(pack),
                });
                return;
            }
            Confirm::RemoveInstance {
                id,
                keep_worlds,
                keep_servers,
                ..
            } => Act::RemoveInstance {
                id,
                keep_worlds,
                keep_servers,
            },
            Confirm::NewPackWithWorld { kept, .. } => Act::NewPackWithWorld { kept },
            Confirm::Duplicate { id, worlds, .. } => Act::Duplicate {
                instance: id,
                worlds,
            },
            Confirm::InstallModpack {
                project, version, ..
            } => {
                self.start_busy(Act::NewModpack {
                    project,
                    version: version.id,
                });
                return;
            }
            Confirm::Import(info) => {
                if info.refused.is_none() {
                    self.start_busy(Act::Import { path: info.path });
                }
                return;
            }
            Confirm::UpdateModpack {
                instance,
                version,
                moves,
                ..
            } => {
                self.start_busy(Act::UpdateModpack {
                    instance,
                    version: version.id,
                    moves: moves.is_some(),
                });
                return;
            }
            Confirm::Export { id, worlds, .. } => Act::Export {
                instance: id,
                worlds,
            },
            Confirm::RemoveServer { id, .. } => Act::RemoveServer { instance, id },
            Confirm::DeleteWorld { id, .. } => Act::DeleteWorld {
                instance,
                id,
                keep: false,
            },
            Confirm::DeleteBackup { path, .. } => Act::DeleteBackup { instance, path },
            Confirm::DeleteShot { name } => Act::DeleteShot {
                instance: self.shots_game.clone(),
                name,
            },
            Confirm::OlderTarget { target, moving, .. } => {
                let Some(world) = self.sending.clone() else {
                    return;
                };
                Act::SendWorld {
                    instance,
                    id: world.id,
                    target,
                    moving,
                }
            }
            Confirm::WorldThere { target, moving, .. } => {
                let Some(world) = self.sending.clone() else {
                    return;
                };
                Act::SendWorld {
                    instance,
                    id: world.id,
                    target,
                    moving,
                }
            }
            Confirm::UpgradeTarget { target, .. } => {
                let Some(world) = self.sending.clone() else {
                    return;
                };
                Act::SendWorld {
                    instance,
                    id: world.id,
                    target,
                    moving: true,
                }
            }
        };
        self.act(act);
    }

    /// An answer from the services. `page` is the page on screen (`None`: not a shell page).
    pub fn on_event(&mut self, event: Event, page: Option<Page>, back: FocusId) -> Effect {
        let was_loading = page.is_some_and(|p| self.loading(p));
        let effect = match event {
            // The pre-flight's message takes these (the app state), never a shell page.
            Event::ModFixes { .. } => Effect::Nothing,
            Event::Mods { kind, result } => {
                // A list of the kind shown before a switch is not this one.
                // Nor is one asked before a ready pack's preview opened (it lists the pack itself).
                if kind != self.mods_kind || self.previewing() {
                    return Effect::Nothing;
                }
                self.mods = load(result);
                self.ask_icons();
                Effect::Nothing
            }
            Event::Hits {
                kind,
                query,
                offset,
                result,
            } => {
                if kind != self.mods_kind || query != self.query {
                    return Effect::Nothing;
                }
                if offset > 0 {
                    // The next page: added under the others; the focus stays where it is.
                    self.hits_more = false;
                    match (result, &mut self.hits) {
                        (Ok(page), Load::Ready(list)) if offset as usize == list.len() => {
                            self.hits_total = page.total;
                            list.extend(page.hits);
                            self.ask_icons();
                            return Effect::Nothing;
                        }
                        (Err(why), _) => return Effect::Say(ToastKind::Error, why),
                        _ => return Effect::Nothing,
                    }
                }
                match result {
                    Ok(page) => {
                        self.hits_total = page.total;
                        self.hits = Load::Ready(page.hits);
                        self.ask_icons();
                    }
                    Err(why) => self.hits = Load::Failed(why),
                }
                Effect::Nothing
            }
            Event::Snapshot(kept) => {
                self.snapshot = kept;
                return Effect::Nothing;
            }
            Event::Updates(r) => {
                // No update check is no reason to say anything: the list stands as it is.
                self.updates = r.unwrap_or_default();
                return Effect::Nothing;
            }
            Event::Plan(r) => {
                return match r {
                    Ok(plan) if page == Some(Page::Mods) => Effect::Ask(Confirm::Install(plan)),
                    Ok(_) => Effect::Nothing,
                    Err(why) => Effect::Say(ToastKind::Error, why),
                };
            }
            Event::RemovePlan(r) => {
                return match r {
                    Ok(info) if page == Some(Page::Mods) => Effect::Ask(Confirm::RemoveMod(info)),
                    Ok(_) => Effect::Nothing,
                    Err(why) => Effect::Say(ToastKind::Error, why),
                };
            }
            // Progress comes before its answer (one channel, in order): it always shows.
            Event::Progress(p) => {
                self.mods_busy = Some(p);
                return Effect::Nothing;
            }
            Event::Icon { url, icon } => {
                if self.icons.contains_key(&url) {
                    let state = icon.map_or(IconState::Missing, IconState::Ready);
                    self.icons.insert(url, state);
                }
                return Effect::Nothing;
            }
            Event::VersionChosen {
                instance,
                loader,
                result,
            } => {
                return match result {
                    Ok((version, fabric)) => {
                        self.loader = None;
                        // Without a loader version the game is vanilla; Ornithe's (before 1.14) counts as Fabric's.
                        let loader = match (&fabric, loader) {
                            (None, _) => Loader::Vanilla,
                            (Some(_), Loader::Quilt) => Loader::Quilt,
                            (Some(_), Loader::NeoForge) => Loader::NeoForge,
                            (Some(_), Loader::LegacyFabric) => Loader::LegacyFabric,
                            (Some(_), Loader::Babric) => Loader::Babric,
                            (Some(_), Loader::Forge) => Loader::Forge,
                            (Some(_), _) => Loader::Fabric,
                        };
                        // Shown at once on the page of that instance (the save follows).
                        if instance == self.instance
                            && let Load::Ready(info) = &mut self.versions
                        {
                            info.current = (version.clone(), loader);
                        }
                        Effect::SaveVersion {
                            instance,
                            version,
                            fabric,
                            loader,
                        }
                    }
                    Err(why) => Effect::Say(ToastKind::Error, why),
                };
            }
            Event::Servers { instance, result } => {
                let mut list = load(result.map(ordered));
                // Each address is pinged once, off the UI thread, a few at a time (every game's list shares one
                // queue); an answer of the last minute is shown again instead.
                if let Load::Ready(servers) = &mut list {
                    self.queue_pings(servers);
                }
                if instance == self.instance {
                    self.servers = list.clone();
                }
                self.game_servers.insert(instance, list);
                self.pump_pings();
                Effect::Nothing
            }
            Event::Ping { address, answer } => {
                self.pings_out = self.pings_out.saturating_sub(1);
                self.pings_flying.remove(&address);
                self.ping_cache
                    .insert(address.clone(), (std::time::Instant::now(), answer));
                let lists =
                    std::iter::once(&mut self.servers).chain(self.game_servers.values_mut());
                for list in lists {
                    if let Load::Ready(list) = list {
                        for s in list
                            .iter_mut()
                            .filter(|s| s.address == address && s.pinging)
                        {
                            s.pinging = false;
                            s.ping_ms = answer.map(|a| a.0);
                            s.players = answer.and_then(|a| a.1);
                        }
                    }
                }
                self.pump_pings();
                // A late answer never moves the focus.
                return Effect::Nothing;
            }
            Event::ModFiles(r) => {
                self.mod_files = load(r);
                Effect::Nothing
            }
            Event::Backups(r) => {
                self.backups = load(r);
                Effect::Nothing
            }
            Event::Shots(r) => {
                // The thumbnails of the newest (a folder of thousands is listed, its oldest without a picture).
                let names: Vec<String> = (r.iter().flatten())
                    .take(SHOT_THUMBS)
                    .map(|s| s.name.clone())
                    .filter(|n| !self.shot_pics.contains_key(&(n.clone(), false)))
                    .collect();
                for name in names {
                    self.shot_pics.insert((name.clone(), false), None);
                    let instance = self.shots_game.clone();
                    self.ask(Request::ShotPicture {
                        instance,
                        name,
                        big: false,
                    });
                }
                self.shots = load(r);
                Effect::Nothing
            }
            Event::ShotPicture {
                instance,
                name,
                big,
                picture,
            } => {
                // One of a game left meanwhile is dropped; one big picture is kept at a time (a few MB each).
                if instance == self.shots_game {
                    if big {
                        self.shot_pics.retain(|(_, b), _| !b);
                    }
                    self.shot_pics.insert((name, big), picture);
                }
                return Effect::Nothing;
            }
            Event::ModFilePicked(None) => Effect::Nothing,
            Event::ModFilePicked(Some(path)) => {
                let instance = self.instance.clone();
                self.act(Act::AddModFile { instance, path });
                Effect::Nothing
            }
            Event::SkinFiles(r) => {
                self.skin_files = load(r);
                Effect::Nothing
            }
            Event::SkinLoaded(r) => {
                return match r {
                    Ok(skin) => {
                        // Shown first on Skórka, previewed with its own model.
                        let model = skin.model;
                        if let Load::Ready(info) = &mut self.skins {
                            info.skins.retain(|s| s.source != SkinSource::File);
                            info.skins.insert(0, skin);
                        }
                        self.skin_pick = Some(0);
                        self.skin_model = Some(model);
                        Effect::Leave(Page::SkinFiles, Str::LibSkinLoaded)
                    }
                    Err(why) => Effect::Say(ToastKind::Error, why),
                };
            }
            Event::Worlds { instance, result } => {
                let list = load(result);
                if instance == self.instance {
                    self.worlds = list.clone();
                }
                self.game_worlds.insert(instance, list);
                Effect::Nothing
            }
            Event::PlayerWorlds {
                instance,
                uuid,
                result,
            } => {
                if let Some((i, u, list)) = &mut self.player_worlds
                    && *i == instance
                    && *u == uuid
                {
                    *list = load(result);
                }
                Effect::Nothing
            }
            Event::Instances(r) => {
                self.instances_all = load(r);
                self.show_instances();
                // Moje gry on screen says once that a retired pack's game was kept (packs v2):
                // the notes go from disk now and stay in this list until it is read again.
                // A pack's version move is said in full on Światy (each game's line above its worlds and the kept
                // copies), the same way.
                if matches!(page, Some(Page::Instances | Page::Worlds))
                    && (self.instance_list().iter())
                        .any(|i| i.retired_note || i.moved_note.is_some())
                {
                    self.act(Act::ForgetRetiredNotes);
                }
                // A pack's new instance is chosen as soon as it is listed; an instance that went
                // (removed) leaves the default chosen. The page on screen shows the chosen one.
                let pending = (self.pending_pack.as_deref())
                    .and_then(|p| self.pack_instance(p))
                    .map(|i| i.id.clone());
                let gone =
                    self.instances.ready().is_some() && self.instance_of(&self.instance).is_none();
                // The pack just installed is the player's act (the current one, saved); the fallback is not.
                self.made_current = pending.clone().or(self.made_current.take());
                let pick = pending.or_else(|| gone.then(|| self.fallback_instance("")));
                if let Some(id) = pick {
                    self.pending_pack = None;
                    self.choose(&id, page.filter(|p| p.per_instance()));
                }
                // Serwery or Światy on screen: a game listed now is read too, a game gone is forgotten.
                if let Some(listed) = self.instances.ready() {
                    let ids: std::collections::HashSet<&str> =
                        listed.iter().map(|i| i.id.as_str()).collect();
                    self.game_servers.retain(|id, _| ids.contains(id.as_str()));
                    self.game_worlds.retain(|id, _| ids.contains(id.as_str()));
                }
                if let Some(p @ (Page::Servers | Page::Worlds)) = page {
                    self.ask_overview(p, true);
                }
                if page == Some(Page::WorldTarget) {
                    self.ask_target_lists();
                }
                // A game whose pack is on a newer Minecraft version moves now, not only at its Play.
                self.start_moves();
                // A favourite no longer listed (removed, also by a removal that failed half-way)
                // goes from `launcher.toml` too, without a word.
                if self.favourite.as_ref().is_some_and(|f| {
                    self.instances.ready().is_some() && self.instance_of(f).is_none()
                }) {
                    self.favourite = None;
                    return Effect::FavouriteGone;
                }
                Effect::Nothing
            }
            Event::KeptWorlds(list) => {
                self.kept_worlds = list;
                Effect::Nothing
            }
            Event::KeptServers(n) => {
                self.kept_servers = n;
                Effect::Nothing
            }
            // A kept world's new pack: the chosen game, its Światy shown.
            Event::Made(id) => {
                self.choose(&id, None);
                self.made_current = Some(id.clone());
                self.ask(Request::Instances);
                self.ask(Request::Worlds {
                    instance: id.clone(),
                });
                Effect::Nothing
            }
            // The change went into the player's copy of a ready pack: the copy is the chosen
            // game (and so the current one, note 14) on the page the player is on.
            Event::Copied { from, to } => {
                // The copy of the set game takes its place as the favourite; a copy of another game (a row's action on
                // it) does not.
                if self.target == from || self.favourite.as_deref() == Some(from.as_str()) {
                    self.made_current = Some(to.clone());
                }
                self.choose(&to, None);
                self.ask(Request::Instances);
                self.refresh_mods();
                self.ask(Request::Snapshot { instance: to });
                Effect::Nothing
            }
            Event::OwnInstance(id) => {
                // The new game is the chosen one; its Mody opens on Przeglądaj, mods, the most
                // popular first, with our mods at the top.
                self.choose(&id, None);
                self.made_current = Some(id.clone());
                self.mods_tab = ModsTab::Browse;
                self.mods_kind = ContentKind::Mod;
                self.query.clear();
                self.search = TextEdit::line(SEARCH_MAX);
                Effect::Nothing
            }
            Event::Versions(r) => {
                self.versions = load(r);
                Effect::Nothing
            }
            // A mod just installed needs another loader version: the pre-flight's message, with the change.
            Event::LoaderCheck { instance, findings } => {
                return if findings.is_empty() {
                    Effect::Nothing
                } else {
                    Effect::LoaderNeeded { instance, findings }
                };
            }
            Event::LoaderVersions(r) => {
                // Only the game shown (a list of another that comes late is dropped).
                if r.as_ref().map_or(true, |l| l.instance == self.instance) {
                    self.loader_list = load(r);
                }
                Effect::Nothing
            }
            Event::Packs(r) => {
                self.packs = load(r);
                self.start_moves();
                Effect::Nothing
            }
            Event::Skins(r) => {
                // A file loaded for a look stays on the list when the list is read again.
                let loaded = (self.skins.ready().into_iter())
                    .flat_map(|i| i.skins.iter())
                    .find(|s| s.source == SkinSource::File)
                    .cloned();
                self.skins = load(r);
                if let (Some(skin), Load::Ready(info)) = (loaded, &mut self.skins)
                    && self.skin_pick.is_some()
                {
                    info.skins.insert(0, skin);
                }
                Effect::Nothing
            }
            Event::PackHits {
                source,
                query,
                minecraft,
                all,
                offset,
                result,
            } => {
                if source != self.pack_source
                    || query != self.pack_query
                    || minecraft != self.pack_mc
                    || all != self.pack_all
                {
                    return Effect::Nothing;
                }
                if offset > 0 {
                    // The next page: added under the others; the focus stays where it is.
                    self.pack_more = false;
                    return match (result, &mut self.pack_hits) {
                        (Ok(page), Load::Ready(list)) if offset as usize == list.len() => {
                            self.pack_total = page.total;
                            list.extend(page.hits);
                            self.ask_icons();
                            Effect::Nothing
                        }
                        (Err(why), _) => Effect::Say(ToastKind::Error, why),
                        _ => Effect::Nothing,
                    };
                }
                self.pack_total = result.as_ref().map_or(0, |h| h.total);
                self.pack_hits = load(result.map(|h| h.hits));
                self.ask_icons();
                Effect::Nothing
            }
            Event::PackPage(r) => {
                self.pack_page = load(r);
                if let Some(url) = self.pack_page.ready().and_then(|p| p.picture.clone())
                    && !self.pictures.contains_key(&url)
                {
                    self.pictures.insert(url.clone(), None);
                    self.ask(Request::Picture { url });
                }
                Effect::Nothing
            }
            Event::Picture { url, picture } => {
                self.pictures.insert(url, picture);
                return Effect::Nothing;
            }
            Event::Found { list, curseforge } => {
                self.found = Load::Ready(list);
                self.curseforge = curseforge;
                Effect::Nothing
            }
            Event::Detected(r) => {
                return match r {
                    Ok(info) => Effect::Ask(Confirm::Import(info)),
                    Err(why) => Effect::Say(ToastKind::Error, why),
                };
            }
            Event::PackContents {
                project,
                version,
                result,
            } => {
                // Only the version still shown (a late answer for another one is not its list).
                let shown = (self.modrinth_preview.as_ref())
                    .is_some_and(|m| m.project == project && m.version.id == version);
                if shown {
                    self.preview_items = load(result);
                    self.fill_preview();
                }
                return Effect::Nothing;
            }
            Event::ModrinthIcon { instance, icon } => {
                if instance == self.instance {
                    self.logo_modrinth = icon;
                }
                return Effect::Nothing;
            }
            Event::PackUpdates(list) => {
                self.pack_updates_asking = false;
                self.pack_updates = list;
                return Effect::Nothing;
            }
            Event::PickFailed(why) => return Effect::Say(ToastKind::Error, why),
            Event::LogoPicked(path) => {
                if let Some(path) = path {
                    let instance = self.instance.clone();
                    self.act(Act::SetIcon {
                        instance,
                        icon: IconPick::File(path),
                    });
                }
                return Effect::Nothing;
            }
            Event::Picked(path) => {
                if let Some(path) = path {
                    self.ask(Request::Detect { path });
                }
                return Effect::Nothing;
            }
            Event::Answer(act, outcome) => return self.answered(act, outcome),
        };
        match page {
            Some(p) if was_loading && !self.loading(p) => Effect::Focus(self.first_item(p, back)),
            _ => effect,
        }
    }

    /// Asks for the icons of the hits that have none yet.
    fn ask_icons(&mut self) {
        if self.icons.len() > ICONS_KEPT {
            self.icons.retain(|_, s| *s == IconState::Asked);
        }
        let hits = (self.hits.ready().into_iter().flatten()).filter_map(|h| h.icon.clone());
        let installed = (self.mods.ready().into_iter().flatten()).filter_map(|m| m.icon.clone());
        let packs = (self.pack_hits.ready().into_iter().flatten()).filter_map(|h| h.icon.clone());
        let urls: Vec<String> = hits
            .chain(installed)
            .chain(packs)
            .filter(|u| !self.icons.contains_key(u))
            .collect();
        for url in urls {
            if self.icons.contains_key(&url) {
                continue;
            }
            self.icons.insert(url.clone(), IconState::Asked);
            self.ask(Request::Icon { url });
        }
    }

    /// Sends the queued pings while fewer than [`MAX_PINGS`] are out.
    fn pump_pings(&mut self) {
        while self.pings_out < MAX_PINGS && !self.ping_queue.is_empty() {
            let address = self.ping_queue.remove(0);
            self.pings_out += 1;
            self.pings_flying.insert(address.clone());
            self.ask(Request::Ping { address });
        }
    }

    /// A list just read: an answer of the last [`PING_FRESH`] is shown again, every other address waits for its
    /// ping (once, whichever games list it, and not while its ping is out).
    fn queue_pings(&mut self, servers: &mut [Server]) {
        let now = std::time::Instant::now();
        for s in servers.iter_mut().filter(|s| s.pinging) {
            match self.ping_cache.get(&s.address) {
                Some((at, answer)) if now.duration_since(*at) < PING_FRESH => {
                    s.pinging = false;
                    s.ping_ms = answer.map(|a| a.0);
                    s.players = answer.and_then(|a| a.1);
                }
                _ if self.ping_queue.contains(&s.address)
                    || self.pings_flying.contains(&s.address) => {}
                _ => self.ping_queue.push(s.address.clone()),
            }
        }
    }

    /// What a change of the content changed: both lists (the hits say what is installed) and
    /// the updates, read again; the hits only while they are shown on the page's first page.
    fn refresh_mods(&mut self) {
        let instance = self.instance.clone();
        self.ask(Request::Mods {
            instance: instance.clone(),
            kind: self.mods_kind,
        });
        self.ask(Request::Updates {
            instance: instance.clone(),
        });
        if self.hits.ready().is_some() {
            self.hits_more = false;
            self.ask(Request::Search {
                instance,
                kind: self.mods_kind,
                query: self.query.clone(),
                offset: 0,
            });
        }
    }

    /// How an action ended: said in a toast; what it changed is asked for again.
    fn answered(&mut self, act: Act, outcome: Outcome) -> Effect {
        // A pack's install is over, however it ended: no card says how far any more.
        if matches!(act, Act::SyncPack { .. } | Act::NewPackInstance { .. }) {
            self.busy_pack = None;
        }
        // A new game, an import or a pack's update is over, however it ended.
        if matches!(
            act,
            Act::NewModpack { .. } | Act::Import { .. } | Act::UpdateModpack { .. }
        ) {
            self.mods_busy = None;
        }
        if let (Act::Export { .. }, Outcome::Saved(path)) = (&act, &outcome) {
            return Effect::ToastFill(
                ToastKind::Info,
                Str::LibExported,
                vec![path.display().to_string()],
            );
        }
        // A move by itself is over: quietly either way (a failure leaves the game as it was; Play tries again). A
        // game that moved is read again (its new version, its note), and the next pending one starts.
        if let Act::MovePack { instance } = &act {
            self.moving = None;
            self.busy_pack = None;
            self.mods_busy = None;
            let moved = outcome == Outcome::Done
                && (self.instance_of(instance)).is_some_and(|i| self.game_version(i).pending);
            if let Outcome::Failed(why) = &outcome {
                eprintln!("library: {instance} not moved to its pack's version now: {why}");
            }
            if moved {
                self.ask(Request::Instances);
            } else {
                self.start_moves();
            }
            return Effect::PackMoved { moved };
        }
        // Brought up to date before Play (or not: no network): the Play goes on either way.
        if let Act::SyncPack { instance, .. } = act {
            self.mods_busy = None;
            let failed = match outcome {
                Outcome::Failed(why) => Some(why),
                _ => None,
            };
            return Effect::PackSynced { instance, failed };
        }
        // Not the player's action: nothing to say. Refused (a game runs) or failed, it is asked
        // again when Serwery opens or the launcher starts next.
        if let Act::SeedServer { instance } = &act {
            if outcome == Outcome::Done {
                self.server_seeded.insert(instance.clone());
                if self.servers_asked
                    && (*instance == self.instance || self.game_servers.contains_key(instance))
                {
                    let instance = instance.clone();
                    self.ask(Request::Servers { instance });
                }
            }
            return Effect::Nothing;
        }
        match outcome {
            Outcome::Failed(why) => {
                if matches!(
                    act,
                    Act::InstallMod { .. }
                        | Act::UpdateMods { .. }
                        | Act::SyncPack { .. }
                        | Act::NewPackInstance { .. }
                ) {
                    self.mods_busy = None;
                    self.refresh_mods();
                }
                // What failed may have changed under us (the game rewrote its list): read it again.
                match act {
                    Act::EditServer { .. } | Act::RemoveServer { .. } | Act::AddServer { .. } => {
                        self.ask(Request::Servers {
                            instance: self.instance.clone(),
                        })
                    }
                    // A pack's instance made before its install failed is there: listed.
                    Act::NewPackInstance { .. } | Act::RemoveInstance { .. } => {
                        self.pending_pack = None;
                        self.ask(Request::Instances);
                    }
                    Act::NewOwnInstance { .. } => self.new_game.creating = false,
                    Act::SetPad { .. }
                    | Act::SetSplit { .. }
                    | Act::SetIcon { .. }
                    | Act::SetPadSupport { .. }
                    | Act::SetLanSupport { .. } => self.ask(Request::Instances),
                    Act::DeleteWorld { .. } | Act::RenameWorld { .. } => {
                        self.ask(Request::Worlds {
                            instance: self.instance.clone(),
                        })
                    }
                    _ => {}
                }
                return Effect::Say(ToastKind::Error, why);
            }
            Outcome::Saved(path) => {
                // A copy made on „Kopie świata”: its list gets it.
                self.ask_backups();
                return Effect::Saved(path);
            }
            // Files the player downloads himself: „Pobierz ręcznie” lists them, its last row runs the same install
            // again (nothing was made yet).
            Outcome::NeedFiles(files) => {
                self.mods_busy = None;
                self.manual_files = files;
                self.manual_act = Some(act);
                return Effect::Open(Page::ManualFiles);
            }
            Outcome::Note(text) => {
                self.mods_busy = None;
                self.refresh_mods();
                if matches!(act, Act::NewPackInstance { .. }) {
                    self.ask(Request::Instances);
                }
                // A new game whose note says another controller mod was turned off: listed, and Home's Play
                // worked out again as for any new game.
                if matches!(act, Act::NewModpack { .. } | Act::Import { .. }) {
                    self.ask(Request::Instances);
                    return Effect::InstancesSaid(text);
                }
                if let Act::UpdateModpack {
                    instance, moves, ..
                } = &act
                {
                    self.manual_act = None;
                    self.pack_updates.retain(|u| u.instance != *instance);
                    // The game is on another Minecraft now: its card and Graj's tile read it again.
                    if *moves {
                        self.ask(Request::Instances);
                        return Effect::InstancesSaid(text);
                    }
                }
                // The content came back with the versions it ran on (after a pack's move to a newer Minecraft).
                if matches!(
                    act,
                    Act::RestoreSnapshot { .. }
                        | Act::FixMods {
                            fix: ModFix::Restore,
                            ..
                        }
                ) {
                    self.ask(Request::Instances);
                    self.ask(Request::Updates {
                        instance: self.instance.clone(),
                    });
                    // The older pack is back, and its update is on offer again: the card's mark with it.
                    self.ask_pack_updates();
                    return Effect::InstancesSaid(text);
                }
                return Effect::Say(ToastKind::Info, text);
            }
            Outcome::Done => {}
        }
        let instance = self.instance.clone();
        match act {
            Act::ToggleMod { .. } => {
                self.ask(Request::Mods {
                    instance,
                    kind: self.mods_kind,
                });
                Effect::Nothing
            }
            // The focus goes with the pack to its new row, on the same button (the switched-on packs are listed first,
            // in the game's order).
            Act::OrderPack { id, up, .. } => {
                let at = (self.mods.ready()).and_then(|m| m.iter().position(|m| m.id == id));
                self.ask(Request::Mods {
                    instance,
                    kind: self.mods_kind,
                });
                match at {
                    Some(i) if up && i > 0 => Effect::Focus(ids::mod_up(i - 1)),
                    Some(i) if !up => Effect::Focus(ids::mod_down(i + 1)),
                    _ => Effect::Nothing,
                }
            }
            Act::RemoveMod { .. } => {
                self.refresh_mods();
                Effect::Toast(ToastKind::Info, Str::LibModRemoved)
            }
            Act::InstallMod { .. } => {
                self.mods_busy = None;
                self.refresh_mods();
                // A mod that needs a newer loader: offered at once (`Event::LoaderCheck`).
                self.ask(Request::LoaderCheck { instance });
                Effect::Toast(ToastKind::Info, Str::LibModInstalled)
            }
            // Answered at the top (`Effect::PackSynced`, `Effect::PackMoved`).
            Act::SyncPack { .. } | Act::MovePack { .. } => Effect::Nothing,
            Act::NewPackInstance { .. } => {
                self.mods_busy = None;
                self.ask(Request::Instances);
                Effect::InstancesChanged(Str::LibPackInstalled)
            }
            Act::OwnCopy { .. } => {
                self.refresh_mods();
                Effect::Toast(ToastKind::Info, Str::LibMadeOwn)
            }
            Act::Duplicate { .. } => {
                self.ask(Request::Instances);
                Effect::Toast(ToastKind::Info, Str::LibDuplicated)
            }
            Act::NewOwnInstance { .. } => {
                self.new_game = NewGameForm::default();
                self.ask(Request::Instances);
                Effect::NewGameMade
            }
            Act::ForgetRetiredNotes => Effect::Nothing,
            Act::SetIcon { .. } => {
                self.ask(Request::Instances);
                Effect::Leave(Page::Logo, Str::LibIconChanged)
            }
            Act::SetSplit { .. } | Act::SetPadSupport { .. } | Act::SetLanSupport { .. } => {
                self.ask(Request::Instances);
                Effect::Nothing
            }
            Act::SetPad { on, .. } => {
                self.ask(Request::Instances);
                Effect::Toast(
                    ToastKind::Info,
                    if on { Str::LibPadOn } else { Str::LibPadOff },
                )
            }
            Act::MakeOwn { .. } => {
                self.ask(Request::Instances);
                Effect::InstancesChanged(Str::LibMadeOwn)
            }
            Act::RestoreKeptWorld { .. } => {
                self.ask(Request::Worlds { instance });
                Effect::Toast(ToastKind::Info, Str::LibKeptRestored)
            }
            Act::NewPackWithWorld { .. } => {
                self.ask(Request::Instances);
                self.ask(Request::Worlds { instance });
                Effect::InstancesChanged(Str::LibKeptNewPackMade)
            }
            Act::ForgetKeptWorld { .. } => {
                self.ask(Request::KeptWorlds);
                Effect::Toast(ToastKind::Info, Str::LibKeptForgotten)
            }
            Act::RestoreKeptServers { .. } => {
                self.ask(Request::Servers { instance });
                Effect::Toast(ToastKind::Info, Str::LibKeptServersAdded)
            }
            Act::RemoveInstance { id, .. } => {
                if self.favourite.as_deref() == Some(id.as_str()) {
                    self.favourite = None;
                }
                self.game_height.remove(&id);
                if self.instance == id {
                    self.instance = self.fallback_instance(&id);
                }
                self.ask(Request::Instances);
                Effect::InstancesChanged(Str::LibInstanceRemoved)
            }
            Act::UpdateMods { .. } => {
                self.mods_busy = None;
                self.refresh_mods();
                Effect::Toast(ToastKind::Info, Str::LibModsUpdated)
            }
            Act::RestoreMod { .. } => {
                self.refresh_mods();
                Effect::Toast(ToastKind::Info, Str::LibModRestored)
            }
            Act::RestoreSnapshot { .. } => {
                self.refresh_mods();
                self.ask(Request::Updates {
                    instance: self.instance.clone(),
                });
                Effect::Toast(ToastKind::Info, Str::LibSnapshotRestored)
            }
            Act::FixMods { .. } => {
                self.refresh_mods();
                Effect::Nothing
            }
            Act::RemoveServer { .. } => {
                self.ask(Request::Servers { instance });
                Effect::Toast(ToastKind::Info, Str::LibServerRemoved)
            }
            Act::SeedServer { .. } => Effect::Nothing,
            Act::AddServer { .. } if self.sending_external() => {
                // A linking method's server went to the chosen game's list.
                self.sending_server = None;
                Effect::Leave(Page::WorldTarget, Str::LibServerCopied)
            }
            Act::AddServer { .. } | Act::EditServer { .. } => {
                // Done here: back to the list, which is read again as the page shows.
                self.ask(Request::Servers { instance });
                Effect::Leave(Page::ServerForm, Str::LibServerSaved)
            }
            Act::DeleteWorld { keep, .. } => {
                self.ask(Request::Worlds { instance });
                if keep {
                    self.ask(Request::KeptWorlds);
                }
                Effect::Toast(
                    ToastKind::Info,
                    if keep {
                        Str::LibWorldKeptDeleted
                    } else {
                        Str::LibWorldDeleted
                    },
                )
            }
            Act::RenameWorld { .. } => {
                // Done here: back to Światy, which reads the list again.
                self.ask(Request::Worlds { instance });
                Effect::Leave(Page::ServerForm, Str::LibWorldRenamed)
            }
            Act::SendServer { moving, .. } => {
                // Done here: back to Serwery, which reads every game's list again as it shows.
                self.sending_server = None;
                let said = if moving {
                    Str::LibServerMoved
                } else {
                    Str::LibServerCopied
                };
                Effect::Leave(Page::WorldTarget, said)
            }
            Act::SendWorld { moving, .. } => {
                // Done here: back to the worlds, which are read again as the page opens (and the
                // instances: their counts).
                self.sending = None;
                self.ask(Request::Instances);
                let said = if moving {
                    Str::LibWorldMoved
                } else {
                    Str::LibWorldCopied
                };
                Effect::Leave(Page::WorldTarget, said)
            }
            // Answered as `Event::VersionChosen`.
            Act::SetVersion { .. } => Effect::Nothing,
            Act::SetLoader {
                instance,
                minecraft,
                loader,
                version,
            } => {
                // Shown at once (the save follows): the new one is the game's.
                if let Load::Ready(l) = &mut self.loader_list
                    && l.instance == instance
                {
                    l.current = version.clone();
                    for r in &mut l.rows {
                        r.current = r.version == version;
                    }
                }
                Effect::SaveVersion {
                    instance,
                    version: minecraft,
                    fabric: Some(version),
                    loader,
                }
            }
            Act::ApplySkin { skin, model } => {
                self.skin_pick = None;
                self.skin_model = None;
                self.ask(Request::Skins);
                match skins::encode(skin.texture_for(model)) {
                    Ok(png) => Effect::UploadSkin {
                        png,
                        slim: model == SkinModel::Slim,
                    },
                    Err(_) => Effect::Toast(ToastKind::Info, Str::LibSkinApplied),
                }
            }
            Act::NewModpack { .. } => {
                self.manual_act = None;
                self.ask(Request::Instances);
                Effect::InstancesChanged(Str::LibModpackInstalled)
            }
            Act::Import { .. } => {
                self.ask(Request::Instances);
                Effect::InstancesChanged(Str::LibImported)
            }
            Act::UpdateModpack { instance, .. } => {
                self.manual_act = None;
                self.pack_updates.retain(|u| u.instance != instance);
                self.refresh_mods();
                Effect::Toast(ToastKind::Info, Str::LibModpackUpdated)
            }
            // Answered above (`Outcome::Saved`).
            Act::Export { .. } => Effect::Nothing,
            // The file manager (the browser) opens: nothing to say.
            Act::OpenWorld { .. } | Act::OpenLink { .. } => Effect::Nothing,
            Act::BackUpWorld { .. } => Effect::Toast(ToastKind::Info, Str::LibDone),
            Act::AddModFile { .. } => {
                self.refresh_mods();
                Effect::Leave(Page::ModFiles, Str::LibModFileAdded)
            }
            Act::DeleteShot { name, .. } => {
                self.shot_at = None;
                self.shot_pics.retain(|(n, _), _| *n != name);
                let instance = self.shots_game.clone();
                self.ask(Request::Shots { instance });
                Effect::Toast(ToastKind::Info, Str::LibShotDeleted)
            }
            Act::OpenShots { .. } | Act::OpenSkinFolder { .. } | Act::OpenGameFolder { .. } => {
                Effect::Nothing
            }
            Act::RestoreBackup { .. } => {
                self.ask(Request::Worlds { instance });
                Effect::Toast(ToastKind::Info, Str::LibBackupRestored)
            }
            Act::DeleteBackup { .. } => {
                self.ask_backups();
                Effect::Toast(ToastKind::Info, Str::LibBackupDeleted)
            }
        }
    }
}

fn load<T>(r: Result<T, String>) -> Load<T> {
    match r {
        Ok(t) => Load::Ready(t),
        Err(why) => Load::Failed(why),
    }
}

fn failed_text<T>(l: &Load<T>) -> Option<String> {
    match l {
        Load::Failed(why) => Some(why.clone()),
        _ => None,
    }
}

/// Compares two Minecraft version ids, or `None` when one of them cannot be placed.
///
/// Releases compare number by number (`1.9` < `1.21` < `1.21.4` < `26.3`: the year-based
/// numbers of 2026 are simply larger), and a release's own pre-versions come before it in
/// Mojang's order: `-snapshot-N` < `-pre-N` (`-preN`, ` Pre-Release N`) < `-rc-N` (`-rcN`) <
/// the release. The weekly snapshots of the old kind (`25w14a`) and unknown names give `None`:
/// where they stand among releases only Mojang's manifest says.
/// Whether a world last played on `world` may go into a game on `game` (note 20): the same or a
/// newer Minecraft where both are numbered versions; a snapshot, Alpha, Beta or any other id
/// only into exactly that id; a world with no version into none (review 8).
pub fn world_fits(game: &str, world: &str) -> bool {
    use std::cmp::Ordering::{Equal, Greater, Less};
    match compare_versions(game, world) {
        Some(Greater | Equal) => true,
        Some(Less) => false,
        None => !world.trim().is_empty() && game == world,
    }
}

pub fn compare_versions(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    Some(version_key(a)?.cmp(&version_key(b)?))
}

/// `(numbers, stage, n)`: stage 0 snapshot, 1 pre-release, 2 release candidate, 3 release.
pub(crate) fn version_key(id: &str) -> Option<(Vec<u32>, u8, u32)> {
    let id = id.trim();
    let (base, rest) = match id.find(['-', ' ']) {
        Some(at) => (&id[..at], id[at + 1..].to_ascii_lowercase()),
        None => (id, String::new()),
    };
    let mut numbers: Vec<u32> = base
        .split('.')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    if numbers.len() < 2 {
        return None;
    }
    // Trailing zeros say nothing: 1.21 is 1.21.0.
    while numbers.len() > 2 && numbers.last() == Some(&0) {
        numbers.pop();
    }
    if rest.is_empty() {
        return Some((numbers, 3, 0));
    }
    let rest = rest.replace(['-', ' '], "");
    let (stage, n) = [("snapshot", 0), ("prerelease", 1), ("pre", 1), ("rc", 2)]
        .into_iter()
        .find_map(|(word, stage)| Some((stage, rest.strip_prefix(word)?)))?;
    let n = if n.is_empty() { 0 } else { n.parse().ok()? };
    Some((numbers, stage, n))
}

/// Playergency's servers first, each group in the list's own order.
pub fn ordered(mut servers: Vec<Server>) -> Vec<Server> {
    servers.sort_by_key(|s| !s.pinned);
    servers
}

/// The front of a skin as a flat picture: 16 pixels wide (14 for the slim model) and 32 high,
/// row by row; `None` is transparent. Head with its hat layer, body, both arms and legs, from
/// the 64×64 layout.
pub fn front_view(tex: &SkinTexture, model: SkinModel) -> Vec<Vec<Option<u32>>> {
    let arm = match model {
        SkinModel::Classic => 4,
        SkinModel::Slim => 3,
    };
    let width = 8 + 2 * arm;
    let mut out = vec![vec![None; width]; 32];
    let mut blit = |sx: usize, sy: usize, w: usize, h: usize, dx: usize, dy: usize| {
        for y in 0..h {
            for x in 0..w {
                let p = tex.at(sx + x, sy + y);
                if p >> 24 != 0 {
                    out[dy + y][dx + x] = Some(p);
                }
            }
        }
    };
    // Head, then the hat layer over it.
    blit(8, 8, 8, 8, arm, 0);
    blit(40, 8, 8, 8, arm, 0);
    // Body.
    blit(20, 20, 8, 12, arm, 8);
    // The right arm (on the viewer's left) and the left arm.
    blit(44, 20, arm, 12, 0, 8);
    blit(36, 52, arm, 12, arm + 8, 8);
    // Legs.
    blit(4, 20, 4, 12, arm, 20);
    blit(20, 52, 4, 12, arm + 4, 20);
    out
}

/// `count` with its noun in the right Polish form (1 mod, 2 mody, 5 modów).
pub fn count(lang: Lang, n: u32, forms: [&str; 3], en: [&str; 2]) -> String {
    match lang {
        Lang::En => format!("{n}\u{a0}{}", if n == 1 { en[0] } else { en[1] }),
        Lang::Pl => {
            let form = if n == 1 {
                forms[0]
            } else if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) {
                forms[1]
            } else {
                forms[2]
            };
            format!("{n}\u{a0}{form}")
        }
    }
}

/// The sample services a showcase state needs beyond [`Services::fake`] (the shell asks them again
/// when it opens, so a list the state's messages carry alone would be answered over): `own-mods`
/// shows a game of the player's own („Moja paczka”, packs v2's „Od Playergency” rows).
pub fn showcase_services(name: &str) -> Option<Services> {
    // Skórka with a cape, and Profil: the demo's made-up skins (a throw-away folder for the shot), so the preview
    // and the card's figure have a model.
    if name.starts_with("lib-skins-cape") || name.starts_with("profile-") || name == "home-profile"
    {
        let dir = Box::leak(Box::new(tempfile::tempdir().ok()?));
        return Some(Services::demo(dir.path()));
    }
    // Szybka gra has „Labirynt” already: the copy picker's „Już tu jest”.
    if matches!(name, "lib-worlds-targets-there" | "confirm-world-there") {
        let worlds = fake::FakeWorlds::default();
        let labirynt = worlds.worlds("main").ok()?.get(3)?.id.clone();
        worlds.copy_to("main", &labirynt, "optymalizacja");
        return Some(Services {
            worlds: Arc::new(worlds),
            ..Services::fake()
        });
    }
    let list = match name {
        "own-mods" => own_sample(),
        "own-mods-old" => own_old_sample(),
        "lib-servers-old" => {
            let mut list = fake::instances();
            if let Some(g) = list.iter_mut().find(|g| g.id == "klasyka") {
                g.minecraft = "b1.7.3".into();
                g.loader = Loader::Vanilla;
            }
            list
        }
        // The set game (Graj's, „Moja gra” in the showcase) takes no server at start: no „Dołącz” anywhere, the line
        // on top says so.
        "lib-servers-nojoin" => {
            let mut list = fake::instances();
            if let Some(g) = list.iter_mut().find(|g| g.id == "main") {
                g.minecraft = "1.16.5".into();
                g.loader = Loader::Vanilla;
                g.pad = None;
            }
            list
        }
        "lib-servers-kept" => {
            return Some(Services {
                servers: Arc::new(fake::FakeServers::default().with_kept(2)),
                ..Services::fake()
            });
        }
        "lib-edit-full"
        | "lib-pack-update-mark"
        | "lib-pack-update-edit"
        | "lib-pack-update-move" => {
            let update = showcase_pack_update(name != "lib-edit-full");
            return Some(Services {
                games: Arc::new(addgame::FakeGames::default().with_updates(vec![update])),
                ..Services::fake()
            });
        }
        "lib-own-logo" => logo_sample(),
        "lib-pack-moved" | "lib-pack-moved-worlds" => moved_sample(),
        "lib-pack-pending" | "home-slider-pending" => pending_sample(),
        _ => return None,
    };
    Some(Services {
        instances: Arc::new(fake::FakeInstances::with(list)),
        ..Services::fake()
    })
}

/// The samples with „Moja gra” wearing a picture of the player's own (a gradient), „Przygoda z przyjaciółmi” the
/// icon of its Modrinth modpack (a checker here), „Szybka gra” a colour it chose, and „Klasyka 1.8”, „Zamek” and
/// „Wyspa” their default colours.
fn logo_sample() -> Vec<Instance> {
    let mut games = fake::instances();
    let side = ICON_SIDE as usize;
    let gradient: Vec<u8> = (0..side * side)
        .flat_map(|i| {
            let (x, y) = (i % side, i / side);
            [(x * 2) as u8, (y * 2) as u8, 200, 255]
        })
        .collect();
    let checker: Vec<u8> = (0..side * side)
        .flat_map(|i| {
            let (x, y) = (i % side / 16, i / side / 16);
            if (x + y) % 2 == 0 {
                [27, 217, 106, 255]
            } else {
                [12, 60, 40, 255]
            }
        })
        .collect();
    for g in &mut games {
        g.icon = match g.id.as_str() {
            "main" => PackIcon::Custom(IconPixels(Arc::new(gradient.clone()))),
            "przygoda" => PackIcon::Custom(IconPixels(Arc::new(checker.clone()))),
            "optymalizacja" => PackIcon::Colour("green"),
            _ => continue,
        };
    }
    // Two more games of his own wearing their default colours (indigo and teal by their ids), beside Klasyka's red.
    if let Some(base) = games.iter().find(|g| g.id == "klasyka").cloned() {
        for (id, pl, en) in [("zamek", "Zamek", "Castle"), ("wyspa", "Wyspa", "Island")] {
            let mut g = base.clone();
            g.id = id.into();
            g.name = Text::new(pl, en);
            games.push(g);
        }
    }
    games
}

/// The samples with Lekka's game just moved to 26.4 (`pgl_core::packmove`): its tile says what changed, once.
fn moved_sample() -> Vec<Instance> {
    let mut list = fake::instances();
    if let Some(g) = list.iter_mut().find(|g| g.id == "optymalizacja") {
        g.name = Text::new("Lekka", "Light");
        g.pack = Some("split".into());
        g.minecraft = "26.4".into();
        g.moved_note = Some(instances::moved_text(&pgl_core::packmove::Moved {
            pack: "split".into(),
            from: "26.3".into(),
            to: "26.4".into(),
            kept_game: Some(("optymalizacja-26-3".into(), "Lekka (26.3)".into())),
            dropped: ["AppleSkin", "FerriteCore", "Shulker Box Tooltip"]
                .map(String::from)
                .to_vec(),
            ..Default::default()
        }));
    }
    list
}

/// The samples with Płynne shadery's game still on 26.3: its card shows 26.4, „Najnowsza”, its
/// move pending.
/// The sample game's pack with a newer version; `moving`: for a newer Minecraft, with an update on its own beside.
fn showcase_pack_update(moving: bool) -> addgame::PackUpdate {
    let version = |number: &str, minecraft: &str| addgame::PackVersion {
        id: format!("v{number}"),
        number: number.into(),
        minecraft: vec![minecraft.into()],
        installable: true,
        loaders: vec!["fabric".into()],
        date: "2026-12-01".into(),
        beta: false,
    };
    addgame::PackUpdate {
        instance: "main".into(),
        version: version("2.0", if moving { "26.4" } else { "26.3" }),
        minecraft: moving.then(|| "26.4".to_string()),
        stay: moving.then(|| version("1.9", "26.3")),
    }
}

fn pending_sample() -> Vec<Instance> {
    let mut list = fake::instances();
    if let Some(g) = list.iter_mut().find(|g| g.id == "optymalizacja") {
        g.name = Text::new("Płynne shadery", "Smooth shaders");
        g.pack = Some("shadery-plynne".into());
        g.minecraft = "26.3".into();
    }
    list
}

/// The samples with the first game made the player's own and named „Moja paczka”.
fn own_sample() -> Vec<Instance> {
    let mut list = fake::instances();
    if let Some(main) = list.first_mut() {
        main.own = true;
        main.name = Text::new("Moja paczka", "My pack");
    }
    list
}

/// [`own_sample`] with „Moja paczka” on 1.8.9, a version whose module is not released in 1.0 (`pgl_core::modules`): it
/// runs vanilla, so Mody shows no „Od Playergency” rows.
fn own_old_sample() -> Vec<Instance> {
    let mut list = own_sample();
    if let Some(main) = list.first_mut() {
        main.minecraft = "1.8.9".into();
        main.loader = Loader::Vanilla;
        (main.pad, main.split) = (None, None);
    }
    list
}

/// NeoForge's Mody and Shadery over the real Modrinth (network; NeoForge's mod
/// browser in 1.0), for the shots of `examples/home.rs`: a scratch data folder with one NeoForge game at the
/// launcher's pinned NeoForge, the real services on it, every list served by them before the last step.
/// `real-neoforge-mods` (26.3, Przeglądaj), `real-neoforge-shaders` (26.3, Shadery's list), `real-neoforge-iris` (the
/// first shader pack's plan: Iris's NeoForge build offered), `real-neoforge-shaders-264` (26.4: Iris has no NeoForge
/// build there Shadery says so). `real-neoforge-new-game`: Nowa gra makes a NeoForge 26.3 game in an empty data folder
/// (the real services, no backend: nothing saved after it) and gives way to its Mody, whose list the shell asks of
/// Modrinth at once, before any Play. `real-atl-packs`: Dodaj grę → ATLauncher over the real ATLauncher, its rows'
/// pictures from ATLauncher's file host.
pub fn neoforge_showcase(name: &str) -> Option<(Services, Vec<crate::state::Msg>)> {
    use crate::state::{Msg, ids as app};
    if name == "real-neoforge-new-game" {
        return neoforge_new_game_showcase();
    }
    if name == "real-mods-loaded" {
        return mods_loaded_showcase();
    }
    if name == "real-atl-packs" {
        return atl_packs_showcase();
    }
    let (mc, kind, plan) = match name {
        "real-neoforge-mods" => ("26.3", ContentKind::Mod, false),
        "real-neoforge-shaders" => ("26.3", ContentKind::Shader, false),
        "real-neoforge-iris" => ("26.3", ContentKind::Shader, true),
        "real-neoforge-shaders-264" => ("26.4", ContentKind::Shader, false),
        _ => return None,
    };
    let dir = Box::leak(Box::new(tempfile::tempdir().ok()?));
    let layout = pgl_core::Layout::new(dir.path());
    let mut cfg = pgl_core::InstanceConfig::new("neoforge", mc);
    cfg.neoforge = Some(pgl_core::neoforge::pinned(mc)?.to_string());
    cfg.title = Some(format!("NeoForge {mc}"));
    pgl_core::instance::create(&layout, &cfg).ok()?;
    let services = Services::real(
        instances::GameDirs::core(layout),
        Arc::new(|| None),
        false,
        None,
    );
    let click = |id: FocusId| Msg::Pointer { id, click: true };
    let serve =
        |r: Request| -> Vec<Msg> { services.serve(r).into_iter().map(Msg::Library).collect() };
    let mut msgs = vec![click(app::home_tab(1))];
    let packs = serve(Request::Packs);
    let tile = Services::fake().packs.packs().map_or(0, |p| p.len());
    msgs.extend(packs);
    msgs.extend(serve(Request::Instances));
    msgs.push(click(ids::tile_edit(tile)));
    // Edytuj's Mody (0) or Shadery (1).
    msgs.push(click(
        app::MODAL_ITEM[usize::from(kind != ContentKind::Mod)],
    ));
    msgs.extend(serve(Request::Mods {
        instance: "neoforge".into(),
        kind,
    }));
    msgs.push(click(ids::tab(1)));
    msgs.extend(serve(Request::Search {
        instance: "neoforge".into(),
        kind,
        query: String::new(),
        offset: 0,
    }));
    if plan {
        msgs.push(click(ids::hit(0)));
    }
    Some((services, msgs))
}

/// [`neoforge_showcase`]'s `real-mods-loaded` (no network for its list): Mody of a Fabric 26.4 game after a game,
/// the marks of `loaded` on its rows. Its jars carry the metadata of three mods with raw new lines in
/// their description (once „not a Fabric mod”), Sodium's shape and a jar that is no mod; the log is that game's
/// real list.
fn mods_loaded_showcase() -> Option<(Services, Vec<crate::state::Msg>)> {
    use crate::state::{Msg, ids as app};
    let dir = Box::leak(Box::new(tempfile::tempdir().ok()?));
    let layout = mods_loaded_game(dir.path())?;
    let services = Services::real(
        instances::GameDirs::core(layout),
        Arc::new(|| None),
        false,
        None,
    );
    let click = |id: FocusId| Msg::Pointer { id, click: true };
    let serve =
        |r: Request| -> Vec<Msg> { services.serve(r).into_iter().map(Msg::Library).collect() };
    let mut msgs = vec![click(app::home_tab(1))];
    let tile = Services::fake().packs.packs().map_or(0, |p| p.len());
    msgs.extend(serve(Request::Packs));
    msgs.extend(serve(Request::Instances));
    msgs.push(click(ids::tile_edit(tile)));
    msgs.push(click(app::MODAL_ITEM[0]));
    msgs.extend(serve(Request::Mods {
        instance: "main".into(),
        kind: ContentKind::Mod,
    }));
    Some((services, msgs))
}

/// [`mods_loaded_showcase`]'s data folder in `root`: the game `main`, its five jars and its last game's log.
fn mods_loaded_game(root: &std::path::Path) -> Option<pgl_core::Layout> {
    use std::io::Write as _;
    let layout = pgl_core::Layout::new(root);
    let mut cfg = pgl_core::InstanceConfig::new("main", "26.4");
    cfg.fabric_loader = Some("0.20.1".into());
    cfg.title = Some("Fabric 26.4".into());
    pgl_core::instance::create(&layout, &cfg).ok()?;
    let mods = layout.instances().join("main/.minecraft/mods");
    std::fs::create_dir_all(&mods).ok()?;
    let jar = |file: &str, entry: &str, text: &str| -> Option<()> {
        let mut z = zip::ZipWriter::new(std::fs::File::create(mods.join(file)).ok()?);
        z.start_file(entry, zip::write::SimpleFileOptions::default())
            .ok()?;
        z.write_all(text.as_bytes()).ok()?;
        z.finish().ok().map(|_| ())
    };
    jar(
        "BetterGrassify-1.8.8+fabric.26.3.jar",
        "fabric.mod.json",
        include_str!("fixtures/fabric-mod-json-bettergrass-1.8.8.txt"),
    )?;
    jar(
        "entity_model_features-3.3.16-26.4-fabric.jar",
        "fabric.mod.json",
        include_str!("fixtures/fabric-mod-json-entity_model_features-3.3.16.txt"),
    )?;
    jar(
        "entity_texture_features-7.2.9-26.4-fabric.jar",
        "fabric.mod.json",
        include_str!("fixtures/fabric-mod-json-entity_texture_features-7.2.9.txt"),
    )?;
    jar(
        "sodium-fabric-0.9.0+mc26.4.jar",
        "fabric.mod.json",
        r#"{"schemaVersion": 1, "id": "sodium", "version": "0.9.0+mc26.4"}"#,
    )?;
    jar(
        "notes.jar",
        "META-INF/MANIFEST.MF",
        "Manifest-Version: 1.0\n",
    )?;
    // The game started after the jars were written.
    let start = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    let log = pgl_core::launch::log_path(&layout, "main", start).ok()?;
    std::fs::create_dir_all(log.parent()?).ok()?;
    std::fs::write(
        log,
        include_str!("fixtures/fabric-26.4-fabulously-optimized-list.log"),
    )
    .ok()?;
    Some(layout)
}

/// [`neoforge_showcase`]'s `real-atl-packs`: the list as the player opens it, its pictures asked by the shell as every
/// list's are.
fn atl_packs_showcase() -> Option<(Services, Vec<crate::state::Msg>)> {
    use crate::state::{Msg, ids as app};
    let dir = Box::leak(Box::new(tempfile::tempdir().ok()?));
    let services = Services::real(
        instances::GameDirs::core(pgl_core::Layout::new(dir.path())),
        Arc::new(|| None),
        false,
        None,
    );
    let click = |id: FocusId| Msg::Pointer { id, click: true };
    let serve =
        |r: Request| -> Vec<Msg> { services.serve(r).into_iter().map(Msg::Library).collect() };
    let mut msgs = vec![click(app::home_tab(1))];
    msgs.extend(serve(Request::Packs));
    msgs.extend(serve(Request::Instances));
    msgs.push(click(ids::ADD_GAME));
    msgs.extend(serve(Request::Found));
    msgs.push(click(ids::ADD_ATLAUNCHER));
    msgs.extend(serve(Request::PackSearch {
        source: addgame::PackSource::AtLauncher,
        query: String::new(),
        minecraft: Some(pgl_core::pad::MINECRAFT.to_string()),
        all: false,
        offset: 0,
    }));
    Some((services, msgs))
}

/// [`neoforge_showcase`]'s `real-neoforge-new-game`.
fn neoforge_new_game_showcase() -> Option<(Services, Vec<crate::state::Msg>)> {
    use crate::state::{Msg, ids as app};
    let dir = Box::leak(Box::new(tempfile::tempdir().ok()?));
    let services = Services::real(
        instances::GameDirs::core(pgl_core::Layout::new(dir.path())),
        Arc::new(|| None),
        false,
        None,
    );
    let click = |id: FocusId| Msg::Pointer { id, click: true };
    let serve =
        |r: Request| -> Vec<Msg> { services.serve(r).into_iter().map(Msg::Library).collect() };
    let mut msgs = vec![click(app::home_tab(1))];
    msgs.extend(serve(Request::Packs));
    msgs.extend(serve(Request::Instances));
    msgs.push(click(ids::NEW_GAME));
    msgs.extend(serve(Request::Versions {
        instance: pgl_core::instance::DEFAULT_INSTANCE.into(),
    }));
    // „Utwórz” on NeoForge, answered as the shell's library thread answers it: the game made, Mody next.
    msgs.extend(serve(Request::Act(Act::NewOwnInstance {
        title: "Nowa NeoForge".into(),
        minecraft: "26.3".into(),
        loader: Loader::NeoForge,
    })));
    Some((services, msgs))
}

/// States of the shell screens held still for a shot (`examples/home.rs`), as the messages that
/// bring `ui::screens::home::showcase_base` there. A page's lists are served when the shell
/// starts; a state that needs a list before its last step carries the sample answer itself.
pub fn showcase() -> Vec<(&'static str, Vec<crate::state::Msg>)> {
    use crate::state::{Msg, ids as app};
    let click = |id: FocusId| Msg::Pointer { id, click: true };
    // Home's Biblioteka tab.
    let settings = || vec![click(app::home_tab(1))];
    let served = |request: Request| -> Vec<Msg> {
        Services::fake()
            .serve(request)
            .into_iter()
            .map(Msg::Library)
            .collect()
    };
    // Biblioteka with its tiles: the packs and the games served (the sample games follow the three ready packs, so
    // „Moja gra” is tile 3).
    let tiles = || {
        let mut msgs = settings();
        msgs.extend(served(Request::Packs));
        msgs.extend(served(Request::Instances));
        msgs
    };
    // „Edytuj” of tile `tile`, then the menu's item `item` (a game of the player's own: Mody 0, Shadery 1, Paczki
    // zasobów 2, Wersja gry 3, Ikona 4, Duplikuj 5, Eksportuj 6, Otwórz folder 7, Usuń 8).
    let edit = |tile: usize, item: usize| {
        let mut msgs = tiles();
        msgs.push(click(ids::tile_edit(tile)));
        msgs.push(click(app::MODAL_ITEM[item]));
        msgs
    };
    // A page: its own tab of Home, or the way Biblioteka opens it („Moja gra”'s Edytuj).
    let hub = |page: Page| {
        if let Some(tab) = crate::state::HomeTab::of(page) {
            let mut msgs = vec![click(app::home_tab(tab.index()))];
            // Światy and Serwery list every game with its own under it: the games, then each game's list.
            if matches!(page, Page::Worlds | Page::Servers) {
                msgs.extend(served(Request::Instances));
                let games = Services::fake().instances.instances().unwrap_or_default();
                for game in games {
                    let instance = game.id;
                    msgs.extend(served(if page == Page::Servers {
                        Request::Servers { instance }
                    } else {
                        Request::Worlds { instance }
                    }));
                }
            }
            return msgs;
        }
        match page {
            Page::Mods => edit(3, 0),
            Page::Versions => edit(3, 3),
            _ => tiles(),
        }
    };
    // „Moja gra”'s Mody, Shadery or Paczki zasobów, each its own Edytuj entry.
    let kind_page = |kind: ContentKind| {
        edit(
            3,
            match kind {
                ContentKind::Mod => 0,
                ContentKind::Shader => 1,
                ContentKind::ResourcePack => 2,
            },
        )
    };
    let instance = || "main".to_string();
    // Play refused for a mod that needs a newer Fabric, then the fixes found.
    // (The fake's fixes answer the same: a `<` range is the conflict.)
    let loader_block = |fixes: Vec<ModFix>| {
        let conflict = matches!(fixes.first(), Some(ModFix::LoaderConflict(_)));
        let (id, name, version, predicate) = if conflict {
            ("starlight", "Starlight", "1.1.2", "<0.20.0")
        } else {
            ("sodium", "Sodium", "0.9.3", ">=0.20.0")
        };
        let finding = pgl_core::modcheck::Finding::Game {
            by: pgl_core::modcheck::Side {
                id: id.into(),
                name: name.into(),
                version: version.into(),
                file: Some(format!("{id}-{version}.jar")),
            },
            part: pgl_core::modcheck::GamePart::Loader,
            predicate: predicate.into(),
            have: if conflict { "0.20.4" } else { "0.19.5" }.into(),
        };
        vec![
            Msg::Backend(crate::backend::BackendEvent::ModsBlocked {
                instance: instance(),
                findings: vec![finding],
            }),
            Msg::Library(Event::ModFixes {
                instance: instance(),
                result: Ok(fixes),
            }),
        ]
    };
    let mut worlds_delete = hub(Page::Worlds);
    worlds_delete.extend(served(Request::Worlds {
        instance: instance(),
    }));
    worlds_delete.push(click(ids::world_delete(1)));
    let mut worlds_older = hub(Page::Worlds);
    worlds_older.extend(served(Request::Worlds {
        instance: instance(),
    }));
    // „Labirynt” (1.21.4, the fourth world) moved to the newer Szybka gra: the upgrade question (an older game is never offered).
    worlds_older.push(click(ids::world_send(3)));
    worlds_older.extend(served(Request::Instances));
    worlds_older.push(click(ids::target_move(0)));
    // Skórka from Profil's button; the skins are what the shell's services have (the real
    // ones over a fixture in `examples/home.rs`).
    let profile = app::home_tab(crate::state::HomeTab::Profile.index());
    let skins = vec![click(profile), click(ids::OPEN_SKINS)];
    let mut split = hub(Page::Split);
    split.push(Msg::Pointer {
        id: ids::PLAYERS,
        click: false,
    });
    split.push(Msg::Nav(crate::input::NavInput::Move(
        crate::input::Dir::Right,
    )));
    let mut split_lobby = hub(Page::Split);
    split_lobby.push(click(ids::SPLIT_START));
    // „Rozdzielczość gry” two sizes down (gaming mode only), on the first step and said on the cards' page.
    let mut split_res = hub(Page::Split);
    split_res.extend(served(Request::Instances));
    split_res.push(click(ids::SPLIT_RES));
    split_res.push(click(ids::SPLIT_RES));
    let mut split_lobby_res = split_res.clone();
    split_lobby_res.push(click(ids::SPLIT_START));
    // The same page with a pad connected, last moved on by the pad or by the keyboard: the hint
    // bar's glyphs for each (`AppState::glyph_style`).
    let by = |nav: Msg| {
        let pad = crate::input::PadInfo {
            name: "Steam Virtual Gamepad".into(),
            vendor: Some(0x28de),
            product: Some(0x11ff),
        };
        let mut msgs = vec![Msg::Pad(crate::input::PadEvent::Connected(pad, true))];
        msgs.extend(hub(Page::Mods));
        msgs.push(nav);
        msgs
    };
    let down = crate::input::NavInput::Move(crate::input::Dir::Down);
    // The on-screen keyboard: a pad connected, A on the field, keys clicked for the text, and
    // a last pad step so the hints are the pad's.
    let pad_msg = |e: crate::input::PadEvent| Msg::Pad(e);
    let connected = || {
        pad_msg(crate::input::PadEvent::Connected(
            crate::input::PadInfo {
                name: "Steam Virtual Gamepad".into(),
                vendor: Some(0x28de),
                product: Some(0x11ff),
            },
            true,
        ))
    };
    let typed = |text: &str| -> Vec<Msg> {
        let keys = crate::osk::keyboard::keys(crate::osk::Page::Letters);
        text.chars()
            .filter_map(|c| {
                let lower = c.to_lowercase().next()?;
                let k = keys
                    .iter()
                    .flatten()
                    .find(|k| k.kind == crate::osk::KeyKind::Char(lower))?;
                Some(Msg::OskKey {
                    row: k.row,
                    col: k.col,
                })
            })
            .collect()
    };
    let osk = |input: crate::osk::OskInput| pad_msg(crate::input::PadEvent::Osk(input));
    let accept = || pad_msg(crate::input::PadEvent::Nav(crate::input::NavInput::Accept));
    let mut osk_search = vec![connected()];
    osk_search.extend(hub(Page::Mods));
    osk_search.push(click(ids::tab(1)));
    osk_search.extend(served(Request::Search {
        instance: instance(),
        kind: ContentKind::Mod,
        query: String::new(),
        offset: 0,
    }));
    osk_search.push(Msg::Pointer {
        id: ids::SEARCH,
        click: false,
    });
    osk_search.push(accept());
    let mut osk_polish = osk_search.clone();
    osk_search.extend(typed("sodi"));
    osk_search.push(osk(crate::osk::OskInput::Move(crate::input::Dir::Right)));
    osk_polish.push(osk(crate::osk::OskInput::Act(crate::osk::Action::Shift)));
    osk_polish.extend(typed("żółw"));
    osk_polish.push(osk(crate::osk::OskInput::Move(crate::input::Dir::Down)));
    osk_polish.push(osk(crate::osk::OskInput::Polish(true)));
    let mut osk_server = vec![connected()];
    osk_server.extend(hub(Page::Servers));
    osk_server.push(click(ids::SERVER_ADD));
    osk_server.push(accept());
    osk_server.extend(typed("dom"));
    osk_server.push(Msg::OskKey { row: 5, col: 9 });
    osk_server.extend(typed("mc.zosia.pl"));
    osk_server.push(osk(crate::osk::OskInput::Move(crate::input::Dir::Up)));
    // Mody: the browse tab with its hits, a plan's question, an install going on, a shader
    // pack's plan with the offer of Iris, a pack's question.
    let browse = |kind: ContentKind| {
        let mut m = kind_page(kind);
        m.push(click(ids::tab(1)));
        m.extend(served(Request::Search {
            instance: instance(),
            kind,
            query: String::new(),
            offset: 0,
        }));
        m
    };
    // Packs v2: a game of the player's own chosen, Mody → Przeglądaj: „Od Playergency” with the pad
    // and split rows on top.
    let own_list = own_sample();
    let mut own_mods = hub(Page::Mods);
    own_mods.push(click(ids::tab(1)));
    own_mods.extend(served(Request::Search {
        instance: instance(),
        kind: ContentKind::Mod,
        query: String::new(),
        offset: 0,
    }));
    let mut own_mods_old = own_mods.clone();
    own_mods.push(Msg::Library(Event::Instances(Ok(own_list))));
    // The same game on 1.8.9 (a module not released in 1.0): no „Od Playergency” rows.
    own_mods_old.push(Msg::Library(Event::Instances(Ok(own_old_sample()))));
    // The hub with its switches and the three ready packs' text cards (packs v2): the packs
    // served, the focus on the second-last card and a key to the last, so the slider shows its end.
    let mut lib_switches = settings();
    lib_switches.extend(served(Request::Packs));
    lib_switches.extend(served(Request::Instances));
    lib_switches.push(Msg::Pointer {
        id: ids::slide(5),
        click: false,
    });
    lib_switches.push(Msg::Nav(crate::input::NavInput::Move(
        crate::input::Dir::Right,
    )));
    // Nowa gra's version row with its support icons: the default (the pad's own version, all three), a snapshot
    // („Rodzaj” one step on) and a Beta (two steps).
    let mut new_game = tiles();
    new_game.push(click(ids::NEW_GAME));
    new_game.extend(served(Request::Versions {
        instance: instance(),
    }));
    let kind_on = |mut msgs: Vec<Msg>, steps: usize| {
        msgs.push(Msg::Pointer {
            id: ids::NEW_KIND,
            click: false,
        });
        for _ in 0..steps {
            msgs.push(Msg::Nav(crate::input::NavInput::Move(
                crate::input::Dir::Right,
            )));
        }
        msgs
    };
    let new_game_snapshot = kind_on(new_game.clone(), 1);
    let new_game_beta = kind_on(new_game.clone(), 2);
    // Nowa gra's loader row: the default version on NeoForge (Left from Fabric), where our mods run.
    // Rows without our mods: `lib-versions-neoforge`.
    let step = |mut msgs: Vec<Msg>, id: FocusId, dir: crate::input::Dir, n: usize| {
        msgs.push(Msg::Pointer { id, click: false });
        for _ in 0..n {
            msgs.push(Msg::Nav(crate::input::NavInput::Move(dir)));
        }
        msgs
    };
    let new_game_loader_ours = step(
        new_game.clone(),
        ids::NEW_LOADER,
        crate::input::Dir::Left,
        1,
    );
    // „Wybierz wersję” from Nowa gra's version row.
    let mut version_pick = new_game.clone();
    version_pick.push(click(ids::NEW_VERSION));
    let mut mods_plan = browse(ContentKind::Mod);
    mods_plan.push(click(ids::hit(3)));
    let mut mods_progress = browse(ContentKind::Mod);
    mods_progress.push(Msg::Library(Event::Progress(ModProgress {
        done: 2,
        total: 5,
    })));
    let mut mods_iris = browse(ContentKind::Shader);
    mods_iris.push(click(ids::hit(1)));
    // The Library's slider: the games first, then the ready packs not installed (the samples
    // have four games, so card 4 is Wydajność).
    let mut pack_ask = settings();
    pack_ask.extend(served(Request::Packs));
    pack_ask.extend(served(Request::Instances));
    pack_ask.push(click(ids::slide(4)));
    // Wydajność installing beside Shadery that is not: only its card says how far.
    let mut pack_installing = pack_ask.clone();
    pack_installing.push(click(app::MODAL_YES));
    pack_installing.push(Msg::Library(Event::Progress(ModProgress {
        done: 3,
        total: 9,
    })));
    pack_installing.push(Msg::Pointer {
        id: ids::slide(5),
        click: false,
    });
    // Home's slider, the focus on the second game's card.
    let mut home_slider: Vec<Msg> = served(Request::Instances);
    home_slider.push(Msg::Pointer {
        id: ids::slide(1),
        click: false,
    });
    // A slider card's menu (notes 16, 19): a right click on Home's second card.
    let mut card_menu = home_slider.clone();
    card_menu.push(Msg::PointerMenu { id: ids::slide(1) });
    // Its „Eksportuj (.mrpack)” (the fourth item of a game of the player's own).
    let mut confirm_export = card_menu.clone();
    confirm_export.push(click(app::MODAL_ITEM[3]));
    // A ready pack's Mody (note 17): read-only, „Zrób z tego swoją grę” focused. The shot's
    // services have one game: it is shown as Shadery na TV's (the list comes last, over theirs).
    let mut ready_list = fake::instances();
    ready_list[0].pack = Some("shadery".into());
    ready_list[0].name = Text::new("Shadery na TV", "Shaders for the TV");
    ready_list.truncate(1);
    let mut mods_ready = hub(Page::Mods);
    mods_ready.extend(served(Request::Mods {
        instance: instance(),
        kind: ContentKind::Mod,
    }));
    mods_ready.push(Msg::Library(Event::Instances(Ok(ready_list))));
    mods_ready.push(Msg::Pointer {
        id: ids::OWN_COPY,
        click: false,
    });
    // Zainstalowane of a game of the player's own with „Wsparcie pada” on: our pad last, „od Playergency”, no Usuń.
    let mut mods_pad = hub(Page::Mods);
    mods_pad.extend(served(Request::Mods {
        instance: instance(),
        kind: ContentKind::Mod,
    }));
    mods_pad.push(Msg::Library(Event::Instances(Ok(own_sample()))));
    // The last mod, then one step down: the pad's row focused as a pad would reach it.
    mods_pad.push(Msg::Pointer {
        id: ids::installed(14),
        click: false,
    });
    mods_pad.push(Msg::Nav(crate::input::NavInput::Move(
        crate::input::Dir::Down,
    )));
    // „Duplikuj” of „Szybka gra”'s Edytuj (batch B): its question, the worlds switch off.
    let confirm_duplicate = edit(4, 3);
    // „Ikona” of „Moja gra”'s Edytuj: the chooser's row and the ten colour tiles, the default
    // one marked.
    let logo = edit(3, 2);
    // Biblioteka with an uploaded picture, a Modrinth icon, a colour chosen and a default colour side by side
    // (`logo_sample`): the icons on the tiles share one shape.
    let mut own_logo = tiles();
    own_logo.push(Msg::Library(Event::Instances(Ok(logo_sample()))));
    // „Dodaj grę” (Modrinth and Import), its pages and questions.
    let mut add_game = tiles();
    add_game.push(click(ids::ADD_GAME));
    add_game.extend(served(Request::Found));
    let mut modpacks = add_game.clone();
    modpacks.push(click(ids::ADD_MODRINTH));
    modpacks.extend(served(Request::PackSearch {
        source: addgame::PackSource::Modrinth,
        query: String::new(),
        minecraft: Some(packs::PACKS_MINECRAFT.to_string()),
        all: false,
        offset: 0,
    }));
    // Every loader: the others marked „nieobsługiwana”.
    let mut modpacks_all = modpacks.clone();
    modpacks_all.push(click(ids::PACK_LOADER));
    modpacks_all.extend(served(Request::PackSearch {
        source: addgame::PackSource::Modrinth,
        query: String::new(),
        minecraft: Some(packs::PACKS_MINECRAFT.to_string()),
        all: true,
        offset: 0,
    }));
    let mut modpack_page = modpacks.clone();
    modpack_page.push(click(ids::pack_hit(1)));
    modpack_page.extend(served(Request::PackPage {
        id: "nJ2Rn3SV".into(),
    }));
    // A version: its lists first, read from its `.mrpack`, then „Zainstaluj” asks.
    let mut modpack_preview = modpack_page.clone();
    modpack_preview.push(click(ids::pack_version(0)));
    modpack_preview.extend(served(Request::PackContents {
        project: "nJ2Rn3SV".into(),
        version: addgame::FakeGames::sample_page().versions[0].id.clone(),
    }));
    let mut confirm_modpack = modpack_preview.clone();
    confirm_modpack.push(click(ids::PREVIEW_INSTALL));
    // CurseForge's search (the sample's hits) and „Pobierz ręcznie” of a pack with two files to download by hand.
    let mut modpacks_cf = add_game.clone();
    modpacks_cf.push(click(ids::ADD_CURSEFORGE));
    modpacks_cf.extend(served(Request::PackSearch {
        source: addgame::PackSource::CurseForge,
        query: String::new(),
        minecraft: Some(pgl_core::pad::MINECRAFT.to_string()),
        all: false,
        offset: 0,
    }));
    // ATLauncher's search: no counts on its rows.
    let mut modpacks_atl = add_game.clone();
    modpacks_atl.push(click(ids::ADD_ATLAUNCHER));
    modpacks_atl.extend(served(Request::PackSearch {
        source: addgame::PackSource::AtLauncher,
        query: String::new(),
        minecraft: Some(pgl_core::pad::MINECRAFT.to_string()),
        all: false,
        offset: 0,
    }));
    let mut manual = modpacks_cf.clone();
    manual.push(Msg::Library(Event::Answer(
        Act::NewModpack {
            project: "cf:100001".into(),
            version: "200102".into(),
        },
        Outcome::NeedFiles(addgame::FakeGames::sample_manual()),
    )));
    let mut confirm_import = add_game.clone();
    confirm_import.push(click(ids::found(0)));
    let mut confirm_refused = add_game.clone();
    confirm_refused.push(click(ids::found(1)));
    let mut confirm_mmc = add_game.clone();
    confirm_mmc.push(click(ids::found(2)));
    let mut confirm_updater = add_game.clone();
    confirm_updater.push(click(ids::found(3)));
    let mut unsafe_name = add_game.clone();
    unsafe_name.push(Msg::Library(Event::Detected(Err(format!(
        "Tego nie da się zaimportować: {}.",
        addgame::unsafe_name_said(crate::i18n::Lang::Pl, "saves/Wyspa/nul.dat")
    )))));
    vec![
        ("lib-add-game", add_game),
        // Biblioteka right after Lekka moved to 26.4: its tile's line says what changed.
        ("lib-pack-moved", {
            let mut msgs = settings();
            msgs.extend(served(Request::Packs));
            msgs.push(Msg::Library(Event::Instances(Ok(moved_sample()))));
            msgs
        }),
        // Światy then: the whole note as the moved game's line above its worlds.
        ("lib-pack-moved-worlds", {
            let tab = crate::state::HomeTab::of(Page::Worlds).map_or(1, |t| t.index());
            let mut msgs = vec![click(app::home_tab(tab))];
            msgs.push(Msg::Library(Event::Instances(Ok(moved_sample()))));
            for game in moved_sample() {
                let instance = game.id;
                msgs.extend(served(Request::Worlds { instance }));
            }
            msgs
        }),
        ("lib-modpacks", modpacks),
        ("lib-modpacks-cf", modpacks_cf),
        ("lib-modpacks-atl", modpacks_atl),
        ("lib-manual-files", manual),
        ("lib-modpacks-all", modpacks_all),
        ("lib-modpack-page", modpack_page),
        ("lib-modpack-preview", modpack_preview),
        ("confirm-modpack", confirm_modpack),
        ("confirm-import", confirm_import),
        ("confirm-import-refused", confirm_refused),
        ("confirm-import-mmc", confirm_mmc),
        ("confirm-import-updater", confirm_updater),
        // A picked zip refused over one file name: the toast names the file (Polish, as the shots are).
        ("lib-import-unsafe-name", unsafe_name),
        ("confirm-duplicate", confirm_duplicate),
        ("lib-logo", logo),
        ("lib-own-logo", own_logo),
        ("mods-browse", browse(ContentKind::Mod)),
        // Shadery's and Paczki zasobów's Przeglądaj: Modrinth's search of that kind („Szukaj shaderów”).
        ("mods-browse-shaders", browse(ContentKind::Shader)),
        ("mods-browse-packs", browse(ContentKind::ResourcePack)),
        ("own-mods", own_mods),
        ("own-mods-old", own_mods_old),
        ("lib-switches", lib_switches),
        // Ustawienia with „Wsparcie VR” switched on, the focus on it.
        ("settings-vr", {
            let mut msgs = vec![click(app::SETTINGS), click(ids::VR_SUPPORT)];
            msgs.push(Msg::Pointer {
                id: ids::VR_SUPPORT,
                click: false,
            });
            msgs
        }),
        // Biblioteka with „Wsparcie VR” on: its VR section after Polecamy – the VR pack where SteamVR is found (the
        // shot script's PGL_SHOT_VR_RUNTIME=1 names a stand-in runtime through OpenVR's VR_PATHREG_OVERRIDE), else
        // „Potrzebny SteamVR”.
        ("lib-hub-vr", {
            let mut msgs = vec![
                click(app::SETTINGS),
                click(ids::VR_SUPPORT),
                click(app::BACK),
            ];
            msgs.extend(tiles());
            msgs
        }),
        ("lib-new-game", new_game),
        ("lib-new-game-snapshot", new_game_snapshot),
        ("lib-new-game-beta", new_game_beta),
        ("lib-version-pick", version_pick),
        ("lib-new-game-loader-ours", new_game_loader_ours),
        ("mods-plan", mods_plan),
        ("mods-progress", mods_progress),
        ("mods-iris", mods_iris),
        ("packs-ask", pack_ask),
        ("packs-installing", pack_installing),
        ("home-slider", home_slider),
        ("card-menu", card_menu),
        ("confirm-export", confirm_export),
        ("mods-ready", mods_ready),
        ("mods-installed-pad", mods_pad),
        ("osk-search", osk_search),
        ("osk-polish", osk_polish),
        ("osk-server", osk_server),
        ("hints-pad", by(Msg::Pad(crate::input::PadEvent::Nav(down)))),
        ("hints-keys", by(Msg::Nav(down))),
        ("lib-hub", settings()),
        // Biblioteka with a pack's game still on 26.3: its card shows the target, „Najnowsza”.
        ("lib-pack-pending", {
            let mut msgs = settings();
            msgs.extend(served(Request::Packs));
            msgs.push(Msg::Library(Event::Instances(Ok(pending_sample()))));
            msgs
        }),
        // Biblioteka scrolled as one page: the focus moved down to its last row takes Polecamy up with the list.
        ("lib-hub-scrolled", {
            let mut msgs = settings();
            let down = crate::input::NavInput::Move(crate::input::Dir::Down);
            msgs.extend((0..6).map(|_| Msg::Nav(down)));
            msgs
        }),
        // Graj's slider with the pending pack's card.
        ("home-slider-pending", {
            let mut msgs = served(Request::Packs);
            msgs.push(Msg::Library(Event::Instances(Ok(pending_sample()))));
            msgs
        }),
        // Biblioteka's tiles with „Moja gra”'s Edytuj open.
        ("lib-edit", {
            let mut msgs = tiles();
            msgs.push(click(ids::tile_edit(3)));
            msgs
        }),
        // A ready pack not installed: its Edytuj opens its own list, „jeszcze nie zainstalowane”.
        ("lib-pack-preview", {
            let mut msgs = tiles();
            msgs.push(click(ids::tile_edit(1)));
            msgs
        }),
        (
            "home-profile",
            vec![click(app::home_tab(crate::state::HomeTab::Profile.index()))],
        ),
        // Profil's „Dodaj serwer” of the Geyser linking method: the game chooser with that server.
        (
            "home-profile-add-server",
            vec![
                click(app::home_tab(crate::state::HomeTab::Profile.index())),
                click(crate::state::ids::account_link_server(0)),
            ],
        ),
        ("lib-worlds-older", worlds_older.clone()),
        // The picker where Szybka gra has „Labirynt” already: its row says „Już tu jest”, its
        // A asks (never over it).
        ("lib-worlds-targets-there", {
            let mut msgs = worlds_older.clone();
            msgs.pop();
            msgs
        }),
        ("confirm-world-there", {
            let mut msgs = worlds_older.clone();
            msgs.pop();
            msgs.push(click(ids::target(0)));
            msgs
        }),
        // „Kopiuj lub przenieś serwer” for Playergency – Survival (the first: ours are listed first): Przygoda lists it already, its row says
        // „Już tu jest”.
        ("lib-servers-targets-there", {
            let mut msgs = hub(Page::Servers);
            msgs.push(click(ids::server_send(game_item(0, 0))));
            msgs.extend(served(Request::Instances));
            msgs
        }),
        // The same page before the question: the newer game's row says the game upgrades the world.
        ("lib-worlds-targets", {
            let mut msgs = worlds_older.clone();
            msgs.pop();
            msgs
        }),
        ("lib-mods", hub(Page::Mods)),
        // Edytuj's Paczki zasobów: the switched-on ones first, in the game's order, with Wyżej and Niżej; the focus on
        // the second one's Wyżej.
        ("lib-resource-packs", {
            let mut msgs = kind_page(ContentKind::ResourcePack);
            msgs.extend(served(Request::Mods {
                instance: instance(),
                kind: ContentKind::ResourcePack,
            }));
            // From the first pack's row down to the second's, then right to its Wyżej.
            msgs.extend(
                [crate::input::Dir::Down, crate::input::Dir::Right]
                    .map(|d| Msg::Nav(crate::input::NavInput::Move(d))),
            );
            msgs
        }),
        // The fullest Edytuj: a game of the player's own whose Modrinth pack has a newer version (nine entries).
        ("lib-edit-full", {
            let mut msgs = tiles();
            msgs.push(Msg::Library(Event::PackUpdates(vec![
                showcase_pack_update(false),
            ])));
            msgs.push(click(ids::tile_edit(3)));
            msgs
        }),
        // A game whose pack has a newer version for a newer Minecraft: the mark on its card.
        ("lib-pack-update-mark", {
            let mut msgs = tiles();
            msgs.push(Msg::Library(Event::PackUpdates(vec![
                showcase_pack_update(true),
            ])));
            msgs
        }),
        // Its Edytuj: „Aktualizuj paczkę do 2.0 (Minecraft … → …)”.
        ("lib-pack-update-edit", {
            let mut msgs = tiles();
            msgs.push(Msg::Library(Event::PackUpdates(vec![
                showcase_pack_update(true),
            ])));
            msgs.push(click(ids::tile_edit(3)));
            msgs
        }),
        // The question before a pack's update that moves the game to a newer Minecraft (the third answer stays).
        ("lib-pack-update-move", {
            let mut msgs = tiles();
            msgs.push(Msg::Library(Event::PackUpdates(vec![
                showcase_pack_update(true),
            ])));
            msgs.push(click(ids::tile_edit(3)));
            msgs.push(click(crate::state::ids::MODAL_ITEM[5]));
            msgs
        }),
        // Edytuj's Shadery: one in use.
        ("lib-shader-packs", {
            let mut msgs = kind_page(ContentKind::Shader);
            msgs.extend(served(Request::Mods {
                instance: instance(),
                kind: ContentKind::Shader,
            }));
            msgs
        }),
        // Down to the sample made for another game version (the sixth mod).
        (
            "lib-mods-other",
            hub(Page::Mods)
                .into_iter()
                .chain(served(Request::Mods {
                    instance: instance(),
                    kind: ContentKind::Mod,
                }))
                .chain(
                    (0..5).map(|_| Msg::Nav(crate::input::NavInput::Move(crate::input::Dir::Down))),
                )
                .collect(),
        ),
        // „Dodaj plik moda” under Moja gra's mods (the focus on it), and in gaming mode (`lib-gaming-…`: the example
        // starts in it) the Downloads folder's jars it lists.
        ("lib-mods-add-file", {
            let mut msgs = hub(Page::Mods);
            msgs.extend(served(Request::Mods {
                instance: instance(),
                kind: ContentKind::Mod,
            }));
            // Down past the fifteen sample mods.
            msgs.extend(
                (0..15).map(|_| Msg::Nav(crate::input::NavInput::Move(crate::input::Dir::Down))),
            );
            msgs
        }),
        ("lib-gaming-mod-files", {
            let mut msgs = hub(Page::Mods);
            msgs.extend(served(Request::Mods {
                instance: instance(),
                kind: ContentKind::Mod,
            }));
            msgs.push(click(ids::ADD_MOD_FILE));
            msgs.extend(served(Request::ModFiles));
            msgs
        }),
        // A world's „Kopie”: its copies, „Zrób kopię” on top.
        ("lib-backups", {
            let mut msgs = hub(Page::Worlds);
            msgs.extend(served(Request::Worlds {
                instance: instance(),
            }));
            msgs.push(click(ids::world_backup(0)));
            let world = (Services::fake().worlds.worlds(&instance()).ok())
                .and_then(|w| w.first().map(|w| w.id.clone()))
                .unwrap_or_default();
            msgs.extend(served(Request::Backups {
                instance: instance(),
                world,
            }));
            msgs
        }),
        ("lib-servers", hub(Page::Servers)),
        // „Dołącz” focused on the first server: the row's one emphasis with the ring.
        ("lib-servers-join", {
            let mut msgs = hub(Page::Servers);
            msgs.push(Msg::Pointer {
                id: ids::server_join(game_item(0, 0)),
                click: false,
            });
            msgs
        }),
        // A game that takes no server at start (Przygoda on vanilla 1.16.5): no Dołącz on its servers, its heading
        // says to join from the game's Multiplayer.
        ("lib-servers-nojoin", hub(Page::Servers)),
        // A game before b1.8 (Klasyka on b1.7.3): no list, a line under the last row says so.
        ("lib-servers-old", hub(Page::Servers)),
        // Servers kept from removed games: „Dodaj z zachowanych” beside „Dodaj serwer” in every game's heading row.
        ("lib-servers-kept", {
            let mut msgs = hub(Page::Servers);
            msgs.push(Msg::Library(Event::KeptServers(2)));
            msgs
        }),
        ("lib-versions", hub(Page::Versions)),
        // „Wersja loadera” from Wersja gry: Fabric's versions for the game, its pack's 0.19.5 current, Sodium's 0.20
        // and newer fitting, the newest stable that fits named above.
        ("lib-loader-versions", {
            let mut msgs = hub(Page::Versions);
            msgs.extend(served(Request::Versions {
                instance: instance(),
            }));
            msgs.push(click(ids::LOADER_VERSION));
            msgs.extend(served(Request::LoaderVersions {
                instance: instance(),
            }));
            msgs.push(Msg::Pointer {
                id: ids::loader_row(1),
                click: false,
            });
            msgs
        }),
        // A version Sodium refuses, away from the pack's: the question says both.
        ("lib-loader-pick", {
            let mut msgs = hub(Page::Versions);
            msgs.extend(served(Request::Versions {
                instance: instance(),
            }));
            msgs.push(click(ids::LOADER_VERSION));
            msgs.extend(served(Request::LoaderVersions {
                instance: instance(),
            }));
            msgs.push(click(ids::loader_row(4)));
            msgs
        }),
        // The pre-flight's message: Sodium needs a newer Fabric, the fix names the newest that fits.
        (
            "mods-loader-fix",
            loader_block(vec![ModFix::ChangeLoader {
                loader: "Fabric".into(),
                to: "0.20.4".into(),
            }]),
        ),
        // No Fabric fits both: the line says which two mods disagree.
        (
            "mods-loader-conflict",
            loader_block(vec![ModFix::LoaderConflict(Text::new(
                "Sodium wymaga Fabric co najmniej 0.20.0, a\u{a0}Starlight działa tylko do Fabric 0.19.5. Żadna wersja \
             Fabric nie pasuje do obu.",
                "Sodium needs Fabric 0.20.0 or newer, and Starlight works only up to Fabric 0.19.5. No Fabric version \
             fits both.",
            ))]),
        ),
        // Wersja gry on NeoForge (Left from Fabric): every version NeoForge runs, the Pad icon on none but
        // 26.3/26.4.
        ("lib-versions-neoforge", {
            let mut msgs = hub(Page::Versions);
            // The list first: its arrival sets the loader shown to the game's.
            msgs.extend(served(Request::Versions {
                instance: instance(),
            }));
            msgs.push(Msg::Pointer {
                id: ids::LOADER,
                click: false,
            });
            msgs.push(Msg::Nav(crate::input::NavInput::Move(
                crate::input::Dir::Left,
            )));
            msgs
        }),
        // Wersja gry on Legacy Fabric (Left from Fabric: NeoForge, Babric, then Legacy Fabric).
        ("lib-versions-legacy-fabric", {
            let mut msgs = hub(Page::Versions);
            msgs.extend(served(Request::Versions {
                instance: instance(),
            }));
            msgs.push(Msg::Pointer {
                id: ids::LOADER,
                click: false,
            });
            for _ in 0..3 {
                msgs.push(Msg::Nav(crate::input::NavInput::Move(
                    crate::input::Dir::Left,
                )));
            }
            msgs
        }),
        ("lib-worlds-delete", worlds_delete),
        ("lib-split", split.clone()),
        ("lib-split-game-res", split_res),
        ("split-lobby-game-res", split_lobby_res),
        // The split setup's cards („Dalej”): what the host's keyboards allow is set by
        // `ui::screens::settings::showcase_finish`, with the pads that joined.
        ("split-lobby", split_lobby.clone()),
        ("split-lobby-four", {
            let mut msgs = split.clone();
            msgs.push(Msg::Nav(crate::input::NavInput::Move(
                crate::input::Dir::Right,
            )));
            msgs.push(click(ids::SPLIT_START));
            msgs
        }),
        ("split-lobby-allow", split_lobby.clone()),
        ("split-lobby-allow-failed", split_lobby.clone()),
        ("split-lobby-keys", split_lobby),
        ("lib-skins", skins.clone()),
        // Skórka with the account's worn cape (the demo's made-up one), the model turned by a drag to show its back.
        ("lib-skins-cape", {
            let mut msgs = vec![Msg::Backend(crate::backend::BackendEvent::Capes(Some(
                crate::backend::demo::demo_capes(),
            )))];
            msgs.extend(skins.clone());
            msgs.push(Msg::SkinDrag {
                dx: 280.0,
                dy: 0.0,
                dragging: true,
            });
            msgs
        }),
        // Skórka's „Peleryna”: five capes, „Pine” worn, „Ember” picked into the preview. (A shot has the focus on the
        // list's first row: the skins arrive after these keys, and an arriving list takes the focus to its top.)
        ("lib-skins-capes", {
            let mut msgs = vec![Msg::Backend(crate::backend::BackendEvent::Capes(Some(
                crate::ui::screens::settings::showcase_capes(5, Some(1)),
            )))];
            msgs.extend(skins.clone());
            // By keys, so the shot has the focus ring and the keys' hints: RB, down to „Ember”, A.
            let key = |nav| Msg::Nav(nav);
            let down = || key(crate::input::NavInput::Move(crate::input::Dir::Down));
            msgs.extend([
                key(crate::input::NavInput::NextTab),
                down(),
                down(),
                down(),
                down(),
                key(crate::input::NavInput::Accept),
            ]);
            msgs
        }),
        // „Peleryna” for an account without capes: one line says so.
        ("lib-skins-capes-none", {
            let mut msgs = vec![Msg::Backend(crate::backend::BackendEvent::Capes(Some(
                Vec::new(),
            )))];
            msgs.extend(skins.clone());
            msgs.push(click(ids::tab(1)));
            msgs
        }),
        // A cape change that failed (no network): the error toast, the worn mark unchanged.
        ("lib-skins-cape-error", {
            let mut msgs = vec![Msg::Backend(crate::backend::BackendEvent::Capes(Some(
                crate::ui::screens::settings::showcase_capes(2, Some(0)),
            )))];
            msgs.extend(skins.clone());
            msgs.extend([
                click(ids::tab(1)),
                click(ids::cape(2)),
                click(ids::CAPE_APPLY),
                Msg::Backend(crate::backend::BackendEvent::Skin(
                    crate::backend::SkinAction::CapeSet,
                    Err(crate::backend::SkinFailure::Other(
                        pgl_core::ErrorKind::Network,
                    )),
                )),
            ]);
            msgs
        }),
        // Real services over the example's fixture folder: Home's tabs open their pages.
        ("real-servers", vec![click(app::home_tab(2))]),
        ("real-worlds", vec![click(app::home_tab(3))]),
        ("real-split", vec![click(app::home_tab(4))]),
        ("real-skins", skins),
        ("real-home", Vec::new()),
        // Home's tile after „Zakończ grę” was answered: the game is closing. (Here, not in Home's
        // showcase: the rig's shot matrix covers that one, and its demo backend ends a game at once.)
        (
            "home-stopping",
            vec![
                Msg::Backend(crate::backend::BackendEvent::GameStarted),
                Msg::Backend(crate::backend::BackendEvent::GameWindowUp),
                Msg::Nav(crate::input::NavInput::Accept),
                Msg::Nav(crate::input::NavInput::Move(crate::input::Dir::Left)),
                Msg::Nav(crate::input::NavInput::Accept),
            ],
        ),
    ]
}
