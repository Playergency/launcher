//! Whether the mods of a game folder can load together, read the way Fabric Loader reads them: each jar's
//! `fabric.mod.json` (its `depends` and `breaks`, its `provides`, the mods nested in it under `META-INF/jars`),
//! the game's own versions (`minecraft`, `fabricloader`, `java`). Fabric refuses such a set with a mouse-only
//! window ("Incompatible mods found!"); the launcher checks first, so the player never meets that window on a pad
//! (Sodium 0.9.3 breaks Iris ≤ 1.12.0, both newest releases for 26.3).
//!
//! The rule everywhere here is **fail open**: a file, a version or a predicate this reading does not understand is
//! no finding. A false finding would stop a game that runs; a missed one is still caught by the game, whose log the
//! launcher reads ([`fabric_failure`]).
//!
//! - `recommends`, `suggests` and `conflicts` are only warnings to Fabric: not read.
//! - A dependency holds when any provider of the id (the mod, a mod that `provides` it, a nested mod) has a version
//!   it accepts; a `breaks` stops the set only when no provider escapes it. Nested mods only provide; their own
//!   rules are not judged (Fabric picks among nested copies, which this reading does not imitate).
//! - Mods for the server only (`"environment": "server"`) are skipped: Fabric does not load them in the client.

#[cfg(any(test, feature = "test-support"))]
pub mod testjar;
#[cfg(test)]
mod tests;
pub mod version;

use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Seek};
use std::path::Path;

use serde_json::Value;

pub use version::{Predicate, Version};

/// Largest nested jar read (into memory) to find its `fabric.mod.json`.
pub const MAX_NESTED_JAR: usize = 32 << 20;
/// Largest total of nested jars read for one jar on disk.
pub const MAX_NESTED_TOTAL: usize = 128 << 20;
/// How deep nested jars are followed (a jar in a jar in a jar).
pub const MAX_DEPTH: usize = 3;
/// How many nested jars one `fabric.mod.json` may name before the rest is ignored.
const MAX_NESTED_COUNT: usize = 256;

/// The ids the game itself provides beside the mods. `mixinextras` ships inside Fabric Loader (0.15 and later).
pub const BUILTIN: [&str; 4] = ["minecraft", "fabricloader", "java", "mixinextras"];

/// One dependency or `breaks` entry: an id and its predicates (any holds). `None` predicates: a value this reading
/// does not understand (never judged).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dep {
    pub id: String,
    pub preds: Option<Vec<String>>,
}

/// What one `fabric.mod.json` says (and, read from a jar, the mods nested in it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModMeta {
    pub id: String,
    /// The `name`, else the id.
    pub name: String,
    pub version: String,
    pub provides: Vec<String>,
    /// `"environment": "server"`.
    pub server_only: bool,
    pub depends: Vec<Dep>,
    pub breaks: Vec<Dep>,
    /// `jars[].file`: the nested jars' paths in the jar.
    pub jars: Vec<String>,
    pub nested: Vec<ModMeta>,
}

/// Fabric's `fabric.mod.json` reader accepts raw control characters inside strings (Entity Texture Features 7.2.7
/// has new lines in its description); serde does not. They become escapes; a BOM is dropped.
fn lenient(bytes: &[u8]) -> Vec<u8> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let mut out = Vec::with_capacity(bytes.len());
    let (mut in_str, mut escaped) = (false, false);
    for &b in bytes {
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            } else if b < 0x20 {
                match b {
                    b'\n' => out.extend_from_slice(b"\\n"),
                    b'\r' => out.extend_from_slice(b"\\r"),
                    b'\t' => out.extend_from_slice(b"\\t"),
                    _ => out.push(b' '),
                }
                continue;
            }
        } else if b == b'"' {
            in_str = true;
        }
        out.push(b);
    }
    out
}

fn deps(v: Option<&Value>) -> Vec<Dep> {
    let Some(Value::Object(map)) = v else {
        return Vec::new();
    };
    map.iter()
        .map(|(id, p)| Dep {
            id: id.to_ascii_lowercase(),
            preds: match p {
                Value::String(s) => Some(vec![s.clone()]),
                Value::Array(a) => a
                    .iter()
                    .map(|x| x.as_str().map(str::to_string))
                    .collect::<Option<Vec<_>>>(),
                _ => None,
            },
        })
        .collect()
}

/// A `fabric.mod.json`'s content (no nested mods yet: [`read_jar`] adds them). `None` when it is not one
/// (no id, not JSON even leniently, schema 0 – the old format no current mod uses).
pub fn parse_json(bytes: &[u8]) -> Option<ModMeta> {
    let v: Value = serde_json::from_slice(&lenient(bytes)).ok()?;
    if v.get("schemaVersion").and_then(Value::as_u64).unwrap_or(0) != 1 {
        return None;
    }
    let id = v.get("id")?.as_str()?.to_ascii_lowercase();
    let version = v.get("version")?.as_str()?.to_string();
    let strings = |key: &str| -> Vec<String> {
        (v.get(key).and_then(Value::as_array).into_iter().flatten())
            .filter_map(|x| x.as_str().map(str::to_ascii_lowercase))
            .collect()
    };
    let server_only = match v.get("environment") {
        Some(Value::String(s)) => s == "server",
        Some(Value::Array(a)) => a.iter().all(|x| x.as_str() == Some("server")) && !a.is_empty(),
        _ => false,
    };
    let jars = (v
        .get("jars")
        .and_then(Value::as_array)
        .into_iter()
        .flatten())
    .filter_map(|j| j.get("file")?.as_str().map(str::to_string))
    .take(MAX_NESTED_COUNT)
    .collect();
    Some(ModMeta {
        name: v
            .get("name")
            .and_then(Value::as_str)
            .filter(|n| !n.trim().is_empty())
            .map_or_else(|| id.clone(), str::to_string),
        id,
        version,
        provides: strings("provides"),
        server_only,
        depends: deps(v.get("depends")),
        breaks: deps(v.get("breaks")),
        jars,
        nested: Vec::new(),
    })
}

fn read_from<R: Read + Seek>(
    r: &mut R,
    depth: usize,
    budget: &mut usize,
) -> io::Result<Option<ModMeta>> {
    let Some(json) = crate::pad::zip_entry(r, "fabric.mod.json", crate::pad::MAX_MOD_JSON)? else {
        return Ok(None);
    };
    let Some(mut meta) = parse_json(&json) else {
        return Ok(None);
    };
    if depth < MAX_DEPTH {
        for path in meta.jars.clone() {
            if *budget == 0 {
                break;
            }
            let limit = MAX_NESTED_JAR.min(*budget);
            let Some(inner) = crate::pad::zip_entry(r, &path, limit)? else {
                continue;
            };
            *budget = budget.saturating_sub(inner.len());
            // A nested jar that cannot be read is not an error of the outer one.
            if let Ok(Some(m)) = read_from(&mut io::Cursor::new(inner), depth + 1, budget) {
                meta.nested.push(m);
            }
        }
    }
    Ok(Some(meta))
}

/// The mod in a jar with the mods nested in it; `Ok(None)` for a jar that is no Fabric mod.
pub fn read_jar(path: &Path) -> io::Result<Option<ModMeta>> {
    let mut f = fs::File::open(path)?;
    let mut budget = MAX_NESTED_TOTAL;
    read_from(&mut f, 0, &mut budget)
}

/// A mod of the game folder and its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JarMod {
    /// The file name in `mods/`.
    pub file: String,
    pub meta: ModMeta,
}

/// Whether Fabric loads `name` from `mods/`: a `.jar` that is not hidden (a `.disabled` file is not a `.jar`).
pub fn loads(name: &str) -> bool {
    name.ends_with(".jar") && !name.starts_with('.')
}

/// The mods Fabric would load from `dir`, sorted by file name. A jar that cannot be read or is no mod is left out
/// (fail open); a missing folder is no mods.
pub fn scan_dir(dir: &Path) -> Vec<JarMod> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<JarMod> = rd
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().to_str()?.to_string();
            if !loads(&file) || !e.path().is_file() {
                return None;
            }
            let meta = read_jar(&e.path()).ok().flatten()?;
            Some(JarMod { file, meta })
        })
        .collect();
    out.sort_by(|a, b| a.file.cmp(&b.file));
    out
}

/// The game a set of mods is checked for. `None`: not known, not checked.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GameEnv {
    pub minecraft: Option<String>,
    pub fabricloader: Option<String>,
    /// Java's feature version (21, 25). Fabric's own `java` mod has exactly this version, not the full one:
    /// `ModDiscoverer` builds it from `java.specification.version` ("25"; checked at the source), so
    /// `"java": ">=25.0.1"` is refused on any Java 25 and `"java": "25"` holds on 25.0.1 – the full version would
    /// get both wrong.
    pub java: Option<u32>,
}

/// A mod as a finding names it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Side {
    pub id: String,
    pub name: String,
    pub version: String,
    /// The jar in `mods/` it is (or is nested in); `None` for the game's own ids.
    pub file: Option<String>,
}

/// The game's own part a mod depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GamePart {
    Minecraft,
    /// Fabric Loader (`fabricloader`).
    Loader,
    Java,
    /// Another loader's version, by its name (`crate::loaderfit`: Quilt's `quilt_loader`, Forge, NeoForge).
    LoaderOf(&'static str),
}

/// One reason Fabric would refuse the set.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Finding {
    /// `by` declares that it breaks `other` at these versions, and `other` is there at one of them.
    Breaks {
        by: Side,
        other: Side,
        predicate: String,
    },
    /// `by` needs the game's `part` at `predicate`; the game has `have`.
    Game {
        by: Side,
        part: GamePart,
        predicate: String,
        have: String,
    },
    /// `by` needs the mod `id` at `predicate`: not there (`have` `None`) or at another version.
    Needs {
        by: Side,
        id: String,
        predicate: String,
        have: Option<Side>,
    },
}

impl Finding {
    /// The mod that declares the rule.
    pub fn by(&self) -> &Side {
        match self {
            Finding::Breaks { by, .. } | Finding::Game { by, .. } | Finding::Needs { by, .. } => by,
        }
    }

    /// The other mod in it (a file in `mods/`), when there is one.
    pub fn other(&self) -> Option<&Side> {
        match self {
            Finding::Breaks { other, .. } => Some(other),
            Finding::Needs { have, .. } => have.as_ref(),
            Finding::Game { .. } => None,
        }
    }
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Finding::Breaks {
                by,
                other,
                predicate,
            } => write!(
                f,
                "{} {} breaks {} {predicate}, and {} {} is there",
                by.name, by.version, other.id, other.name, other.version
            ),
            Finding::Game {
                by,
                part,
                predicate,
                have,
            } => write!(
                f,
                "{} {} needs {part:?} {predicate}, the game has {have}",
                by.name, by.version
            ),
            Finding::Needs {
                by,
                id,
                predicate,
                have,
            } => match have {
                Some(h) => write!(
                    f,
                    "{} {} needs {id} {predicate}, {} {} is there",
                    by.name, by.version, h.name, h.version
                ),
                None => write!(
                    f,
                    "{} {} needs {id} {predicate}, which is not there",
                    by.name, by.version
                ),
            },
        }
    }
}

/// Who provides an id: its version (`None`: not known, accepted by every rule) and the mod.
struct Provider {
    version: Option<Version>,
    side: Side,
    /// The top-level jar it is in (to leave a mod's own copies out of its `breaks`).
    top: usize,
}

fn newest(ps: &[&Provider]) -> Option<Side> {
    let semver = |p: &&&Provider| matches!(&p.version, Some(Version::Semantic(_)));
    let mut best: Option<&Provider> = None;
    for p in ps.iter().filter(semver) {
        best = match best {
            Some(b) if !version::is_newer(p.version.as_ref(), b.version.as_ref()) => Some(b),
            _ => Some(p),
        };
    }
    best.or(ps.first().copied()).map(|p| p.side.clone())
}

fn join(preds: &[String]) -> String {
    preds.join(" || ")
}

/// Every reason Fabric would refuse `mods` on `env` (fail open: nothing for what is not understood), sorted:
/// `breaks` first, then the game's versions, then missing or wrong dependencies.
pub fn check(mods: &[JarMod], env: &GameEnv) -> Vec<Finding> {
    let mut providers: HashMap<String, Vec<Provider>> = HashMap::new();
    fn add(
        map: &mut HashMap<String, Vec<Provider>>,
        m: &ModMeta,
        file: &str,
        top: usize,
        depth: usize,
    ) {
        if m.server_only {
            return;
        }
        let side = Side {
            id: m.id.clone(),
            name: m.name.clone(),
            version: m.version.clone(),
            file: Some(file.to_string()),
        };
        for id in std::iter::once(&m.id).chain(&m.provides) {
            map.entry(id.clone()).or_default().push(Provider {
                version: Version::parse(&m.version),
                side: side.clone(),
                top,
            });
        }
        if depth < MAX_DEPTH {
            for n in &m.nested {
                add(map, n, file, top, depth + 1);
            }
        }
    }
    for (i, jm) in mods.iter().enumerate() {
        add(&mut providers, &jm.meta, &jm.file, i, 0);
    }
    let game_side = |id: &str, v: &str| Side {
        id: id.into(),
        name: id.into(),
        version: v.into(),
        file: None,
    };
    let java = env.java.map(|j| j.to_string());
    for (id, v) in [
        ("minecraft", env.minecraft.as_deref()),
        ("fabricloader", env.fabricloader.as_deref()),
        ("java", java.as_deref()),
        ("mixinextras", None),
    ] {
        let version = match id {
            // A snapshot's id is no version Fabric would compare as we would: not judged.
            "minecraft" => v.and_then(Version::parse).filter(Version::is_semantic),
            _ => v.and_then(Version::parse),
        };
        providers.entry(id.into()).or_default().push(Provider {
            version,
            side: game_side(id, v.unwrap_or("?")),
            top: usize::MAX,
        });
    }
    let mut out = Vec::new();
    for (i, jm) in mods.iter().enumerate() {
        let m = &jm.meta;
        if m.server_only {
            continue;
        }
        let by = Side {
            id: m.id.clone(),
            name: m.name.clone(),
            version: m.version.clone(),
            file: Some(jm.file.clone()),
        };
        for d in &m.depends {
            if d.id == m.id || m.provides.contains(&d.id) {
                continue;
            }
            let Some(raw) = &d.preds else { continue };
            let Some(preds) = version::parse_any(raw) else {
                continue;
            };
            let ps: Vec<&Provider> = providers
                .get(&d.id)
                .map(|v| v.iter().collect())
                .unwrap_or_default();
            let ok = |p: &&Provider| match &p.version {
                None => true,
                Some(v) => version::any_holds(&preds, v),
            };
            if ps.iter().any(ok) {
                continue;
            }
            let part = match d.id.as_str() {
                "minecraft" => Some(GamePart::Minecraft),
                "fabricloader" => Some(GamePart::Loader),
                "java" => Some(GamePart::Java),
                _ => None,
            };
            match part {
                Some(part) => out.push(Finding::Game {
                    by: by.clone(),
                    part,
                    predicate: join(raw),
                    have: ps
                        .first()
                        .map(|p| p.side.version.clone())
                        .unwrap_or_default(),
                }),
                None => out.push(Finding::Needs {
                    by: by.clone(),
                    id: d.id.clone(),
                    predicate: join(raw),
                    have: newest(&ps),
                }),
            }
        }
        for d in &m.breaks {
            let Some(raw) = &d.preds else { continue };
            let Some(preds) = version::parse_any(raw) else {
                continue;
            };
            let ps: Vec<&Provider> = (providers.get(&d.id).into_iter().flatten())
                .filter(|p| p.top != i && p.top != usize::MAX)
                .collect();
            if ps.is_empty() {
                continue;
            }
            let broken = |p: &&Provider| match &p.version {
                None => false,
                Some(v) => version::any_holds(&preds, v),
            };
            if ps.iter().all(broken) {
                out.push(Finding::Breaks {
                    by: by.clone(),
                    other: newest(&ps).unwrap_or_else(|| by.clone()),
                    predicate: join(raw),
                });
            }
        }
    }
    let rank = |f: &Finding| match f {
        Finding::Breaks { .. } => 0,
        Finding::Game { .. } => 1,
        Finding::Needs { .. } => 2,
    };
    out.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));
    out.dedup();
    out
}

/// Lines from the end of a start's part of the log where Fabric's refusal is looked for: it is the last thing a
/// refused start writes (the exception, its stack and the details are well under this).
const FAILURE_TAIL_LINES: usize = 400;

/// What Fabric said when it refused to start the game: the details it lists under "Incompatible mods found!" /
/// "Mod resolution failed" (its `FormattedException`), at most four lines. Only this start's part of the log counts
/// (from its last "Loading Minecraft" line), only near its end, and not at all when that start reached its window
/// (a mod quoting such a text while the game ran is no refusal). `None` when there is no such refusal.
pub fn fabric_failure(log: &str) -> Option<String> {
    let from = log
        .rfind("Loading Minecraft ")
        .map_or(0, |i| log[..i].rfind('\n').map_or(0, |n| n + 1));
    let section = &log[from..];
    if section.lines().any(crate::launch::window_up) {
        return None;
    }
    // The start of the last FAILURE_TAIL_LINES lines (a final new line ends a line, it starts none).
    let body = section.trim_end_matches('\n');
    let cut = (body.rmatch_indices('\n').nth(FAILURE_TAIL_LINES - 1)).map_or(0, |(i, _)| i + 1);
    let tail = &body[cut..];
    let at = tail
        .find("FormattedException: ")
        .or_else(|| tail.find("Incompatible mods found"))?;
    let rest = &tail[at..];
    let mut lines: Vec<String> = Vec::new();
    // The "More details:" bullets name the conflict; the suggested solution comes before them.
    let details = rest
        .find("More details:")
        .map(|d| &rest[d..])
        .unwrap_or(rest);
    for l in details.lines().skip(1) {
        let t = l.trim();
        if let Some(b) = t.strip_prefix("- ") {
            lines.push(b.to_string());
        } else if t.starts_with("at ") || t.is_empty() {
            break;
        }
        if lines.len() == 4 {
            break;
        }
    }
    if lines.is_empty() {
        // The exception's own message: the text after its class name.
        let first = rest.lines().next().unwrap_or_default();
        let msg = first.split_once(": ").map_or(first, |(_, m)| m).trim();
        if msg.is_empty() || msg.starts_with("FormattedException") {
            return None;
        }
        lines.push(msg.to_string());
    }
    Some(lines.join("\n"))
}

/// The game `name` runs, as far as its files say: the Minecraft and Fabric (or Quilt's Fabric) versions of `instance.toml`, Java's
/// feature version from the install marker (`None` until installed).
pub fn env_for(layout: &crate::Layout, name: &str) -> GameEnv {
    let cfg = crate::instance::load(layout, name).ok();
    let java = crate::instance::installed(layout, name)
        .ok()
        .flatten()
        .map(|i| i.version.java.major_version);
    GameEnv {
        minecraft: cfg.as_ref().map(|c| c.minecraft.clone()),
        // Quilt provides a Fabric Loader version of its own (InstanceConfig::fabric_level).
        fabricloader: cfg.and_then(|c| c.fabric_level(layout)),
        java,
    }
}

/// A jar's `fabric.mod.json` and its nested mods' as one JSON value, the fixture form the tests and the ready
/// packs' check keep instead of jars: `{"fabric.mod.json": {…}, "nested": {"META-INF/jars/x.jar": {…}}}`.
/// `Ok(None)` for a jar that is no Fabric mod.
pub fn fixture_of_jar(path: &Path) -> io::Result<Option<Value>> {
    let mut f = fs::File::open(path)?;
    let mut budget = MAX_NESTED_TOTAL;
    fixture_from(&mut f, 0, &mut budget)
}

fn fixture_from<R: Read + Seek>(
    r: &mut R,
    depth: usize,
    budget: &mut usize,
) -> io::Result<Option<Value>> {
    let Some(json) = crate::pad::zip_entry(r, "fabric.mod.json", crate::pad::MAX_MOD_JSON)? else {
        return Ok(None);
    };
    let Some(meta) = parse_json(&json) else {
        return Ok(None);
    };
    let Ok(value) = serde_json::from_slice::<Value>(&lenient(&json)) else {
        return Ok(None);
    };
    let mut out = serde_json::Map::new();
    out.insert("fabric.mod.json".into(), value);
    let mut nested = serde_json::Map::new();
    if depth < MAX_DEPTH {
        for path in &meta.jars {
            if *budget == 0 {
                break;
            }
            let Some(inner) = crate::pad::zip_entry(r, path, MAX_NESTED_JAR.min(*budget))? else {
                continue;
            };
            *budget = budget.saturating_sub(inner.len());
            if let Ok(Some(v)) = fixture_from(&mut io::Cursor::new(inner), depth + 1, budget) {
                nested.insert(path.clone(), v);
            }
        }
    }
    if !nested.is_empty() {
        out.insert("nested".into(), Value::Object(nested));
    }
    Ok(Some(Value::Object(out)))
}

/// The mod a fixture value describes, with its nested mods (the inverse of [`fixture_of_jar`]).
pub fn meta_of_fixture(v: &Value) -> Option<ModMeta> {
    let bytes = serde_json::to_vec(v.get("fabric.mod.json")?).ok()?;
    let mut meta = parse_json(&bytes)?;
    if let Some(Value::Object(nested)) = v.get("nested") {
        meta.nested = nested.values().filter_map(meta_of_fixture).collect();
    }
    Some(meta)
}
