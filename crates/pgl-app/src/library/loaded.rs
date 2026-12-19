//! What Fabric (or NeoForge) loaded in an instance's last game, for Mody's rows („załadowany w ostatniej grze”).
//!
//! The log is the launcher's own: every start writes the game's stdout and stderr to
//! `logs/<instance>-<YYYYmmdd-HHMMSS>.log` (UTC, `pgl_core::launch::log_path`), in the release and
//! in the dev build alike. The game's own `latest.log` is no use: it lands in the game's working
//! folder (the dev build's `dev-offline/home/logs/`, not `minecraft/logs/`) and is rotated by the game.
//!
//! Fabric names what it loads by mod id (`fabric.mod.json`'s `id`), not by Modrinth slug or file
//! name, and its "Loading N mods" count includes java, minecraft, fabricloader and the modules
//! nested in Fabric API: each installed jar's own id is read and looked up in the list, and only
//! the player's mods are counted. NeoForge's FML lists its mods under "Mod List:" as `Name Version (modId)`, each
//! jar's id read from its `META-INF/neoforge.mods.toml`; a log with that list and no Fabric list is a NeoForge game.
//!
//! Only the latest start counts, and only while it is still about what is installed: when an
//! enabled jar was written after that start (an install, an update), the log says nothing about
//! it, and nothing is shown at all until the next game.

use std::collections::HashSet;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::i18n::Lang;

/// The most of a log that is read: Fabric's list and its failures come first.
const MAX_READ: u64 = 4 << 20;
/// The most of a `fabric.mod.json` that is read.
const MAX_MOD_JSON: u64 = 256 << 10;

/// What the last game says about one mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadMark {
    Loaded,
    /// Not loaded, with the log's reason (or ours when it gives none).
    Failed(Reason),
}

/// Why a mod did not load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// The log's line that names it (Fabric's own words, e.g. a missing dependency).
    Log(String),
    /// The jar has no `fabric.mod.json`: not a Fabric mod.
    NotFabric,
    /// The jar has no `neoforge.mods.toml` (a NeoForge game): not a NeoForge mod.
    NotNeoForge,
    /// Fabric listed what it loaded and this was not among it, with no line saying why.
    NotListed,
    /// Fabric never got to its list (it stopped before: see the game's log).
    NoList,
}

impl LoadMark {
    /// What the row says.
    pub fn text(&self, lang: Lang) -> String {
        let pl = lang == Lang::Pl;
        let why = match self {
            LoadMark::Loaded => {
                return (if pl {
                    "załadowany w ostatniej grze"
                } else {
                    "loaded in the last game"
                })
                .into();
            }
            LoadMark::Failed(Reason::Log(line)) => line.as_str(),
            LoadMark::Failed(Reason::NotFabric) if pl => "to nie jest mod Fabric",
            LoadMark::Failed(Reason::NotFabric) => "not a Fabric mod",
            LoadMark::Failed(Reason::NotNeoForge) if pl => "to nie jest mod NeoForge",
            LoadMark::Failed(Reason::NotNeoForge) => "not a NeoForge mod",
            LoadMark::Failed(Reason::NotListed) if pl => "Fabric go pominął (szczegóły w logu gry)",
            LoadMark::Failed(Reason::NotListed) => "Fabric left it out (see the game's log)",
            LoadMark::Failed(Reason::NoList) if pl => "gra zatrzymała się przed modami (log gry)",
            LoadMark::Failed(Reason::NoList) => "the game stopped before the mods (game log)",
        };
        if pl {
            format!("nie załadował się: {why}")
        } else {
            format!("did not load: {why}")
        }
    }
}

/// The line over Mody's list: how many of the marked mods the last game loaded; `None` when no
/// row has a mark.
pub fn summary(lang: Lang, marks: &[&LoadMark]) -> Option<String> {
    let total = marks.len();
    let loaded = marks.iter().filter(|m| ***m == LoadMark::Loaded).count();
    Some(match (lang, total) {
        (_, 0) => return None,
        (Lang::Pl, 1) if loaded == 1 => "Ostatnia gra: mod załadowany".into(),
        (Lang::Pl, 1) => "Ostatnia gra: mod się nie załadował".into(),
        (Lang::Pl, _) => format!("Ostatnia gra: {loaded} z {total} modów załadowanych"),
        (Lang::En, 1) if loaded == 1 => "Last game: the mod loaded".into(),
        (Lang::En, 1) => "Last game: the mod did not load".into(),
        (Lang::En, _) => format!("Last game: {loaded} of {total} mods loaded"),
    })
}

/// The newest log of `instance` in `logs` and the time its start was named with.
pub fn newest_log(logs: &Path, instance: &str) -> Option<(PathBuf, SystemTime)> {
    let prefix = format!("{instance}-");
    std::fs::read_dir(logs)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let stamp = name.strip_prefix(&prefix)?.strip_suffix(".log")?;
            Some((e.path(), started(stamp)?))
        })
        .max_by_key(|(_, t)| *t)
}

/// `YYYYmmdd-HHMMSS` (UTC, as `launch::log_path` names a log) as a time.
fn started(stamp: &str) -> Option<SystemTime> {
    let (date, time) = stamp.split_once('-')?;
    if date.len() != 8
        || time.len() != 6
        || !(date.bytes().chain(time.bytes())).all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let n = |s: &str| s.parse::<i64>().ok();
    let (y, m, d) = (n(&date[..4])?, n(&date[4..6])?, n(&date[6..])?);
    let (hh, mm, ss) = (n(&time[..2])?, n(&time[2..4])?, n(&time[4..])?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    // Days since 1970-01-01 from a civil date (Howard Hinnant's algorithm, as `launch` uses).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + hh * 3_600 + mm * 60 + ss;
    Some(UNIX_EPOCH + Duration::from_secs(u64::try_from(secs).ok()?))
}

/// The mod ids the game's loader listed: Fabric's, else NeoForge's; `None` when the log has neither list.
pub fn loaded_ids(log: &str) -> Option<HashSet<String>> {
    fabric_ids(log).or_else(|| neoforge_ids(log))
}

/// The mod ids NeoForge's FML listed under "Mod List:" (`\t\tName Version (modId)` lines after the
/// `Name Version (Mod Id)` header), nested jars too; `None` when the log has no such list.
fn neoforge_ids(log: &str) -> Option<HashSet<String>> {
    let mut lines = log.lines();
    lines.find(|l| l.trim_end().ends_with("Mod List:"))?;
    let mut ids = HashSet::new();
    for l in lines {
        let t = l.trim();
        if t.is_empty() || t == "Name Version (Mod Id)" {
            continue;
        }
        if !l.starts_with('\t') {
            break;
        }
        if let Some((_, id)) = t.strip_suffix(')').and_then(|x| x.rsplit_once('(')) {
            ids.insert(id.to_ascii_lowercase());
        }
    }
    Some(ids)
}

/// The mod ids Fabric listed under "Loading N mods:", nested ones too; `None` when the log has
/// no such list (Fabric stopped before it, or the game was not a Fabric one).
fn fabric_ids(log: &str) -> Option<HashSet<String>> {
    let mut lines = log.lines();
    lines.find(|l| {
        l.split_once("]: ")
            .is_some_and(|(_, m)| m.starts_with("Loading ") && m.trim_end().ends_with(" mods:"))
    })?;
    Some(
        lines
            .take_while(|l| l.starts_with('\t'))
            .filter_map(|l| {
                let l = l.trim_start();
                let l = (l.strip_prefix("- "))
                    .or_else(|| l.strip_prefix("|-- "))
                    .or_else(|| l.strip_prefix("\\-- "))?;
                l.split_whitespace().next().map(str::to_string)
            })
            .collect(),
    )
}

/// The first line of the log that names mod `id` as Fabric names a mod in its errors
/// (`… 'Name' (id) …`), trimmed, when the log has one.
fn reason_line(log: &str, id: &str) -> Option<String> {
    let needle = format!("({id})");
    log.lines().find(|l| l.contains(&needle)).map(|l| {
        let l = l.trim();
        let l = l.split_once("]: ").map_or(l, |(_, m)| m);
        l.trim_start_matches("- ")
            .trim()
            .chars()
            .take(200)
            .collect()
    })
}

/// The `id` of the Fabric mod in `jar` (its `fabric.mod.json`), if it is one.
pub fn fabric_id(jar: &Path) -> Option<String> {
    let f = std::fs::File::open(jar).ok()?;
    let mut z = zip::ZipArchive::new(f).ok()?;
    let entry = z.by_name("fabric.mod.json").ok()?;
    let mut text = String::new();
    entry.take(MAX_MOD_JSON).read_to_string(&mut text).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v.get("id")?.as_str().map(str::to_string)
}

/// The marks of the enabled `jars` (paths in the mods folder) from `instance`'s last game, in the
/// same order; `None` when there is no log, or when one of them was written after its start
/// (that game did not have it: nothing is said until the next).
pub fn marks(
    logs: &Path,
    instance: &str,
    jars: &[PathBuf],
    on_neoforge: bool,
) -> Option<Vec<LoadMark>> {
    let (path, start) = newest_log(logs, instance)?;
    // The log's name has whole seconds: a jar written in the second the game started counts as
    // before it.
    let limit = start + Duration::from_secs(1);
    // The later of its write and its last change: switched on after the game (a rename) keeps its
    // write time, but the change shows.
    let newer = |p: &PathBuf| {
        use pgl_core::os::fs::MetadataExt as _;
        std::fs::metadata(p).map_or(true, |m| {
            let changed = UNIX_EPOCH + Duration::from_secs(u64::try_from(m.ctime()).unwrap_or(0));
            m.modified().map_or(true, |t| t.max(changed) >= limit)
        })
    };
    if jars.iter().any(newer) {
        return None;
    }
    let mut text = Vec::new();
    std::fs::File::open(&path)
        .ok()?
        .take(MAX_READ)
        .read_to_end(&mut text)
        .ok()?;
    Some(from_log(&String::from_utf8_lossy(&text), jars, on_neoforge))
}

/// The marks of `jars` from a log's text.
/// `on_neoforge`: the game is a NeoForge one (its config says so, not its log: a game that stopped before FML's list
/// still has NeoForge's jars).
fn from_log(log: &str, jars: &[PathBuf], on_neoforge: bool) -> Vec<LoadMark> {
    let listed = if on_neoforge {
        neoforge_ids(log)
    } else {
        fabric_ids(log)
    };
    jars.iter()
        .map(|jar| {
            let id = if on_neoforge {
                pgl_core::pad::neoforge_mod_ids(jar)
                    .ok()
                    .and_then(|ids| ids.into_iter().next())
            } else {
                fabric_id(jar)
            };
            let Some(id) = id else {
                return LoadMark::Failed(if on_neoforge {
                    Reason::NotNeoForge
                } else {
                    Reason::NotFabric
                });
            };
            match &listed {
                Some(ids) if ids.contains(&id) => LoadMark::Loaded,
                _ => LoadMark::Failed(match (reason_line(log, &id), &listed) {
                    (Some(line), _) => Reason::Log(line),
                    (None, Some(_)) => Reason::NotListed,
                    (None, None) => Reason::NoList,
                }),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    /// A jar with a `fabric.mod.json` of `id` (or none).
    pub(crate) fn jar(path: &Path, id: Option<&str>) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        if let Some(id) = id {
            z.start_file("fabric.mod.json", opts).unwrap();
            write!(z, r#"{{"schemaVersion": 1, "id": "{id}", "version": "1"}}"#).unwrap();
        } else {
            z.start_file("META-INF/MANIFEST.MF", opts).unwrap();
        }
        z.finish().unwrap();
    }

    /// A real log of the Deck's dev build (`logs/main-20261126-134825.log`): our pad
    /// mod only, as every game there before the Wydajność pack.
    const DECK: &str = include_str!("fixtures/deck-main-20261126-134825.log");

    #[test]
    fn the_list_is_read_from_a_real_log() {
        let ids = loaded_ids(DECK).unwrap();
        for id in [
            "fabricloader",
            "mixinextras",
            "java",
            "minecraft",
            "playergency_pad",
        ] {
            assert!(ids.contains(id), "{id} in {ids:?}");
        }
        assert_eq!(ids.len(), 5);
        assert_eq!(loaded_ids("[main/INFO]: Loading Minecraft 26.3"), None);
    }

    /// FML's list in a real NeoForge 26.4 log (the rig's game: our NeoForge pad jar only): read by
    /// mod id; a NeoForge jar is marked by its `neoforge.mods.toml` id, a jar without one is no NeoForge mod (also a
    /// Fabric-only one), and a NeoForge mod the list left out is said so.
    #[test]
    fn neoforges_list_is_read_and_its_jars_marked() {
        let log = include_str!("fixtures/neoforge-26.4-latest.log");
        let ids = loaded_ids(log).unwrap();
        let mut want = vec!["minecraft", "neoforge", "playergency_pad"];
        let mut got: Vec<&str> = ids.iter().map(String::as_str).collect();
        got.sort_unstable();
        want.sort_unstable();
        assert_eq!(got, want);
        let dir = tempfile::tempdir().unwrap();
        let neo = |p: &Path, id: &str| {
            let mut z = zip::ZipWriter::new(std::fs::File::create(p).unwrap());
            z.start_file(
                pgl_core::pad::NEOFORGE_MODS_TOML,
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            write!(z, "modLoader = \"javafml\"\n[[mods]]\nmodId = \"{id}\"\n").unwrap();
            z.finish().unwrap();
        };
        let pad = dir.path().join("playergency-pad.jar");
        neo(&pad, "playergency_pad");
        let jei = dir.path().join("jei.jar");
        neo(&jei, "jei");
        let fabric_only = dir.path().join("modmenu.jar");
        jar(&fabric_only, Some("modmenu"));
        assert_eq!(
            from_log(log, &[pad.clone(), jei.clone(), fabric_only.clone()], true),
            [
                LoadMark::Loaded,
                LoadMark::Failed(Reason::NotListed),
                LoadMark::Failed(Reason::NotNeoForge)
            ]
        );
        // A NeoForge game that stopped before FML's list: its jars are NeoForge's still, never „not a Fabric mod”.
        let stopped =
            "[main/INFO] [net.neoforged.fml.loading.FMLLoader/]: Starting FancyModLoader\n";
        assert_eq!(
            from_log(stopped, &[pad, fabric_only], true),
            [
                LoadMark::Failed(Reason::NoList),
                LoadMark::Failed(Reason::NotNeoForge)
            ]
        );
        // The Fabric game's view of a NeoForge log: no Fabric list there.
        assert_eq!(
            from_log(log, &[jei], false),
            [LoadMark::Failed(Reason::NotFabric)]
        );
        assert_eq!(
            LoadMark::Failed(Reason::NotNeoForge).text(Lang::Pl),
            "nie załadował się: to nie jest mod NeoForge"
        );
    }

    /// The shape of a list with Fabric API's nested modules (as Fabric prints it, `|--` and
    /// `\--`): the nested ones are read too, and the count stays the player's own mods.
    #[test]
    fn nested_modules_are_listed_and_the_count_is_the_players() {
        let log = "[21:17:39] [main/INFO]: Loading 9 mods:\n\
            \t- cloth-config 26.3.159\n\
            \t   \\-- cloth-basic-math 0.6.1\n\
            \t- fabric-api 0.166.2+26.3\n\
            \t   |-- fabric-api-base 2.0.6+fcdff87f5d\n\
            \t   \\-- fabric-rendering-v1 27.3.1+28694c565d\n\
            \t- fabricloader 0.20.1\n\
            \t- java 25\n\
            \t- minecraft 26.3\n\
            \t- sodium 0.9.3+mc26.3\n\
            [21:17:39] [main/INFO]: SpongePowered MIXIN Subsystem Version=0.8.7\n";
        let ids = loaded_ids(log).unwrap();
        assert!(ids.contains("fabric-rendering-v1") && ids.contains("cloth-basic-math"));
        assert!(!ids.contains("SpongePowered"));
        let dir = tempfile::tempdir().unwrap();
        let jars: Vec<PathBuf> = [
            ("fabric-api.jar", Some("fabric-api")),
            ("sodium.jar", Some("sodium")),
            ("iris.jar", Some("iris")),
            ("readme.jar", None),
        ]
        .iter()
        .map(|(f, id)| {
            let p = dir.path().join(f);
            jar(&p, *id);
            p
        })
        .collect();
        assert_eq!(
            from_log(log, &jars, false),
            [
                LoadMark::Loaded,
                LoadMark::Loaded,
                LoadMark::Failed(Reason::NotListed),
                LoadMark::Failed(Reason::NotFabric)
            ]
        );
    }

    /// Fabric stops before its list: the mod is named with the log's own line when there is one.
    #[test]
    fn a_failed_start_names_what_the_log_says() {
        let log = "[12:00:00] [main/ERROR]: Incompatible mods found!\n\
            \t - Mod 'Sodium' (sodium) 0.9.3 requires any version of fabric-api, which is missing!\n";
        let dir = tempfile::tempdir().unwrap();
        let (s, i) = (dir.path().join("sodium.jar"), dir.path().join("iris.jar"));
        jar(&s, Some("sodium"));
        jar(&i, Some("iris"));
        assert_eq!(
            from_log(log, &[s, i], false),
            [
                LoadMark::Failed(Reason::Log(
                    "Mod 'Sodium' (sodium) 0.9.3 requires any version of fabric-api, which is missing!"
                        .into()
                )),
                LoadMark::Failed(Reason::NoList)
            ]
        );
    }

    #[test]
    fn the_summary_counts_the_players_mods() {
        let (ok, bad) = (LoadMark::Loaded, LoadMark::Failed(Reason::NotListed));
        assert_eq!(summary(Lang::Pl, &[]), None);
        assert_eq!(
            summary(Lang::Pl, &[&ok; 12]).as_deref(),
            Some("Ostatnia gra: 12 z 12 modów załadowanych")
        );
        assert_eq!(
            summary(Lang::En, &[&ok, &bad]).as_deref(),
            Some("Last game: 1 of 2 mods loaded")
        );
        assert_eq!(
            summary(Lang::Pl, &[&bad]).as_deref(),
            Some("Ostatnia gra: mod się nie załadował")
        );
        assert_eq!(
            bad.text(Lang::Pl),
            "nie załadował się: Fabric go pominął (szczegóły w logu gry)"
        );
    }

    #[test]
    fn a_start_time_is_read_from_the_logs_name() {
        let t = started("20261126-134825").unwrap();
        assert_eq!(
            t.duration_since(UNIX_EPOCH).unwrap().as_secs(),
            1_795_700_905
        );
        assert_eq!(started("20261126-1348"), None);
        assert_eq!(started("2026112x-134825"), None);
        assert_eq!(
            pgl_core::launch::log_path(&pgl_core::Layout::new("/d"), "main", t)
                .unwrap()
                .file_name()
                .unwrap(),
            "main-20261126-134825.log"
        );
    }

    /// The Deck: the newest log (13:48 UTC, the pad mod only) is from before the pack
    /// was installed (20:17): nothing is said about the pack's mods, nor about the pad.
    /// Unix only for now: its last step (a jar switched on by a rename) is seen through ctime, which Windows' std
    /// does not expose (its stand-in is the write time, which a rename keeps).
    #[cfg(unix)]
    #[test]
    fn a_log_from_before_the_mods_were_written_says_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        let old = logs.join("main-20261125-135657.log");
        std::fs::write(&old, "").unwrap();
        std::fs::write(logs.join("main-20261126-134825.log"), DECK).unwrap();
        std::fs::write(logs.join("other-20261127-000000.log"), "").unwrap();
        assert_eq!(
            newest_log(&logs, "main").unwrap().0,
            logs.join("main-20261126-134825.log")
        );
        let sodium = dir.path().join("sodium.jar");
        jar(&sodium, Some("sodium"));
        // The jar is written now, long after that start.
        assert_eq!(
            marks(&logs, "main", std::slice::from_ref(&sodium), false),
            None
        );
        // A start after it: the marks are the log's.
        let now = pgl_core::launch::log_path(
            &pgl_core::Layout::new(dir.path()),
            "main",
            SystemTime::now() + Duration::from_secs(2),
        )
        .unwrap();
        std::fs::write(&now, DECK).unwrap();
        assert_eq!(
            marks(&logs, "main", std::slice::from_ref(&sodium), false),
            Some(vec![LoadMark::Failed(Reason::NotListed)])
        );
        assert_eq!(marks(&dir.path().join("none"), "main", &[], false), None);
        // An instance never reads the log of another whose id starts with its own.
        std::fs::write(logs.join("vanilla-plus-20261126-101010.log"), DECK).unwrap();
        assert!(newest_log(&logs, "vanilla").is_none());
        assert!(newest_log(&logs, "vanilla-plus").is_some());
        // Off during a game, on after it: the rename keeps the jar's write time (from before that
        // game) but not its change time, and the log is not about it.
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        let now = SystemTime::now();
        let layout = pgl_core::Layout::new(dir.path());
        let game = pgl_core::launch::log_path(&layout, "main", now - Duration::from_secs(50));
        std::fs::write(game.unwrap(), DECK).unwrap();
        let off = dir.path().join("sodium.jar.disabled");
        jar(&off, Some("sodium"));
        let f = std::fs::File::options().write(true).open(&off).unwrap();
        f.set_modified(now - Duration::from_secs(100)).unwrap();
        drop(f);
        let on = dir.path().join("sodium.jar");
        std::fs::rename(&off, &on).unwrap();
        assert!(
            std::fs::metadata(&on).unwrap().modified().unwrap() < now - Duration::from_secs(60)
        );
        assert_eq!(marks(&logs, "main", &[on], false), None);
    }
}
