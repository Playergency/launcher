//! The player's instances (multi-instance): the default one (`main`, the game the launcher always
//! had) and one per ready pack installed. Each is `instances/<id>/` in the data folder (its
//! `instance.toml`, install record and, for core, its `.minecraft`); the game folder Play starts
//! comes from [`GameDirs`] (core's `.minecraft`, the dev build's kept session folder). Making one
//! copies the player's `options.txt` and server list from the default instance; removing one takes
//! its folders and never the default.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use pgl_core::Layout;
use pgl_core::instance::{self, DEFAULT_INSTANCE, InstanceConfig};

use super::{
    ICON_SIDE, IconPick, IconPixels, Instance, LangCell, Loader, Modpack, Outcome, PackIcon, Text,
    packs,
};
use crate::i18n::Lang;

/// Where each instance's game folder is: core's `instances/<id>/.minecraft`, or what the build's
/// `Variant` says (the dev build's kept session folders), and what only that instance uses
/// outside `instances/<id>/`.
#[derive(Clone)]
pub struct GameDirs {
    layout: Layout,
    game: fn(&Layout, &str) -> PathBuf,
    own: fn(&Layout, &str) -> Option<PathBuf>,
}

impl GameDirs {
    pub fn new(
        layout: Layout,
        game: fn(&Layout, &str) -> PathBuf,
        own: fn(&Layout, &str) -> Option<PathBuf>,
    ) -> Self {
        Self { layout, game, own }
    }

    /// Core's folders (`instances/<id>/.minecraft`, nothing outside).
    pub fn core(layout: Layout) -> Self {
        Self::new(layout, crate::app::core_game_dir, crate::app::core_own_dir)
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The game folder of instance `id`; a name an instance cannot have is refused (never a path).
    pub fn game(&self, id: &str) -> Result<PathBuf, String> {
        if !instance::valid_name(id) {
            return Err(format!("invalid instance name {id:?}"));
        }
        Ok((self.game)(&self.layout, id))
    }

    /// What only `id` uses outside `instances/<id>/` (removed with it).
    pub fn own(&self, id: &str) -> Option<PathBuf> {
        if !instance::valid_name(id) || id == DEFAULT_INSTANCE {
            return None;
        }
        (self.own)(&self.layout, id)
    }
}

/// The instances, made and removed.
pub trait InstanceStore: Send + Sync {
    /// Every instance: the default first (while it is there or still to be made), then the others
    /// by name.
    fn instances(&self) -> Result<Vec<Instance>, String>;
    /// Makes a new instance for `pack` (its version from the pack, `fabric_loader` resolved by the
    /// caller), with a copy of the default instance's `options.txt` and server list; its id.
    fn create(&self, pack: &Modpack, fabric_loader: Option<String>) -> Result<String, String>;
    /// Makes a game of the player's own („Stwórz własną paczkę”): his `title`, `minecraft` with `loader` at
    /// `version` (Fabric's, Ornithe's or Quilt's loader version, NeoForge's version; `None` vanilla), the same copy of
    /// the default instance's files as [`InstanceStore::create`], our gamepad mod in it where it fits; its id. The
    /// loader is in the game's `instance.toml` from the start: Mody browses the game the moment it is made.
    fn create_own(
        &self,
        title: &str,
        minecraft: &str,
        loader: Loader,
        version: Option<String>,
    ) -> Result<String, String>;
    /// Puts our gamepad mod into instance `id` (`on`) or takes it out; the jar follows at once.
    fn set_pad(&self, id: &str, on: bool) -> Outcome;
    /// „Wsparcie pada” for every game (packs v2): core's marker in the data folder, our gamepad mod
    /// synced in every game at once, and, switched on, the pad part of the comfortable defaults
    /// (`pgl_core::comfort::pad_part`) where the player never changed those keys.
    fn set_pad_support(&self, _on: bool) -> Outcome {
        Outcome::Done
    }
    /// „Gra w sieci LAN” for every game: core's marker in the data folder and our
    /// gamepad mod synced in every game at once (with the pad off, LAN alone keeps the jar).
    fn set_lan_support(&self, _on: bool) -> Outcome {
        Outcome::Done
    }
    /// „Podzielony ekran” of a game of the player's own (`on`: offered to split sessions), the
    /// marker [`NO_SPLIT_FILE`] in its folder.
    fn set_split(&self, _id: &str, _on: bool) -> Outcome {
        Outcome::Done
    }
    /// Packs v2: game `id` of a retired ready pack becomes the player's own in place, keeping its
    /// `title`, with the one-time note [`RETIRED_NOTE_FILE`] beside it.
    fn make_retired(&self, _id: &str, _title: &str) -> Outcome {
        Outcome::Done
    }
    /// The one-time notes of [`InstanceStore::make_retired`] removed (Moje gry has shown them).
    fn forget_retired_notes(&self) {}
    /// „Ikona” of game `id` (a game of the player's own): the mark on a colour, or a picture cropped to its middle square and
    /// scaled to [`super::ICON_SIDE`]; kept beside the game ([`ICON_FILE`], [`ICON_PNG`]).
    fn set_icon(&self, _id: &str, _icon: &super::IconPick) -> Outcome {
        Outcome::Done
    }
    /// Keeps a Modrinth modpack's own icon beside game `id` ([`MODRINTH_ICON_PNG`]), replacing the copy kept before;
    /// it shows only while the game has no pick of the player's own.
    fn keep_modrinth_icon(&self, _id: &str, _icon: &ModrinthIcon) -> Outcome {
        Outcome::Done
    }
    /// Game `id`'s kept Modrinth icon and whether it wears it („Ikona z Modrintha” on Ikona's page).
    fn modrinth_icon(&self, _id: &str) -> Option<(IconPixels, bool)> {
        None
    }
    /// Removes instance `id` with its worlds, mods and settings (the default too: it is then never
    /// made again).
    fn remove(&self, id: &str) -> Outcome;
    /// „Zrób z tego swoją grę”: a game of the player's own copied from game `id` (a ready
    /// pack's), named „<its name> (moja)”, with every world, setting and
    /// mod; `id` itself is never touched. Copied into a hidden folder first and renamed into
    /// place: half copied is not made. Its id.
    fn copy_own(&self, id: &str) -> Result<String, String>;
    /// „Duplikuj” (batch B): a game of the player's own copied from game `id`, named „<its name> (kopia)”, with its
    /// settings, mods and config, its worlds only when `worlds`; never its logs, crash files or split players'
    /// folders. Made as [`Instances::copy_own`] is (hidden folder, then renamed: half copied is not made). Its id.
    fn duplicate(&self, id: &str, worlds: bool) -> Result<String, String>;
    /// Note 17's migration: ready pack game `id`, changed by the player, becomes his own pack in
    /// place (same id and folder), named „<its name> (moja)”; the pack's sync memory and
    /// activation marker go.
    fn make_own(&self, _id: &str) -> Outcome {
        Outcome::Done
    }
    /// The own-pack copies a run left half made (`.pgl-copy-*` directly under `instances/`,
    /// real folders older than `started`) removed (review 7); nothing else.
    fn clean_orphans(&self, _started: std::time::SystemTime) {}
    /// Whether game `id` is listed (the default also while it is still to be made).
    fn exists(&self, id: &str) -> bool {
        (self.instances().ok().into_iter().flatten()).any(|i| i.id == id)
    }
    /// The ready pack game `id` was made for (`None`: the default, an own game, no such game).
    fn pack_of(&self, id: &str) -> Option<String> {
        (self.instances().ok()?.into_iter())
            .find(|i| i.id == id)
            .and_then(|i| i.pack)
    }
}

/// The files of the default instance's game folder a new instance starts with: the player's
/// options (controls, sound, language). Never the server list or its seed marker: a new game
/// of any kind starts with only our server (`servers::seed_default`); the player's other servers come through
/// „Dodaj z zachowanych”.
pub const COPIED: [&str; 1] = ["options.txt"];

/// The real instances of the data folder.
pub struct GameInstances {
    dirs: GameDirs,
    lang: Arc<LangCell>,
}

impl GameInstances {
    pub fn new(dirs: GameDirs, lang: Arc<LangCell>) -> Self {
        Self { dirs, lang }
    }

    /// A copy of game `id` as a game of the player's own named `title`: everything (`duplicate` `None`, „Zrób z
    /// tego swoją grę”) or, for „Duplikuj” (`Some(worlds)`), its settings, mods and config with its worlds only
    /// when asked, never its logs, crash reports, JVM crash files or split players' folders. Copied into hidden
    /// folders and renamed into place; half copied is not made. The copy's id, or why not (plain words).
    fn copy_instance(
        &self,
        id: &str,
        title: String,
        duplicate: Option<bool>,
    ) -> Result<String, String> {
        let layout = self.dirs.layout();
        let mut cfg = instance::load(layout, id).map_err(|e| e.to_string())?;
        let src = layout.instance(id).map_err(|e| e.to_string())?;
        let new = self.fresh_id(&title)?;
        let skip = |rel: &Path| match duplicate {
            None => false,
            Some(worlds) => duplicate_skips(rel, worlds),
        };

        let dst = layout.instance(&new).map_err(|e| e.to_string())?;
        let (from_pack, from_minecraft) = (cfg.pack.clone(), cfg.minecraft.clone());
        cfg.name = new.clone();
        cfg.pack = None;
        cfg.title = Some(title);
        // Hidden names `instance::list` never lists; beside the destination, so the rename stays
        // on one file system.
        let tmp = |dir: &Path| {
            let name = dir.file_name().map(|n| n.to_string_lossy().into_owned());
            dir.with_file_name(format!(".pgl-copy-{}", name.unwrap_or_default()))
        };
        let own = self.dirs.own(id).filter(|o| o.is_dir());
        let own_dst = own.as_ref().and_then(|_| self.dirs.own(&new));
        let mut made: Vec<PathBuf> = Vec::new();
        let done = (|| -> Result<(), String> {
            // The dev build's own folder (its game folder) first, the instance folder last: the
            // copy is listed only once everything is in place.
            if let (Some(from), Some(to)) = (&own, &own_dst) {
                let t = tmp(to);
                let _ = remove_own(&t);
                made.push(t.clone());
                copy_tree_except(from, &t, Path::new(""), &skip).map_err(|e| e.to_string())?;
                forget_pack_markers(&t);
                std::fs::rename(&t, to).map_err(|e| e.to_string())?;
                made.push(to.clone());
            }
            let t = tmp(&dst);
            let _ = remove_own(&t);
            made.push(t.clone());
            copy_tree_except(&src, &t, Path::new(""), &skip).map_err(|e| e.to_string())?;
            // A pack made the player's own follows its pack to newer versions; a duplicate
            // („Duplikuj”) stays where it is.
            match (duplicate, &from_pack) {
                (None, Some(pack)) => remember_origin(&src, &t, pack, &from_minecraft),
                (Some(_), _) => {
                    let _ = std::fs::remove_file(t.join(pgl_core::packmove::ORIGIN));
                }
                (None, None) => {}
            }
            forget_pack_markers(&t);
            cfg.validate().map_err(|e| e.to_string())?;
            let text = toml::to_string(&cfg).map_err(|e| e.to_string())?;
            pgl_core::write_atomic(&t.join(instance::CONFIG_FILE), text.as_bytes(), 0o644)
                .map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(t.join(RETIRED_NOTE_FILE));
            std::fs::rename(&t, &dst).map_err(|e| e.to_string())?;
            Ok(())
        })();
        if let Err(why) = done {
            // Half copied is not made: what was put down goes, the original was only read.
            for dir in made.iter().rev() {
                let _ = remove_own(dir);
            }
            return Err(why);
        }
        Ok(new)
    }

    fn say(&self, pl: &str, en: &str) -> String {
        match self.lang.get() {
            Lang::Pl => pl.into(),
            Lang::En => en.into(),
        }
    }

    /// A new instance: an id from `base` (one whose own folder outside `instances/` is still
    /// there, a removal that failed half-way, is taken too: a new instance never starts with an
    /// old one's worlds or mods), its settings from `cfg`, a copy of [`COPIED`] from
    /// [`Self::copy_source`]. Half made is not made.
    fn make(&self, base: &str, cfg: impl FnOnce(&str) -> InstanceConfig) -> Result<String, String> {
        let layout = self.dirs.layout();
        let id = self.fresh_id(base)?;
        instance::create(layout, &cfg(&id)).map_err(|e| e.to_string())?;
        let copied = (|| -> Result<(), String> {
            let to = self.dirs.game(&id)?;
            std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
            let Some(source) = self.copy_source(&id) else {
                return Ok(());
            };
            let from = self.dirs.game(&source)?;
            for name in COPIED {
                let src = from.join(name);
                // Only plain files: a link in the player's folder is not followed into the copy.
                if std::fs::symlink_metadata(&src).is_ok_and(|m| m.is_file()) {
                    let mut bytes = std::fs::read(&src).map_err(|e| e.to_string())?;
                    // The other game's resource pack files are not in this one: its list starts with none (a modpack's
                    // own `options.txt` then sets the author's, and nothing of the player's other game switches on a
                    // pack file of the same name). Built-in packs and every other line stay.
                    if name == "options.txt"
                        && let Ok(cfg) = instance::load(layout, &id)
                        && let era = pgl_core::packopts::era(&cfg.minecraft)
                        && era != pgl_core::packopts::Era::TexturePacks
                        && pgl_core::packopts::resource_packs(&bytes, era)
                            .is_ok_and(|f| !f.is_empty())
                        && let Ok(cleared) =
                            pgl_core::packopts::with_resource_packs(&bytes, era, &[])
                    {
                        bytes = cleared;
                    }
                    pgl_core::write_atomic(&to.join(name), &bytes, 0o644)
                        .map_err(|e| e.to_string())?;
                }
            }
            Ok(())
        })();
        // Comfortable first settings for how it will be played (packs v2; never over a value the
        // player changed in the copied options): a failure is the settings', not the game's.
        if copied.is_ok()
            && let Ok(to) = self.dirs.game(&id)
        {
            let host = pgl_core::host::HostInfo::detect();
            let profile = pgl_core::comfort::select(
                pgl_core::pad::globally_wanted(layout.root()),
                host.is_steam_deck,
                host.gaming_mode,
            );
            let pairs = pgl_core::comfort::defaults(profile, host.total_ram_mb);
            if let Err(e) = pgl_core::comfort::write(&to, &pairs) {
                eprintln!("instances: comfortable defaults for {id}: {e}");
            }
        }
        if let Err(why) = copied {
            // Half made is not made: nothing of it stays.
            let _ = instance::remove(layout, &id);
            if let Some(own) = self.dirs.own(&id) {
                let _ = remove_own(&own);
            }
            return Err(self.say(
                &format!("Nie udało się utworzyć nowej gry: {why}"),
                &format!("The new game could not be made: {why}"),
            ));
        }
        Ok(id)
    }

    /// The game a new instance `new` takes [`COPIED`] from: the default while it exists; without it
    /// (removed, or not made yet) the game played last (its newest game log); none played: none.
    fn copy_source(&self, new: &str) -> Option<String> {
        let layout = self.dirs.layout();
        let names = instance::list(layout).ok()?;
        if names.iter().any(|n| n == DEFAULT_INSTANCE) {
            return Some(DEFAULT_INSTANCE.into());
        }
        (names.into_iter())
            .filter(|n| n != new)
            .filter_map(|n| Some((crate::backend::last_played(layout, &n)?, n)))
            .max()
            .map(|(_, n)| n)
    }

    /// An id from `base` no instance has, nor a left-over own folder outside `instances/` (a
    /// removal that failed half-way), nor a copy in progress.
    fn fresh_id(&self, base: &str) -> Result<String, String> {
        let layout = self.dirs.layout();
        let mut taken = instance::list(layout).map_err(|e| e.to_string())?;
        loop {
            let id = instance::new_id(base, &taken);
            let left = (self.dirs.own(&id)).is_some_and(|o| std::fs::symlink_metadata(o).is_ok())
                || (layout.instance(&id)).is_ok_and(|d| std::fs::symlink_metadata(d).is_ok());
            match left && !taken.contains(&id) {
                true => taken.push(id),
                false => return Ok(id),
            }
        }
    }

    /// Our gamepad mod in instance `id`'s game folder by the rule every Play keeps
    /// (`pgl_core::pad`): there where it fits and the player wants it, else not.
    fn sync_pad(&self, id: &str) -> Outcome {
        let layout = self.dirs.layout();
        let Ok(cfg) = instance::load(layout, id) else {
            return Outcome::Done;
        };
        // Core's rule, as Play syncs: the game's real loader (Quilt by the Fabric version it provides, NeoForge its
        // own jar), in this game's folder.
        let synced = (self.dirs.game(id)).and_then(|g| {
            pgl_core::pad::sync_instance_in(layout, &cfg, &g.join("mods"))
                .map_err(|e| e.to_string())
        });
        match synced {
            Ok(_) => Outcome::Done,
            Err(why) => Outcome::Failed(self.say(
                &format!("Nie udało się zmienić Playergency Pad: {why}"),
                &format!("Playergency Pad could not be changed: {why}"),
            )),
        }
    }

    fn entry(&self, id: &str) -> Instance {
        let layout = self.dirs.layout();
        let cfg = instance::load(layout, id).ok();
        let pack = cfg.as_ref().and_then(|c| c.pack.clone());
        let dir = layout.instance(id).ok();
        let retired_note = (dir.as_ref())
            .is_some_and(|d| std::fs::symlink_metadata(d.join(RETIRED_NOTE_FILE)).is_ok());
        let follows = (dir.as_ref())
            .filter(|_| pack.is_none())
            .and_then(|d| pgl_core::packmove::Origin::load(d))
            .map(|o| o.pack);
        let moved_note = (dir.as_ref())
            .and_then(|d| pgl_core::packmove::Moved::load(d))
            .map(|m| moved_text(&m));
        let no_split = (dir.as_ref())
            .is_some_and(|d| std::fs::symlink_metadata(d.join(NO_SPLIT_FILE)).is_ok());
        let title = cfg.as_ref().and_then(|c| c.title.clone());
        // A VR game (made from a VR pack, or a copy that follows one) has no pad mod and no split screen to switch.
        let vr = (pack.as_deref().or(follows.as_deref())).is_some_and(super::packs::is_vr);
        let pad = cfg.as_ref().filter(|_| !vr).and_then(|c| {
            // A NeoForge game has its own jar (`pad::fits_instance`, neoforge part 3: Mody said „tylko 26.3, 26.4” there).
            pgl_core::pad::fits_instance(layout, c)
                // The pad's features in this game (not whether the jar is there: LAN play keeps it with the pad off).
                .then(|| (layout.instance(id)).is_ok_and(|d| pgl_core::pad::pad_active(&d)))
        });
        Instance {
            id: id.to_string(),
            name: match &title {
                Some(t) => Text::new(t, t),
                None => display_name(id, pack.as_deref()),
            },
            own: title.is_some(),
            pad,
            voice_chat: (self.dirs.game(id).ok())
                .is_some_and(|g| pgl_core::voicechat::present(&g.join("mods"))),
            minecraft: cfg
                .as_ref()
                .map(|c| c.minecraft.clone())
                .unwrap_or_default(),
            loader: cfg.as_ref().map_or(Loader::Fabric, Loader::of),
            neoforge_beta: (cfg.as_ref())
                .and_then(|c| c.neoforge.as_deref())
                .is_some_and(pgl_core::neoforge::is_beta),
            mods: self
                .dirs
                .game(id)
                .map_or(0, |g| count_mods(&g.join("mods"))),
            last_played: crate::backend::last_played(layout, id)
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs()),
            split: pad.map(|_| !no_split),
            pack,
            retired_note,
            follows,
            moved_note,
            made: (layout.instance(id)).is_ok_and(|d| d.is_dir()),
            icon: dir.as_deref().map(read_icon).unwrap_or_default(),
        }
    }
}

/// The colour a game of the player's own picked for its icon (`colour:<id>` of [`crate::theme::ICON_COLOURS`], the
/// file's whole text), in `instances/<id>/`: beside the game, not in its `instance.toml` (an older launcher refuses
/// fields it does not know). Any other text (a ready logo's name from before: `grass`, `sword`, …) is no
/// pick: the game wears its Modrinth icon when one is kept, else its default colour.
pub const ICON_FILE: &str = "pgl-icon";
/// What [`ICON_FILE`] holds before a colour's id.
pub const ICON_COLOUR_PREFIX: &str = "colour:";
/// The player's own logo, [`ICON_SIDE`]² PNG, in `instances/<id>/`; it wins over [`ICON_FILE`] (only one is kept).
pub const ICON_PNG: &str = "pgl-icon.png";
/// The biggest picture „Wgraj własną ikonę” reads, in bytes.
pub const ICON_MAX_BYTES: u64 = 32 * 1024 * 1024;

/// A Modrinth modpack's own icon as this launcher re-drew it ([`ICON_SIDE`]² PNG of ours, never the downloaded bytes), in
/// `instances/<id>/`, kept apart from the player's pick: a colour or an upload never loses it,
/// and „Ikona z Modrintha” wears it again. Worn while the game has no pick of its own ([`ICON_FILE`], [`ICON_PNG`]).
pub const MODRINTH_ICON_PNG: &str = "pgl-icon-modrinth.png";
/// What [`MODRINTH_ICON_PNG`] came from and when it was last compared with Modrinth ([`ModrinthIconMeta`]).
pub const MODRINTH_ICON_META: &str = "pgl-icon-modrinth.toml";

/// Where a game's Modrinth icon came from (`instances/<id>/`[`MODRINTH_ICON_META`]).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModrinthIconMeta {
    /// The modpack's Modrinth project.
    pub project: String,
    /// Its `icon_url` when the copy was made.
    pub url: String,
    /// sha256 of the bytes downloaded (hex): a changed icon is told by its content, not only by its address.
    pub digest: String,
    /// When the copy was last compared with Modrinth (Unix seconds; [`super::upstream::ICON_RECHECK`]).
    pub checked: u64,
}

/// A Modrinth modpack's icon to keep beside a game: where it came from and its pixels ([`ICON_SIDE`]² RGBA).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModrinthIcon {
    pub meta: ModrinthIconMeta,
    pub pixels: IconPixels,
}

/// The icon kept in game folder `dir`: the player's picture, a colour picked, the Modrinth modpack's own icon, or the
/// default colour (nothing kept, or what is kept unreadable or from before the colours).
pub fn read_icon(dir: &Path) -> PackIcon {
    if let Some(px) = read_png_icon(&dir.join(ICON_PNG)) {
        return PackIcon::Custom(px);
    }
    match std::fs::read_to_string(dir.join(ICON_FILE)).map(|t| colour_of(&t)) {
        Ok(Some(id)) => PackIcon::Colour(id),
        _ => {
            read_png_icon(&dir.join(MODRINTH_ICON_PNG)).map_or(PackIcon::Default, PackIcon::Custom)
        }
    }
}

/// The colour [`ICON_FILE`]'s text names, `None` for anything else.
fn colour_of(text: &str) -> Option<&'static str> {
    let id = text.trim().strip_prefix(ICON_COLOUR_PREFIX)?;
    crate::theme::icon_colour(id).map(|c| c.id)
}

/// A kept [`ICON_SIDE`]² PNG of ours, `None` when it is missing or anything else.
fn read_png_icon(path: &Path) -> Option<IconPixels> {
    let bytes = std::fs::read(path).ok()?;
    let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()?;
    let img = img.to_rgba8();
    (img.width() == ICON_SIDE && img.height() == ICON_SIDE)
        .then(|| IconPixels(Arc::new(img.into_raw())))
}

/// The Modrinth icon kept in game folder `dir` and whether the game wears it (no pick of the player's own).
pub fn read_modrinth_icon(dir: &Path) -> Option<(IconPixels, bool)> {
    let px = read_png_icon(&dir.join(MODRINTH_ICON_PNG))?;
    let worn = read_icon(dir) == PackIcon::Custom(px.clone())
        && read_png_icon(&dir.join(ICON_PNG)).is_none();
    Some((px, worn))
}

/// Where the Modrinth icon kept in game folder `dir` came from (`None`: none kept, or the record unreadable).
pub fn read_modrinth_meta(dir: &Path) -> Option<ModrinthIconMeta> {
    toml::from_str(&std::fs::read_to_string(dir.join(MODRINTH_ICON_META)).ok()?).ok()
}

/// Writes the record of the Modrinth icon kept in game folder `dir` (its check time moved on, the picture as it is).
pub fn write_modrinth_meta(dir: &Path, meta: &ModrinthIconMeta) -> Result<(), String> {
    let text = toml::to_string(meta).map_err(|e| e.to_string())?;
    pgl_core::write_atomic(&dir.join(MODRINTH_ICON_META), text.as_bytes(), 0o644)
        .map_err(|e| e.to_string())
}

/// Keeps `icon` as game folder `dir`'s Modrinth icon, replacing the copy kept before; what the game wears is not
/// touched (a pick of the player's own still wins). The picture first, then its record: a record never names a
/// picture that is not there.
pub fn write_modrinth_icon(dir: &Path, icon: &ModrinthIcon) -> Result<(), String> {
    let img = image::RgbaImage::from_raw(ICON_SIDE, ICON_SIDE, icon.pixels.0.to_vec())
        .ok_or_else(|| "not a square icon".to_string())?;
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    pgl_core::write_atomic(&dir.join(MODRINTH_ICON_PNG), &png, 0o644).map_err(|e| e.to_string())?;
    write_modrinth_meta(dir, &icon.meta)
}

/// A picture file (PNG, JPEG or WebP, told by its content) as a logo: its middle square, scaled to [`ICON_SIDE`]
/// (a small pixel-art picture by whole pixels, so it stays sharp).
pub fn logo_from_file(path: &Path) -> Result<image::RgbaImage, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > ICON_MAX_BYTES {
        return Err(format!("{} MB", size / (1024 * 1024)));
    }
    // The player's own file: the image crate's usual limits (a big photo is fine).
    decode_icon(
        &std::fs::read(path).map_err(|e| e.to_string())?,
        image::Limits::default(),
    )
}

/// The largest side of a Modrinth modpack's icon decoded (a bigger one is refused before it is decoded).
pub const ICON_MAX_SIDE: u32 = 4096;

/// A Modrinth modpack's icon from the network (PNG, JPEG or WebP, told by its content) as a game's icon, as
/// [`logo_from_file`] makes one from an upload, but decoded with tight limits (side, memory): a picture that claims
/// to be huge is refused instead of filling the memory.
pub fn logo_from_bytes(bytes: &[u8]) -> Result<image::RgbaImage, String> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(ICON_MAX_SIDE);
    limits.max_image_height = Some(ICON_MAX_SIDE);
    limits.max_alloc = Some(256 << 20);
    decode_icon(bytes, limits)
}

/// A picture's bytes as an icon: only PNG, JPEG or WebP, decoded within `limits`, its middle square scaled to
/// [`ICON_SIDE`].
fn decode_icon(bytes: &[u8], limits: image::Limits) -> Result<image::RgbaImage, String> {
    if bytes.len() as u64 > ICON_MAX_BYTES {
        return Err(format!("{} MB", bytes.len() / (1024 * 1024)));
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    match reader.format() {
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP) => {}
        _ => return Err("not PNG, JPEG or WebP".into()),
    }
    reader.limits(limits);
    let img = reader.decode().map_err(|e| e.to_string())?.to_rgba8();
    let side = img.width().min(img.height());
    if side == 0 {
        return Err("empty picture".into());
    }
    let x = (img.width() - side) / 2;
    let y = (img.height() - side) / 2;
    let square = image::imageops::crop_imm(&img, x, y, side, side).to_image();
    let filter = if side < ICON_SIDE && ICON_SIDE.is_multiple_of(side) {
        image::imageops::FilterType::Nearest
    } else {
        image::imageops::FilterType::Lanczos3
    };
    Ok(image::imageops::resize(
        &square, ICON_SIDE, ICON_SIDE, filter,
    ))
}

/// The one-time note beside a game a retired ready pack left (packs v2): Moje gry says once that
/// the pack is no longer developed and the game was kept as the player's.
pub const RETIRED_NOTE_FILE: &str = "pgl-retired-pack";

/// The marker in `instances/<id>/` that keeps a game of the player's own out of split-screen
/// sessions (its „Podzielony ekran” switch in „Od Playergency” off).
pub const NO_SPLIT_FILE: &str = "pgl-no-split";

/// The name an instance is shown by: its pack's title, „Moja gra” for the default, else its id.
pub fn display_name(id: &str, pack: Option<&str>) -> Text {
    if let Some(p) = pack
        && let Some(found) = (packs::ready().unwrap_or_default().into_iter()).find(|x| x.id == p)
    {
        return found.title;
    }
    if let Some(p) = pack
        && let Some((_, title)) = packs::retired().into_iter().find(|(x, _)| x == p)
    {
        return title;
    }
    if id == DEFAULT_INSTANCE {
        return Text::new("Moja gra", "My game");
    }
    Text::new(id, id)
}

/// The enabled mods in `mods`: `.jar` files, our own gamepad mod not counted (the launcher puts it
/// in every game), nor a hidden file (the game does not load one; an update check's staged candidates,
/// `.pgl-staging.…jar`, made a card say „32 mody” for 18 while the check ran).
pub fn count_mods(mods: &Path) -> u32 {
    let Ok(entries) = std::fs::read_dir(mods) else {
        return 0;
    };
    let n = entries
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.ends_with(".jar")
                && !name.starts_with('.')
                && !name.starts_with(pgl_core::pad::PREFIX)
                && e.file_type().is_ok_and(|t| t.is_file())
        })
        .count();
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// What „Duplikuj” leaves out of a copy, by the path inside the instance (or the dev build's game folder): the
/// worlds unless asked for, the logs, the crash reports, the JVM's crash files and split players' folders.
pub fn duplicate_skips(rel: &Path, worlds: bool) -> bool {
    let name = rel
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let game = |n: &str| rel == Path::new(n) || rel == Path::new(".minecraft").join(n);
    pgl_core::crashfile::is_crash_file(&name)
        || (!worlds && game("saves"))
        || game("logs")
        || game("crash-reports")
        || (!worlds && game("backups"))
        || rel == Path::new("players")
}

/// Copies the folder `from` to `to` (which must not exist): files with their permissions, links as links (never
/// followed), folders recursively, leaving out what `skip` names (by the path under the copy's root, `rel` being
/// `from`'s).
fn copy_tree_except(
    from: &Path,
    to: &Path,
    rel: &Path,
    skip: &dyn Fn(&Path) -> bool,
) -> std::io::Result<()> {
    std::fs::create_dir(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let (src, dst, r) = (e.path(), to.join(e.file_name()), rel.join(e.file_name()));
        if skip(&r) {
            continue;
        }
        let kind = e.file_type()?;
        if kind.is_symlink() {
            pgl_core::os::fs::symlink(std::fs::read_link(&src)?, &dst)?;
        } else if kind.is_dir() {
            copy_tree_except(&src, &dst, &r, skip)?;
        } else if kind.is_file() {
            std::fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// A copy is no ready pack's: the pack's sync memory and activation marker (beside the
/// content record, anywhere under the copied folder's first two levels) do not come along.
/// The ready pack a game made the player's own came from, with the pins its folder was last brought to (its sync
/// memo), kept in `to` (`pgl_core::packmove::Origin`): the copy follows the pack to newer Minecraft versions, his
/// additions kept. A failed write is logged: the copy then stays on its version.
fn remember_origin(src: &Path, to: &Path, pack: &str, minecraft: &str) {
    let memo = super::modrinth::SyncMemo::load(src);
    let pins = (memo.synced.clone())
        .or_else(|| memo.judged_pins())
        .unwrap_or_default();
    let origin = pgl_core::packmove::Origin {
        pack: pack.to_string(),
        minecraft: minecraft.to_string(),
        pins,
    };
    if let Err(e) = origin.save(to) {
        eprintln!("library: the pack of {} not remembered: {e}", to.display());
    }
}

/// What a pack's last version move did, said once in Moje gry (`pgl_core::packmove::Moved`).
pub(crate) fn moved_text(m: &pgl_core::packmove::Moved) -> Text {
    let (from, to) = (&m.from, &m.to);
    let mut pl = format!("Przeniesiona na Minecraft {to}.");
    let mut en = format!("Moved to Minecraft {to}.");
    // The old version stays a game of its own (its name says the version).
    if let Some((_, name)) = &m.kept_game {
        pl.push_str(&format!(
            " Wersja {from} została w Bibliotece jako „{name}” – z Twoimi światami i serwerami."
        ));
        en.push_str(&format!(
            " The {from} version stays in the Library as “{name}” – with your worlds and servers."
        ));
    } else if !m.kept.is_empty() {
        pl.push_str(&format!(
            " Kopia światów z {from} jest w „Zachowanych światach”."
        ));
        en.push_str(&format!(
            " A copy of the {from} worlds is in “Kept worlds”."
        ));
    }
    if !m.dropped.is_empty() {
        let l = m.dropped.join(", ");
        pl.push_str(&format!(
            " Na {to} jeszcze ich nie ma: {l} – wrócą z aktualizacją."
        ));
        en.push_str(&format!(" Not on {to} yet: {l} – back in an update."));
    }
    if !m.disabled.is_empty() {
        let l = m.disabled.join(", ");
        pl.push_str(&format!(" Wyłączone (brak wersji na {to}): {l}."));
        en.push_str(&format!(" Switched off (no version for {to}): {l}."));
    }
    if !m.updated.is_empty() {
        let l = m.updated.join(", ");
        pl.push_str(&format!(" Zaktualizowane: {l}."));
        en.push_str(&format!(" Updated: {l}."));
    }
    Text::new(pl, en)
}

fn forget_pack_markers(dir: &Path) {
    let names = [
        super::modrinth::SYNC_MEMO,
        pgl_core::packact::MARKER,
        pgl_core::packact::RECORD,
    ];
    let mut dirs = vec![dir.to_path_buf()];
    if let Ok(rd) = std::fs::read_dir(dir) {
        dirs.extend(
            rd.flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.path()),
        );
    }
    for d in dirs {
        for n in names {
            let _ = std::fs::remove_file(d.join(n));
        }
    }
}

/// Removes a folder that is ours: a real folder (never a link), gone already is fine.
fn remove_own(dir: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(dir) {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(dir),
        Ok(_) => Err(std::io::Error::other(format!(
            "{} is not a folder",
            dir.display()
        ))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Deletes the game logs of `id` in `logs` (`<id>-<UTC>.log` exactly, never another instance's);
/// one that cannot be deleted stays (`backend::last_played` leaves it out).
fn remove_logs(logs: &Path, id: &str) {
    let Ok(entries) = std::fs::read_dir(logs) else {
        return;
    };
    for e in entries.flatten() {
        if crate::backend::is_game_log_of(&e.file_name().to_string_lossy(), id)
            && e.file_type().is_ok_and(|t| t.is_file())
        {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

impl InstanceStore for GameInstances {
    fn exists(&self, id: &str) -> bool {
        let layout = self.dirs.layout();
        (id == DEFAULT_INSTANCE && instance::default_wanted(layout))
            || instance::list(layout).is_ok_and(|n| n.iter().any(|n| n == id))
    }

    fn instances(&self) -> Result<Vec<Instance>, String> {
        let layout = self.dirs.layout();
        let names = instance::list(layout).map_err(|e| e.to_string())?;
        // The default first while it is there or still to be made (a first start: its first Play
        // makes it); once the player removed it, only what exists.
        let default = instance::default_wanted(layout).then_some(DEFAULT_INSTANCE);
        let others = names.iter().filter(|n| *n != DEFAULT_INSTANCE);
        Ok(default
            .into_iter()
            .chain(others.map(String::as_str))
            .map(|id| self.entry(id))
            .collect())
    }

    fn create(&self, pack: &Modpack, fabric_loader: Option<String>) -> Result<String, String> {
        let id = self.make(&pack.id, |id| InstanceConfig {
            fabric_loader,
            pack: Some(pack.id.clone()),
            ..InstanceConfig::new(id, &pack.minecraft)
        })?;
        if pack.vr {
            // A VR game (Vivecraft binds the VR controllers itself): our pad mod never goes in and split screen is not
            // offered. Core's own markers, so every pad sync and split pick sees it (`pgl_core::pad::wanted`).
            let marked = (self.dirs.layout().instance(&id))
                .map_err(|e| e.to_string())
                .and_then(|d| {
                    pgl_core::pad::set_wanted(&d, false).map_err(|e| e.to_string())?;
                    pgl_core::write_atomic(
                        &d.join(NO_SPLIT_FILE),
                        b"A VR game: no split screen.\n",
                        0o644,
                    )
                    .map_err(|e| e.to_string())
                });
            if let Err(why) = marked {
                let _ = self.remove(&id);
                return Err(why);
            }
        }
        Ok(id)
    }

    fn create_own(
        &self,
        title: &str,
        minecraft: &str,
        loader: Loader,
        version: Option<String>,
    ) -> Result<String, String> {
        let title = title.trim();
        if title.is_empty() {
            return Err(self.say("Podaj nazwę gry.", "Give the game a name."));
        }
        // As Wersja gry saves a loader: NeoForge's version is `neoforge` (no Fabric loader), every other is
        // `fabric_loader` of its kind (Quilt's; Ornithe's before 1.14 counts as Fabric's).
        let (fabric_loader, neoforge, forge) = match loader {
            Loader::NeoForge => (None, version, None),
            Loader::Forge => (None, None, version),
            _ => (version, None, None),
        };
        let id = self.make(title, |id| InstanceConfig {
            fabric_loader,
            loader: loader.kind(),
            neoforge,
            forge,
            title: Some(title.to_string()),
            ..InstanceConfig::new(id, minecraft)
        })?;
        // Our gamepad mod at once where it fits: the new game's folder has it from the start.
        // A failure here is not the game's: every Play syncs it again (and says so if it fails).
        let _ = self.sync_pad(&id);
        Ok(id)
    }

    fn set_pad(&self, id: &str, on: bool) -> Outcome {
        let layout = self.dirs.layout();
        let dir = match layout.instance(id) {
            Ok(d) if d.is_dir() => d,
            _ => {
                return Outcome::Failed(self.say(
                    "Najpierw zainstaluj tę grę (Graj).",
                    "Install this game first (Play).",
                ));
            }
        };
        if let Err(e) = pgl_core::pad::set_wanted(&dir, on) {
            return Outcome::Failed(self.say(
                &format!("Nie udało się zmienić Playergency Pad: {e}"),
                &format!("Playergency Pad could not be changed: {e}"),
            ));
        }
        self.sync_pad(id)
    }

    fn set_pad_support(&self, on: bool) -> Outcome {
        let layout = self.dirs.layout();
        if let Err(e) = pgl_core::pad::set_globally_wanted(layout.root(), on) {
            return Outcome::Failed(self.say(
                &format!("Nie udało się zmienić wsparcia pada: {e}"),
                &format!("Pad support could not be changed: {e}"),
            ));
        }
        let host = pgl_core::host::HostInfo::detect();
        let pad = pgl_core::comfort::pad_part(pgl_core::comfort::select(
            on,
            host.is_steam_deck,
            host.gaming_mode,
        ));
        let mut failed = None;
        for inst in self.instances().unwrap_or_default() {
            if !inst.made {
                continue;
            }
            if let Outcome::Failed(why) = self.sync_pad(&inst.id) {
                failed = Some(why);
            }
            if on
                && inst.pad.is_some()
                && let Ok(g) = self.dirs.game(&inst.id)
                && let Err(e) = pgl_core::comfort::write(&g, &pad)
            {
                eprintln!("instances: pad defaults for {}: {e}", inst.id);
            }
        }
        failed.map_or(Outcome::Done, Outcome::Failed)
    }

    fn set_lan_support(&self, on: bool) -> Outcome {
        let layout = self.dirs.layout();
        if let Err(e) = pgl_core::pad::set_lan_wanted(layout.root(), on) {
            return Outcome::Failed(self.say(
                &format!("Nie udało się zmienić gry w sieci LAN: {e}"),
                &format!("LAN play could not be changed: {e}"),
            ));
        }
        let mut failed = None;
        for inst in self.instances().unwrap_or_default() {
            if inst.made
                && let Outcome::Failed(why) = self.sync_pad(&inst.id)
            {
                failed = Some(why);
            }
        }
        failed.map_or(Outcome::Done, Outcome::Failed)
    }

    fn set_split(&self, id: &str, on: bool) -> Outcome {
        let Ok(dir) = self.dirs.layout().instance(id) else {
            return Outcome::Done;
        };
        let file = dir.join(NO_SPLIT_FILE);
        let done = if on {
            match std::fs::remove_file(&file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            }
        } else {
            pgl_core::write_atomic(&file, b"Not offered to split-screen sessions.\n", 0o644)
                .map_err(|e| e.to_string())
        };
        match done {
            Ok(()) => Outcome::Done,
            Err(e) => Outcome::Failed(self.say(
                &format!("Nie udało się zmienić podzielonego ekranu: {e}"),
                &format!("Split screen could not be changed: {e}"),
            )),
        }
    }

    fn make_retired(&self, id: &str, title: &str) -> Outcome {
        let layout = self.dirs.layout();
        let run = || -> Result<(), String> {
            let mut cfg = instance::load(layout, id).map_err(|e| e.to_string())?;
            if cfg.pack.is_none() {
                return Ok(());
            }
            let dir = layout.instance(id).map_err(|e| e.to_string())?;
            cfg.pack = None;
            cfg.title = Some(title.to_string());
            pgl_core::write_atomic(&dir.join(RETIRED_NOTE_FILE), title.as_bytes(), 0o644)
                .map_err(|e| e.to_string())?;
            instance::save(layout, &cfg).map_err(|e| e.to_string())?;
            forget_pack_markers(&dir);
            if let Some(own) = self.dirs.own(id) {
                forget_pack_markers(&own);
            }
            Ok(())
        };
        match run() {
            Ok(()) => Outcome::Done,
            Err(why) => Outcome::Failed(why),
        }
    }

    fn keep_modrinth_icon(&self, id: &str, icon: &ModrinthIcon) -> Outcome {
        match (self.dirs.layout().instance(id).map_err(|e| e.to_string()))
            .and_then(|dir| write_modrinth_icon(&dir, icon))
        {
            Ok(()) => Outcome::Done,
            Err(why) => Outcome::Failed(self.say(
                &format!("Nie udało się zmienić ikony: {why}"),
                &format!("The icon could not be changed: {why}"),
            )),
        }
    }

    fn modrinth_icon(&self, id: &str) -> Option<(IconPixels, bool)> {
        read_modrinth_icon(&self.dirs.layout().instance(id).ok()?)
    }

    fn set_icon(&self, id: &str, icon: &IconPick) -> Outcome {
        let layout = self.dirs.layout();
        let run = || -> Result<(), String> {
            let dir = layout.instance(id).map_err(|e| e.to_string())?;
            if !dir.is_dir() {
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            }
            let gone = |name: &str| match std::fs::remove_file(dir.join(name)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            };
            match icon {
                IconPick::Colour(id) => {
                    let Some(colour) = crate::theme::icon_colour(id) else {
                        return Err(id.clone());
                    };
                    let text = format!("{ICON_COLOUR_PREFIX}{}", colour.id);
                    pgl_core::write_atomic(&dir.join(ICON_FILE), text.as_bytes(), 0o644)
                        .map_err(|e| e.to_string())?;
                    gone(ICON_PNG)
                }
                // The Modrinth modpack's own icon again: the player's pick goes, the kept copy shows.
                IconPick::Modrinth => {
                    if read_png_icon(&dir.join(MODRINTH_ICON_PNG)).is_none() {
                        return Err("no Modrinth icon".into());
                    }
                    gone(ICON_PNG)?;
                    gone(ICON_FILE)
                }
                IconPick::File(path) => {
                    let img = logo_from_file(path)?;
                    let mut png = Vec::new();
                    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                        .map_err(|e| e.to_string())?;
                    pgl_core::write_atomic(&dir.join(ICON_PNG), &png, 0o644)
                        .map_err(|e| e.to_string())?;
                    gone(ICON_FILE)
                }
            }
        };
        match run() {
            Ok(()) => Outcome::Done,
            Err(why) => Outcome::Failed(self.say(
                &format!("Nie udało się zmienić ikony: {why}"),
                &format!("The icon could not be changed: {why}"),
            )),
        }
    }

    fn forget_retired_notes(&self) {
        for inst in self.instances().unwrap_or_default() {
            if let Ok(d) = self.dirs.layout().instance(&inst.id) {
                let _ = std::fs::remove_file(d.join(RETIRED_NOTE_FILE));
                let _ = std::fs::remove_file(d.join(pgl_core::packmove::MOVED));
            }
        }
    }

    fn pack_of(&self, id: &str) -> Option<String> {
        instance::load(self.dirs.layout(), id).ok()?.pack
    }

    fn clean_orphans(&self, started: std::time::SystemTime) {
        let dir = self.dirs.layout().instances();
        let Ok(rd) = std::fs::read_dir(&dir) else {
            return;
        };
        for e in rd.flatten() {
            if !e.file_name().to_string_lossy().starts_with(".pgl-copy-") {
                continue;
            }
            let path = e.path();
            let old = (std::fs::symlink_metadata(&path).ok())
                .filter(|m| m.is_dir())
                .and_then(|m| m.modified().ok())
                .is_some_and(|t| t < started);
            if old && let Err(why) = std::fs::remove_dir_all(&path) {
                eprintln!("library: {} left: {why}", path.display());
            }
        }
    }

    fn make_own(&self, id: &str) -> Outcome {
        let layout = self.dirs.layout();
        let run = || -> Result<(), String> {
            let mut cfg = instance::load(layout, id).map_err(|e| e.to_string())?;
            if cfg.pack.is_none() {
                return Ok(());
            }
            let title = format!(
                "{} {}",
                self.entry(id).name.get(self.lang.get()),
                self.say("(moja)", "(mine)")
            );
            let dir = layout.instance(id).map_err(|e| e.to_string())?;
            if let Some(pack) = &cfg.pack {
                remember_origin(&dir, &dir, pack, &cfg.minecraft);
            }
            cfg.pack = None;
            cfg.title = Some(title);
            instance::save(layout, &cfg).map_err(|e| e.to_string())?;
            forget_pack_markers(&dir);
            if let Some(own) = self.dirs.own(id) {
                forget_pack_markers(&own);
            }
            Ok(())
        };
        match run() {
            Ok(()) => Outcome::Done,
            Err(why) => Outcome::Failed(why),
        }
    }

    fn copy_own(&self, id: &str) -> Result<String, String> {
        let failed = |why: String| {
            self.say(
                &format!("Nie udało się zrobić własnej gry: {why}"),
                &format!("Your own game could not be made: {why}"),
            )
        };
        let title = format!(
            "{} {}",
            self.entry(id).name.get(self.lang.get()),
            self.say("(moja)", "(mine)")
        );
        self.copy_instance(id, title, None).map_err(failed)
    }

    fn duplicate(&self, id: &str, worlds: bool) -> Result<String, String> {
        let failed = |why: String| {
            self.say(
                &format!("Nie udało się zduplikować gry: {why}"),
                &format!("The game could not be duplicated: {why}"),
            )
        };
        let title = format!(
            "{} {}",
            self.entry(id).name.get(self.lang.get()),
            self.say("(kopia)", "(copy)")
        );
        self.copy_instance(id, title, Some(worlds)).map_err(failed)
    }

    fn remove(&self, id: &str) -> Outcome {
        // Its own folder first (the dev build's kept session: worlds, mods): one left over would
        // come back to a new instance with the same id. Failing here leaves the instance listed,
        // to be removed again.
        if let Some(own) = self.dirs.own(id)
            && let Err(e) = remove_own(&own)
        {
            return Outcome::Failed(self.say(
                &format!("Nie udało się usunąć folderu {}: {e}", own.display()),
                &format!("The folder {} could not be removed: {e}", own.display()),
            ));
        }
        let removed = instance::remove(self.dirs.layout(), id);
        // Its game logs go with it (also when its folder was gone already): a new instance that
        // gets the same id again starts with no "last played".
        if instance::valid_name(id)
            && (self.dirs.layout().instance(id))
                .is_ok_and(|d| std::fs::symlink_metadata(d).is_err())
        {
            remove_logs(&self.dirs.layout().logs(), id);
        }
        if let Err(e) = removed {
            return Outcome::Failed(self.say(
                &format!("Nie udało się usunąć: {e}"),
                &format!("It could not be removed: {e}"),
            ));
        }
        Outcome::Done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cards_mod_count_is_the_jars_the_game_loads() {
        let dir = tempfile::tempdir().unwrap();
        let pad = format!("{}26.3.jar", pgl_core::pad::PREFIX);
        for name in [
            "sodium.jar",
            "lithium.jar",
            "off.jar.disabled",
            ".pgl-staging.42.0.sodium-new.jar",
            pad.as_str(),
        ] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        std::fs::create_dir(dir.path().join("folder.jar")).unwrap();
        assert_eq!(count_mods(dir.path()), 2);
        assert_eq!(count_mods(&dir.path().join("none")), 0);
    }
    use crate::library::servers;

    fn dev_game(layout: &Layout, id: &str) -> PathBuf {
        let base = layout.root().join("dev");
        if id == DEFAULT_INSTANCE {
            base.join("home/minecraft")
        } else {
            base.join("instances").join(id).join("home/minecraft")
        }
    }

    fn dev_own(layout: &Layout, id: &str) -> Option<PathBuf> {
        Some(layout.root().join("dev/instances").join(id))
    }

    fn pack(id: &str) -> Modpack {
        packs::ready()
            .unwrap()
            .into_iter()
            .find(|p| p.id == id)
            .unwrap()
    }

    /// A copied file as a new game gets it: `options.txt` with this machine's comfortable first
    /// settings (`pgl_core::comfort`), the rest as it was.
    fn comforted(name: &str, bytes: Vec<u8>) -> Vec<u8> {
        if name != "options.txt" {
            return bytes;
        }
        let host = pgl_core::host::HostInfo::detect();
        let profile = pgl_core::comfort::select(true, host.is_steam_deck, host.gaming_mode);
        let pairs = pgl_core::comfort::defaults(profile, host.total_ram_mb);
        pgl_core::comfort::merge(&String::from_utf8(bytes).unwrap(), &pairs).into_bytes()
    }

    fn store(dir: &Path, dev: bool) -> GameInstances {
        let layout = Layout::new(dir);
        let dirs = if dev {
            GameDirs::new(layout, dev_game, dev_own)
        } else {
            GameDirs::core(layout)
        };
        GameInstances::new(dirs, Arc::new(LangCell::default()))
    }

    /// A ready pack's game made the player's own (note 17's migration, „Zrób z tego swoją grę”) remembers the pack
    /// and the pins its folder was at, so it follows the pack to newer Minecraft versions (`pgl_core::packmove`); a
    /// duplicate („Duplikuj”) does not.
    #[test]
    fn a_pack_made_the_players_own_remembers_its_pack_and_a_duplicate_does_not() {
        use pgl_core::packmove::{ORIGIN, Origin};
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), false);
        let layout = s.dirs.layout().clone();
        let memo = br#"{"judged":"26.3;AAAAAAAA=a1,","skipped":[],"synced":{"AAAAAAAA":"a1"}}"#;
        let mut ids = Vec::new();
        for p in ["split", "shadery"] {
            let id = s.create(&pack(p), Some("0.20.1".into())).unwrap();
            std::fs::write(
                layout
                    .instance(&id)
                    .unwrap()
                    .join(super::super::modrinth::SYNC_MEMO),
                memo,
            )
            .unwrap();
            ids.push(id);
        }
        let want = |pack: &str| Origin {
            pack: pack.into(),
            minecraft: packs::PACKS_MINECRAFT.into(),
            pins: [("AAAAAAAA".to_string(), "a1".to_string())].into(),
        };
        assert_eq!(s.make_own(&ids[0]), Outcome::Done);
        assert_eq!(
            Origin::load(&layout.instance(&ids[0]).unwrap()),
            Some(want("split"))
        );
        let copy = s.copy_own(&ids[1]).unwrap();
        assert_eq!(
            Origin::load(&layout.instance(&copy).unwrap()),
            Some(want("shadery"))
        );
        assert!(
            Origin::load(&layout.instance(&ids[1]).unwrap()).is_none(),
            "the ready pack itself has none"
        );
        let dup = s.duplicate(&ids[0], false).unwrap();
        assert!(!layout.instance(&dup).unwrap().join(ORIGIN).exists());
    }

    /// Packs v2: a game of a retired pack becomes the player's own in place, keeping its title
    /// and everything in it, with a one-time note that goes once Moje gry has shown it.
    #[test]
    fn a_retired_packs_game_is_kept_as_the_players_own_with_its_title() {
        for dev in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let s = store(dir.path(), dev);
            let layout = s.dirs.layout().clone();
            let mut cfg = InstanceConfig::new("deck", "26.3");
            cfg.pack = Some("deck".into());
            instance::create(&layout, &cfg).unwrap();
            let game = s.dirs.game("deck").unwrap();
            std::fs::create_dir_all(game.join("saves/Świat")).unwrap();
            let entry = |s: &GameInstances| {
                (s.instances().unwrap().into_iter())
                    .find(|i| i.id == "deck")
                    .unwrap()
            };
            // Before: named from the retired list (no ready pack has the id any more).
            assert_eq!(entry(&s).name.get(Lang::Pl), "Steam Deck i pad");
            assert_eq!(s.make_retired("deck", "Steam Deck i pad"), Outcome::Done);
            let e = entry(&s);
            assert!(e.own && e.pack.is_none() && e.retired_note, "{e:?}");
            assert_eq!(e.name.get(Lang::Pl), "Steam Deck i pad");
            assert!(game.join("saves/Świat").is_dir());
            s.forget_retired_notes();
            assert!(!entry(&s).retired_note);
            // Twice is once: an own game is left alone.
            assert_eq!(s.make_retired("deck", "x"), Outcome::Done);
            assert_eq!(entry(&s).name.get(Lang::Pl), "Steam Deck i pad");
        }
    }

    /// Packs v2: a new pack game gets the comfortable defaults; the copied options' own values stay.
    #[test]
    fn a_new_game_gets_comfortable_defaults_over_vanilla_values_only() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), false);
        let layout = s.dirs.layout().clone();
        instance::create(&layout, &InstanceConfig::new(DEFAULT_INSTANCE, "26.3")).unwrap();
        let main = s.dirs.game(DEFAULT_INSTANCE).unwrap();
        std::fs::create_dir_all(&main).unwrap();
        std::fs::write(
            main.join("options.txt"),
            "autoJump:false\nrenderDistance:20\n",
        )
        .unwrap();
        let id = s.create(&pack("split"), None).unwrap();
        let text = std::fs::read_to_string(s.dirs.game(&id).unwrap().join("options.txt")).unwrap();
        assert!(text.contains("autoJump:true\n"), "{text}");
        assert!(text.contains("renderDistance:20\n"), "{text}");
        assert!(text.contains("onboardAccessibility:false\n"), "{text}");
    }

    /// A new game used to take the servers of other games: a new game (Nowa gra, our pack, a Modrinth pack's game, which all go through
    /// `make`) took the default game's server list, so it opened with servers of other games. It starts with no list
    /// and no marker; our server is then put there alone.
    #[test]
    fn a_new_game_of_any_kind_starts_with_only_our_server() {
        for dev in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let s = store(dir.path(), dev);
            let layout = s.dirs.layout().clone();
            instance::create(&layout, &InstanceConfig::new(DEFAULT_INSTANCE, "26.3")).unwrap();
            let main = s.dirs.game(DEFAULT_INSTANCE).unwrap();
            // The default holds a list (not ours alone) and a marker.
            std::fs::create_dir_all(&main).unwrap();
            std::fs::write(main.join(servers::FILE), b"mc.hypixel.net").unwrap();
            std::fs::write(main.join(servers::SEED_MARKER), "added\n").unwrap();
            // The default switches on a pack file of its own: the new games' lists start without it.
            std::fs::write(
                main.join("options.txt"),
                "autoJump:true\nresourcePacks:[\"vanilla\",\"file/Mine.zip\"]\n",
            )
            .unwrap();
            let own = s.create_own("Nowa", "26.3", Loader::Vanilla, None).unwrap();
            let neo = s
                .create_own("Paczka", "26.3", Loader::NeoForge, Some("26.3.1".into()))
                .unwrap();
            let pack = s.create(&pack("split"), None).unwrap();
            for id in [own, neo, pack] {
                let game = s.dirs.game(&id).unwrap();
                assert!(!game.join(servers::FILE).exists(), "{id}");
                assert!(!game.join(servers::SEED_MARKER).exists(), "{id}");
                assert_eq!(servers::seed_default(&game), Ok(servers::Seeded::Added));
                let options = std::fs::read_to_string(game.join("options.txt")).unwrap();
                assert!(
                    options.contains("resourcePacks:[\"vanilla\"]\n"),
                    "{id}: {options}"
                );
                assert!(options.contains("autoJump:true\n"), "{id}: {options}");
            }
            // The default's own list is untouched.
            assert_eq!(
                std::fs::read(main.join(servers::FILE)).unwrap(),
                b"mc.hypixel.net"
            );
        }
    }

    #[test]
    fn a_pack_becomes_an_instance_with_the_players_options_and_no_servers() {
        for dev in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let s = store(dir.path(), dev);
            let layout = s.dirs.layout().clone();
            instance::create(&layout, &InstanceConfig::new(DEFAULT_INSTANCE, "26.3")).unwrap();
            let main = s.dirs.game(DEFAULT_INSTANCE).unwrap();
            std::fs::create_dir_all(main.join("mods")).unwrap();
            std::fs::create_dir_all(main.join("saves/Świat")).unwrap();
            std::fs::write(main.join("options.txt"), "autoJump:true\n").unwrap();
            std::fs::write(main.join(servers::FILE), b"nbt").unwrap();
            std::fs::write(main.join(servers::SEED_MARKER), "removed\n").unwrap();
            std::fs::write(main.join("mods/playergency-pad-0.1.0.jar"), b"pad").unwrap();
            std::fs::write(main.join("mods/sodium.jar"), b"s").unwrap();

            let id = s.create(&pack("split"), Some("0.18.1".into())).unwrap();
            assert_eq!(id, "split");
            let cfg = instance::load(&layout, &id).unwrap();
            assert_eq!(cfg.pack.as_deref(), Some("split"));
            assert_eq!(cfg.minecraft, packs::PACKS_MINECRAFT);
            assert_eq!(cfg.fabric_loader.as_deref(), Some("0.18.1"));
            let game = s.dirs.game(&id).unwrap();
            for name in COPIED {
                assert_eq!(
                    std::fs::read(game.join(name)).unwrap(),
                    comforted(name, std::fs::read(main.join(name)).unwrap()),
                    "{name}"
                );
            }
            // Only those: no worlds, no mods, no servers of the default come along.
            assert!(!game.join("saves").exists() && !game.join("mods").exists());
            assert!(!game.join(servers::FILE).exists());
            assert!(!game.join(servers::SEED_MARKER).exists());
            // A second copy of the same pack gets an id of its own.
            assert_eq!(s.create(&pack("split"), None).unwrap(), "split-2");

            let list = s.instances().unwrap();
            let ids: Vec<_> = list.iter().map(|i| i.id.as_str()).collect();
            assert_eq!(ids, ["main", "split", "split-2"]);
            assert_eq!(list[0].name.pl, "Moja gra");
            assert_eq!(list[0].mods, 1, "the pad mod is not counted");
            assert_eq!(list[1].name.pl, "Lekka");
            assert_eq!(list[1].last_played, None);

            // Removing one takes its folders; never a path.
            assert_eq!(s.remove("split"), Outcome::Done);
            assert!(!layout.instance("split").unwrap().exists());
            if dev {
                assert!(!dir.path().join("dev/instances/split").exists());
            }
            assert!(matches!(s.remove("../main"), Outcome::Failed(_)));
            assert!(main.join("saves/Świat").is_dir());
            // The default goes like any other and is not listed again; the marker says so.
            assert_eq!(s.remove(DEFAULT_INSTANCE), Outcome::Done);
            assert!(!layout.instance(DEFAULT_INSTANCE).unwrap().exists());
            assert!(instance::default_removed(&layout));
            let ids: Vec<_> = (s.instances().unwrap().into_iter()).map(|i| i.id).collect();
            assert_eq!(ids, ["split-2"]);
            if dev {
                // The dev build's default lives in the session folder that holds every other
                // game's: that folder is never taken with it.
                let other = dir.path().join("dev/instances/split-2/home/minecraft");
                assert!(other.is_dir());
            } else {
                assert!(!main.exists());
            }
            assert_eq!(s.remove("split-2"), Outcome::Done);
            assert!(
                s.instances().unwrap().is_empty(),
                "no game at all, none made up"
            );
        }
    }

    #[test]
    fn a_dev_instance_goes_own_folder_first_and_a_left_over_one_is_never_reused() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), true);
        let layout = s.dirs.layout().clone();
        instance::create(&layout, &InstanceConfig::new(DEFAULT_INSTANCE, "26.3")).unwrap();
        // A folder left over from an earlier instance of that id: the new one takes the next id.
        let old = dir
            .path()
            .join("dev/instances/split/home/minecraft/saves/stary");
        std::fs::create_dir_all(&old).unwrap();
        let id = s.create(&pack("split"), None).unwrap();
        assert_eq!(id, "split-2");
        assert!(old.is_dir(), "never deleted on the way");
        assert!(!s.dirs.game(&id).unwrap().join("saves").exists());
        // An own folder that cannot be removed (here: a file where it should be) fails the
        // removal before the settings go: the instance stays listed, to be removed again.
        let own = dir.path().join("dev/instances").join(&id);
        std::fs::remove_dir_all(&own).unwrap();
        std::fs::write(&own, "x").unwrap();
        assert!(matches!(s.remove(&id), Outcome::Failed(_)));
        assert!(s.instances().unwrap().iter().any(|i| i.id == id));
        std::fs::remove_file(&own).unwrap();
        assert_eq!(s.remove(&id), Outcome::Done);
        assert!(!s.instances().unwrap().iter().any(|i| i.id == id));
    }

    #[test]
    fn the_default_is_listed_before_it_is_made_and_game_dirs_refuse_paths() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), false);
        let list = s.instances().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, DEFAULT_INSTANCE);
        assert_eq!(list[0].minecraft, "");
        for bad in ["../x", "", "a/b", "Main"] {
            assert!(s.dirs.game(bad).is_err(), "{bad}");
            assert_eq!(s.dirs.own(bad), None);
        }
        assert_eq!(
            s.dirs.game("main").unwrap(),
            dir.path().join("instances/main/.minecraft")
        );
    }

    #[test]
    fn a_removed_instances_logs_go_with_it_and_a_reused_id_starts_unplayed() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), false);
        let layout = s.dirs.layout().clone();
        instance::create(&layout, &InstanceConfig::new(DEFAULT_INSTANCE, "26.3")).unwrap();
        let id = s.create(&pack("split"), None).unwrap();
        std::fs::create_dir_all(layout.logs()).unwrap();
        let logs = layout.logs();
        for name in [
            "split-20261126-101010.log",
            "split-2-20261126-101010.log",
            "main-20261126-101010.log",
            "launcher.log",
        ] {
            std::fs::write(logs.join(name), "x").unwrap();
        }
        assert_eq!(s.remove(&id), Outcome::Done);
        assert!(!logs.join("split-20261126-101010.log").exists());
        for kept in [
            "split-2-20261126-101010.log",
            "main-20261126-101010.log",
            "launcher.log",
        ] {
            assert!(logs.join(kept).exists(), "{kept}");
        }
        // Made again under the same id: never played.
        assert_eq!(s.create(&pack("split"), None).unwrap(), id);
        let list = s.instances().unwrap();
        assert_eq!(list.iter().find(|i| i.id == id).unwrap().last_played, None);
    }

    #[test]
    fn a_log_older_than_the_instance_is_not_its_last_game_and_a_settings_save_keeps_it() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), false);
        let layout = s.dirs.layout().clone();
        std::fs::create_dir_all(layout.logs()).unwrap();
        // Left over from an older instance of the same id (a removal that could not delete it).
        let old = std::fs::File::create(layout.logs().join("shadery-20261120-101010.log")).unwrap();
        old.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(86_400))
            .unwrap();
        let cfg = InstanceConfig::new("shadery", "26.3");
        instance::create(&layout, &cfg).unwrap();
        let born = std::fs::metadata(layout.instance("shadery").unwrap())
            .unwrap()
            .created();
        let played = |id: &str| {
            let list = s.instances().unwrap();
            list.iter().find(|i| i.id == id).unwrap().last_played
        };
        if born.is_ok() {
            assert_eq!(
                played("shadery"),
                None,
                "the old log is not this instance's"
            );
        }
        std::fs::write(layout.logs().join("shadery-20261126-101010.log"), "x").unwrap();
        assert!(played("shadery").is_some());
        // A settings save writes instance.toml again: the game played stays played.
        std::thread::sleep(std::time::Duration::from_millis(20));
        instance::save(&layout, &cfg).unwrap();
        assert!(played("shadery").is_some());
    }

    #[test]
    fn last_played_reads_only_the_instances_own_logs() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), false);
        let layout = s.dirs.layout().clone();
        for id in ["vanilla", "vanilla-plus"] {
            instance::create(&layout, &InstanceConfig::new(id, "26.3")).unwrap();
        }
        std::fs::create_dir_all(layout.logs()).unwrap();
        std::fs::write(layout.logs().join("vanilla-plus-20261126-101010.log"), "x").unwrap();
        let list = s.instances().unwrap();
        let of = |id: &str| list.iter().find(|i| i.id == id).unwrap().last_played;
        assert!(of("vanilla-plus").is_some());
        assert_eq!(of("vanilla"), None);
    }

    /// Our pad jar at a new game and on the switches follows the game's real loader, as Play's sync does
    /// (`pad::sync_instance`): a Quilt game by the Fabric version Quilt provides and only where its module lists
    /// Quilt (never by Quilt's own loader version taken as Fabric's), a NeoForge game its NeoForge jar on a released
    /// module at the pinned NeoForge. Switched off and on again, the jar follows.
    #[test]
    fn the_pad_jar_follows_the_games_real_loader() {
        use pgl_core::pad;
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), false);
        let layout = s.dirs.layout().clone();
        let has = |id: &str, file: &str| s.dirs.game(id).unwrap().join("mods").join(file).is_file();
        let mut neo_jars = 0;
        for mc in ["26.3", "26.4"] {
            // Quilt 0.30.2: as Fabric's version it would fit; Quilt provides a lower Fabric level until installed.
            let id = s
                .create_own(
                    &format!("Quilt {mc}"),
                    mc,
                    Loader::Quilt,
                    Some("0.30.2".into()),
                )
                .unwrap();
            let cfg = instance::load(&layout, &id).unwrap();
            let fits = pgl_core::quilt::with_our_mod(mc)
                && pad::applies(mc, cfg.fabric_level(&layout).as_deref());
            assert_eq!(has(&id, pad::FILE), fits, "Quilt {mc}");
            if mc == "26.4" {
                assert!(!has(&id, pad::FILE), "26.4's module lists no Quilt");
            }
            let Some(neo) = pgl_core::neoforge::pinned(mc) else {
                continue;
            };
            let id = s
                .create_own(&format!("Neo {mc}"), mc, Loader::NeoForge, Some(neo.into()))
                .unwrap();
            let Some(jar) = pad::neoforge_jar_on(mc, neo) else {
                continue;
            };
            neo_jars += 1;
            assert!(
                has(&id, jar.file()),
                "NeoForge {mc}: its jar from the start"
            );
            assert!(!has(&id, pad::FILE), "never the Fabric jar");
            assert_eq!(s.set_pad(&id, false), Outcome::Done);
            assert!(!has(&id, jar.file()), "NeoForge {mc}: pad off");
            assert_eq!(s.set_pad(&id, true), Outcome::Done);
            assert!(has(&id, jar.file()), "NeoForge {mc}: pad on again");
        }
        assert!(neo_jars > 0, "a released NeoForge module is checked");
    }

    /// `remove-default`'s open item: with „Moja gra” removed a new game takes the player's options
    /// and servers from the game played last; with nothing played, nothing.
    #[test]
    fn without_the_default_a_new_game_copies_the_game_played_last() {
        for dev in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let s = store(dir.path(), dev);
            let layout = s.dirs.layout().clone();
            instance::create(&layout, &InstanceConfig::new(DEFAULT_INSTANCE, "26.3")).unwrap();
            let a = s.create(&pack("split"), None).unwrap();
            let b = s
                .create_own("Druga", "26.3", Loader::Vanilla, None)
                .unwrap();
            for (id, opts) in [(&a, "old"), (&b, "new")] {
                let game = s.dirs.game(id).unwrap();
                std::fs::write(game.join("options.txt"), opts).unwrap();
            }
            assert_eq!(s.remove(DEFAULT_INSTANCE), Outcome::Done);

            // Never played: nothing is copied (and making the game does not fail).
            let none = s.create(&pack("split"), None).unwrap();
            let game = s.dirs.game(&none).unwrap();
            for name in COPIED {
                if name == "options.txt" {
                    // Only the comfortable first settings.
                    assert_eq!(
                        std::fs::read(game.join(name)).unwrap(),
                        comforted(name, Vec::new())
                    );
                    continue;
                }
                assert!(!game.join(name).exists(), "{name}");
            }

            // `b` played last (its log newer than `a`'s, both after the games were made): the
            // new game gets `b`'s files.
            std::fs::create_dir_all(layout.logs()).unwrap();
            let log = |id: &str, ahead: u64| {
                let f = std::fs::File::create(
                    layout
                        .logs()
                        .join(format!("{id}-20261128-10101{ahead}.log")),
                )
                .unwrap();
                f.set_modified(
                    std::time::SystemTime::now() + std::time::Duration::from_secs(ahead),
                )
                .unwrap();
            };
            log(&a, 1);
            log(&b, 5);
            let c = s.create(&pack("split"), None).unwrap();
            let game = s.dirs.game(&c).unwrap();
            assert_eq!(
                std::fs::read(game.join("options.txt")).unwrap(),
                comforted("options.txt", b"new".to_vec())
            );
            assert!(!game.join(servers::FILE).exists());
            assert!(!game.join(servers::SEED_MARKER).exists());
        }
    }

    /// The VR pack's game: our pad mod is out for good (core's marker, so every pad sync leaves it out) and
    /// split screen is not offered; the game lists no pad or split switch; another pack's game keeps both.
    #[test]
    fn a_vr_packs_game_has_no_pad_mod_and_no_split_screen() {
        use pgl_core::pad;
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), false);
        let layout = s.dirs.layout().clone();
        let vr = s.create(&pack("vr"), Some(pad::LOADER.into())).unwrap();
        let other = s.create(&pack("split"), Some(pad::LOADER.into())).unwrap();
        let d = layout.instance(&vr).unwrap();
        assert!(!pad::wanted(&d), "the pad mod never goes in");
        assert!(d.join(NO_SPLIT_FILE).is_file());
        assert!(pad::wanted(&layout.instance(&other).unwrap()));
        let listed = s.instances().unwrap();
        let of = |id: &str| listed.iter().find(|i| i.id == id).unwrap().clone();
        let g = of(&vr);
        assert_eq!((g.pad, g.split), (None, None));
        assert!(g.is_vr() && g.pack.as_deref() == Some("vr"));
        let o = of(&other);
        assert!(!o.is_vr());
        // On 26.4 the Lekka game carries the pad (its module is released) and offers split.
        assert_eq!((o.pad.is_some(), o.split.is_some()), (true, true));
        // The player's own copy of the VR game follows the VR pack and keeps the markers.
        let copy = s.copy_own(&vr).unwrap();
        let c = of_list(&s, &copy);
        assert!(c.is_vr() && c.pad.is_none() && c.split.is_none());
        assert!(!pad::wanted(&layout.instance(&copy).unwrap()));
    }

    fn of_list(s: &GameInstances, id: &str) -> Instance {
        (s.instances().unwrap().into_iter())
            .find(|i| i.id == id)
            .unwrap()
    }

    #[test]
    fn a_players_own_game_has_his_name_our_pad_mod_and_lets_it_go() {
        use pgl_core::pad;
        for dev in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let s = store(dir.path(), dev);
            let layout = s.dirs.layout().clone();
            instance::create(&layout, &InstanceConfig::new(DEFAULT_INSTANCE, "26.3")).unwrap();
            let main = s.dirs.game(DEFAULT_INSTANCE).unwrap();
            std::fs::create_dir_all(&main).unwrap();
            std::fs::write(main.join("options.txt"), "autoJump:false\n").unwrap();
            assert!(
                s.create_own("  ", pad::MINECRAFT, Loader::Vanilla, None)
                    .is_err(),
                "no name"
            );
            let id = s
                .create_own(
                    " Mój świat ",
                    pad::MINECRAFT,
                    Loader::Fabric,
                    Some("0.99.0".into()),
                )
                .unwrap();
            assert_eq!(id, "moj-swiat");
            let cfg = instance::load(&layout, &id).unwrap();
            assert_eq!(cfg.title.as_deref(), Some("Mój świat"));
            assert_eq!(cfg.pack, None);
            let game = s.dirs.game(&id).unwrap();
            assert_eq!(
                std::fs::read(game.join("options.txt")).unwrap(),
                comforted("options.txt", b"autoJump:false\n".to_vec())
            );
            let jar = game.join("mods").join(pad::FILE);
            assert!(jar.is_file(), "our pad mod from the start");
            let entry = |s: &GameInstances| {
                s.instances()
                    .unwrap()
                    .into_iter()
                    .find(|i| i.id == id)
                    .unwrap()
            };
            let made = entry(&s);
            assert!(made.own && made.pad == Some(true) && made.mods == 0);
            assert_eq!(made.name.pl, "Mój świat");
            // Out, and in again: the jar follows at once.
            assert_eq!(s.set_pad(&id, false), Outcome::Done);
            assert!(!jar.exists());
            assert_eq!(entry(&s).pad, Some(false));
            assert_eq!(s.set_pad(&id, true), Outcome::Done);
            assert!(jar.is_file());
            assert_eq!(entry(&s).pad, Some(true));
            // Another version: no jar, and the list says it cannot run there.
            let old = s
                .create_own("Stara", "1.20.1", Loader::Fabric, Some("0.17.3".into()))
                .unwrap();
            assert!(
                !s.dirs
                    .game(&old)
                    .unwrap()
                    .join("mods")
                    .join(pad::FILE)
                    .exists()
            );
            let list = s.instances().unwrap();
            assert_eq!(list.iter().find(|i| i.id == old).unwrap().pad, None);
            // The default and a ready pack's game are no games of the player's own.
            assert!(!list[0].own);
            assert!(matches!(s.set_pad("nie-ma", false), Outcome::Failed(_)));
        }
    }
    /// „Duplikuj”: settings, mods and config come along, the worlds only when asked; logs, crash reports, JVM
    /// crash files and split players' folders never; the original untouched; the copy is the player's own.
    #[test]
    fn a_game_is_duplicated_without_its_logs_and_worlds_only_when_asked() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), false);
        let layout = s.dirs.layout().clone();
        instance::create(&layout, &InstanceConfig::new(DEFAULT_INSTANCE, "26.3")).unwrap();
        let id = s.create(&pack("shadery"), Some("0.20.1".into())).unwrap();
        let game = s.dirs.game(&id).unwrap();
        for (rel, body) in [
            ("saves/Świat/level.dat", "lvl"),
            ("mods/iris.jar", "iris"),
            ("config/iris.properties", "shaderPack=x"),
            ("options.txt", "fov:90"),
            ("logs/latest.log", "log"),
            ("crash-reports/crash-1.txt", "crash"),
            ("hs_err_pid42.log", "--accessToken secret"),
        ] {
            let p = game.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
        }
        let players = game.parent().unwrap().join("players/abc");
        std::fs::create_dir_all(&players).unwrap();
        let before = walk(dir.path(), &id, &s);

        let new = s.duplicate(&id, false).unwrap();
        assert_eq!(new, "najlepsza-grafika-kopia");
        let cfg = instance::load(&layout, &new).unwrap();
        assert_eq!(cfg.title.as_deref(), Some("Najlepsza grafika (kopia)"));
        assert_eq!(cfg.pack, None);
        let copy = s.dirs.game(&new).unwrap();
        assert_eq!(std::fs::read(copy.join("mods/iris.jar")).unwrap(), b"iris");
        assert!(copy.join("config/iris.properties").is_file());
        assert!(copy.join("options.txt").is_file());
        for gone in ["saves", "logs", "crash-reports", "hs_err_pid42.log"] {
            assert!(!copy.join(gone).exists(), "{gone}");
        }
        assert!(!copy.parent().unwrap().join("players").exists());
        assert_eq!(
            walk(dir.path(), &id, &s),
            before,
            "the original is untouched"
        );

        let with = s.duplicate(&id, true).unwrap();
        assert_eq!(with, "najlepsza-grafika-kopia-2");
        let copy = s.dirs.game(&with).unwrap();
        assert_eq!(
            std::fs::read(copy.join("saves/Świat/level.dat")).unwrap(),
            b"lvl"
        );
        assert!(!copy.join("logs").exists());
        assert!(duplicate_skips(Path::new(".minecraft/saves"), false));
        assert!(!duplicate_skips(Path::new(".minecraft/saves"), true));
        assert!(!duplicate_skips(
            Path::new(".minecraft/saves/x/logs"),
            false
        ));
        // World backups are worlds too.
        assert!(duplicate_skips(Path::new("backups"), false));
        assert!(!duplicate_skips(Path::new("backups"), true));
    }

    #[cfg(unix)]
    /// „Zrób z tego swoją grę”: an own game with everything of the ready pack's (worlds,
    /// settings, mods, a link as a link), named „<name> (moja)”; the
    /// ready pack's files untouched; no pack memory comes along; a failed copy leaves nothing.
    #[test]
    fn a_ready_pack_is_copied_into_an_own_game_and_never_touched() {
        for dev in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let s = store(dir.path(), dev);
            let layout = s.dirs.layout().clone();
            instance::create(&layout, &InstanceConfig::new(DEFAULT_INSTANCE, "26.3")).unwrap();
            let id = s.create(&pack("shadery"), Some("0.20.1".into())).unwrap();
            let game = s.dirs.game(&id).unwrap();
            let record_dir = game.parent().unwrap().to_path_buf();
            std::fs::create_dir_all(game.join("saves/Świat/region")).unwrap();
            std::fs::write(game.join("saves/Świat/level.dat"), b"lvl").unwrap();
            std::fs::create_dir_all(game.join("mods")).unwrap();
            std::fs::write(game.join("mods/iris.jar"), b"iris").unwrap();
            std::fs::write(game.join("options.txt"), b"fov:90\n").unwrap();
            std::os::unix::fs::symlink("/nie/ma", game.join("link")).unwrap();
            std::fs::write(record_dir.join(super::super::modrinth::SYNC_MEMO), b"{}").unwrap();
            std::fs::write(record_dir.join(pgl_core::packact::MARKER), b"x").unwrap();
            let before = walk(dir.path(), &id, &s);

            let new = s.copy_own(&id).unwrap();
            assert_eq!(new, "najlepsza-grafika-moja");
            let cfg = instance::load(&layout, &new).unwrap();
            assert_eq!(cfg.title.as_deref(), Some("Najlepsza grafika (moja)"));
            assert_eq!(cfg.pack, None);
            assert_eq!(cfg.fabric_loader.as_deref(), Some("0.20.1"));
            let copy = s.dirs.game(&new).unwrap();
            assert_eq!(
                std::fs::read(copy.join("saves/Świat/level.dat")).unwrap(),
                b"lvl"
            );
            assert!(copy.join("saves/Świat/region").is_dir());
            assert_eq!(std::fs::read(copy.join("mods/iris.jar")).unwrap(), b"iris");
            assert_eq!(
                std::fs::read(copy.join("options.txt")).unwrap(),
                b"fov:90\n"
            );
            assert_eq!(
                std::fs::read_link(copy.join("link")).unwrap(),
                Path::new("/nie/ma")
            );
            let copy_record = copy.parent().unwrap();
            assert!(!copy_record.join(super::super::modrinth::SYNC_MEMO).exists());
            assert!(!copy_record.join(pgl_core::packact::MARKER).exists());
            let entry = (s.instances().unwrap().into_iter())
                .find(|i| i.id == new)
                .unwrap();
            assert!(entry.own && entry.pack.is_none());
            assert_eq!(s.pack_of(&new), None);
            assert_eq!(s.pack_of(&id).as_deref(), Some("shadery"));
            // The ready pack's own files are as they were.
            assert_eq!(walk(dir.path(), &id, &s), before);
            // No hidden copy folder left behind.
            let hidden = std::fs::read_dir(layout.instances())
                .unwrap()
                .flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with(".pgl-copy"));
            assert!(!hidden);
            // A second copy gets an id of its own.
            assert_eq!(s.copy_own(&id).unwrap(), "najlepsza-grafika-moja-2");

            // A copy that fails half-way (a folder that cannot be read) leaves nothing.
            let locked = game.join("saves/zamek");
            std::fs::create_dir_all(&locked).unwrap();
            std::fs::write(locked.join("a"), b"a").unwrap();
            std::fs::set_permissions(&locked, pgl_core::os::fs::PermissionsExt::from_mode(0o000))
                .unwrap();
            let readable = std::fs::read_dir(&locked).is_ok();
            if !readable {
                let listed = s.instances().unwrap().len();
                assert!(s.copy_own(&id).is_err());
                assert_eq!(s.instances().unwrap().len(), listed);
                let left = std::fs::read_dir(layout.instances())
                    .unwrap()
                    .flatten()
                    .any(|e| e.file_name().to_string_lossy().starts_with(".pgl-copy"));
                assert!(!left, "no half copy left");
            }
            std::fs::set_permissions(&locked, pgl_core::os::fs::PermissionsExt::from_mode(0o755))
                .unwrap();
        }
    }

    #[cfg(unix)]
    /// Review 7: a copy's temp folder a stopped run left directly under `instances/` goes at the
    /// next start; one made after this start, one deeper down, a link of that name and a game stay.
    #[test]
    fn half_made_copies_of_an_earlier_run_go_at_start() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), false);
        let layout = s.dirs.layout().clone();
        instance::create(&layout, &instance::InstanceConfig::new("gra", "26.3")).unwrap();
        let root = layout.instances();
        let old = root.join(".pgl-copy-gra-moja");
        std::fs::create_dir_all(old.join(".minecraft/saves/w")).unwrap();
        let deep = root.join("gra/.pgl-copy-x");
        std::fs::create_dir_all(&deep).unwrap();
        let target = dir.path().join("cudze");
        std::fs::create_dir_all(&target).unwrap();
        std::os::unix::fs::symlink(&target, root.join(".pgl-copy-link")).unwrap();
        let started = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        let new = root.join(".pgl-copy-nowa");
        std::fs::create_dir_all(&new).unwrap();
        let file = std::fs::File::open(&new).unwrap();
        file.set_modified(started + std::time::Duration::from_secs(5))
            .unwrap();
        s.clean_orphans(started);
        assert!(!old.exists(), "the earlier run's half copy");
        assert!(new.is_dir() && deep.is_dir() && target.is_dir());
        assert!(std::fs::symlink_metadata(root.join(".pgl-copy-link")).is_ok());
        assert!(
            layout
                .instance("gra")
                .unwrap()
                .join(instance::CONFIG_FILE)
                .is_file()
        );
    }

    /// Every file under game `id`'s folders with its bytes (links by target).
    fn walk(root: &Path, id: &str, s: &GameInstances) -> Vec<(PathBuf, Vec<u8>)> {
        fn go(d: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            let mut es: Vec<_> = std::fs::read_dir(d).unwrap().flatten().collect();
            es.sort_by_key(|e| e.file_name());
            for e in es {
                let t = e.file_type().unwrap();
                if t.is_symlink() {
                    out.push((
                        e.path(),
                        std::fs::read_link(e.path())
                            .unwrap()
                            .into_os_string()
                            .into_encoded_bytes(),
                    ));
                } else if t.is_dir() {
                    go(&e.path(), out);
                } else {
                    out.push((e.path(), std::fs::read(e.path()).unwrap()));
                }
            }
        }
        let _ = root;
        let mut out = Vec::new();
        go(&s.dirs.layout().instance(id).unwrap(), &mut out);
        if let Some(own) = s.dirs.own(id) {
            go(&own, &mut out);
        }
        out
    }

    /// „Ikona”: a picture (PNG, JPEG, WebP; any shape) is kept as its middle square scaled
    /// to `ICON_SIDE`, beside the game, and read back after the store is made again; a colour replaces it (and the
    /// other way round, only one kept); an id that is no colour, a file that is no picture and a picture in another
    /// format are refused with the icon as it was; `instance.toml` never changes.
    #[test]
    fn an_icon_is_a_cropped_square_picture_or_a_colour_kept_beside_the_game() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), false);
        let layout = s.dirs.layout().clone();
        let id = s.create_own("Logo", "26.3", Loader::Vanilla, None).unwrap();
        let inst = |s: &GameInstances| {
            s.instances()
                .unwrap()
                .into_iter()
                .find(|i| i.id == id)
                .unwrap()
        };
        assert_eq!(inst(&s).icon, PackIcon::Default);
        let toml = std::fs::read(layout.instance(&id).unwrap().join("instance.toml")).unwrap();
        let pics = tempfile::tempdir().unwrap();
        // 300×200: red left and right edges, blue in the middle square; only blue is kept.
        let mut wide = image::RgbaImage::from_pixel(300, 200, image::Rgba([255, 0, 0, 255]));
        for x in 50..250 {
            for y in 0..200 {
                wide.put_pixel(x, y, image::Rgba([0, 0, 255, 255]));
            }
        }
        for (name, format) in [
            ("a.png", image::ImageFormat::Png),
            ("b.jpg", image::ImageFormat::Jpeg),
            ("c.webp", image::ImageFormat::WebP),
        ] {
            let path = pics.path().join(name);
            let img = image::DynamicImage::ImageRgba8(wide.clone());
            let img = if format == image::ImageFormat::Jpeg {
                image::DynamicImage::ImageRgb8(img.to_rgb8())
            } else {
                img
            };
            img.save_with_format(&path, format).unwrap();
            assert_eq!(
                s.set_icon(&id, &IconPick::File(path)),
                Outcome::Done,
                "{name}"
            );
            let again = store(dir.path(), false);
            let PackIcon::Custom(px) = inst(&again).icon else {
                panic!("{name}: {:?}", inst(&again).icon);
            };
            let side = ICON_SIDE as usize;
            assert_eq!(px.0.len(), side * side * 4, "{name}");
            for (x, y) in [(0, 0), (side - 1, side / 2), (side / 2, side - 1)] {
                let at = (y * side + x) * 4;
                let [r, _, b, _] = [px.0[at], px.0[at + 1], px.0[at + 2], px.0[at + 3]];
                assert!(
                    b > 200 && r < 60,
                    "{name} ({x},{y}): r {r} b {b}: the edges were not cropped"
                );
            }
            assert!(!layout.instance(&id).unwrap().join(ICON_FILE).exists());
        }
        // A colour: kept by its id, the picture gone.
        assert_eq!(
            s.set_icon(&id, &IconPick::Colour("teal".into())),
            Outcome::Done
        );
        assert_eq!(
            inst(&store(dir.path(), false)).icon,
            PackIcon::Colour("teal")
        );
        assert_eq!(
            std::fs::read_to_string(layout.instance(&id).unwrap().join(ICON_FILE)).unwrap(),
            "colour:teal"
        );
        assert!(!layout.instance(&id).unwrap().join(ICON_PNG).exists());
        // Refused, the icon as it was (a ready logo's old name is no colour either).
        for bad in ["creeper", "tree", "colour:creeper", ""] {
            assert!(
                matches!(
                    s.set_icon(&id, &IconPick::Colour(bad.into())),
                    Outcome::Failed(_)
                ),
                "{bad:?}"
            );
        }
        let text = pics.path().join("not.png");
        std::fs::write(&text, "not a picture").unwrap();
        assert!(matches!(
            s.set_icon(&id, &IconPick::File(text)),
            Outcome::Failed(_)
        ));
        let gif = pics.path().join("d.gif");
        std::fs::write(&gif, b"GIF89a\x01\x00\x01\x00\x00\x00\x00;").unwrap();
        assert!(matches!(
            s.set_icon(&id, &IconPick::File(gif)),
            Outcome::Failed(_)
        ));
        assert_eq!(inst(&s).icon, PackIcon::Colour("teal"));
        // A small pixel-art picture is scaled by whole pixels: still exactly two colours.
        let mut small = image::RgbaImage::from_pixel(16, 16, image::Rgba([0, 255, 0, 255]));
        small.put_pixel(0, 0, image::Rgba([0, 0, 0, 255]));
        let path = pics.path().join("small.png");
        small.save(&path).unwrap();
        let big = logo_from_file(&path).unwrap();
        let colours: std::collections::BTreeSet<[u8; 4]> = big.pixels().map(|p| p.0).collect();
        assert_eq!(colours.len(), 2, "{colours:?}");
        assert_eq!(
            std::fs::read(layout.instance(&id).unwrap().join("instance.toml")).unwrap(),
            toml,
            "instance.toml is not touched"
        );
    }

    /// A Modrinth modpack's icon is decoded with limits and only from PNG, JPEG or WebP, and kept
    /// as our own 128 px PNG apart from the player's pick: a colour or an upload hides it but
    /// never deletes it, „Ikona z Modrintha” (`IconPick::Modrinth`) wears it again, and a new copy (the refresh) replaces
    /// the kept one without overriding the player's pick.
    #[test]
    fn a_modpacks_icon_is_kept_apart_from_the_players_pick() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), false);
        let layout = s.dirs.layout().clone();
        let id = s
            .create_own("Paczka", "26.3", Loader::Vanilla, None)
            .unwrap();
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(400, 300, image::Rgba([10, 200, 30, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let img = logo_from_bytes(&png).unwrap();
        assert_eq!(img.dimensions(), (ICON_SIDE, ICON_SIDE));
        assert!(logo_from_bytes(b"GIF89a\x01\x00\x01\x00\x00\x00\x00;").is_err());
        assert!(logo_from_bytes(b"<html>not found</html>").is_err());
        assert!(logo_from_bytes(&[]).is_err());
        // Wider than a modpack's icon may be: refused from the network, taken from the player's own file.
        let wide = tempfile::tempdir().unwrap();
        let strip = wide.path().join("strip.png");
        image::RgbaImage::from_pixel(ICON_MAX_SIDE + 100, 8, image::Rgba([1, 2, 3, 255]))
            .save(&strip)
            .unwrap();
        assert!(logo_from_bytes(&std::fs::read(&strip).unwrap()).is_err());
        assert_eq!(
            logo_from_file(&strip).unwrap().dimensions(),
            (ICON_SIDE, ICON_SIDE)
        );
        let worn = |s: &GameInstances| {
            (s.instances().unwrap().into_iter())
                .find(|i| i.id == id)
                .unwrap()
                .icon
        };
        let icon = |px: &IconPixels| ModrinthIcon {
            meta: ModrinthIconMeta {
                project: "AbCd1234".into(),
                url: "https://cdn.modrinth.com/data/AbCd1234/icon.png".into(),
                digest: "d1".into(),
                checked: 100,
            },
            pixels: px.clone(),
        };
        // Nothing kept: no option, and wearing it is refused.
        assert_eq!(s.modrinth_icon(&id), None);
        assert!(matches!(
            s.set_icon(&id, &IconPick::Modrinth),
            Outcome::Failed(_)
        ));
        // Kept: worn while the game has no pick of its own, read back after the store is made again.
        let px = IconPixels(Arc::new(img.into_raw()));
        assert_eq!(s.keep_modrinth_icon(&id, &icon(&px)), Outcome::Done);
        let inst = layout.instance(&id).unwrap();
        assert!(inst.join(MODRINTH_ICON_PNG).exists());
        assert!(
            !inst.join(ICON_PNG).exists(),
            "not stored as his own picture"
        );
        assert_eq!(
            worn(&store(dir.path(), false)),
            PackIcon::Custom(px.clone())
        );
        assert_eq!(s.modrinth_icon(&id), Some((px.clone(), true)));
        assert_eq!(read_modrinth_meta(&inst).unwrap(), icon(&px).meta);
        // A colour hides it, never deletes it.
        let colour = crate::theme::ICON_COLOURS[1].id;
        assert_eq!(
            s.set_icon(&id, &IconPick::Colour(colour.into())),
            Outcome::Done
        );
        assert_eq!(worn(&s), PackIcon::Colour(colour));
        assert_eq!(s.modrinth_icon(&id), Some((px.clone(), false)));
        // So does an upload.
        assert_eq!(
            s.set_icon(&id, &IconPick::File(strip.clone())),
            Outcome::Done
        );
        let upload = match worn(&s) {
            PackIcon::Custom(u) => u,
            other => panic!("{other:?}"),
        };
        assert_ne!(upload, px);
        // A new Modrinth copy replaces the kept one; the player's pick stays what he sees.
        let px2 = IconPixels(Arc::new(
            [9u8, 8, 7, 255].repeat((ICON_SIDE * ICON_SIDE) as usize),
        ));
        assert_eq!(s.keep_modrinth_icon(&id, &icon(&px2)), Outcome::Done);
        assert_eq!(worn(&s), PackIcon::Custom(upload));
        assert_eq!(s.modrinth_icon(&id), Some((px2.clone(), false)));
        // „Ikona z Modrintha”: his pick goes, the kept copy shows.
        assert_eq!(s.set_icon(&id, &IconPick::Modrinth), Outcome::Done);
        assert_eq!(worn(&s), PackIcon::Custom(px2.clone()));
        assert_eq!(s.modrinth_icon(&id), Some((px2, true)));
        assert!(!inst.join(ICON_PNG).exists() && !inst.join(ICON_FILE).exists());
        // Pixels of the wrong size are refused with the copy as it was.
        let bad = IconPixels(Arc::new(vec![0; 16]));
        assert!(matches!(
            s.keep_modrinth_icon(&id, &icon(&bad)),
            Outcome::Failed(_)
        ));
        assert!(s.modrinth_icon(&id).is_some(), "the icon as it was");
    }

    /// The ready logos are gone: what an older launcher kept in `pgl-icon` (a logo's name such as
    /// `grass` or `sword`), or any text that names no colour, is read as no pick – the default colour, or the Modrinth
    /// icon when one is kept – and the next pick of a colour overwrites it.
    #[test]
    fn an_old_ready_logo_name_falls_back_to_the_default_colour() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), false);
        let id = s
            .create_own("Stara", "26.3", Loader::Vanilla, None)
            .unwrap();
        let inst = s.dirs.layout().instance(&id).unwrap();
        let worn = |s: &GameInstances| {
            (s.instances().unwrap().into_iter())
                .find(|i| i.id == id)
                .unwrap()
                .icon
        };
        let icon = |px: &IconPixels| ModrinthIcon {
            meta: ModrinthIconMeta {
                project: "AbCd1234".into(),
                url: "https://cdn.modrinth.com/data/AbCd1234/icon.png".into(),
                digest: "d1".into(),
                checked: 100,
            },
            pixels: px.clone(),
        };
        for old in [
            "grass",
            "sword",
            "moon",
            "creeper",
            "",
            "colour:",
            "colour:grass",
            "red",
            "COLOUR:red",
        ] {
            std::fs::write(inst.join(ICON_FILE), old).unwrap();
            assert_eq!(read_icon(&inst), PackIcon::Default, "{old:?}");
            assert_eq!(
                worn(&store(dir.path(), false)),
                PackIcon::Default,
                "{old:?}"
            );
        }
        // Whitespace around a good one (edited by hand) is fine.
        std::fs::write(inst.join(ICON_FILE), " colour:violet\n").unwrap();
        assert_eq!(read_icon(&inst), PackIcon::Colour("violet"));
        // With a Modrinth icon kept, an old name shows that icon.
        std::fs::write(inst.join(ICON_FILE), "sword").unwrap();
        let px = IconPixels(Arc::new(
            [3u8, 4, 5, 255].repeat((ICON_SIDE * ICON_SIDE) as usize),
        ));
        assert_eq!(s.keep_modrinth_icon(&id, &icon(&px)), Outcome::Done);
        assert_eq!(read_icon(&inst), PackIcon::Custom(px.clone()));
        assert_eq!(s.modrinth_icon(&id), Some((px, true)));
        // A colour picked replaces the old text.
        assert_eq!(
            s.set_icon(&id, &IconPick::Colour("pink".into())),
            Outcome::Done
        );
        assert_eq!(read_icon(&inst), PackIcon::Colour("pink"));
    }
}
