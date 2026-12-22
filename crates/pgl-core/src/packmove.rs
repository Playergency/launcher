//! A ready pack's version move (our packs always follow the newest Minecraft version, and the
//! installed copies move with them – the game version and the pack – once a launcher update moves a pack).
//!
//! - **When:** at the Play after the launcher's pack list says a newer version than the game has (`newer`); only
//!   forward (a world migrates forward only). Whether our pad mod is released for the new version is the release
//!   process's rule, not checked here.
//! - **The old version kept as a game of its own first** (it replaced the kept-worlds backup):
//!   before anything changes the whole instance folder (its worlds, split players' worlds, `servers.dat`, options,
//!   mods) is copied into a new instance, e.g. „Płynne shadery (26.3)” (`Move::old_title`), a game of the player's own
//!   (no `pack`, no origin, no pack markers: it never follows a pack and never updates by itself), marked
//!   [`KEPT_FROM`]. The game files (versions, libraries, Java) are in the shared store, so the copy costs the instance
//!   folder's size; a free-space check (that size and a margin; the probe is the caller's, [`crate::os::free_bytes`])
//!   refuses cleanly ([`Error::NoSpace`]) before anything is copied. The moved game keeps its own worlds and servers,
//!   which migrate forward only there. A copy left by an earlier try of the same move is reused, never doubled.
//! - **Staged, then one switch:** the content folders (`mods/`, `resourcepacks/`, `shaderpacks/`) and the content
//!   record are mirrored as hard links into `<instance>/.pgl-move/stage` (the launcher never writes a jar in place, so
//!   the live files are untouched), brought there to the new pin set (our pad mod for the new version, the pack's
//!   pinned versions downloaded and verified, files the pins do not name removed – or, in a copy the player changed,
//!   his own items updated where Modrinth has a build for the new version and switched off where it has none), and the
//!   new version's game files are installed with their marker kept aside. Only then the live folders are swapped for
//!   the staged ones by renames and the instance's config is saved with the new version: that save is the commit.
//!   Any failure before it (network, disk, a pin that does not install) puts every renamed folder back and removes
//!   the staged work and this move's copy of the old version: the old pack plays as before.
//! - **Journal:** `.pgl-pack-move.json` is written before the first change; a launcher killed mid-move finds it at the
//!   next start ([`recover`], offline and quick): before the commit everything is put back, after it the leftovers go.
//! - **An undo that cannot finish** (a program holds the game's folder, a disk that became read-only) is
//!   [`Error::HalfMoved`]: the journal and `.pgl-move/old`, the only copy of the folders renamed aside, stay, nothing
//!   new starts over them and the game is not played with half its files. Every Play and every start tries again. The
//!   copy of the old version then stays for good: the player may have played it meanwhile.
//! - After the switch the old version's restore points (`.pgl-snapshot`, `.pgl-previous`) are removed: they hold the
//!   old version's jars, which would break the moved game. The copy of the old version is the way back.
//! - A copy the player changed (note 17's own pack, „(moja)”) remembers the pack it came from in `.pgl-pack-origin.json`
//!   ([`Origin`]): it moves too, our part with it, his additions kept where they can be.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::instance::{self, InstanceConfig};
use crate::modrinth::{self, Item, Kind, Modrinth, Target, Update, content};
use crate::{Ctx, Error, Result};

/// The pack a copy the player changed came from, with the version and pins it was at (beside `instance.toml`).
pub const ORIGIN: &str = ".pgl-pack-origin.json";
/// A move under way (beside `instance.toml`).
pub const JOURNAL: &str = ".pgl-pack-move.json";
/// The move's work folder inside the instance.
pub const WORK: &str = ".pgl-move";
/// What the last move did, for the launcher to say once (beside `instance.toml`).
pub const MOVED: &str = ".pgl-pack-moved.json";
/// The marker in the copy of the old version ([`KeptFrom`]).
pub const KEPT_FROM: &str = ".pgl-kept-from.json";
/// The prefix of the hidden folder (under `instances/`) the copy of the old version is built in.
const KEEP_PART: &str = ".pgl-keep-";
/// The kept worlds' folder under the data folder (the Library's „Zachowane światy”).
pub const KEPT_DIR: &str = "kept-worlds";
/// Free space kept beyond the worlds' own size.
pub const SPACE_MARGIN: u64 = 64 << 20;

const FOLDERS: [&str; 3] = ["mods", "resourcepacks", "shaderpacks"];
const SNAPSHOT_DIR: &str = ".pgl-snapshot";
const INSTALLED: &str = ".installed.json";

/// The pack a copy the player changed was made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    pub pack: String,
    pub minecraft: String,
    #[serde(default)]
    pub pins: BTreeMap<String, String>,
}

impl Origin {
    pub fn load(instance_dir: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(instance_dir.join(ORIGIN)).ok()?).ok()
    }

    pub fn save(&self, instance_dir: &Path) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| Error::Config(e.to_string()))?;
        crate::write_atomic(&instance_dir.join(ORIGIN), &bytes, 0o644)
    }
}

/// Whether `to` is a later release than `from` (dotted numbers, `26.4` > `26.3`, `26.4.1` > `26.4`). Anything else
/// (a snapshot, an old id) is never a move.
pub fn newer(to: &str, from: &str) -> bool {
    let parts = |v: &str| -> Option<Vec<u64>> { v.split('.').map(|p| p.parse().ok()).collect() };
    match (parts(to), parts(from)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

/// The move asked for.
#[derive(Debug, Clone, Default)]
pub struct Move {
    /// The pack's id (for the note and the origin).
    pub pack: String,
    pub to_minecraft: String,
    /// The Fabric loader for the new version (`None`: vanilla).
    pub to_loader: Option<String>,
    /// The pack's new pin set, its dependencies included.
    pub pins: BTreeMap<String, String>,
    /// The pack's own projects (its items).
    pub projects: Vec<String>,
    /// A copy the player changed: his items are kept (updated or switched off), not removed.
    pub edited: bool,
    /// The new version's game files installed before the switch (the launcher always; a rig check that has its own
    /// game may leave them out).
    pub game_files: bool,
    /// Files written beside `instance.toml` with the switch (the launcher's pack sync memo for the new pins). The
    /// copy of the old version goes without them (they are pack markers).
    pub extra_files: Vec<(String, Vec<u8>)>,
    /// The name the copy of the old version gets, e.g. „Płynne shadery (26.3)” (empty: „<instance> (<version>)”).
    pub old_title: String,
}

/// The copy of a game's old version a move kept (in its folder, [`KEPT_FROM`]): which game on which version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptFrom {
    pub source: String,
    pub minecraft: String,
}

/// What a move did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    pub pack: String,
    pub from: String,
    pub to: String,
    /// The kept worlds' ids of the backup (the older moves kept worlds instead of a copy of the game).
    #[serde(default)]
    pub kept: Vec<String>,
    /// The copy of the old version, a game of its own: its id and its name.
    #[serde(default)]
    pub kept_game: Option<(String, String)>,
    /// The player's own items updated to a build for the new version.
    #[serde(default)]
    pub updated: Vec<String>,
    /// The player's own items switched off (no build for the new version).
    #[serde(default)]
    pub disabled: Vec<String>,
    /// The pack's items left out on the new version (removed from an untouched pack).
    #[serde(default)]
    pub dropped: Vec<String>,
}

impl Moved {
    pub fn load(instance_dir: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(instance_dir.join(MOVED)).ok()?).ok()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Journal {
    from: String,
    to: String,
    #[serde(default)]
    kept: Vec<String>,
    /// The copy of the old version this move makes (or reuses): its id and name. Removed when the move is undone.
    #[serde(default)]
    kept_game: Option<(String, String)>,
    /// Instance-level files the switch replaces (beside `instance.toml`), besides the content folders.
    #[serde(default)]
    files: Vec<String>,
}

/// The free-space probe (bytes free for the file system holding a path; `None`: not known, not checked).
pub type FreeSpace<'a> = &'a (dyn Fn(&Path) -> Option<u64> + Sync);

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn kept_dir(ctx_layout: &crate::layout::Layout) -> PathBuf {
    ctx_layout.root().join(KEPT_DIR)
}

/// Moves instance `name` to `mv.to_minecraft` (module docs). The instance must not be running.
pub async fn run(
    ctx: &Ctx,
    api: &Modrinth,
    name: &str,
    mv: &Move,
    free: FreeSpace<'_>,
) -> Result<Moved> {
    let layout = &ctx.layout;
    let dir = layout.instance(name)?;
    let Some(_moving) = Moving::begin(&dir) else {
        return Err(Error::Config(format!("{name} is being moved already")));
    };
    recover_left(layout, name)?;
    let cfg = instance::load(layout, name)?;
    if !newer(&mv.to_minecraft, &cfg.minecraft) {
        return Err(Error::Config(format!(
            "{name}: {} is not newer than {}",
            mv.to_minecraft, cfg.minecraft
        )));
    }
    let target = Target::for_instance(layout, &cfg)?;
    let title = match mv.old_title.trim() {
        "" => format!("{name} ({})", cfg.minecraft),
        t => t.to_string(),
    };
    let (keep_id, fresh) = match kept_copy(layout, name, &cfg.minecraft) {
        Some(id) => (id, false),
        None => (keep_id_for(layout, name, &cfg.minecraft)?, true),
    };
    // Before the copy: the space it takes, so a full disk refuses with nothing done.
    if fresh {
        let need = size_of(&dir) + SPACE_MARGIN;
        if let Some(have) = free(&layout.instances())
            && have < need
        {
            return Err(Error::NoSpace { need, free: have });
        }
    }
    let mut files: Vec<String> = mv.extra_files.iter().map(|(n, _)| n.clone()).collect();
    files.push(modrinth::RECORD_FILE.to_string());
    if mv.game_files {
        files.push(INSTALLED.to_string());
    }
    if mv.edited {
        files.push(ORIGIN.to_string());
    }
    let journal = Journal {
        from: cfg.minecraft.clone(),
        to: mv.to_minecraft.clone(),
        kept: Vec::new(),
        // A copy an earlier try left is reused and kept whatever this try does.
        kept_game: fresh.then(|| (keep_id.clone(), title.clone())),
        files,
    };
    write_json(&dir.join(JOURNAL), &journal)?;
    let copied = if fresh {
        keep_old_version(layout, name, &cfg, &keep_id, &title, mv)
    } else {
        Ok(())
    };
    let staged = match copied {
        Ok(()) => stage(ctx, api, name, &cfg, &target, &dir, mv).await,
        Err(e) => Err(e),
    };
    let moved = staged.and_then(|(new_cfg, mut moved)| {
        switch(layout, &target, &dir, &journal, &new_cfg)?;
        moved.kept_game = Some((keep_id.clone(), title.clone()));
        Ok(moved)
    });
    match moved {
        Ok(mut moved) => {
            moved.pack = mv.pack.clone();
            moved.from = cfg.minecraft.clone();
            moved.to = mv.to_minecraft.clone();
            finish(&dir, &moved);
            Ok(moved)
        }
        Err(e) => {
            if let Err(half) = undo(layout, &target.game_dir, &dir, &journal) {
                eprintln!("packmove: {name}: {e}; not undone: {half}");
                return Err(half);
            }
            Err(e)
        }
    }
}

/// The instances a move works on in this process: a running move is not one a killed launcher left.
static MOVING: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

struct Moving(PathBuf);

impl Moving {
    /// `None` when `dir` is being moved (or recovered) right now.
    fn begin(dir: &Path) -> Option<Self> {
        let mut all = MOVING.lock().unwrap_or_else(|e| e.into_inner());
        if all.iter().any(|d| d == dir) {
            return None;
        }
        all.push(dir.to_path_buf());
        Some(Moving(dir.to_path_buf()))
    }
}

impl Drop for Moving {
    fn drop(&mut self) {
        let mut all = MOVING.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|d| *d != self.0);
    }
}

/// A move a killed launcher left (its journal): before the commit (the config still on the old version) everything is
/// put back and this move's world copies removed; after it the leftovers go. Offline and quick; nothing to do without
/// a journal, or while this process is moving the game. `Some(true)`: a finished move was completed, `Some(false)`: an
/// unfinished one undone. [`Error::HalfMoved`]: it could not be undone now (module docs); the game must not start.
pub fn recover(layout: &crate::layout::Layout, name: &str) -> Result<Option<bool>> {
    let dir = layout.instance(name)?;
    match Moving::begin(&dir) {
        Some(_moving) => recover_left(layout, name),
        None => Ok(None),
    }
}

fn recover_left(layout: &crate::layout::Layout, name: &str) -> Result<Option<bool>> {
    let dir = layout.instance(name)?;
    let at = dir.join(JOURNAL);
    let work = dir.join(WORK);
    let bytes = match std::fs::read(&at) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // A work folder without a journal is a move that never started changing anything.
            if work.exists() {
                let _ = std::fs::remove_dir_all(&work);
            }
            return Ok(None);
        }
        Err(e) => return Err(io(&at)(e)),
    };
    let Ok(journal) = serde_json::from_slice::<Journal>(&bytes) else {
        // Not readable as a journal: with anything moved aside that is the only copy, so nothing is touched.
        let old = work.join("old");
        if std::fs::read_dir(&old).is_ok_and(|mut d| d.next().is_some()) {
            return Err(Error::HalfMoved { kept: old });
        }
        let _ = std::fs::remove_dir_all(&work);
        std::fs::remove_file(&at).map_err(io(&at))?;
        return Ok(Some(false));
    };
    let cfg = instance::load(layout, name)?;
    let target = Target::for_instance(layout, &cfg)?;
    if cfg.minecraft == journal.to {
        let moved = Moved {
            from: journal.from.clone(),
            to: journal.to.clone(),
            kept: journal.kept.clone(),
            kept_game: journal.kept_game.clone(),
            ..Moved::default()
        };
        finish(&dir, &moved);
        Ok(Some(true))
    } else {
        undo(layout, &target.game_dir, &dir, &journal)?;
        Ok(Some(false))
    }
}

/// Where each swapped thing lives: a content folder in the game folder, a file beside `instance.toml`.
fn live_path(game_dir: &Path, dir: &Path, key: &str) -> PathBuf {
    if FOLDERS.contains(&key) {
        game_dir.join(key)
    } else {
        dir.join(key)
    }
}

fn remove_any(path: &Path) {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => {
            let _ = std::fs::remove_dir_all(path);
        }
        Ok(_) => {
            let _ = std::fs::remove_file(path);
        }
        Err(_) => {}
    }
}

/// Before the commit: every live thing renamed aside comes back (the staged one in its place goes), the work folder
/// and this move's world copies go, the journal last. [`Error::HalfMoved`] when something does not come back: the
/// journal and the folder it is in stay, the next start tries again.
fn undo(
    layout: &crate::layout::Layout,
    game_dir: &Path,
    dir: &Path,
    journal: &Journal,
) -> Result<()> {
    let old = dir.join(WORK).join("old");
    for key in FOLDERS
        .iter()
        .map(|s| s.to_string())
        .chain(journal.files.iter().cloned())
    {
        let aside = old.join(&key);
        let live = live_path(game_dir, dir, &key);
        if std::fs::symlink_metadata(&aside).is_ok() {
            remove_any(&live);
            // The game folder itself may be gone (the player's doing): its content still comes back.
            if let Some(parent) = live.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Err(e) = std::fs::rename(&aside, &live) {
                eprintln!("packmove: {} not put back: {e}", live.display());
                // The copy of the old version is the player's from now on: he may play it until this works.
                if journal.kept_game.is_some() {
                    let kept = Journal {
                        kept_game: None,
                        ..journal.clone()
                    };
                    if let Err(e) = write_json(&dir.join(JOURNAL), &kept) {
                        eprintln!("packmove: the journal not written: {e}");
                    }
                }
                return Err(Error::HalfMoved { kept: old });
            }
        } else if std::fs::symlink_metadata(old.join(format!("{key}.new"))).is_ok() {
            // It did not exist before the switch: the staged one goes.
            remove_any(&live);
        }
    }
    let _ = std::fs::remove_dir_all(dir.join(WORK));
    // This move's copy of the old version (half built or whole), only when it is the one this game's move made.
    if let Some((id, _)) = &journal.kept_game
        && instance::valid_name(id)
    {
        let root = layout.instances();
        let _ = std::fs::remove_dir_all(root.join(format!("{KEEP_PART}{id}")));
        let whole = root.join(id);
        let ours = read_kept_from(&whole).is_some_and(|k| {
            Some(k.source.as_str()) == dir.file_name().and_then(|n| n.to_str())
                && k.minecraft == journal.from
        });
        if ours {
            let _ = std::fs::remove_dir_all(whole);
        }
    }
    let kept = kept_dir(layout);
    for k in &journal.kept {
        if !k.is_empty() && !k.contains('/') && !k.contains('\\') && !k.starts_with('.') {
            let _ = std::fs::remove_dir_all(kept.join(k));
        }
    }
    let at = dir.join(JOURNAL);
    std::fs::remove_file(&at).map_err(io(&at))
}

/// After the commit: the old version's restore points and the work folder go, the note is written, the journal last.
fn finish(dir: &Path, moved: &Moved) {
    let _ = std::fs::remove_dir_all(dir.join(WORK));
    let _ = std::fs::remove_dir_all(dir.join(SNAPSHOT_DIR));
    let _ = std::fs::remove_dir_all(dir.join(content::PREVIOUS_DIR));
    if let Err(e) = write_json(&dir.join(MOVED), moved) {
        eprintln!("packmove: the note not written: {e}");
    }
    let _ = std::fs::remove_file(dir.join(JOURNAL));
}

fn write_json<T: Serialize>(path: &Path, v: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(v).map_err(|e| Error::Config(e.to_string()))?;
    crate::write_atomic(path, &bytes, 0o644)
}

/// The staged game: content at the new pins, the pad mod, the game files; the new config (not saved) and the note.
async fn stage(
    ctx: &Ctx,
    api: &Modrinth,
    name: &str,
    cfg: &InstanceConfig,
    target: &Target,
    dir: &Path,
    mv: &Move,
) -> Result<(InstanceConfig, Moved)> {
    let work = dir.join(WORK);
    if work.exists() {
        std::fs::remove_dir_all(&work).map_err(io(&work))?;
    }
    let stage = work.join("stage");
    let st = Target {
        dir: stage.clone(),
        game_dir: stage.join(".minecraft"),
        minecraft: mv.to_minecraft.clone(),
        fabric: mv.to_loader.is_some(),
        quilt: false,
        old_fabric: None,
        // A ready pack is a Fabric pack (packs.toml): its move never lands on NeoForge.
        neoforge: false,
        forge: false,
        shader_loader: None,
        loader_version: mv.to_loader.clone(),
        java: None,
    };
    std::fs::create_dir_all(&st.game_dir).map_err(io(&st.game_dir))?;
    for f in FOLDERS {
        let from = target.game_dir.join(f);
        if std::fs::symlink_metadata(&from).is_ok() {
            link_tree(&from, &st.game_dir.join(f))?;
        }
    }
    let record = target.record_path();
    if record.exists() {
        link_file(&record, &st.record_path())?;
    }
    // Our pad mod for the new version first: the solver then sees the folder as the new game will.
    let mods = st.game_dir.join("mods");
    std::fs::create_dir_all(&mods).map_err(io(&mods))?;
    crate::pad::sync_for(&mods, dir, &mv.to_minecraft, mv.to_loader.as_deref())?;
    let mut moved = bring(api, &st, mv).await?;
    verify_pins(&st, mv)?;
    let mut new_cfg = cfg.clone();
    new_cfg.minecraft = mv.to_minecraft.clone();
    new_cfg.fabric_loader = mv.to_loader.clone();
    // The move's loader is Fabric's newest stable (`to_loader`): a copy the player had put on Quilt moves onto Fabric,
    // which runs the same mods (our mod on Quilt is per version, crate::quilt::with_our_mod).
    new_cfg.loader = crate::instance::LoaderKind::Fabric;
    if mv.game_files {
        instance::install_as(
            ctx,
            name,
            new_cfg.clone(),
            &stage.join(INSTALLED),
            false,
            |_| {},
        )
        .await?;
    }
    for (file, bytes) in &mv.extra_files {
        crate::write_atomic(&stage.join(file), bytes, 0o644)?;
    }
    if mv.edited {
        let origin = Origin {
            pack: mv.pack.clone(),
            minecraft: mv.to_minecraft.clone(),
            pins: mv.pins.clone(),
        };
        origin.save(&stage)?;
    }
    moved.dropped.sort();
    moved.disabled.sort();
    moved.updated.sort();
    Ok((new_cfg, moved))
}

/// The renames: each live content folder and file aside, the staged one in; then the config saved (the commit).
fn switch(
    layout: &crate::layout::Layout,
    target: &Target,
    dir: &Path,
    journal: &Journal,
    new_cfg: &InstanceConfig,
) -> Result<()> {
    let work = dir.join(WORK);
    let stage = work.join("stage");
    let old = work.join("old");
    std::fs::create_dir_all(&old).map_err(io(&old))?;
    for key in FOLDERS
        .iter()
        .map(|s| s.to_string())
        .chain(journal.files.iter().cloned())
    {
        let live = live_path(&target.game_dir, dir, &key);
        let staged = if FOLDERS.contains(&key.as_str()) {
            stage.join(".minecraft").join(&key)
        } else {
            stage.join(&key)
        };
        if std::fs::symlink_metadata(&staged).is_err() {
            continue;
        }
        if std::fs::symlink_metadata(&live).is_ok() {
            std::fs::rename(&live, old.join(&key)).map_err(io(&live))?;
        } else {
            // A mark that nothing was there, so an undo removes the staged one.
            std::fs::write(old.join(format!("{key}.new")), b"").map_err(io(&old))?;
        }
        std::fs::rename(&staged, &live).map_err(io(&live))?;
    }
    crate::os::sync_path(&target.game_dir).map_err(io(&target.game_dir))?;
    instance::save(layout, new_cfg)
}

/// The staged content brought to the new pins (module docs).
async fn bring(api: &Modrinth, st: &Target, mv: &Move) -> Result<Moved> {
    let mut moved = Moved::default();
    let scan = content::scan(st)?;
    let mut behind: Vec<Item> = Vec::new();
    let mut theirs: Vec<Item> = Vec::new();
    for e in &scan.entries {
        // Iris's per-pack settings are the game's own file beside the shader pack.
        if e.kind == Kind::Shader && e.file_name.ends_with(".txt") {
            continue;
        }
        let pinned = e
            .item
            .as_ref()
            .and_then(|x| Some((x, mv.pins.get(&x.project_id)?)));
        match (pinned, &e.item) {
            (Some((x, pin)), _) => {
                if *pin != x.version_id {
                    behind.push(x.clone());
                }
                if !e.enabled {
                    modrinth::set_enabled(st, &e.file_name, true)?;
                }
            }
            (None, item) if !mv.edited => {
                let path = st.folder(e.kind).join(e.disk_name());
                remove_entry(&path)?;
                moved.dropped.push(
                    item.as_ref()
                        .map_or_else(|| e.file_name.clone(), |x| x.title.clone()),
                );
            }
            (None, Some(x)) => {
                if e.enabled {
                    theirs.push(x.clone());
                }
            }
            (None, None) => {
                // A file of his own with nothing to look it up by: a mod jar is switched off (it was made for the
                // old version), a resource or shader pack stays.
                if e.enabled && e.kind == Kind::Mod {
                    modrinth::set_enabled(st, &e.file_name, false)?;
                    moved.disabled.push(e.file_name.clone());
                }
            }
        }
    }
    if !mv.edited {
        // Removed files leave the record: written once, from what is there now.
        let mut record = content::scan(st)?.record();
        record.items.retain(|i| mv.pins.contains_key(&i.project_id));
        record.save(st)?;
    }
    // Our part to its pins.
    let mut updates = Vec::new();
    for x in &behind {
        let pin = &mv.pins[&x.project_id];
        let version = api
            .version(pin)
            .await?
            .filter(|v| v.project_id == x.project_id)
            .ok_or_else(|| Error::Config(format!("{}: pinned version {pin} is gone", x.title)))?;
        let file = version
            .primary_file()
            .cloned()
            .ok_or_else(|| Error::Config(format!("{}: version {pin} has no file", x.title)))?;
        updates.push(Update {
            item: x.clone(),
            version,
            file,
        });
    }
    if !updates.is_empty() {
        modrinth::apply_update_solved(api, st, &updates).await?;
    }
    let pins: modrinth::Pins = mv.pins.clone().into_iter().collect();
    for id in &mv.projects {
        let scan = content::scan(st)?;
        if scan
            .entries
            .iter()
            .any(|e| e.item.as_ref().is_some_and(|x| &x.project_id == id))
        {
            continue;
        }
        let planned = modrinth::plan_install_pinned(api, st, id, &pins).await?;
        if planned.is_blocked() {
            return Err(Error::Config(format!(
                "{id}: the pinned set does not install on {}",
                st.minecraft
            )));
        }
        if !planned.items.is_empty() {
            modrinth::apply_install_solved(api, st, &planned, &|_, _| {}).await?;
        }
    }
    // His own items: a build for the new version where Modrinth has one, else switched off.
    let mut own_updates = Vec::new();
    for x in &theirs {
        let versions = api
            .project_versions(&x.project_id, x.kind, st)
            .await?
            .unwrap_or_default();
        match modrinth::pick_version(&versions, x.kind, st) {
            Some(v) if v.id == x.version_id => {}
            Some(v) => match v.primary_file().cloned() {
                Some(file) => own_updates.push(Update {
                    item: x.clone(),
                    version: v.clone(),
                    file,
                }),
                None => {
                    modrinth::set_enabled(st, &x.file_name, false)?;
                    moved.disabled.push(x.title.clone());
                }
            },
            None => {
                modrinth::set_enabled(st, &x.file_name, false)?;
                moved.disabled.push(x.title.clone());
            }
        }
    }
    if !own_updates.is_empty() {
        let applied = modrinth::apply_update_solved(api, st, &own_updates).await?;
        let held: Vec<&str> = applied.kept.iter().map(|k| k.project.as_str()).collect();
        for u in &own_updates {
            if held.contains(&u.item.project_id.as_str()) {
                modrinth::set_enabled(st, &u.item.file_name, false)?;
                moved.disabled.push(u.item.title.clone());
            } else {
                moved.updated.push(u.item.title.clone());
            }
        }
    }
    Ok(moved)
}

/// Every pinned project in the stage at its pin and switched on: else the move stops before the switch.
fn verify_pins(st: &Target, mv: &Move) -> Result<()> {
    let scan = content::scan(st)?;
    for (project, pin) in &mv.pins {
        let at = scan.entries.iter().any(|e| {
            e.enabled
                && e.item
                    .as_ref()
                    .is_some_and(|x| &x.project_id == project && &x.version_id == pin)
        });
        // A dependency no item of this version asks for any more is not installed: only the pack's own projects
        // and what got installed must be at their pins.
        let present = scan
            .entries
            .iter()
            .any(|e| e.item.as_ref().is_some_and(|x| &x.project_id == project));
        if !at && (mv.projects.contains(project) || present) {
            return Err(Error::Config(format!(
                "{project} is not at its pinned version {pin} after the move"
            )));
        }
    }
    Ok(())
}

fn remove_entry(path: &Path) -> Result<()> {
    let m = std::fs::symlink_metadata(path).map_err(io(path))?;
    if m.is_dir() {
        std::fs::remove_dir_all(path).map_err(io(path))
    } else {
        std::fs::remove_file(path).map_err(io(path))
    }
}

/// A file as a hard link (a copy where links do not work).
fn link_file(from: &Path, to: &Path) -> Result<()> {
    if std::fs::hard_link(from, to).is_err() {
        std::fs::copy(from, to).map_err(io(to))?;
    }
    Ok(())
}

/// `from` mirrored at `to` with hard links; a link inside refuses the move (a pack's folders are real).
fn link_tree(from: &Path, to: &Path) -> Result<()> {
    let meta = std::fs::symlink_metadata(from).map_err(io(from))?;
    if !meta.is_dir() {
        return Err(Error::Config(format!(
            "{} is not a plain folder",
            from.display()
        )));
    }
    std::fs::create_dir_all(to).map_err(io(to))?;
    for e in std::fs::read_dir(from).map_err(io(from))? {
        let e = e.map_err(io(from))?;
        let t = e.file_type().map_err(io(from))?;
        let dest = to.join(e.file_name());
        if t.is_dir() {
            link_tree(&e.path(), &dest)?;
        } else if t.is_file() {
            link_file(&e.path(), &dest)?;
        } else {
            return Err(Error::Config(format!(
                "{} is a link: the pack is not moved",
                e.path().display()
            )));
        }
    }
    Ok(())
}

fn read_kept_from(dir: &Path) -> Option<KeptFrom> {
    serde_json::from_slice(&std::fs::read(dir.join(KEPT_FROM)).ok()?).ok()
}

/// The copy of game `name`'s version `minecraft` an earlier move kept, when there is one.
pub fn kept_copy(layout: &crate::layout::Layout, name: &str, minecraft: &str) -> Option<String> {
    let names = instance::list(layout).ok()?;
    names.into_iter().find(|id| {
        id != name
            && layout
                .instance(id)
                .ok()
                .and_then(|d| read_kept_from(&d))
                .is_some_and(|k| k.source == name && k.minecraft == minecraft)
    })
}

/// A free id for the copy of game `name` on `minecraft` („shadery-plynne-26-3”).
fn keep_id_for(layout: &crate::layout::Layout, name: &str, minecraft: &str) -> Result<String> {
    let taken = instance::list(layout)?;
    Ok(instance::new_id(
        &format!("{name}-{}", minecraft.replace('.', "-")),
        &taken,
    ))
}

/// The old version as a game of its own (module docs): the whole instance folder copied into a hidden folder, the pack
/// markers and the move's own files taken out, its config written as the player's own game named `title` (the same
/// version and loader), then renamed into place: whole or not there at all.
fn keep_old_version(
    layout: &crate::layout::Layout,
    name: &str,
    cfg: &InstanceConfig,
    id: &str,
    title: &str,
    mv: &Move,
) -> Result<()> {
    let from = layout.instance(name)?;
    let root = layout.instances();
    let part = root.join(format!("{KEEP_PART}{id}"));
    let _ = std::fs::remove_dir_all(&part);
    let built = (|| -> Result<()> {
        copy_tree(&from, &part)?;
        let mut gone: Vec<String> = [
            WORK,
            JOURNAL,
            MOVED,
            ORIGIN,
            crate::packact::MARKER,
            crate::packact::RECORD,
        ]
        .map(str::to_string)
        .to_vec();
        gone.extend(mv.extra_files.iter().map(|(n, _)| n.clone()));
        for n in &gone {
            remove_any(&part.join(n));
            remove_any(&part.join(".minecraft").join(n));
        }
        let mut own = cfg.clone();
        own.name = id.to_string();
        own.pack = None;
        own.title = Some(title.to_string());
        let text = instance::checked_toml(&own)?;
        crate::write_atomic(&part.join(instance::CONFIG_FILE), text.as_bytes(), 0o644)?;
        write_json(
            &part.join(KEPT_FROM),
            &KeptFrom {
                source: name.to_string(),
                minecraft: cfg.minecraft.clone(),
            },
        )?;
        std::fs::rename(&part, root.join(id)).map_err(io(&part))?;
        crate::os::sync_path(&root).map_err(io(&root))
    })();
    if built.is_err() {
        let _ = std::fs::remove_dir_all(&part);
    }
    built
}

/// The bytes of a folder's files, links not followed.
fn size_of(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(e.path()),
                Ok(t) if t.is_file() => total += e.metadata().map(|m| m.len()).unwrap_or(0),
                _ => {}
            }
        }
    }
    total
}

/// A plain copy of a folder (links and special files left out), each file written to disk.
fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to).map_err(io(to))?;
    for e in std::fs::read_dir(from).map_err(io(from))? {
        let e = e.map_err(io(from))?;
        let t = e.file_type().map_err(io(from))?;
        let dest = to.join(e.file_name());
        if t.is_dir() {
            copy_tree(&e.path(), &dest)?;
        } else if t.is_file() {
            std::fs::copy(e.path(), &dest).map_err(io(&dest))?;
            crate::os::sync_path(&dest).map_err(io(&dest))?;
        }
    }
    crate::os::sync_path(to).map_err(io(to))
}

#[cfg(test)]
#[path = "packmove_tests.rs"]
mod tests;
