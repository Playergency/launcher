//! „Wersja loadera”: which version of a game's mod loader its mods accept, the newest one that
//! fits them all, and – when none does – which two mods disagree.
//!
//! What a mod asks of its loader, by loader:
//! - Fabric, Legacy Fabric, Babric: `fabric.mod.json` `depends.fabricloader` (Fabric's own predicates,
//!   [`crate::modcheck::version`]).
//! - Quilt: `quilt.mod.json` `quilt_loader.depends` entries with id `quilt_loader` (the same predicate syntax). A
//!   Fabric mod's `fabricloader` on Quilt is judged against the Fabric version an installed Quilt provides, which is
//!   not known for a Quilt not installed: not judged here (`crate::modcheck` still checks the installed one).
//! - Forge: `META-INF/mods.toml` `loaderVersion` of a `javafml` mod (a Maven range over Forge's major version: Forge's
//!   FML language version is its major, `[47,)` on 1.20.1) and a required `[[dependencies.<mod>]]` on `modId="forge"`
//!   (`versionRange`, a Maven range over Forge's build, `47.4.28`). `mcmod.info` (before 1.13) has no range.
//! - NeoForge: a required dependency on `modId="neoforge"` (a Maven range over NeoForge's version). Its
//!   `loaderVersion` is FancyModLoader's own version (`[4,)`), not NeoForge's: not judged.
//!
//! The rule of [`crate::modcheck`] holds here too: **fail open**. A range that does not read, a version that does not
//! compare, a file that is no mod: no constraint. A wrong constraint would stop a game that runs.
//!
//! Our pad jar is never one of the mods read here (its files start with [`crate::pad::PREFIX`]): whether a loader
//! version keeps it is [`pad_keeps`], asked per version, so a pick that would drop it can say so.

use std::cmp::Ordering;
use std::io::{Read, Seek};
use std::path::Path;

use crate::fabric::LoaderRef;
use crate::instance::{InstanceConfig, LoaderKind};
use crate::modcheck::version::{self, Predicate};

/// The mod loader a game runs on, as far as its versions go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Loader {
    Fabric,
    Quilt,
    LegacyFabric,
    Babric,
    Forge,
    NeoForge,
}

impl Loader {
    /// The loader of `cfg` and its version; `None` for a vanilla game.
    pub fn of(cfg: &InstanceConfig) -> Option<(Loader, &str)> {
        if let Some(v) = cfg.forge.as_deref() {
            return Some((Loader::Forge, v));
        }
        if let Some(v) = cfg.neoforge.as_deref() {
            return Some((Loader::NeoForge, v));
        }
        let v = cfg.fabric_loader.as_deref()?;
        Some((
            match cfg.loader {
                LoaderKind::Fabric => Loader::Fabric,
                LoaderKind::Quilt => Loader::Quilt,
                LoaderKind::LegacyFabric => Loader::LegacyFabric,
                LoaderKind::Babric => Loader::Babric,
            },
            v,
        ))
    }

    /// Its name on screen.
    pub fn name(self) -> &'static str {
        match self {
            Loader::Fabric => "Fabric",
            Loader::Quilt => "Quilt",
            Loader::LegacyFabric => "Legacy Fabric",
            Loader::Babric => "Babric",
            Loader::Forge => "Forge",
            Loader::NeoForge => "NeoForge",
        }
    }

    /// `cfg` with its loader's version set to `version` (nothing else changes).
    pub fn set(self, cfg: &mut InstanceConfig, version: &str) {
        let v = Some(version.to_string());
        match self {
            Loader::Forge => cfg.forge = v,
            Loader::NeoForge => cfg.neoforge = v,
            _ => cfg.fabric_loader = v,
        }
    }
}

// ---- Maven ranges ----

/// Maven's version order, as Forge's and NeoForge's `ComparableVersion` reads the versions these loaders use: items
/// split at `.` and `-`, numbers by value (a missing one is 0), a number after any word, and a pre-release word
/// (`alpha`, `beta`, `milestone`, `rc`, `snapshot`, `pre`) before the release itself (`26.4.0.21-beta` <
/// `26.4.0.21`).
pub fn maven_cmp(a: &str, b: &str) -> Ordering {
    #[derive(PartialEq)]
    enum Item<'a> {
        Num(u64),
        Word(&'a str),
    }
    fn split(s: &str) -> Vec<Item<'_>> {
        s.split(['.', '-'])
            .filter(|p| !p.is_empty())
            .map(|p| match p.parse::<u64>() {
                Ok(n) => Item::Num(n),
                Err(_) => Item::Word(p),
            })
            .collect()
    }
    fn pre(w: &str) -> bool {
        let w = w.to_ascii_lowercase();
        [
            "alpha",
            "beta",
            "milestone",
            "rc",
            "cr",
            "snapshot",
            "pre",
            "a",
            "b",
            "m",
        ]
        .iter()
        .any(|p| w.starts_with(p))
    }
    fn word_rank(w: &str) -> u8 {
        let w = w.to_ascii_lowercase();
        for (i, p) in ["alpha", "beta", "milestone", "rc", "snapshot"]
            .iter()
            .enumerate()
        {
            if w.starts_with(p) {
                return i as u8;
            }
        }
        10
    }
    let (x, y) = (split(a), split(b));
    for i in 0..x.len().max(y.len()) {
        let o = match (x.get(i), y.get(i)) {
            (Some(Item::Num(m)), Some(Item::Num(n))) => m.cmp(n),
            (Some(Item::Num(_)), Some(Item::Word(_))) => Ordering::Greater,
            (Some(Item::Word(_)), Some(Item::Num(_))) => Ordering::Less,
            (Some(Item::Word(v)), Some(Item::Word(w))) => word_rank(v)
                .cmp(&word_rank(w))
                .then_with(|| v.to_ascii_lowercase().cmp(&w.to_ascii_lowercase())),
            (Some(Item::Num(m)), None) => m.cmp(&0),
            (None, Some(Item::Num(n))) => 0.cmp(n),
            (Some(Item::Word(v)), None) => {
                if pre(v) {
                    Ordering::Less
                } else {
                    Ordering::Greater
                }
            }
            (None, Some(Item::Word(w))) => {
                if pre(w) {
                    Ordering::Greater
                } else {
                    Ordering::Less
                }
            }
            (None, None) => Ordering::Equal,
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    Ordering::Equal
}

/// One interval of a Maven range: each bound with whether it is inclusive; `None`: open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interval {
    pub low: Option<(String, bool)>,
    pub high: Option<(String, bool)>,
}

impl Interval {
    pub fn holds(&self, v: &str) -> bool {
        let low = self
            .low
            .as_ref()
            .is_none_or(|(b, inc)| match maven_cmp(v, b) {
                Ordering::Greater => true,
                Ordering::Equal => *inc,
                Ordering::Less => false,
            });
        let high = self
            .high
            .as_ref()
            .is_none_or(|(b, inc)| match maven_cmp(v, b) {
                Ordering::Less => true,
                Ordering::Equal => *inc,
                Ordering::Greater => false,
            });
        low && high
    }
}

/// A Maven version range as Forge's `VersionRange.createFromVersionSpec` reads it: `[47,)`, `[1.0,2.0)`, `(,1.0]`,
/// `[1.0]`, several joined by commas (any holds). Empty, `*` or a bare version (a recommendation, not a bound): any
/// version, `Some(vec![])`. `None`: not understood (no constraint).
pub fn parse_maven(spec: &str) -> Option<Vec<Interval>> {
    let s: String = spec.chars().filter(|c| !c.is_whitespace()).collect();
    if s.is_empty() || s == "*" || !(s.starts_with('[') || s.starts_with('(')) {
        // A bare version holds anything (Maven's "soft" requirement); anything else stray is not understood.
        return (!s.contains([']', ')', ','])).then(Vec::new);
    }
    let mut out = Vec::new();
    let mut rest = s.as_str();
    while !rest.is_empty() {
        let open = rest.chars().next()?;
        if open != '[' && open != '(' {
            return None;
        }
        let end = rest.find([']', ')'])?;
        let close = rest[end..].chars().next()?;
        let body = &rest[1..end];
        let bound = |b: &str, inc: bool| (!b.is_empty()).then(|| (b.to_string(), inc));
        let iv = match body.split_once(',') {
            None => {
                // `[1.0]`: exactly that.
                if open != '[' || close != ']' || body.is_empty() {
                    return None;
                }
                Interval {
                    low: Some((body.to_string(), true)),
                    high: Some((body.to_string(), true)),
                }
            }
            Some((lo, hi)) => {
                if hi.contains(',') {
                    return None;
                }
                Interval {
                    low: bound(lo, open == '['),
                    high: bound(hi, close == ']'),
                }
            }
        };
        out.push(iv);
        rest = &rest[end + 1..];
        rest = rest.strip_prefix(',').unwrap_or(rest);
    }
    Some(out)
}

// ---- what the mods need ----

/// What one mod needs of the loader's version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Range {
    /// Fabric's (or Quilt's) predicates: any holds.
    Fabric(Vec<Predicate>),
    /// A Maven range over the loader's version (NeoForge) or its build (Forge's `47.4.28`).
    Maven(Vec<Interval>),
    /// A Maven range over Forge's major version (a `javafml` mod's `loaderVersion`).
    ForgeMajor(Vec<Interval>),
}

/// One mod's requirement on the loader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    /// The mod's name as it calls itself.
    pub name: String,
    /// Its version (empty where its file does not say).
    pub version: String,
    /// Its file in `mods/`.
    pub file: String,
    /// The range as the mod writes it.
    pub text: String,
    pub range: Range,
}

impl Need {
    /// Whether loader version `version` (of Minecraft `minecraft`) satisfies it; `None` when that cannot be told
    /// (a version that does not read): no constraint.
    pub fn holds(&self, minecraft: &str, version: &str) -> Option<bool> {
        match &self.range {
            Range::Fabric(preds) => {
                let v = version::Version::parse(version)?;
                Some(version::any_holds(preds, &v))
            }
            Range::Maven(ivs) => {
                let v = crate::forge::build_of(version, minecraft).unwrap_or(version);
                Some(ivs.is_empty() || ivs.iter().any(|i| i.holds(v)))
            }
            Range::ForgeMajor(ivs) => {
                let build = crate::forge::build_of(version, minecraft)?;
                let major = build.split('.').next()?;
                Some(ivs.is_empty() || ivs.iter().any(|i| i.holds(major)))
            }
        }
    }
}

fn fabric_need(meta: &crate::modcheck::ModMeta, file: &str, id: &str) -> Option<Need> {
    if meta.server_only {
        return None;
    }
    let dep = meta.depends.iter().find(|d| d.id == id)?;
    let raw = dep.preds.as_ref()?;
    let preds = version::parse_any(raw)?;
    Some(Need {
        name: meta.name.clone(),
        version: meta.version.clone(),
        file: file.to_string(),
        text: raw.join(" || "),
        range: Range::Fabric(preds),
    })
}

/// A `quilt.mod.json`'s need of `quilt_loader`.
pub fn quilt_need(json: &[u8], file: &str) -> Option<Need> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    let ql = v.get("quilt_loader")?;
    let id = ql.get("id").and_then(|i| i.as_str()).unwrap_or(file);
    let name = (ql.get("metadata").and_then(|m| m.get("name")))
        .and_then(|n| n.as_str())
        .unwrap_or(id)
        .to_string();
    let version = ql
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let dep = (ql.get("depends")?.as_array()?.iter())
        .find(|d| d.get("id").and_then(|i| i.as_str()) == Some("quilt_loader"))?;
    if dep.get("optional").and_then(|o| o.as_bool()) == Some(true) {
        return None;
    }
    let raw: Vec<String> = match dep.get("versions")? {
        serde_json::Value::String(s) => vec![s.clone()],
        serde_json::Value::Array(a) => a
            .iter()
            .map(|x| x.as_str().map(str::to_string))
            .collect::<Option<_>>()?,
        _ => return None,
    };
    let preds = version::parse_any(&raw)?;
    Some(Need {
        name,
        version,
        file: file.to_string(),
        text: raw.join(" || "),
        range: Range::Fabric(preds),
    })
}

/// A `mods.toml` (Forge, `loader` [`Loader::Forge`]) or `neoforge.mods.toml` (NeoForge)'s needs of its loader: at most
/// one per range kind, for the file's first mod's name.
pub fn toml_needs(text: &str, file: &str, loader: Loader) -> Vec<Need> {
    let Ok(t) = text.parse::<toml::Table>() else {
        return Vec::new();
    };
    let name = (t.get("mods").and_then(|m| m.as_array()))
        .and_then(|m| m.first())
        .and_then(|m| m.get("displayName").or_else(|| m.get("modId")))
        .and_then(|n| n.as_str())
        .unwrap_or(file)
        .to_string();
    // `${file.jarVersion}` and the like are filled in by the loader: not a version to show.
    let version = (t.get("mods").and_then(|m| m.as_array()))
        .and_then(|m| m.first())
        .and_then(|m| m.get("version"))
        .and_then(|v| v.as_str())
        .filter(|v| !v.contains('$'))
        .unwrap_or_default()
        .to_string();
    let need = |text: &str, range: Range| Need {
        name: name.clone(),
        version: version.clone(),
        file: file.to_string(),
        text: text.to_string(),
        range,
    };
    let mut out = Vec::new();
    if loader == Loader::Forge
        && t.get("modLoader").and_then(|m| m.as_str()) == Some("javafml")
        && let Some(lv) = t.get("loaderVersion").and_then(|l| l.as_str())
        && let Some(ivs) = parse_maven(lv).filter(|i| !i.is_empty())
    {
        out.push(need(lv, Range::ForgeMajor(ivs)));
    }
    let wanted = match loader {
        Loader::Forge => "forge",
        Loader::NeoForge => "neoforge",
        _ => return out,
    };
    let deps = t.get("dependencies").and_then(|d| d.as_table());
    for list in deps.into_iter().flat_map(|d| d.values()) {
        for dep in list.as_array().into_iter().flatten() {
            if dep.get("modId").and_then(|m| m.as_str()) != Some(wanted) {
                continue;
            }
            let required = match dep.get("type").and_then(|t| t.as_str()) {
                Some(t) => t.eq_ignore_ascii_case("required"),
                None => dep.get("mandatory").and_then(|m| m.as_bool()) != Some(false),
            };
            let server = dep.get("side").and_then(|s| s.as_str()) == Some("SERVER");
            let Some(r) = dep.get("versionRange").and_then(|r| r.as_str()) else {
                continue;
            };
            if !required || server {
                continue;
            }
            if let Some(ivs) = parse_maven(r).filter(|i| !i.is_empty()) {
                out.push(need(r, Range::Maven(ivs)));
                return out;
            }
        }
    }
    out
}

/// The needs of one jar for `loader` (empty: none, or not a mod of it).
fn jar_needs<R: Read + Seek>(r: &mut R, file: &str, loader: Loader) -> Vec<Need> {
    let entry = |r: &mut R, name: &str| {
        crate::pad::zip_entry(r, name, crate::pad::MAX_MOD_JSON)
            .ok()
            .flatten()
    };
    match loader {
        Loader::Fabric | Loader::LegacyFabric | Loader::Babric => entry(r, "fabric.mod.json")
            .and_then(|j| crate::modcheck::parse_json(&j))
            .and_then(|m| fabric_need(&m, file, "fabricloader"))
            .into_iter()
            .collect(),
        Loader::Quilt => entry(r, "quilt.mod.json")
            .and_then(|j| quilt_need(&j, file))
            .into_iter()
            .collect(),
        Loader::Forge | Loader::NeoForge => {
            let names: &[&str] = if loader == Loader::Forge {
                &["META-INF/mods.toml"]
            } else {
                &[crate::pad::NEOFORGE_MODS_TOML, "META-INF/mods.toml"]
            };
            for n in names {
                if let Some(bytes) = entry(r, n) {
                    let text = String::from_utf8_lossy(&bytes);
                    return toml_needs(&text, file, loader);
                }
            }
            Vec::new()
        }
    }
}

/// What the mods in `mods_dir` need of `loader`'s version, by file name (the jars the loader loads; never our pad
/// jar). A missing folder or a jar that does not read: nothing (fail open).
pub fn needs(mods_dir: &Path, loader: Loader) -> Vec<Need> {
    let Ok(rd) = std::fs::read_dir(mods_dir) else {
        return Vec::new();
    };
    let mut files: Vec<(String, std::path::PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            (crate::modcheck::loads(&name)
                && !name.starts_with(crate::pad::PREFIX)
                && e.path().is_file())
            .then(|| (name, e.path()))
        })
        .collect();
    files.sort();
    let mut out = Vec::new();
    for (name, path) in files {
        if let Ok(mut f) = std::fs::File::open(&path) {
            out.extend(jar_needs(&mut f, &name, loader));
        }
    }
    out
}

// ---- the fit ----

/// One version of the loader's list, judged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub version: String,
    pub stable: bool,
    /// The needs (indices) this version does not satisfy.
    pub refused_by: Vec<usize>,
    /// Whether our pad jar runs on it: `None` where the game has no pad to keep (it has none now, or this loader
    /// never gets one).
    pub pad: Option<bool>,
}

impl Row {
    /// Fits every mod and keeps our pad where the game has it.
    pub fn fits(&self) -> bool {
        self.refused_by.is_empty() && self.pad != Some(false)
    }
}

/// Every version of `list` (newest first, as the meta gives it) judged against `needs`; `pad` says per version
/// whether our pad runs on it (`None`: no pad to keep).
pub fn rows(
    list: &[LoaderRef],
    needs: &[Need],
    minecraft: &str,
    pad: &dyn Fn(&str) -> Option<bool>,
) -> Vec<Row> {
    list.iter()
        .map(|l| Row {
            version: l.version.clone(),
            stable: l.stable,
            refused_by: (needs.iter().enumerate())
                .filter(|(_, n)| n.holds(minecraft, &l.version) == Some(false))
                .map(|(i, _)| i)
                .collect(),
            pad: pad(&l.version),
        })
        .collect()
}

/// What the automatic fix offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    /// The game's own version fits already (or nothing is known against it).
    Keep,
    /// The newest version that fits every mod and keeps our pad: a stable one, a beta only where no stable fits.
    Change(String),
    /// No version fits all: mod `a` and mod `b` (indices into the needs) want versions no one version has; `b`
    /// `None`: `a` alone fits no version of this list. `pad`: only because our pad would be dropped (every version the
    /// mods accept drops it).
    Conflict {
        a: usize,
        b: Option<usize>,
        pad: bool,
    },
}

/// The pick for a game on `current` (rows from [`rows`]).
pub fn pick(rows: &[Row], current: &str) -> Pick {
    if rows.is_empty() {
        return Pick::Keep;
    }
    if rows
        .iter()
        .find(|r| r.version == current)
        .is_some_and(Row::fits)
    {
        return Pick::Keep;
    }
    if let Some(r) =
        (rows.iter().find(|r| r.stable && r.fits())).or_else(|| rows.iter().find(|r| r.fits()))
    {
        return if r.version == current {
            Pick::Keep
        } else {
            Pick::Change(r.version.clone())
        };
    }
    // Nothing fits. A version every mod accepts exists: it is the pad that stops it.
    let n = rows
        .iter()
        .flat_map(|r| r.refused_by.iter())
        .max()
        .map_or(0, |m| m + 1);
    if rows.iter().any(|r| r.refused_by.is_empty()) || n == 0 {
        return Pick::Conflict {
            a: 0,
            b: None,
            pad: true,
        };
    }
    for a in 0..n {
        if rows.iter().all(|r| r.refused_by.contains(&a)) {
            return Pick::Conflict {
                a,
                b: None,
                pad: false,
            };
        }
    }
    for a in 0..n {
        for b in a + 1..n {
            if rows
                .iter()
                .all(|r| r.refused_by.contains(&a) || r.refused_by.contains(&b))
            {
                return Pick::Conflict {
                    a,
                    b: Some(b),
                    pad: false,
                };
            }
        }
    }
    // Three or more together: the two that refuse the newest version.
    let newest = &rows[0].refused_by;
    Pick::Conflict {
        a: newest[0],
        b: newest.get(1).copied(),
        pad: false,
    }
}

/// The versions of the list one need accepts, as a sentence would name them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Span {
    /// None of the list.
    Nothing,
    /// From this one to the newest.
    AtLeast(String),
    /// From the oldest to this one.
    AtMost(String),
    Between(String, String),
    /// Every one.
    Any,
}

/// What need `i` accepts of `rows` (newest first).
pub fn span(rows: &[Row], i: usize) -> Span {
    let ok: Vec<usize> = (0..rows.len())
        .filter(|&k| !rows[k].refused_by.contains(&i))
        .collect();
    let (Some(&newest), Some(&oldest)) = (ok.first(), ok.last()) else {
        return Span::Nothing;
    };
    match (newest == 0, oldest == rows.len() - 1) {
        (true, true) => Span::Any,
        (true, false) => Span::AtLeast(rows[oldest].version.clone()),
        (false, true) => Span::AtMost(rows[newest].version.clone()),
        (false, false) => Span::Between(rows[oldest].version.clone(), rows[newest].version.clone()),
    }
}

// ---- the game's side ----

/// Whether our pad runs on `loader` `version` for game `cfg` (`None`: this game has no pad to keep – it has none on
/// its loader now, the player switched it off, or this loader never gets one).
pub fn pad_keeps(layout: &crate::Layout, cfg: &InstanceConfig, version: &str) -> Option<bool> {
    let (loader, now) = Loader::of(cfg)?;
    let dir = layout.instance(&cfg.name).ok()?;
    if !crate::pad::wanted(&dir) {
        return None;
    }
    let on = |v: &str| -> Option<bool> {
        match loader {
            Loader::Fabric => Some(crate::pad::why_not(&cfg.minecraft, Some(v)).is_none()),
            Loader::Quilt => {
                if !crate::quilt::with_our_mod(&cfg.minecraft) {
                    return None;
                }
                let level = crate::quilt::provided_fabric(&layout.libraries(), v);
                Some(crate::pad::why_not(&cfg.minecraft, Some(&level)).is_none())
            }
            Loader::NeoForge => {
                crate::pad::neoforge_jar_for(&cfg.minecraft)?;
                Some(crate::pad::neoforge_jar_on(&cfg.minecraft, v).is_some())
            }
            Loader::Forge | Loader::LegacyFabric | Loader::Babric => None,
        }
    };
    // Only a pad the game has now is kept.
    if on(now) != Some(true) {
        return None;
    }
    on(version)
}

/// Every version of the game's loader for its Minecraft, newest first, from the loader's own meta (Ornithe's before
/// 1.14 where a Fabric game runs on Ornithe's loader).
pub async fn versions(ctx: &crate::Ctx, cfg: &InstanceConfig) -> crate::Result<Vec<LoaderRef>> {
    let (loader, _) = Loader::of(cfg).ok_or_else(|| {
        crate::Error::Config(format!(
            "instance {}: a vanilla game has no loader",
            cfg.name
        ))
    })?;
    let (c, ep, mc) = (&ctx.client, &ctx.ep, cfg.minecraft.as_str());
    let mut list = match loader {
        Loader::Fabric if crate::ornithe::has_loader(mc) => {
            crate::ornithe::ornithe_loaders(c, ep, mc).await
        }
        Loader::Fabric => crate::fabric::fabric_loaders(c, ep, mc).await,
        Loader::Quilt => crate::quilt::quilt_loaders(c, ep, mc).await,
        Loader::LegacyFabric => {
            crate::legacyfabric::loaders(c, ep, crate::legacyfabric::Flavour::LegacyFabric, mc)
                .await
        }
        Loader::Babric => {
            crate::legacyfabric::loaders(c, ep, crate::legacyfabric::Flavour::Babric, mc).await
        }
        Loader::Forge => {
            let listing = crate::forge::forge_listing(c, ep).await?;
            Ok(crate::forge::versions_for(&listing, mc))
        }
        Loader::NeoForge => crate::neoforge::neoforge_versions(c, ep, mc).await,
    }?;
    // Fabric's meta (and Ornithe's, Legacy Fabric's, Babric's, which serve its shape) flags only its newest release
    // `stable`: a plain numbered version is a release, one with a pre-release part (`0.15.0-beta.1`) is not.
    if matches!(
        loader,
        Loader::Fabric | Loader::LegacyFabric | Loader::Babric
    ) {
        for l in &mut list {
            l.stable = l.stable || crate::quilt::stable(&l.version);
        }
    }
    Ok(list)
}

/// A game's loader versions judged: its loader, its version now, the rows and the needs they were judged against.
#[derive(Debug, Clone)]
pub struct Fit {
    pub loader: Loader,
    pub current: String,
    pub needs: Vec<Need>,
    pub rows: Vec<Row>,
}

impl Fit {
    pub fn pick(&self) -> Pick {
        pick(&self.rows, &self.current)
    }
}

/// [`Fit`] of game `name` against the list `list` (from [`versions`]); the mods are read from its game folder.
pub fn fit(
    layout: &crate::Layout,
    cfg: &InstanceConfig,
    game_dir: &Path,
    list: &[LoaderRef],
) -> Option<Fit> {
    let (loader, current) = Loader::of(cfg)?;
    let needs = needs(&game_dir.join("mods"), loader);
    let rows = rows(list, &needs, &cfg.minecraft, &|v| pad_keeps(layout, cfg, v));
    Some(Fit {
        loader,
        current: current.to_string(),
        needs,
        rows,
    })
}

/// The file in a game's instance folder that keeps the loader version its modpack names (written at the pack's
/// install and at each update that moves the loader): „wymagana przez paczkę” on the list, and a pick away from it
/// warns. A game of no pack (or one made before this file) has none.
pub const PACK_LOADER_FILE: &str = "pgl-pack-loader";

/// The loader version game `name`'s pack names ([`PACK_LOADER_FILE`]); `None` for a game of no pack.
pub fn pack_version(layout: &crate::Layout, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(layout.instance(name).ok()?.join(PACK_LOADER_FILE)).ok()?;
    let v = text.trim();
    (!v.is_empty() && v.len() < 128).then(|| v.to_string())
}

/// Records `version` as the loader version game `name`'s pack names.
pub fn record_pack_version(layout: &crate::Layout, name: &str, version: &str) -> crate::Result<()> {
    let path = layout.instance(name)?.join(PACK_LOADER_FILE);
    crate::fsutil::write_atomic(&path, format!("{version}\n").as_bytes(), 0o644)
}

/// A need the game's version does not satisfy, as the pre-flight's message names it (`crate::modcheck::Finding`).
pub fn finding(need: &Need, loader: Loader, current: &str) -> crate::modcheck::Finding {
    let part = match loader {
        Loader::Fabric | Loader::LegacyFabric | Loader::Babric => crate::modcheck::GamePart::Loader,
        other => crate::modcheck::GamePart::LoaderOf(other.name()),
    };
    crate::modcheck::Finding::Game {
        by: crate::modcheck::Side {
            id: need.file.clone(),
            name: need.name.clone(),
            version: need.version.clone(),
            file: Some(need.file.clone()),
        },
        part,
        predicate: need.text.clone(),
        have: current.to_string(),
    }
}

/// The needs the game's own version does not satisfy (the pre-flight's loader check for every loader, cheap: no
/// list is read). Empty when the game is vanilla or every mod is content.
pub fn refusing(cfg: &InstanceConfig, game_dir: &Path) -> Vec<Need> {
    let Some((loader, current)) = Loader::of(cfg) else {
        return Vec::new();
    };
    needs(&game_dir.join("mods"), loader)
        .into_iter()
        .filter(|n| n.holds(&cfg.minecraft, current) == Some(false))
        .collect()
}

#[cfg(test)]
mod tests;
