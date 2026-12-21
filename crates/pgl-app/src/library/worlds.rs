//! The real worlds: the instance's `saves/`. A world is a folder with a `level.dat` (gzip NBT:
//! `Data.LevelName`, `Data.GameType`, `Data.Version.Name`, `Data.LastPlayed` in ms since 1970,
//! hardcore in `Data.difficulty_settings.hardcore` since 26.x, `Data.hardcore` before).
//!
//! Back up: a zip of the world's folder in `<data>/backups/<game>/` (outside the game's folder,
//! so removing a game leaves its copies), zip64 when it needs it. The copies made before, in the instance's own
//! `backups/`, are listed too. „Kopie” lists a world's copies by the zip's top folder (never by the file name: world
//! folders have `-` in them); „Przywróć” unpacks one under a hidden name in `saves/` (every entry under the one top
//! folder, no link, no path out of it) and renames it to a free name (`<world> (2)`): never over a world.
//! Delete: only a real folder directly in `saves/` (never a link, never a path from outside).
//! Open folder: `xdg-open`, offered only where it can open one ([`can_open_folders`]).
//! Copy or move to another instance: the world's folder copied file by file (links inside it are
//! not followed) under a hidden name in the target's `saves/`, then renamed to a free name; a move
//! removes the original only after the copy is complete.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::nbt::{self, Tag};
use super::{GameMode, KeptWorld, LangCell, Outcome, World, WorldStore};
use crate::i18n::Lang;

/// The largest `level.dat` unpacked.
const MAX_LEVEL_DAT: u64 = 32 << 20;

/// The clock the "last played" days are counted from (a test or a shot holds it still).
pub type Clock = Arc<dyn Fn() -> SystemTime + Send + Sync>;

/// Where the worlds are: one folder for every instance (the shots, the tests), or each instance's
/// own game folder.
enum Folder {
    Fixed(PathBuf),
    Instances(super::instances::GameDirs),
}

pub struct SavesFolder {
    folder: Folder,
    lang: Arc<LangCell>,
    clock: Clock,
    open_folders: bool,
    /// Where the worlds of removed packs are kept (note 20): `kept-worlds/` in the data folder,
    /// outside `instances/`.
    kept_dir: Option<PathBuf>,
}

/// The kept worlds' folder in the data folder.
pub const KEPT_DIR: &str = "kept-worlds";

impl SavesFolder {
    /// The worlds in `game_dir`, whatever instance is asked for (a shot, a test).
    pub fn new(game_dir: impl Into<PathBuf>, lang: Arc<LangCell>, open_folders: bool) -> Self {
        Self::with_folder(Folder::Fixed(game_dir.into()), lang, open_folders)
    }

    /// Each instance's own worlds, in its game folder.
    pub fn of(dirs: super::instances::GameDirs, lang: Arc<LangCell>, open_folders: bool) -> Self {
        let kept = dirs.layout().root().join(KEPT_DIR);
        Self {
            kept_dir: Some(kept),
            ..Self::with_folder(Folder::Instances(dirs), lang, open_folders)
        }
    }

    fn with_folder(folder: Folder, lang: Arc<LangCell>, open_folders: bool) -> Self {
        Self {
            folder,
            lang,
            clock: Arc::new(SystemTime::now),
            open_folders,
            kept_dir: None,
        }
    }

    /// `instance`'s game folder (a name an instance cannot have is refused).
    fn game_dir(&self, instance: &str) -> Result<PathBuf, String> {
        match &self.folder {
            Folder::Fixed(dir) => Ok(dir.clone()),
            Folder::Instances(dirs) => dirs.game(instance),
        }
    }

    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    fn saves(&self, instance: &str) -> Result<PathBuf, String> {
        Ok(self.game_dir(instance)?.join("saves"))
    }

    /// Where `instance`'s backups go: `<data>/backups/<instance>/` (one folder for every instance: `backups/`
    /// beside the game folder).
    pub fn backup_dir(&self, instance: &str) -> Result<PathBuf, String> {
        let game = self.game_dir(instance)?;
        Ok(match &self.folder {
            Folder::Instances(dirs) => backups_of(dirs.layout(), instance),
            Folder::Fixed(_) => Self::old_backups(&game),
        })
    }

    /// Where copies were made before: `backups/` beside the game folder, in the instance.
    fn old_backups(game: &Path) -> PathBuf {
        match game.parent() {
            Some(p) => p.join("backups"),
            None => game.join("backups"),
        }
    }

    /// Every folder `instance`'s copies may be in: today's, then the one before.
    fn backup_dirs(&self, instance: &str) -> Result<Vec<PathBuf>, String> {
        let mut dirs = vec![self.backup_dir(instance)?];
        let old = Self::old_backups(&self.game_dir(instance)?);
        if !dirs.contains(&old) {
            dirs.push(old);
        }
        Ok(dirs)
    }

    /// `path` when it is a copy of `instance`: a plain `.zip` file directly in one of its backup folders.
    fn backup_file(&self, instance: &str, path: &Path) -> Result<PathBuf, String> {
        let gone = || {
            self.say(
                "Tej kopii już nie ma.".into(),
                "That backup is gone.".into(),
            )
        };
        let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(gone)?;
        if !name.ends_with(".zip") || name.starts_with('.') {
            return Err(gone());
        }
        let parent = path.parent().ok_or_else(gone)?;
        if !self.backup_dirs(instance)?.iter().any(|d| d == parent) {
            return Err(gone());
        }
        match std::fs::symlink_metadata(path) {
            Ok(m) if m.is_file() => Ok(path.to_path_buf()),
            _ => Err(gone()),
        }
    }

    fn say(&self, pl: String, en: String) -> String {
        match self.lang.get() {
            Lang::Pl => pl,
            Lang::En => en,
        }
    }

    /// The world's folder: a plain folder directly in `instance`'s `saves/`, named `id`.
    fn world_dir(&self, instance: &str, id: &str) -> Result<PathBuf, String> {
        let bad = || {
            self.say(
                "Tego świata już nie ma w folderze gry.".into(),
                "That world is no longer in the game folder.".into(),
            )
        };
        if id.is_empty() || id == "." || id == ".." || id.contains(['/', '\\', '\0']) {
            return Err(bad());
        }
        let dir = self.saves(instance)?.join(id);
        match std::fs::symlink_metadata(&dir) {
            Ok(m) if m.is_dir() => Ok(dir),
            _ => Err(bad()),
        }
    }
}

/// Whether a folder can be opened for the player here: a desktop with `xdg-open` on the PATH,
/// not Steam's gaming mode (nothing there shows a file manager).
pub fn can_open_folders(gaming_mode: bool) -> bool {
    !gaming_mode
        && std::env::var_os("PATH")
            .is_some_and(|path| std::env::split_paths(&path).any(|d| d.join("xdg-open").is_file()))
}

/// What `level.dat` says about a world.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Level {
    pub name: String,
    pub mode: GameMode,
    pub version: String,
    /// Milliseconds since 1970; 0 when never.
    pub last_played: i64,
    /// `Data.version`, the storage format (19133 Anvil, 19132 McRegion; none in the Alpha format).
    pub storage: Option<i64>,
}

pub fn read_level(path: &Path) -> Result<Level, String> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(f)
        .take(MAX_LEVEL_DAT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_LEVEL_DAT {
        return Err("level.dat is too big".into());
    }
    let (_, root) = nbt::read(&bytes)?;
    let data = root.get("Data").ok_or("level.dat has no Data")?;
    let int = |t: Option<&Tag>| t.and_then(Tag::as_i64);
    let hardcore = int(data
        .get("difficulty_settings")
        .and_then(|d| d.get("hardcore")))
    .or_else(|| int(data.get("hardcore")))
    .unwrap_or(0)
        != 0;
    let mode = match int(data.get("GameType")).unwrap_or(0) {
        _ if hardcore => GameMode::Hardcore,
        1 => GameMode::Creative,
        2 => GameMode::Adventure,
        3 => GameMode::Spectator,
        _ => GameMode::Survival,
    };
    Ok(Level {
        name: data
            .get("LevelName")
            .and_then(Tag::as_str)
            .unwrap_or_default(),
        mode,
        version: (data.get("Version").and_then(|v| v.get("Name")))
            .and_then(Tag::as_str)
            .unwrap_or_default(),
        last_played: int(data.get("LastPlayed")).unwrap_or(0),
        storage: int(data.get("version")),
    })
}

/// The bytes of a folder's files, links not followed.
fn size_of(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            match e.metadata() {
                Ok(m) if m.is_dir() => stack.push(e.path()),
                Ok(m) if m.is_file() => total += m.len(),
                _ => {}
            }
        }
    }
    total
}

/// Every file and folder under `dir` (relative paths with `/`; a folder's ends with `/`), links
/// skipped, sorted. A name that is not UTF-8 fails: a zip would store it changed.
fn files_of(dir: &Path) -> std::io::Result<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    let mut stack = vec![(String::new(), dir.to_path_buf())];
    while let Some((rel, d)) = stack.pop() {
        for e in std::fs::read_dir(&d)? {
            let e = e?;
            let name = e.file_name().into_string().map_err(|n| {
                std::io::Error::other(format!("a name that is not UTF-8: {}", n.to_string_lossy()))
            })?;
            let rel = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            let t = e.file_type()?;
            if t.is_dir() {
                out.push((format!("{rel}/"), e.path()));
                stack.push((rel, e.path()));
            } else if t.is_file() {
                out.push((rel, e.path()));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Zips `dir` into `to` (written beside as `.part`, renamed when whole), the world's folder name
/// at the top as the game's own "Backup" does.
pub fn zip_folder(dir: &Path, top: &str, to: &Path) -> Result<(), String> {
    use std::io::Write as _;
    // Our own part file: two backups at once never share one.
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let part = to.with_extension(format!("zip.{}-{n}.part", std::process::id()));
    let result = (|| -> Result<(), String> {
        let f = std::fs::File::create(&part).map_err(|e| e.to_string())?;
        let mut z = zip::ZipWriter::new(std::io::BufWriter::new(f));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .large_file(false);
        for (rel, path) in files_of(dir).map_err(|e| e.to_string())? {
            if let Some(folder) = rel.strip_suffix('/') {
                // Empty folders too (the game expects some, as `data/`).
                z.add_directory(format!("{top}/{folder}"), opts)
                    .map_err(|e| e.to_string())?;
                continue;
            }
            let len = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
            let opts = opts.large_file(len >= u64::from(u32::MAX));
            z.start_file(format!("{top}/{rel}"), opts)
                .map_err(|e| e.to_string())?;
            let mut src = std::fs::File::open(&path).map_err(|e| e.to_string())?;
            std::io::copy(&mut src, &mut z).map_err(|e| e.to_string())?;
        }
        let mut w = z.finish().map_err(|e| e.to_string())?;
        w.flush().map_err(|e| e.to_string())?;
        Ok(())
    })();
    match result {
        // Published only under a name nobody took meanwhile (a link fails if it exists).
        Ok(()) => {
            let linked = std::fs::hard_link(&part, to).map_err(|e| e.to_string());
            let _ = std::fs::remove_file(&part);
            linked
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

/// `YYYYMMDD-HHMMSS` in UTC.
fn stamp(t: SystemTime) -> String {
    let s = t
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let (days, rest) = (s.div_euclid(86_400), s.rem_euclid(86_400));
    // Civil from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// Where game `instance`'s world copies are kept: `<data>/backups/<instance>/` („Kopie” lists them by world).
pub fn backups_of(layout: &pgl_core::Layout, instance: &str) -> PathBuf {
    layout.root().join("backups").join(instance)
}

/// What [`copy_worlds`] left: where the copies are and each one made.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorldCopies {
    pub dir: PathBuf,
    pub files: Vec<PathBuf>,
}

/// Why [`copy_worlds`] made no copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyError {
    /// The disk has `free` bytes, the copies need `need`.
    NoSpace {
        need: u64,
        free: u64,
    },
    Failed(String),
}

/// Room kept free beside the copies' own size.
pub const COPY_MARGIN: u64 = 64 * 1024 * 1024;

/// Every world folder under `saves` (a link to a world elsewhere too), by name.
fn world_dirs(saves: &Path) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = (std::fs::read_dir(saves).into_iter().flatten())
        .flatten()
        .filter(|e| std::fs::metadata(e.path()).is_ok_and(|m| m.is_dir()))
        .filter_map(|e| Some((e.file_name().into_string().ok()?, e.path())))
        .filter(|(name, _)| !name.starts_with('.'))
        .collect();
    out.sort();
    out
}

/// Whether zip `at` holds exactly `dir`'s files under `top`, each read back whole (the zip's own CRC check) and of
/// the size on disk.
fn zip_matches(dir: &Path, top: &str, at: &Path) -> Result<(), String> {
    let f = std::fs::File::open(at).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| e.to_string())?;
    let mut want: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
    for (rel, path) in files_of(dir).map_err(|e| e.to_string())? {
        if !rel.ends_with('/') {
            let len = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
            want.insert(format!("{top}/{rel}"), len);
        }
    }
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| e.to_string())?;
        if e.is_dir() {
            continue;
        }
        let name = e.name().map_err(|e| e.to_string())?.into_owned();
        let read = std::io::copy(&mut e, &mut std::io::sink()).map_err(|e| e.to_string())?;
        match want.remove(&name) {
            Some(len) if len == read => {}
            Some(len) => return Err(format!("{name}: {read} bytes of {len}")),
            None => return Err(format!("{name}: not a file of the world")),
        }
    }
    match want.keys().next() {
        Some(missing) => Err(format!("{missing}: missing from the copy")),
        None => Ok(()),
    }
}

/// A copy of every world of a game before a change that converts them (a pack update to a newer Minecraft
/// version): each world of `game`'s `saves/`, and of its split players' own folders (`players/<id>/saves`), zipped
/// into `to` as „Kopie” does (`<world>-<stamp>-pack-update.zip`, the world's folder on top: Światy → Kopie lists it
/// under its world and „Przywróć” unpacks it as a new world), then read back and compared with the world.
/// `free` answers how many bytes `to`'s disk still takes (`None`: unknown, the copy is tried); too little refuses
/// before anything is written. Any failure removes the copies this call made.
pub fn copy_worlds(
    game: &Path,
    to: &Path,
    now: SystemTime,
    free: &dyn Fn(&Path) -> Option<u64>,
) -> Result<WorldCopies, CopyError> {
    let mut worlds: Vec<(String, String, PathBuf)> = (world_dirs(&game.join("saves")).into_iter())
        .map(|(name, dir)| (name, String::new(), dir))
        .collect();
    // A split player's own folder is `players/<id>/` beside the game folder or in it.
    let players = [
        game.parent().map(|p| p.join("players")),
        Some(game.join("players")),
    ];
    for dir in players.into_iter().flatten() {
        for (player, at) in world_dirs(&dir) {
            let tag: String = player
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .take(8)
                .collect();
            for (name, dir) in world_dirs(&at.join("saves")) {
                worlds.push((name, format!("-player-{tag}"), dir));
            }
        }
    }
    let mut copies = WorldCopies {
        dir: to.to_path_buf(),
        files: Vec::new(),
    };
    if worlds.is_empty() {
        return Ok(copies);
    }
    let need = (worlds.iter().map(|(_, _, d)| size_of(d)).sum::<u64>()).saturating_add(COPY_MARGIN);
    if let Some(free) = free(to)
        && free < need
    {
        return Err(CopyError::NoSpace { need, free });
    }
    let stamp = stamp(now);
    let made = (|| -> Result<(), String> {
        std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
        for (name, tag, dir) in &worlds {
            let base = format!("{name}-{stamp}{tag}-pack-update");
            let at = (0..100)
                .map(|n| match n {
                    0 => to.join(format!("{base}.zip")),
                    n => to.join(format!("{base}-{n}.zip")),
                })
                .find(|p| !p.exists())
                .ok_or("no free name")?;
            zip_folder(dir, name, &at).map_err(|e| format!("{name}: {e}"))?;
            copies.files.push(at.clone());
            zip_matches(dir, name, &at).map_err(|e| format!("{name}: {e}"))?;
        }
        Ok(())
    })();
    match made {
        Ok(()) => Ok(copies),
        Err(why) => {
            for f in &copies.files {
                let _ = std::fs::remove_file(f);
            }
            Err(CopyError::Failed(why))
        }
    }
}

impl SavesFolder {
    /// The worlds of one `saves/` folder, last played first.
    fn worlds_in(&self, saves: PathBuf) -> Result<Vec<World>, String> {
        let entries = match std::fs::read_dir(saves) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(self.say(
                    format!("Nie da się odczytać folderu światów: {e}"),
                    format!("The worlds folder cannot be read: {e}"),
                ));
            }
        };
        let now = (self.clock)();
        let mut worlds: Vec<(i64, World)> = Vec::new();
        for e in entries.flatten() {
            let Ok(t) = e.file_type() else { continue };
            // A link to a world elsewhere is listed, read only (followed for its level.dat).
            let linked = t.is_symlink() && std::fs::metadata(e.path()).is_ok_and(|m| m.is_dir());
            if !t.is_dir() && !linked {
                continue;
            }
            let id = e.file_name().to_string_lossy().into_owned();
            let dir = e.path();
            // A folder without a readable level.dat is not a world the game lists either.
            let Ok(level) = read_level(&dir.join("level.dat")) else {
                continue;
            };
            let days = (level.last_played > 0).then(|| {
                let at = SystemTime::UNIX_EPOCH + Duration::from_millis(level.last_played as u64);
                (now.duration_since(at).unwrap_or_default().as_secs() / 86_400) as u32
            });
            let mb = if linked { 0 } else { size_of(&dir) }.div_ceil(1_000_000);
            worlds.push((
                level.last_played,
                World {
                    name: if level.name.is_empty() {
                        id.clone()
                    } else {
                        level.name
                    },
                    id,
                    mode: level.mode,
                    last_played_days: days,
                    size_mb: u32::try_from(mb).unwrap_or(u32::MAX),
                    minecraft: level.version,
                    linked,
                    storage: level.storage,
                },
            ));
        }
        // The game's own order: last played first.
        worlds.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
        Ok(worlds.into_iter().map(|(_, w)| w).collect())
    }
}

/// The one top folder of a world's zip (`None`: not a zip, empty, or more than one top folder).
pub fn zip_top(path: &Path) -> Option<String> {
    let f = std::fs::File::open(path).ok()?;
    let mut z = zip::ZipArchive::new(f).ok()?;
    let mut top: Option<String> = None;
    for i in 0..z.len() {
        let entry = z.by_index_raw(i).ok()?;
        let name = entry.enclosed_name()?;
        let first = name.components().next()?.as_os_str().to_str()?.to_string();
        match &top {
            None => top = Some(first),
            Some(t) if *t == first => {}
            Some(_) => return None,
        }
    }
    top
}

/// The largest world a copy is unpacked to, and the most entries it may have.
const MAX_RESTORE_BYTES: u64 = 64 << 30;
const MAX_RESTORE_ENTRIES: usize = 1 << 20;

/// Unpacks a world's zip into `into` (which must not exist): every entry under `top/`, no link, no path out of it;
/// the folder is `into/<top>`'s content, written as `into` itself.
fn unzip_world(path: &Path, top: &str, into: &Path) -> Result<(), String> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    if z.len() > MAX_RESTORE_ENTRIES {
        return Err("too many files".into());
    }
    std::fs::create_dir(into).map_err(|e| e.to_string())?;
    let mut total = 0u64;
    for i in 0..z.len() {
        let mut entry = z.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_symlink() {
            return Err(format!(
                "a link in the backup: {}",
                entry.name().unwrap_or_default()
            ));
        }
        let name = entry.enclosed_name().ok_or_else(|| {
            format!(
                "a path out of the world: {}",
                entry.name().unwrap_or_default()
            )
        })?;
        let rel = name.strip_prefix(top).map_err(|_| {
            format!(
                "a file outside the world: {}",
                entry.name().unwrap_or_default()
            )
        })?;
        let to = into.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        total = total.saturating_add(entry.size());
        if total > MAX_RESTORE_BYTES {
            return Err("the backup is too large".into());
        }
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&to)
            .map_err(|e| e.to_string())?;
        std::io::copy(&mut (&mut entry).take(MAX_RESTORE_BYTES), &mut out)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The picture files the game writes to `screenshots/` (and what a player may put there).
fn is_shot(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !name.starts_with('.') && [".png", ".jpg", ".jpeg"].iter().any(|e| lower.ends_with(e))
}

/// The largest screenshot decoded (a 16K shot of a mod is not one to show).
const MAX_SHOT_BYTES: u64 = 256 << 20;

/// A picture file decoded and scaled to fit `w`×`h` (never up), as BGRA.
pub fn picture_fitting(path: &Path, w: u32, h: u32) -> Option<super::addgame::Picture> {
    if std::fs::metadata(path).ok()?.len() > MAX_SHOT_BYTES {
        return None;
    }
    let mut reader = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(1 << 30);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let img = if img.width() > w || img.height() > h {
        img.resize(w, h, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut bgra = rgba.into_raw();
    for px in bgra.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    Some(super::addgame::Picture { w, h, bgra })
}

/// `YYYY-MM-DD HH:MM` (UTC) of a stamp's time.
fn made_text(t: SystemTime) -> String {
    let s = stamp(t);
    format!(
        "{}-{}-{} {}:{}",
        &s[0..4],
        &s[4..6],
        &s[6..8],
        &s[9..11],
        &s[11..13]
    )
}

impl SavesFolder {
    /// Screenshot `name` of `instance`: a plain picture file directly in its `screenshots/`.
    fn shot_file(&self, instance: &str, name: &str) -> Result<PathBuf, String> {
        let gone = || {
            self.say(
                "Tego zrzutu już nie ma.".into(),
                "That screenshot is gone.".into(),
            )
        };
        if !is_shot(name) || name.contains(['/', '\\', '\0']) {
            return Err(gone());
        }
        let path = self.game_dir(instance)?.join("screenshots").join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() => Ok(path),
            _ => Err(gone()),
        }
    }
}

impl WorldStore for SavesFolder {
    fn shots(&self, instance: &str) -> Result<Vec<super::Shot>, String> {
        let dir = self.game_dir(instance)?.join("screenshots");
        let Ok(read) = std::fs::read_dir(&dir) else {
            return Ok(Vec::new());
        };
        let mut out: Vec<(SystemTime, super::Shot)> = read
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_str()?.to_string();
                let m = std::fs::symlink_metadata(e.path()).ok()?;
                (m.is_file() && is_shot(&name)).then(|| {
                    let t = m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    (
                        t,
                        super::Shot {
                            name,
                            size: m.len(),
                            made: made_text(t),
                        },
                    )
                })
            })
            .collect();
        out.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.name.cmp(&a.1.name)));
        Ok(out.into_iter().map(|(_, s)| s).collect())
    }

    fn shot_picture(
        &self,
        instance: &str,
        name: &str,
        w: u32,
        h: u32,
    ) -> Option<super::addgame::Picture> {
        picture_fitting(&self.shot_file(instance, name).ok()?, w, h)
    }

    fn delete_shot(&self, instance: &str, name: &str) -> Outcome {
        match self.shot_file(instance, name) {
            Ok(p) => match std::fs::remove_file(&p) {
                Ok(()) => Outcome::Done,
                Err(e) => Outcome::Failed(self.say(
                    format!("Nie udało się usunąć zrzutu: {e}"),
                    format!("The screenshot could not be removed: {e}"),
                )),
            },
            Err(why) => Outcome::Failed(why),
        }
    }

    fn open_game(&self, instance: &str) -> Outcome {
        if !self.open_folders {
            return Outcome::Failed(self.say(
                "Tutaj nie da się otworzyć folderu.".into(),
                "A folder cannot be opened here.".into(),
            ));
        }
        match self.game_dir(instance) {
            Ok(dir) => open_dir(&dir),
            Err(why) => Outcome::Failed(why),
        }
    }

    fn open_shots(&self, instance: &str) -> Outcome {
        let dir = match self.game_dir(instance) {
            Ok(g) => g.join("screenshots"),
            Err(why) => return Outcome::Failed(why),
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return Outcome::Failed(e.to_string());
        }
        match std::process::Command::new("xdg-open").arg(&dir).spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
                Outcome::Done
            }
            Err(e) => Outcome::Failed(self.say(
                format!("Nie da się otworzyć folderu: {e}"),
                format!("The folder cannot be opened: {e}"),
            )),
        }
    }

    fn backups(&self, instance: &str, world: &str) -> Result<Vec<super::Backup>, String> {
        let mut out: Vec<(SystemTime, super::Backup)> = Vec::new();
        for dir in self.backup_dirs(instance)? {
            let Ok(read) = std::fs::read_dir(&dir) else {
                continue;
            };
            for e in read.flatten() {
                let path = e.path();
                let Some(name) = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(str::to_string)
                else {
                    continue;
                };
                let Ok(m) = std::fs::symlink_metadata(&path) else {
                    continue;
                };
                if !m.is_file() || !name.ends_with(".zip") || name.starts_with('.') {
                    continue;
                }
                if zip_top(&path).as_deref() != Some(world) {
                    continue;
                }
                let t = m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                out.push((
                    t,
                    super::Backup {
                        path,
                        name,
                        world: world.to_string(),
                        size: m.len(),
                        made: made_text(t),
                    },
                ));
            }
        }
        out.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.name.cmp(&b.1.name)));
        Ok(out.into_iter().map(|(_, b)| b).collect())
    }

    fn restore_backup(&self, instance: &str, path: &Path) -> Outcome {
        let fail = |e: String| {
            Outcome::Failed(self.say(
                format!("Nie udało się przywrócić kopii: {e}"),
                format!("The backup could not be restored: {e}"),
            ))
        };
        let (path, saves) = match self
            .backup_file(instance, path)
            .and_then(|p| Ok((p, self.saves(instance)?)))
        {
            Ok(x) => x,
            Err(why) => return Outcome::Failed(why),
        };
        let Some(top) = zip_top(&path) else {
            return fail(self.say(
                "to nie kopia jednego świata".into(),
                "not a backup of one world".into(),
            ));
        };
        if top.starts_with('.') {
            return fail(self.say(
                "to nie kopia jednego świata".into(),
                "not a backup of one world".into(),
            ));
        }
        if let Err(e) = std::fs::create_dir_all(&saves) {
            return fail(e.to_string());
        }
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let part = saves.join(format!(".restore-{}-{n}.pgl-part", std::process::id()));
        let _ = std::fs::remove_dir_all(&part);
        let done = unzip_world(&path, &top, &part).and_then(|()| {
            // A free name: the world's own while it is not there, else „<world> (2)”…
            let name = (1..1000)
                .map(|n| match n {
                    1 => top.clone(),
                    n => format!("{top} ({n})"),
                })
                .find(|n| std::fs::symlink_metadata(saves.join(n)).is_err())
                .ok_or_else(|| "no free name".to_string())?;
            let to = saves.join(&name);
            if std::fs::symlink_metadata(&to).is_ok() {
                return Err("the name was taken meanwhile".into());
            }
            std::fs::rename(&part, &to).map_err(|e| e.to_string())?;
            let _ = pgl_core::os::sync_path(&saves);
            Ok(to)
        });
        let to = match done {
            Ok(to) => to,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&part);
                return fail(e);
            }
        };
        // Its name says it is the copy (the game lists both by name).
        let when = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .map(made_text)
            .unwrap_or_default();
        if let Ok(level) = read_level(&to.join("level.dat")) {
            let date = when.split(' ').next().unwrap_or_default();
            let name = self.say(
                format!("{} (kopia z {date})", level.name),
                format!("{} (backup of {date})", level.name),
            );
            if let Err(e) = set_level_name(&to, &name) {
                eprintln!("worlds: the restored world keeps its name: {e}");
            }
        }
        Outcome::Done
    }

    fn delete_backup(&self, instance: &str, path: &Path) -> Outcome {
        match self.backup_file(instance, path) {
            Ok(p) => match std::fs::remove_file(&p) {
                Ok(()) => Outcome::Done,
                Err(e) => Outcome::Failed(self.say(
                    format!("Nie udało się usunąć kopii: {e}"),
                    format!("The backup could not be removed: {e}"),
                )),
            },
            Err(why) => Outcome::Failed(why),
        }
    }

    fn worlds(&self, instance: &str) -> Result<Vec<World>, String> {
        self.worlds_in(self.saves(instance)?)
    }

    fn player_worlds(&self, instance: &str, uuid: &str) -> Result<Vec<World>, String> {
        if !pgl_core::accounts::valid_uuid(uuid) {
            return Ok(Vec::new());
        }
        let game = self.game_dir(instance)?;
        let Some(inst) = game.parent() else {
            return Ok(Vec::new());
        };
        // A split player's own game folder (`pgl_core::split::game_dir`): `<instance>/players/<uuid>`.
        self.worlds_in(inst.join("players").join(uuid).join("saves"))
    }

    fn open_folder(&self, instance: &str, id: &str) -> Outcome {
        if !self.open_folders {
            return Outcome::Failed(self.say(
                "Tutaj nie da się otworzyć folderu.".into(),
                "A folder cannot be opened here.".into(),
            ));
        }
        let dir = match self.world_dir(instance, id) {
            Ok(d) => d,
            Err(why) => return Outcome::Failed(why),
        };
        match std::process::Command::new("xdg-open")
            .arg(&dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            // Reaped off the caller's thread: xdg-open returns at once, the file manager stays.
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
                Outcome::Done
            }
            Err(e) => Outcome::Failed(self.say(
                format!("Nie da się otworzyć folderu: {e}"),
                format!("The folder cannot be opened: {e}"),
            )),
        }
    }

    fn back_up(&self, instance: &str, id: &str) -> Outcome {
        let (dir, backups) = match self
            .world_dir(instance, id)
            .and_then(|d| Ok((d, self.backup_dir(instance)?)))
        {
            Ok(d) => d,
            Err(why) => return Outcome::Failed(why),
        };
        let fail = |e: String| {
            Outcome::Failed(self.say(
                format!("Kopia zapasowa się nie udała: {e}"),
                format!("The backup failed: {e}"),
            ))
        };
        if let Err(e) = std::fs::create_dir_all(&backups) {
            return fail(e.to_string());
        }
        let base = format!("{id}-{}", stamp((self.clock)()));
        // The first free name; a name taken between the look and the publish tries the next.
        for n in 0..100 {
            let to = match n {
                0 => backups.join(format!("{base}.zip")),
                n => backups.join(format!("{base}-{n}.zip")),
            };
            if to.exists() {
                continue;
            }
            match zip_folder(&dir, id, &to) {
                Ok(()) => return Outcome::Saved(to),
                Err(_) if to.exists() => continue,
                Err(e) => return fail(e),
            }
        }
        fail(self.say("brak wolnej nazwy".into(), "no free name".into()))
    }

    fn delete(&self, instance: &str, id: &str) -> Outcome {
        let dir = match self.world_dir(instance, id) {
            Ok(d) => d,
            Err(why) => return Outcome::Failed(why),
        };
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => Outcome::Done,
            Err(e) => Outcome::Failed(self.say(
                format!("Nie da się usunąć świata: {e}"),
                format!("The world cannot be deleted: {e}"),
            )),
        }
    }

    fn copy_to(&self, instance: &str, id: &str, target: &str) -> Outcome {
        match self.send(instance, id, target, false) {
            Ok(_) => Outcome::Done,
            Err(why) => Outcome::Failed(why),
        }
    }

    /// The copy first; the world leaves `instance` only once the copy is whole: every entry
    /// copied (a link or a special file in the world fails the move, the world staying here)
    /// and on disk.
    /// The name the world shows (`Data.LevelName` in its `level.dat`); its folder keeps its name, so nothing keyed
    /// by the folder (the game's own `saves/` entry, Xaero's waypoints and map) changes. Refused while the game has
    /// the world open (it holds `session.lock` and would write its own `level.dat` back). The old file is kept as
    /// `level.dat_old` first, as the game itself does.
    fn rename(&self, instance: &str, id: &str, name: &str) -> Outcome {
        let dir = match self.world_dir(instance, id) {
            Ok(d) => d,
            Err(why) => return Outcome::Failed(why),
        };
        let fail = |e: String| {
            Outcome::Failed(self.say(
                format!("Nie udało się zmienić nazwy świata: {e}"),
                format!("The world could not be renamed: {e}"),
            ))
        };
        if world_open(&dir) {
            return Outcome::Failed(self.say(
                "Ten świat jest otwarty w grze – zamknij go i spróbuj jeszcze raz.".into(),
                "This world is open in the game – leave it and try again.".into(),
            ));
        }
        match set_level_name(&dir, name) {
            Ok(()) => Outcome::Done,
            Err(e) => fail(e),
        }
    }

    fn move_to(&self, instance: &str, id: &str, target: &str) -> Outcome {
        let from = match self.send(instance, id, target, true) {
            Ok(from) => from,
            Err(why) => return Outcome::Failed(why),
        };
        match std::fs::remove_dir_all(&from) {
            Ok(()) => Outcome::Done,
            Err(e) => Outcome::Failed(self.say(
                format!("Świat skopiowany, ale nie usunięty stąd: {e}"),
                format!("The world was copied but not removed from here: {e}"),
            )),
        }
    }

    fn keep_all(&self, instance: &str) -> Result<Vec<String>, String> {
        let Some(kept) = &self.kept_dir else {
            return Err(self.say(
                "Tu nie ma miejsca na zachowane światy.".into(),
                "There is no place for kept worlds here.".into(),
            ));
        };
        let fail = |e: String| {
            self.say(
                format!("Nie udało się zachować światów: {e}"),
                format!("The worlds could not be kept: {e}"),
            )
        };
        // Every folder in `saves/`, a world whose `level.dat` does not read too (review 4): the
        // removal takes them all. A world that is itself a link lives elsewhere and stays there;
        // our hidden part folders are no worlds.
        let saves = self.saves(instance)?;
        let mut names: Vec<String> = match std::fs::read_dir(&saves) {
            Ok(rd) => (rd.flatten())
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| !n.starts_with('.'))
                .collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(fail(e.to_string())),
        };
        names.sort();
        let mut made: Vec<String> = Vec::new();
        for name in &names {
            match self.copy_into(&saves.join(name), kept, name, true) {
                Ok(id) => made.push(id),
                Err(e) => {
                    // None of this call's copies stays: the pack is not removed either.
                    for m in &made {
                        let _ = std::fs::remove_dir_all(kept.join(m));
                    }
                    return Err(fail(e.to_string()));
                }
            }
        }
        Ok(made)
    }

    fn keep(&self, instance: &str, id: &str) -> Result<String, String> {
        let Some(kept) = &self.kept_dir else {
            return Err(self.say(
                "Tu nie ma miejsca na zachowane światy.".into(),
                "There is no place for kept worlds here.".into(),
            ));
        };
        let dir = self.world_dir(instance, id)?;
        self.copy_into(&dir, kept, id, true).map_err(|e| {
            self.say(
                format!("Nie udało się zachować świata, więc nic nie zostało usunięte: {e}"),
                format!("The world could not be kept, so nothing was deleted: {e}"),
            )
        })
    }

    fn kept(&self) -> Vec<KeptWorld> {
        let Some(Ok(rd)) = self.kept_dir.as_ref().map(std::fs::read_dir) else {
            return Vec::new();
        };
        let mut out: Vec<KeptWorld> = (rd.flatten())
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| {
                let id = e.file_name().to_string_lossy().into_owned();
                if id.starts_with('.') {
                    return None;
                }
                // A kept folder whose `level.dat` does not read is listed by its name, on no
                // known version (review 4: it can still be removed, never put in a wrong game).
                let (name, minecraft) = match read_level(&e.path().join("level.dat")) {
                    Ok(level) => (level.name, level.version),
                    Err(_) => (id.clone(), String::new()),
                };
                Some(KeptWorld {
                    id,
                    name,
                    minecraft,
                })
            })
            .collect();
        out.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.id.cmp(&b.id))
        });
        out
    }

    fn restore_kept(&self, kept: &str, instance: &str) -> Outcome {
        let Some(dir) = self.kept_dir.as_ref().map(|d| d.join(kept)) else {
            return Outcome::Failed("—".into());
        };
        if kept.starts_with('.') || kept.contains('/') || !dir.is_dir() {
            return Outcome::Failed(self.say(
                "Tego zachowanego świata już nie ma.".into(),
                "That kept world is gone.".into(),
            ));
        }
        let saves = match self.saves(instance) {
            Ok(s) => s,
            Err(why) => return Outcome::Failed(why),
        };
        match self.copy_into(&dir, &saves, kept, true) {
            Ok(_) => Outcome::Done,
            Err(e) => Outcome::Failed(self.say(
                format!("Nie udało się przywrócić świata: {e}"),
                format!("The world could not be restored: {e}"),
            )),
        }
    }

    fn forget_kept(&self, kept: &str) -> Outcome {
        let Some(dir) = self.kept_dir.as_ref().map(|d| d.join(kept)) else {
            return Outcome::Done;
        };
        if kept.starts_with('.') || kept.contains('/') {
            return Outcome::Done;
        }
        match std::fs::symlink_metadata(&dir) {
            Ok(m) if m.is_dir() => match std::fs::remove_dir_all(&dir) {
                Ok(()) => Outcome::Done,
                Err(e) => Outcome::Failed(e.to_string()),
            },
            _ => Outcome::Done,
        }
    }

    fn can_open_folders(&self) -> bool {
        self.open_folders
    }
}

impl SavesFolder {
    /// Copies world `id` of `instance` into `target`'s `saves/` under the first free name (its own,
    /// else „<name> (2)”, …): built under a hidden name and renamed when whole, so the game never
    /// lists half a world. With `whole` (a move) an entry that cannot be copied (a link, a
    /// special file) fails it before the rename, and the copy is written to disk before the
    /// answer. The world's folder, for a move to remove.
    /// Copies world folder `from` into `dir` under a free name from `base` (a hidden part folder
    /// first, renamed into place: half copied is never listed); the name. With `whole` an entry
    /// that cannot be copied (a link, a special file) fails it before the rename (review 4).
    /// Every file, folder and the rename written to disk, as `send` does.
    fn copy_into(
        &self,
        from: &Path,
        dir: &Path,
        base: &str,
        whole: bool,
    ) -> std::io::Result<String> {
        if std::fs::symlink_metadata(dir).is_err() {
            std::fs::create_dir_all(dir)?;
            if let Some(parent) = dir.parent() {
                pgl_core::os::sync_path(parent)?;
            }
        }
        let name = (1..1000)
            .map(|n| match n {
                1 => base.to_string(),
                n => format!("{base} ({n})"),
            })
            .find(|n| std::fs::symlink_metadata(dir.join(n)).is_err())
            .ok_or_else(|| std::io::Error::other("no free name"))?;
        let part = dir.join(format!(".{name}.pgl-part"));
        let _ = std::fs::remove_dir_all(&part);
        let mut skipped = Vec::new();
        let done =
            copy_tree(from, &part, &mut skipped).and_then(|()| {
                if whole && let Some(first) = skipped.first() {
                    return Err(std::io::Error::other(self.say(
                    format!(
                        "{} {} nie da się skopiować (link albo plik specjalny, np. {} w {base})",
                        skipped.len(),
                        if skipped.len() == 1 { "element" } else { "elementów" },
                        first.display()
                    ),
                    format!(
                        "{} item(s) cannot be copied (a link or a special file, e.g. {} in {base})",
                        skipped.len(),
                        first.display()
                    ),
                )));
                }
                std::fs::rename(&part, dir.join(&name))?;
                pgl_core::os::sync_path(dir)
            });
        if let Err(e) = done {
            let _ = std::fs::remove_dir_all(&part);
            return Err(e);
        }
        Ok(name)
    }

    fn send(&self, instance: &str, id: &str, target: &str, whole: bool) -> Result<PathBuf, String> {
        let from = self.world_dir(instance, id)?;
        let to_saves = self.saves(target)?;
        if self.game_dir(target)? == self.game_dir(instance)? {
            return Err(self.say(
                "To jest ta sama gra.".into(),
                "That is the same game.".into(),
            ));
        }
        let fail = |e: std::io::Error| {
            self.say(
                format!("Nie udało się skopiować świata: {e}"),
                format!("The world could not be copied: {e}"),
            )
        };
        std::fs::create_dir_all(&to_saves).map_err(fail)?;
        let name = (1..100)
            .map(|n| match n {
                1 => id.to_string(),
                n => format!("{id} ({n})"),
            })
            .find(|n| std::fs::symlink_metadata(to_saves.join(n)).is_err())
            .ok_or_else(|| self.say("brak wolnej nazwy".into(), "no free name".into()))?;
        let part = to_saves.join(format!(".{name}.pgl-part"));
        let _ = std::fs::remove_dir_all(&part);
        let mut skipped = Vec::new();
        let copied = copy_tree(&from, &part, &mut skipped).and_then(|()| {
            if whole && let Some(first) = skipped.first() {
                return Err(std::io::Error::other(self.say(
                    format!(
                        "{} {} nie da się przenieść (link albo plik specjalny, np. {}); świat zostaje tutaj",
                        skipped.len(),
                        if skipped.len() == 1 { "element" } else { "elementów" },
                        first.display()
                    ),
                    format!(
                        "{} item(s) cannot be moved (a link or a special file, e.g. {}); the world stays here",
                        skipped.len(),
                        first.display()
                    ),
                )));
            }
            // Never over a world that appeared meanwhile.
            if std::fs::symlink_metadata(to_saves.join(&name)).is_ok() {
                return Err(std::io::Error::other("the name was taken meanwhile"));
            }
            std::fs::rename(&part, to_saves.join(&name))?;
            if whole {
                // The rename on disk too, before the original goes.
                pgl_core::os::sync_path(&to_saves)?;
            }
            Ok(())
        });
        if let Err(e) = copied {
            let _ = std::fs::remove_dir_all(&part);
            return Err(fail(e));
        }
        // Xaero's waypoints and map follow the world (keyed by its folder name): copied under the name it has in the
        // target; the original's stay until the world leaves (a move), the copy being whole by then.
        let (from_game, to_game) = (self.game_dir(instance)?, self.game_dir(target)?);
        if let Err(e) = super::xaero::follow(
            &from_game,
            super::xaero::Of::World(id),
            &to_game,
            super::xaero::Of::World(&name),
            whole,
        ) {
            eprintln!("xaero: the map data of world {id} did not follow it: {e}");
        }
        Ok(from)
    }
}

/// Copies the folder `from` to `to` (which must not exist): folders and plain files, each
/// written to disk (`sync_all`); links and special files are left out (never followed out of
/// the world) and named in `skipped`, relative to `from`.
pub(super) fn copy_tree(from: &Path, to: &Path, skipped: &mut Vec<PathBuf>) -> std::io::Result<()> {
    fn walk(from: &Path, to: &Path, rel: &Path, skipped: &mut Vec<PathBuf>) -> std::io::Result<()> {
        std::fs::create_dir(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            let t = e.file_type()?;
            let dest = to.join(e.file_name());
            if t.is_dir() {
                walk(&e.path(), &dest, &rel.join(e.file_name()), skipped)?;
            } else if t.is_file() {
                std::fs::copy(e.path(), &dest)?;
                pgl_core::os::sync_path(&dest)?;
            } else {
                skipped.push(rel.join(e.file_name()));
            }
        }
        pgl_core::os::sync_path(to)
    }
    walk(from, to, Path::new(""), skipped)
}

/// Whether the game has the world open: it holds a lock on the world's `session.lock` while it plays it (Java's
/// `FileChannel.tryLock`: an fcntl record lock on Linux, which flock does not see). Asked by taking the same lock
/// for a moment: refused, another process holds it.
#[cfg(target_os = "linux")]
pub(super) fn world_open(dir: &Path) -> bool {
    use rustix::fs::{FlockOperation, fcntl_lock};
    let Ok(f) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(dir.join("session.lock"))
    else {
        return false;
    };
    match fcntl_lock(&f, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => {
            let _ = fcntl_lock(&f, FlockOperation::NonBlockingUnlock);
            false
        }
        Err(e) => e == rustix::io::Errno::AGAIN || e == rustix::io::Errno::ACCESS,
    }
}

/// Elsewhere Java's lock is the system's own file lock, which `try_lock` sees.
#[cfg(not(target_os = "linux"))]
pub(super) fn world_open(dir: &Path) -> bool {
    let Ok(f) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(dir.join("session.lock"))
    else {
        return false;
    };
    match f.try_lock() {
        Ok(()) => {
            let _ = f.unlock();
            false
        }
        Err(std::fs::TryLockError::WouldBlock) => true,
        Err(std::fs::TryLockError::Error(_)) => false,
    }
}

/// Sets `Data.LevelName` in the world's `level.dat`, every other tag kept byte for byte: the old file copied to
/// `level.dat_old` first, the new one written beside it and renamed over it (on disk before the rename).
pub fn set_level_name(dir: &Path, name: &str) -> Result<(), String> {
    use std::io::Write as _;
    let path = dir.join("level.dat");
    let f = std::fs::File::open(&path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(f)
        .take(MAX_LEVEL_DAT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_LEVEL_DAT {
        return Err("level.dat is too big".into());
    }
    let (root_name, mut root) = nbt::read(&bytes)?;
    let Tag::Compound(items) = &mut root else {
        return Err("level.dat is not a compound".into());
    };
    let Some((_, data)) = items.iter_mut().find(|(k, _)| k == b"Data") else {
        return Err("level.dat has no Data".into());
    };
    data.set("LevelName", Tag::text(name));
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&nbt::write(&root_name, &root))
        .map_err(|e| e.to_string())?;
    let packed = gz.finish().map_err(|e| e.to_string())?;
    std::fs::copy(&path, dir.join("level.dat_old")).map_err(|e| e.to_string())?;
    let part = dir.join(".level.dat.pgl-part");
    let written = (|| {
        let mut out = std::fs::File::create(&part)?;
        out.write_all(&packed)?;
        out.sync_all()?;
        std::fs::rename(&part, &path)?;
        pgl_core::os::sync_path(dir)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&part);
        return Err(e.to_string());
    }
    Ok(())
}

/// Writes a world's `level.dat` as the game does (gzip NBT), for tests and the showcase.
pub fn write_level(dir: &Path, level: &Level, hardcore_new_place: bool) -> std::io::Result<()> {
    use std::io::Write as _;
    std::fs::create_dir_all(dir)?;
    let game_type = match level.mode {
        GameMode::Creative => 1,
        GameMode::Adventure => 2,
        GameMode::Spectator => 3,
        GameMode::Survival | GameMode::Hardcore => 0,
    };
    let hardcore = Tag::Byte(i8::from(level.mode == GameMode::Hardcore));
    let mut data = vec![
        (b"LevelName".to_vec(), Tag::text(&level.name)),
        (b"GameType".to_vec(), Tag::Int(game_type)),
        (b"LastPlayed".to_vec(), Tag::Long(level.last_played)),
    ];
    // A world of before 15w32a names no version (a fixture of an old format: empty `version`).
    if !level.version.is_empty() {
        data.push((b"DataVersion".to_vec(), Tag::Int(5023)));
        data.push((
            b"Version".to_vec(),
            Tag::Compound(vec![
                (b"Id".to_vec(), Tag::Int(5023)),
                (b"Name".to_vec(), Tag::text(&level.version)),
                (b"Series".to_vec(), Tag::text("main")),
                (b"Snapshot".to_vec(), Tag::Byte(0)),
            ]),
        ));
    }
    if let Some(storage) = level.storage {
        data.push((
            b"version".to_vec(),
            Tag::Int(i32::try_from(storage).unwrap_or(19133)),
        ));
    }
    if hardcore_new_place {
        data.push((
            b"difficulty_settings".to_vec(),
            Tag::Compound(vec![
                (b"difficulty".to_vec(), Tag::text("normal")),
                (b"hardcore".to_vec(), hardcore),
            ]),
        ));
    } else {
        data.push((b"hardcore".to_vec(), hardcore));
    }
    let root = Tag::Compound(vec![(b"Data".to_vec(), Tag::Compound(data))]);
    let f = std::fs::File::create(dir.join("level.dat"))?;
    let mut gz = flate2::write::GzEncoder::new(f, flate2::Compression::default());
    gz.write_all(&nbt::write(b"", &root))?;
    gz.finish()?;
    Ok(())
}

/// Folder `dir` in the file manager (`xdg-open`, reaped off the caller's thread); `dir` must be a folder.
pub fn open_dir(dir: &Path) -> Outcome {
    if !dir.is_dir() {
        return Outcome::Failed(format!("{}: not a folder", dir.display()));
    }
    match std::process::Command::new("xdg-open")
        .arg(dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
            Outcome::Done
        }
        Err(e) => Outcome::Failed(format!("xdg-open: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_worlds(game: &Path) {
        for (world, file, body) in [
            ("Alfa", "level.dat", "a".repeat(10)),
            ("Alfa", "region/r.0.0.mca", "b".repeat(5000)),
            ("Beta", "level.dat", "c".repeat(20)),
        ] {
            let at = game.join("saves").join(world).join(file);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, body).unwrap();
        }
        std::fs::create_dir_all(game.join("saves/Alfa/data")).unwrap();
    }

    /// Before a pack update that converts worlds: every world, a split player's too, is a verified zip in the copies
    /// folder that „Kopie” lists under its world.
    #[test]
    fn every_world_is_copied_and_read_back() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join("inst/game");
        two_worlds(&game);
        let p2 = d.path().join("inst/players/0a1b2c3d-ffff/saves/Gamma");
        std::fs::create_dir_all(&p2).unwrap();
        std::fs::write(p2.join("level.dat"), "g").unwrap();
        let to = d.path().join("backups/inst");
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_797_768_000);
        let asked = std::cell::RefCell::new(Vec::new());
        let copies = copy_worlds(&game, &to, at, &|p| {
            asked.borrow_mut().push(p.to_path_buf());
            Some(u64::MAX)
        })
        .unwrap();
        assert_eq!(*asked.borrow(), std::slice::from_ref(&to));
        let names: Vec<String> = (copies.files.iter())
            .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        let stamp = stamp(at);
        assert_eq!(
            names,
            [
                format!("Alfa-{stamp}-pack-update.zip"),
                format!("Beta-{stamp}-pack-update.zip"),
                format!("Gamma-{stamp}-player-0a1b2c3d-pack-update.zip"),
            ]
        );
        assert_eq!(copies.dir, to);
        for (f, world) in copies.files.iter().zip(["Alfa", "Beta", "Gamma"]) {
            assert_eq!(zip_top(f).as_deref(), Some(world));
        }
        // The copy holds the world's bytes and its empty folder.
        let mut z = zip::ZipArchive::new(std::fs::File::open(&copies.files[0]).unwrap()).unwrap();
        let mut body = String::new();
        (z.by_name("Alfa/region/r.0.0.mca").unwrap())
            .read_to_string(&mut body)
            .unwrap();
        assert_eq!(body, "b".repeat(5000));
        assert!(z.by_name("Alfa/data/").is_ok());
        // A second copy in the same second takes another name, never the first one's.
        let again = copy_worlds(&game, &to, at, &|_| None).unwrap();
        assert!(again.files.iter().all(|f| !copies.files.contains(f)));
        assert!(copies.files.iter().all(|f| f.is_file()));
        // A game without worlds: nothing to copy, no folder made.
        let empty = d.path().join("other/game");
        let none = copy_worlds(&empty, &d.path().join("backups/other"), at, &|_| Some(0)).unwrap();
        assert!(none.files.is_empty());
        assert!(!d.path().join("backups/other").exists());
    }

    /// Too little room refuses before anything is written; a copy that differs from its world is no copy.
    #[test]
    fn a_world_copy_without_room_or_whole_files_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join("inst/game");
        two_worlds(&game);
        let to = d.path().join("backups/inst");
        let at = SystemTime::UNIX_EPOCH;
        let need = 5030 + COPY_MARGIN;
        assert_eq!(
            copy_worlds(&game, &to, at, &|_| Some(need - 1)),
            Err(CopyError::NoSpace {
                need,
                free: need - 1
            })
        );
        assert!(!to.exists());
        assert!(copy_worlds(&game, &to, at, &|_| Some(need)).is_ok());
        // The copies folder cannot be made (a file is in its place): refused.
        let blocked = d.path().join("blocked");
        std::fs::write(&blocked, "").unwrap();
        assert!(matches!(
            copy_worlds(&game, &blocked.join("inst"), at, &|_| None),
            Err(CopyError::Failed(_))
        ));
        // A zip that lacks a file of the world, or holds one of another size, does not pass.
        let whole = d.path().join("whole.zip");
        zip_folder(&game.join("saves/Alfa"), "Alfa", &whole).unwrap();
        assert_eq!(
            zip_matches(&game.join("saves/Alfa"), "Alfa", &whole),
            Ok(())
        );
        std::fs::write(game.join("saves/Alfa/new.dat"), "n").unwrap();
        let why = zip_matches(&game.join("saves/Alfa"), "Alfa", &whole).unwrap_err();
        assert!(why.contains("new.dat: missing"), "{why}");
        std::fs::remove_file(game.join("saves/Alfa/new.dat")).unwrap();
        std::fs::write(game.join("saves/Alfa/level.dat"), "longer than it was").unwrap();
        let why = zip_matches(&game.join("saves/Alfa"), "Alfa", &whole).unwrap_err();
        assert!(why.contains("level.dat: 10 bytes of 18"), "{why}");
    }

    /// A world that cannot be copied (a file name a zip would change) fails the whole copy: the copies already
    /// made are removed.
    #[cfg(unix)]
    #[test]
    fn a_failed_world_copy_leaves_no_copies() {
        use std::os::unix::ffi::OsStrExt as _;
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join("inst/game");
        two_worlds(&game);
        let bad = std::ffi::OsStr::from_bytes(b"bad-\xff.dat");
        std::fs::write(game.join("saves/Beta").join(bad), "x").unwrap();
        let to = d.path().join("backups/inst");
        let Err(CopyError::Failed(why)) =
            copy_worlds(&game, &to, SystemTime::UNIX_EPOCH, &|_| None)
        else {
            panic!("copied");
        };
        assert!(why.starts_with("Beta: "), "{why}");
        assert_eq!(std::fs::read_dir(&to).unwrap().count(), 0);
    }

    const DAY_MS: i64 = 86_400_000;
    /// 12:00 UTC.
    const NOW_MS: i64 = 1_795_694_400_000;

    fn store(game: &Path) -> SavesFolder {
        SavesFolder::new(game, Arc::new(LangCell::new(Lang::Pl)), true).with_clock(Arc::new(|| {
            SystemTime::UNIX_EPOCH + Duration::from_millis(NOW_MS as u64)
        }))
    }

    fn fixture(game: &Path) {
        let saves = game.join("saves");
        let level = |name: &str, mode, version: &str, ago: i64| Level {
            name: name.into(),
            mode,
            version: version.into(),
            last_played: NOW_MS - ago * DAY_MS,
            storage: Some(19133),
        };
        write_level(
            &saves.join("Nowy świat"),
            &level("Zamek 🏰", GameMode::Survival, "26.3", 0),
            true,
        )
        .unwrap();
        std::fs::create_dir_all(saves.join("Nowy świat/region")).unwrap();
        std::fs::write(
            saves.join("Nowy świat/region/r.0.0.mca"),
            vec![7u8; 2_500_000],
        )
        .unwrap();
        write_level(
            &saves.join("twardy"),
            &level("Twardy", GameMode::Hardcore, "1.21.4", 3),
            false,
        )
        .unwrap();
        write_level(
            &saves.join("kreatywny"),
            &level("Budowa", GameMode::Creative, "26.3", 1),
            true,
        )
        .unwrap();
        // Not worlds: a file, a folder without level.dat, a broken level.dat.
        std::fs::write(saves.join("notatki.txt"), "x").unwrap();
        std::fs::create_dir_all(saves.join("pusty")).unwrap();
        std::fs::create_dir_all(saves.join("zepsuty")).unwrap();
        std::fs::write(saves.join("zepsuty/level.dat"), "nie gzip").unwrap();
    }

    #[test]
    fn lists_worlds_from_their_level_dat_last_played_first() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join(".minecraft");
        fixture(&game);
        let worlds = store(&game).worlds("default").unwrap();
        let got: Vec<_> = (worlds.iter())
            .map(|w| {
                (
                    w.id.as_str(),
                    w.name.as_str(),
                    w.mode,
                    w.minecraft.as_str(),
                    w.last_played_days,
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (
                    "Nowy świat",
                    "Zamek 🏰",
                    GameMode::Survival,
                    "26.3",
                    Some(0)
                ),
                ("kreatywny", "Budowa", GameMode::Creative, "26.3", Some(1)),
                ("twardy", "Twardy", GameMode::Hardcore, "1.21.4", Some(3)),
            ]
        );
        assert_eq!(
            worlds[0].size_mb, 3,
            "2.5 MB of region and level.dat, rounded up"
        );
        // No saves folder yet: no worlds, no error.
        assert!(
            store(&dir.path().join("none"))
                .worlds("default")
                .unwrap()
                .is_empty()
        );
    }

    /// A split player who is not the primary keeps its worlds in `<instance>/players/<uuid>/saves` (follow-up
    /// batch 1): listed for that account only; a uuid that is no account id lists nothing.
    #[test]
    fn a_split_players_own_worlds_are_read_from_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join(".minecraft");
        fixture(&dir.path().join("players/u-2"));
        std::fs::create_dir_all(game.join("saves")).unwrap();
        let s = store(&game);
        assert!(s.worlds("default").unwrap().is_empty());
        let own = s.player_worlds("default", "u-2").unwrap();
        assert!(own.iter().any(|w| w.id == "Nowy świat"), "{own:?}");
        assert!(s.player_worlds("default", "u-3").unwrap().is_empty());
        assert!(s.player_worlds("default", "../u-2").unwrap().is_empty());
    }

    #[test]
    fn a_backup_is_a_zip_of_the_world_in_the_instances_backups() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join(".minecraft");
        fixture(&game);
        let s = store(&game);
        let Outcome::Saved(path) = s.back_up("default", "Nowy świat") else {
            panic!("no backup");
        };
        assert_eq!(
            path,
            dir.path().join("backups/Nowy świat-20261126-120000.zip")
        );
        let mut z = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
        let mut names: Vec<String> = z
            .file_names()
            .filter_map(|n| Some(n.ok()?.into_owned()))
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "Nowy świat/level.dat",
                "Nowy świat/region/",
                "Nowy świat/region/r.0.0.mca"
            ]
        );
        let mut region = Vec::new();
        z.by_name("Nowy świat/region/r.0.0.mca")
            .unwrap()
            .read_to_end(&mut region)
            .unwrap();
        assert_eq!(region, vec![7u8; 2_500_000]);
        // A second one the same second does not overwrite the first.
        let Outcome::Saved(second) = s.back_up("default", "Nowy świat") else {
            panic!()
        };
        assert_ne!(second, path);
        assert!(!backups_have_parts(&dir.path().join("backups")));
    }

    /// „Kopie”: a copy goes to `<data>/backups/<game>/`, the list finds a world's copies by
    /// the zip's top folder (an old copy in the instance's own `backups/` too, another world's never), „Przywróć”
    /// adds a new world under a free name with its name saying it is the copy (the world itself untouched), „Usuń”
    /// takes only a copy of that game; a zip with a path out of its world or a second top folder is refused whole.
    #[cfg(unix)]
    #[test]
    fn copies_are_listed_by_world_restored_as_new_worlds_and_removed() {
        use std::io::Write as _;
        let dir = tempfile::tempdir().unwrap();
        let layout = pgl_core::Layout::new(dir.path());
        let s = SavesFolder::of(
            crate::library::instances::GameDirs::core(layout),
            Arc::new(LangCell::new(Lang::Pl)),
            false,
        );
        let main = dir.path().join("instances/main/.minecraft");
        fixture(&main);
        let Outcome::Saved(copy) = s.back_up("main", "Nowy świat") else {
            panic!("no backup");
        };
        assert_eq!(copy.parent().unwrap(), dir.path().join("backups/main"));
        // A copy of before, in the instance's own folder, and one of another world.
        let old = dir.path().join("instances/main/backups");
        std::fs::create_dir_all(&old).unwrap();
        zip_folder(
            &main.join("saves/Nowy świat"),
            "Nowy świat",
            &old.join("Nowy świat-20261101-100000.zip"),
        )
        .unwrap();
        zip_folder(
            &main.join("saves/twardy"),
            "twardy",
            &old.join("twardy-1.zip"),
        )
        .unwrap();
        let list = s.backups("main", "Nowy świat").unwrap();
        assert_eq!(list.len(), 2, "{list:?}");
        assert!(list.iter().all(|b| b.world == "Nowy świat"));
        assert_eq!(s.backups("main", "twardy").unwrap().len(), 1);

        // Restored as „Nowy świat (2)”, its name saying it is the copy; the world itself as it was.
        assert_eq!(s.restore_backup("main", &copy), Outcome::Done);
        let back = main.join("saves/Nowy świat (2)");
        let name = read_level(&back.join("level.dat")).unwrap().name;
        assert!(name.starts_with("Zamek 🏰 (kopia z "), "{name}");
        assert_eq!(
            read_level(&main.join("saves/Nowy świat/level.dat"))
                .unwrap()
                .name,
            "Zamek 🏰"
        );
        assert_eq!(
            std::fs::read(back.join("region/r.0.0.mca")).unwrap(),
            vec![7u8; 2_500_000]
        );
        assert_eq!(s.restore_backup("main", &copy), Outcome::Done);
        assert!(main.join("saves/Nowy świat (3)").is_dir());

        // A zip that reaches out of its world, or holds two, is refused and leaves nothing.
        let bad = dir.path().join("backups/main/zly.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&bad).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("swiat/level.dat", o).unwrap();
        z.write_all(b"x").unwrap();
        z.start_file("swiat/../../uciekinier", o).unwrap();
        z.write_all(b"x").unwrap();
        z.finish().unwrap();
        assert!(matches!(s.restore_backup("main", &bad), Outcome::Failed(_)));
        let mut z = zip::ZipWriter::new(std::fs::File::create(&bad).unwrap());
        for f in ["a/level.dat", "b/level.dat"] {
            z.start_file(f, o).unwrap();
            z.write_all(b"x").unwrap();
        }
        z.finish().unwrap();
        assert!(matches!(s.restore_backup("main", &bad), Outcome::Failed(_)));
        let saves: Vec<String> = std::fs::read_dir(main.join("saves"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            !saves
                .iter()
                .any(|n| n.starts_with('.') || n == "swiat" || n == "a"),
            "{saves:?}"
        );
        assert!(!dir.path().join("instances/uciekinier").exists());

        // „Usuń”: a copy of this game only, never a file elsewhere.
        let elsewhere = dir.path().join("cenne.zip");
        std::fs::copy(&copy, &elsewhere).unwrap();
        assert!(matches!(
            s.delete_backup("main", &elsewhere),
            Outcome::Failed(_)
        ));
        assert!(elsewhere.exists());
        assert_eq!(s.delete_backup("main", &copy), Outcome::Done);
        assert!(!copy.exists());
        assert_eq!(s.backups("main", "Nowy świat").unwrap().len(), 1);
    }

    /// „Zrzuty ekranu” reads only plain pictures directly in the game's `screenshots/`: newest first, a thumbnail
    /// scaled down to fit (never up), a name reaching elsewhere or a link refused, „Usuń” of that file only.
    #[cfg(unix)]
    #[test]
    fn screenshots_are_the_games_own_pictures_only() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join(".minecraft");
        let shots = game.join("screenshots");
        std::fs::create_dir_all(&shots).unwrap();
        let png = |path: &Path, w, h| image::RgbaImage::new(w, h).save(path).unwrap();
        png(&shots.join("stary.png"), 1920, 1080);
        png(&shots.join("nowy.png"), 64, 36);
        let old = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        std::fs::File::options()
            .write(true)
            .open(shots.join("stary.png"))
            .unwrap()
            .set_modified(old)
            .unwrap();
        std::fs::write(shots.join("notatka.txt"), "x").unwrap();
        let outside = dir.path().join("cenne.png");
        png(&outside, 8, 8);
        std::os::unix::fs::symlink(&outside, shots.join("link.png")).unwrap();
        let s = store(&game);
        let list = s.shots("default").unwrap();
        let names: Vec<&str> = list.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["nowy.png", "stary.png"]);
        let p = s.shot_picture("default", "stary.png", 192, 108).unwrap();
        assert_eq!((p.w, p.h, p.bgra.len()), (192, 108, 192 * 108 * 4));
        let p = s.shot_picture("default", "nowy.png", 192, 108).unwrap();
        assert_eq!((p.w, p.h), (64, 36));
        assert!(s.shot_picture("default", "link.png", 192, 108).is_none());
        assert!(
            s.shot_picture("default", "../../cenne.png", 192, 108)
                .is_none()
        );
        assert!(matches!(
            s.delete_shot("default", "link.png"),
            Outcome::Failed(_)
        ));
        assert!(matches!(
            s.delete_shot("default", "../../cenne.png"),
            Outcome::Failed(_)
        ));
        assert!(outside.exists());
        assert_eq!(s.delete_shot("default", "nowy.png"), Outcome::Done);
        assert!(!shots.join("nowy.png").exists());
        // A game with no screenshots yet: an empty list, not a failure.
        std::fs::remove_dir_all(&shots).unwrap();
        assert_eq!(s.shots("default").unwrap(), Vec::new());
    }

    fn backups_have_parts(dir: &Path) -> bool {
        std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(".part"))
    }

    #[cfg(unix)]
    #[test]
    fn delete_takes_only_a_real_world_folder_in_saves() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join(".minecraft");
        fixture(&game);
        let outside = dir.path().join("cenne");
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, game.join("saves/link")).unwrap();
        let s = store(&game);
        for bad in ["..", ".", "", "../cenne", "link", "notatki.txt", "a/b"] {
            assert!(
                matches!(s.delete("default", bad), Outcome::Failed(_)),
                "{bad:?}"
            );
        }
        assert!(outside.exists());
        assert_eq!(s.delete("default", "twardy"), Outcome::Done);
        assert!(!game.join("saves/twardy").exists());
        assert_eq!(s.worlds("default").unwrap().len(), 2);
    }

    /// „Zachowaj i usuń”: the one world is copied whole into the kept worlds and listed there, then the delete takes
    /// it from the game; with no place for kept worlds, or a world that is not there, nothing is kept and the caller
    /// deletes nothing.
    #[test]
    fn one_world_is_kept_before_it_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join(".minecraft");
        fixture(&game);
        assert!(
            store(&game).keep("default", "twardy").is_err(),
            "no kept folder"
        );
        let s = SavesFolder {
            kept_dir: Some(dir.path().join(KEPT_DIR)),
            ..store(&game)
        };
        assert!(s.keep("default", "nie-ma").is_err());
        assert!(s.keep("default", "../saves").is_err());
        let id = s.keep("default", "twardy").unwrap();
        assert!(
            dir.path()
                .join(KEPT_DIR)
                .join(&id)
                .join("level.dat")
                .is_file()
        );
        assert!(s.kept().iter().any(|k| k.id == id), "{:?}", s.kept());
        assert_eq!(s.delete("default", "twardy"), Outcome::Done);
        assert!(!game.join("saves/twardy").exists());
        assert!(
            dir.path().join(KEPT_DIR).join(&id).is_dir(),
            "the kept copy stays"
        );
    }

    #[cfg(unix)]
    /// The lock holder of [`hold_lock`]: run as its own process (the test binary again), it takes a whole-file fcntl
    /// write lock on the file named in `PGL_TEST_HOLD_LOCK`, as Java's `FileChannel.tryLock` does, says `held` and
    /// keeps it until its stdin closes. Run as an ordinary test it does nothing.
    #[test]
    #[cfg(target_os = "linux")]
    fn lock_holder() {
        use std::io::Write as _;
        let Some(path) = std::env::var_os("PGL_TEST_HOLD_LOCK") else {
            return;
        };
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .unwrap();
        rustix::fs::fcntl_lock(&f, rustix::fs::FlockOperation::LockExclusive).unwrap();
        println!("\nheld");
        std::io::stdout().flush().unwrap();
        let _ = std::io::stdin().read(&mut [0u8; 1]);
    }

    /// Another process holding `path`'s record lock (the game with the world open) until the child is dropped.
    #[cfg(target_os = "linux")]
    fn hold_lock(path: &Path) -> std::process::Child {
        use std::io::BufRead as _;
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "library::worlds::tests::lock_holder",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("PGL_TEST_HOLD_LOCK", path)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
        for line in lines.by_ref() {
            if line.unwrap().trim() == "held" {
                // The rest of its output is read away, so it never dies of a closed pipe while it holds the lock.
                std::thread::spawn(move || lines.for_each(drop));
                return child;
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("the lock holder never took the lock");
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_world_is_renamed_in_its_level_dat_with_the_old_one_kept_and_its_folder_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join(".minecraft");
        fixture(&game);
        let s = store(&game);
        let world = game.join("saves/Nowy świat");
        let before = read_level(&world.join("level.dat")).unwrap();
        let raw = |p: &Path| {
            let mut b = Vec::new();
            flate2::read::GzDecoder::new(std::fs::File::open(p).unwrap())
                .read_to_end(&mut b)
                .unwrap();
            nbt::read(&b).unwrap()
        };
        let (_, old_root) = raw(&world.join("level.dat"));
        assert_eq!(
            s.rename("default", "Nowy świat", "Zamek nad rzeką ąę"),
            Outcome::Done
        );
        // The new name reads back; everything else is as it was, the folder too.
        let after = read_level(&world.join("level.dat")).unwrap();
        assert_eq!(after.name, "Zamek nad rzeką ąę");
        assert_eq!(
            (after.mode, after.version, after.last_played),
            (before.mode, before.version, before.last_played)
        );
        let (_, mut new_root) = raw(&world.join("level.dat"));
        if let Tag::Compound(items) = &mut new_root
            && let Some((_, data)) = items.iter_mut().find(|(k, _)| k == b"Data")
        {
            data.set("LevelName", Tag::text("Zamek 🏰"));
        }
        assert_eq!(new_root, old_root);
        // The file before the change is level.dat_old; no part file is left.
        assert_eq!(
            read_level(&world.join("level.dat_old")).unwrap().name,
            "Zamek 🏰"
        );
        assert!(!world.join(".level.dat.pgl-part").exists());
        let ids: Vec<String> = s
            .worlds("default")
            .unwrap()
            .into_iter()
            .map(|w| w.id)
            .collect();
        assert!(ids.contains(&"Nowy świat".to_string()), "{ids:?}");

        // The world open in the game (its session.lock held with a record lock, as Java takes it): refused, nothing
        // written.
        std::fs::write(world.join("session.lock"), "☃").unwrap();
        let mut game = hold_lock(&world.join("session.lock"));
        let Outcome::Failed(why) = s.rename("default", "Nowy świat", "Inna") else {
            panic!("renamed while open");
        };
        assert!(why.contains("otwarty w grze"), "{why}");
        assert_eq!(
            read_level(&world.join("level.dat")).unwrap().name,
            "Zamek nad rzeką ąę"
        );
        drop(game.stdin.take());
        game.wait().unwrap();
        assert_eq!(s.rename("default", "Nowy świat", "Inna"), Outcome::Done);
        // A folder that is not a world of this game is refused.
        assert!(matches!(
            s.rename("default", "../poza", "x"),
            Outcome::Failed(_)
        ));
    }

    #[test]
    fn xaeros_map_data_follows_a_world_to_another_game_under_its_new_folder_name() {
        let dir = tempfile::tempdir().unwrap();
        let layout = pgl_core::Layout::new(dir.path());
        let s = SavesFolder::of(
            crate::library::instances::GameDirs::core(layout),
            Arc::new(LangCell::new(Lang::Pl)),
            false,
        );
        let main = dir.path().join("instances/main/.minecraft");
        let pack = dir.path().join("instances/wydajnosc/.minecraft");
        fixture(&main);
        // Both targets have Xaero's mods (a game without them gets no map data: `xaero::installed`).
        for game in ["wydajnosc", "trzecia"] {
            let mods = dir
                .path()
                .join("instances")
                .join(game)
                .join(".minecraft/mods");
            std::fs::create_dir_all(&mods).unwrap();
            std::fs::write(mods.join("xaerominimap.jar"), "jar").unwrap();
        }
        let waypoints = |game: &Path, key: &str| game.join("xaero/minimap").join(key).join("dim%0");
        let tiles = |game: &Path, key: &str| game.join("xaero/world-map").join(key).join("null");
        std::fs::create_dir_all(waypoints(&main, "twardy")).unwrap();
        std::fs::write(waypoints(&main, "twardy").join("mw$default_1.txt"), "dom").unwrap();
        std::fs::create_dir_all(tiles(&main, "twardy")).unwrap();
        std::fs::write(tiles(&main, "twardy").join("0_0.zip"), "map").unwrap();
        // The pack has a world of that folder name already: the copy is "twardy (2)" there, its data too.
        write_level(
            &pack.join("saves/twardy"),
            &Level {
                name: "Inny".into(),
                mode: GameMode::Survival,
                version: "26.3".into(),
                last_played: 0,
                storage: Some(19133),
            },
            true,
        )
        .unwrap();
        assert_eq!(s.copy_to("main", "twardy", "wydajnosc"), Outcome::Done);
        assert!(
            waypoints(&pack, "twardy (2)")
                .join("mw$default_1.txt")
                .is_file()
        );
        assert!(tiles(&pack, "twardy (2)").join("0_0.zip").is_file());
        assert!(!pack.join("xaero/minimap/twardy").exists());
        assert!(
            waypoints(&main, "twardy")
                .join("mw$default_1.txt")
                .is_file()
        );
        // Moved to a third game: the data leaves with it.
        assert_eq!(s.move_to("main", "twardy", "trzecia"), Outcome::Done);
        let third = dir.path().join("instances/trzecia/.minecraft");
        assert!(
            waypoints(&third, "twardy")
                .join("mw$default_1.txt")
                .is_file()
        );
        assert!(!main.join("xaero/minimap/twardy").exists());
        assert!(!main.join("xaero/world-map/twardy").exists());
    }

    // Unix only: it makes a symlink and a unix socket inside the world (dropped by 0fd1b062, which broke the
    // Windows check; restored in int1211).
    #[cfg(unix)]
    #[test]
    fn a_world_is_copied_or_moved_whole_to_another_instance_under_a_free_name() {
        let dir = tempfile::tempdir().unwrap();
        let layout = pgl_core::Layout::new(dir.path());
        let s = SavesFolder::of(
            crate::library::instances::GameDirs::core(layout),
            Arc::new(LangCell::new(Lang::Pl)),
            false,
        );
        let main = dir.path().join("instances/main/.minecraft");
        let pack = dir.path().join("instances/wydajnosc/.minecraft");
        fixture(&main);
        let outside = dir.path().join("cenne");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("sekret"), "x").unwrap();
        std::os::unix::fs::symlink(&outside, main.join("saves/twardy/link")).unwrap();
        assert_eq!(s.copy_to("main", "twardy", "wydajnosc"), Outcome::Done);
        assert_eq!(s.copy_to("main", "twardy", "wydajnosc"), Outcome::Done);
        let names: Vec<String> = s
            .worlds("wydajnosc")
            .unwrap()
            .into_iter()
            .map(|w| w.id)
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(names.contains(&"twardy (2)".to_string()), "{names:?}");
        // The link inside the world is not followed into the copy; the original stays.
        assert!(!pack.join("saves/twardy/link").exists());
        assert!(main.join("saves/twardy/level.dat").is_file());
        // No half copy is left behind.
        assert!(std::fs::read_dir(pack.join("saves")).unwrap().all(|e| {
            !e.unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".pgl-part")
        }));
        // A move that would leave something behind (a link, a socket) fails before anything
        // changes: the world stays here whole, no copy and no half copy there.
        let saves_before = s.worlds("wydajnosc").unwrap().len();
        match s.move_to("main", "twardy", "wydajnosc") {
            Outcome::Failed(why) => assert!(
                why.contains("link") && why.contains("świat zostaje tutaj"),
                "{why}"
            ),
            other => panic!("{other:?}"),
        }
        assert!(main.join("saves/twardy/level.dat").is_file());
        assert!(std::fs::symlink_metadata(main.join("saves/twardy/link")).is_ok());
        assert_eq!(s.worlds("wydajnosc").unwrap().len(), saves_before);
        std::fs::remove_file(main.join("saves/twardy/link")).unwrap();
        let socket = main.join("saves/kreatywny/pgl.sock");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        assert!(matches!(
            s.move_to("main", "kreatywny", "wydajnosc"),
            Outcome::Failed(_)
        ));
        assert!(socket.exists() && main.join("saves/kreatywny/level.dat").is_file());
        // A move: in the target whole, then gone from here.
        assert_eq!(s.move_to("main", "Nowy świat", "wydajnosc"), Outcome::Done);
        assert!(!main.join("saves/Nowy świat").exists());
        assert_eq!(
            std::fs::metadata(pack.join("saves/Nowy świat/region/r.0.0.mca"))
                .unwrap()
                .len(),
            2_500_000
        );
        // Never to itself, never from a path, never to one.
        for (id, target) in [
            ("kreatywny", "main"),
            ("../x", "wydajnosc"),
            ("kreatywny", "../x"),
        ] {
            assert!(
                matches!(s.copy_to("main", id, target), Outcome::Failed(_)),
                "{id} {target}"
            );
        }
    }

    #[test]
    fn folders_only_where_they_open() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!can_open_folders(true), "never in gaming mode");
        let no = SavesFolder::new(dir.path(), Arc::new(LangCell::new(Lang::En)), false);
        assert!(matches!(no.open_folder("default", "x"), Outcome::Failed(_)));
        assert!(matches!(no.open_game("default"), Outcome::Failed(_)));
        assert!(!no.can_open_folders());
        // A game's folder: only a folder that is there (never spawns for a missing one).
        let yes = SavesFolder::new(
            dir.path().join("gone"),
            Arc::new(LangCell::new(Lang::En)),
            true,
        );
        assert!(matches!(yes.open_game("default"), Outcome::Failed(_)));
    }

    #[test]
    fn stamps_are_utc_dates() {
        let t = SystemTime::UNIX_EPOCH + Duration::from_millis(NOW_MS as u64);
        assert_eq!(stamp(t), "20261126-120000");
        assert_eq!(stamp(SystemTime::UNIX_EPOCH), "19700101-000000");
    }
}

// Symlinked saves: unix only.
#[cfg(all(test, unix))]
mod link_tests {
    use super::*;

    fn store(game: &Path) -> SavesFolder {
        SavesFolder::new(game, Arc::new(LangCell::new(Lang::Pl)), true)
    }

    /// A world is dated by its `level.dat` – `Version.Name` since 15w32a, before that the storage
    /// format (`version` 19133 Anvil, 19132 McRegion, none in the Alpha format), read back as written.
    #[test]
    fn every_level_dat_format_is_read_with_its_version_or_storage() {
        let dir = tempfile::tempdir().unwrap();
        for (folder, version, storage) in [
            ("named", "1.21.4", Some(19133)),
            ("anvil", "", Some(19133)),
            ("region", "", Some(19132)),
            ("alpha", "", None),
        ] {
            let path = dir.path().join(folder);
            let level = Level {
                name: folder.into(),
                mode: GameMode::Survival,
                version: version.into(),
                last_played: 1,
                storage,
            };
            write_level(&path, &level, false).unwrap();
            let read = read_level(&path.join("level.dat")).unwrap();
            assert_eq!(
                (read.version.as_str(), read.storage),
                (version, storage),
                "{folder}"
            );
        }
    }

    fn level(name: &str) -> Level {
        Level {
            name: name.into(),
            mode: GameMode::Survival,
            version: "26.3".into(),
            last_played: 1,
            storage: Some(19133),
        }
    }

    /// A link inside a world is neither counted nor zipped; an empty folder is kept in the zip;
    /// a world that is itself a link is listed read only.
    #[test]
    fn links_are_left_out_of_size_and_backup_and_a_linked_world_is_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("game");
        let saves = game.join("saves");
        write_level(&saves.join("w"), &level("W"), true).unwrap();
        std::fs::create_dir_all(saves.join("w/data")).unwrap();
        let outside = dir.path().join("big.bin");
        std::fs::write(&outside, vec![1u8; 3_000_000]).unwrap();
        std::os::unix::fs::symlink(&outside, saves.join("w/big.bin")).unwrap();
        let elsewhere = dir.path().join("elsewhere");
        write_level(&elsewhere, &level("Daleko"), true).unwrap();
        std::os::unix::fs::symlink(&elsewhere, saves.join("link")).unwrap();
        let s = store(&game);
        let worlds = s.worlds("main").unwrap();
        let w = worlds.iter().find(|w| w.id == "w").unwrap();
        assert_eq!(w.size_mb, 1, "the linked 3 MB are not counted");
        let linked = worlds.iter().find(|w| w.id == "link").unwrap();
        assert!(linked.linked && !w.linked);
        // A linked world is never backed up or deleted here.
        assert!(matches!(s.delete("main", "link"), Outcome::Failed(_)));
        assert!(elsewhere.join("level.dat").exists());
        let Outcome::Saved(zip) = s.back_up("main", "w") else {
            panic!("no backup");
        };
        let z = zip::ZipArchive::new(std::fs::File::open(&zip).unwrap()).unwrap();
        let names: Vec<String> = z.file_names().map(|n| n.unwrap().into_owned()).collect();
        assert!(names.iter().any(|n| n == "w/data/"), "{names:?}");
        assert!(!names.iter().any(|n| n.contains("big.bin")), "{names:?}");
        // No part file is left behind.
        let left: Vec<_> = std::fs::read_dir(zip.parent().unwrap())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(left.len(), 1, "{left:?}");
    }
}
