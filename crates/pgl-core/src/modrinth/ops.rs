//! Install (with required dependencies), update, remove and enable or disable content in an instance.
//!
//! Downloads go to a hidden staging name in the content folder through Modrinth's downloader (sha512 and size
//! checked, `.part` file, atomic rename); only when every file of a step is in place are they renamed to their
//! names and the record written once. A failed step removes its staged files and leaves the record as it was.

use super::{
    DependencyType, IRIS_MOD_ID, IRIS_PROJECT, Kind, Modrinth, Project, Target, Version,
    VersionFile,
    content::{DISABLED, Entry, Item, PREVIOUS_DIR, Record, Scan, disk_name},
    pick::{fits, pick_version},
    solve,
};
use crate::{
    download::{Download, Hash},
    error::{Error, Result},
    fsutil::blocking,
    layout::safe_segment,
    pad,
};
use std::{
    collections::{HashSet, VecDeque},
    fmt, fs,
    path::{Path, PathBuf},
};

/// Why something is offered beside a plan (the caller may accept it with its own `plan_install`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferReason {
    /// A shader pack on Fabric needs Iris (which brings Sodium).
    ShaderLoader,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub kind: Kind,
    /// A Modrinth project id.
    pub project: String,
    pub reason: OfferReason,
}

/// One file a plan installs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub kind: Kind,
    pub project: Project,
    pub version: Version,
    pub file: VersionFile,
    /// Required by another item, not chosen by the player.
    pub dependency: bool,
}

impl Planned {
    pub(super) fn item(&self, enabled: bool) -> Item {
        let v = &self.version;
        Item {
            kind: self.kind,
            project_id: self.project.id.clone(),
            slug: self.project.slug.clone(),
            title: self.project.title.clone(),
            version_id: v.id.clone(),
            version_number: v.version_number.clone(),
            file_name: self.file.filename.clone(),
            sha512: self.file.hashes.sha512.to_ascii_lowercase(),
            url: self.file.url.clone(),
            size: self.file.size,
            side: v.environment.clone().filter(|e| e != "unknown"),
            published: v.date_published.clone(),
            enabled,
            dependency: self.dependency,
            requires: v.required_projects().map(str::to_string).collect(),
            icon_url: self.project.icon_url.clone(),
            game_versions: v.game_versions.clone(),
            loaders: v.loaders.clone(),
            beta: v.version_type != super::VersionType::Release,
            previous: None,
        }
    }
}

/// What stops a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// A required dependency has no version for this instance.
    NoCompatibleVersion {
        project: String,
        required_by: String,
    },
    /// A required dependency Modrinth does not know (or names only by a version that is gone).
    NotFound {
        project: String,
        required_by: String,
    },
    /// A required dependency of a kind the launcher does not install (a modpack, a plugin).
    UnsupportedKind {
        project: String,
        project_type: String,
        required_by: String,
    },
    /// `declared_by` says it does not work with `project`, which is installed or in the plan.
    Incompatible {
        project: String,
        declared_by: String,
    },
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::NoCompatibleVersion {
                project,
                required_by,
            } => write!(
                f,
                "{required_by} needs {project}, which has no version for this instance"
            ),
            Problem::NotFound {
                project,
                required_by,
            } => write!(
                f,
                "{required_by} needs {project}, which Modrinth does not know"
            ),
            Problem::UnsupportedKind {
                project,
                project_type,
                required_by,
            } => write!(
                f,
                "{required_by} needs {project}, a {project_type} (not installed by the launcher)"
            ),
            Problem::Incompatible {
                project,
                declared_by,
            } => write!(f, "{declared_by} does not work with {project}"),
        }
    }
}

/// What installing a project would do.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InstallPlan {
    /// The chosen project first, then its required dependencies (each project once).
    pub items: Vec<Planned>,
    /// Titles of required projects that are installed already (also the chosen one, then `items` is empty).
    pub already: Vec<String>,
    /// Anything here blocks [`apply_install`].
    pub problems: Vec<Problem>,
    /// Not installed unless the caller plans and applies them too.
    pub offers: Vec<Offer>,
}

impl InstallPlan {
    pub fn is_blocked(&self) -> bool {
        !self.problems.is_empty()
    }

    fn blocked_error(&self) -> Error {
        let why: Vec<String> = self.problems.iter().map(|p| p.to_string()).collect();
        Error::Unsupported(format!("cannot install: {}", why.join("; ")))
    }
}

/// A newer version of an installed item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub item: Item,
    pub version: Version,
    pub file: VersionFile,
}

/// What removing an entry would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovePlan {
    pub entry: Entry,
    /// Titles of installed items that require it (they may stop working).
    pub needed_by: Vec<String>,
    /// Dependencies nothing else would need any more (removed only when the caller says so).
    pub orphans: Vec<Item>,
}

pub(super) async fn scan_async(target: &Target) -> Result<Scan> {
    let t = target.clone();
    blocking(&target.dir, move || super::content::scan(&t)).await
}

pub(super) fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// True when Iris is in the instance: from Modrinth, or a hand-placed jar whose mod id is `iris` (Fabric's
/// `fabric.mod.json`, or NeoForge's `neoforge.mods.toml` on a NeoForge game).
fn iris_present(scan: &Scan, target: &Target) -> bool {
    scan.entries.iter().any(|e| match &e.item {
        Some(i) => i.project_id == IRIS_PROJECT,
        None if e.kind != Kind::Mod => false,
        None => {
            let jar = target.folder(Kind::Mod).join(e.disk_name());
            if target.neoforge {
                pad::neoforge_mod_ids(&jar).is_ok_and(|ids| ids.iter().any(|id| id == IRIS_MOD_ID))
            } else {
                pad::fabric_mod_id(&jar)
                    .ok()
                    .flatten()
                    .is_some_and(|id| id == IRIS_MOD_ID)
            }
        }
    })
}

/// Whether shader packs can run in this instance: Iris is in it, or Modrinth has an Iris version for it (on
/// NeoForge Iris's own NeoForge build, which a new Minecraft may not have yet: Iris had one for 26.3,
/// none for 26.4). Read from Modrinth, never from the game id.
pub async fn shader_loader_ready(api: &Modrinth, target: &Target) -> Result<bool> {
    if !target.modded() {
        return Ok(false);
    }
    if iris_present(&scan_async(target).await?, target) {
        return Ok(true);
    }
    Ok(best(api, IRIS_PROJECT, Kind::Mod, target).await?.is_some())
}

/// The newest fitting version of `project` (`None` when there is none).
async fn best(
    api: &Modrinth,
    project: &str,
    kind: Kind,
    target: &Target,
) -> Result<Option<Version>> {
    let versions = api
        .project_versions(project, kind, target)
        .await?
        .unwrap_or_default();
    Ok(pick_version(&versions, kind, target).cloned())
}

/// Plans installing `project` (id or slug) and every required dependency it brings, recursively; projects in
/// the instance already are not planned again, and a cycle ends where it closes. A project that does not exist
/// is [`Error::Config`]; one without a version for the instance is [`Error::Unsupported`].
pub async fn plan_install(api: &Modrinth, target: &Target, project: &str) -> Result<InstallPlan> {
    plan_install_pinned(api, target, project, &Pins::new()).await
}

/// Whether a required dependency that has no version for this instance belongs to another loader of a
/// multi-loader version: Modrinth keeps one dependency list per version, so a jar for Fabric and NeoForge
/// (Zoomify 2.17: `fabric`, `neoforge`) names KotlinLangForge, a NeoForge-only library, as required beside
/// Fabric Language Kotlin. Only when the dependent version is for several loaders and the dependency's project
/// is for none of ours (its Modrinth `loaders` known and without it). Fabric still reads the jar's own
/// `fabric.mod.json`, and the mod check judges it before Play.
///
/// Only a dependency that is a mod for mod loaders alone (B2 review): a required data pack or resource pack
/// (Modrinth loaders `datapack`, `minecraft`) is never dropped this way. Only the plan's dependency loop calls
/// it, with the dependency's project as Modrinth gives it; the update and solver paths build their roots with
/// empty `loaders` but plan their dependencies through the same loop.
fn other_loaders_dependency(dependent: &Version, dep: &Project, ours: Option<&[&str]>) -> bool {
    let Some(ours) = ours else {
        return false;
    };
    let ours = |l: &String| ours.contains(&l.as_str());
    dependent.loaders.len() > 1
        && dependent.loaders.iter().any(ours)
        && dep.project_type == "mod"
        && !dep.loaders.is_empty()
        && dep
            .loaders
            .iter()
            .all(|l| MOD_LOADERS.contains(&l.as_str()))
        && !dep.loaders.iter().any(ours)
}

/// Modrinth's mod loaders (its `loader` tags of the `mod` project type); `datapack`, `minecraft` and the shader
/// loaders are not among them.
const MOD_LOADERS: [&str; 12] = [
    "fabric",
    "quilt",
    "forge",
    "neoforge",
    "liteloader",
    "modloader",
    "rift",
    "babric",
    "bta-babric",
    "legacy-fabric",
    "ornithe",
    "nilloader",
];

/// The projects that come with `project` as if it required them (Modrinth ids): Xaero's World Map with Xaero's
/// Minimap (not the other way round – the world map stands on its own).
pub fn paired(project: &str) -> &'static [&'static str] {
    match project {
        super::XAERO_MINIMAP => &[super::XAERO_WORLD_MAP],
        _ => &[],
    }
}

/// Modrinth version ids by project id: a ready pack's tested set (`packs.toml`).
pub type Pins = std::collections::HashMap<String, String>;

/// The version `pins` names for `project` when it fits the instance.
async fn pinned(
    api: &Modrinth,
    pins: &Pins,
    project: &str,
    kind: Kind,
    target: &Target,
) -> Result<Option<Version>> {
    let Some(id) = pins.get(project) else {
        return Ok(None);
    };
    Ok(api
        .version(id)
        .await?
        .filter(|v| v.project_id == project && fits(v, kind, target)))
}

/// [`plan_install`] with `pins`: the project and its dependencies at the pinned versions where a pin is given and
/// fits (a ready pack's tested set), else as [`plan_install`] chooses.
pub async fn plan_install_pinned(
    api: &Modrinth,
    target: &Target,
    project: &str,
    pins: &Pins,
) -> Result<InstallPlan> {
    let proj = api
        .project(project)
        .await?
        .ok_or_else(|| Error::Config(format!("no Modrinth project {project:?}")))?;
    let kind = Kind::from_project_type(&proj.project_type).ok_or_else(|| {
        Error::Unsupported(format!(
            "{} is a {}: the launcher installs mods, shader packs and resource packs",
            proj.title, proj.project_type
        ))
    })?;
    let loader = target.loader_for(kind)?;
    let scan = scan_async(target).await?;
    // A shader pack on NeoForge only where Iris runs there: refused before anything is planned (on Fabric Iris has a
    // build for every version the launcher offers mods on).
    if kind == Kind::Shader
        && target.neoforge
        && target.shader_loader.is_none()
        && !iris_present(&scan, target)
        && best(api, IRIS_PROJECT, Kind::Mod, target).await?.is_none()
    {
        return Err(Error::Unsupported(format!(
            "Iris has no NeoForge build for Minecraft {} yet: shader packs cannot run there",
            target.minecraft
        )));
    }
    let installed: HashSet<String> = scan
        .entries
        .iter()
        .filter_map(|e| e.item.as_ref().map(|i| i.project_id.clone()))
        .collect();
    let mut plan = InstallPlan::default();
    if installed.contains(&proj.id) {
        plan.already.push(proj.title.clone());
        return Ok(plan);
    }
    let version = match pinned(api, pins, &proj.id, kind, target).await? {
        Some(v) => Some(v),
        None => best(api, &proj.id, kind, target).await?,
    }
    .ok_or_else(|| {
        Error::Unsupported(format!(
            "{} has no version for Minecraft {} ({loader})",
            proj.title, target.minecraft
        ))
    })?;
    let file = version.primary_file().cloned().ok_or_else(|| {
        Error::BadData(format!(
            "{}: version {} has no file",
            proj.title, version.id
        ))
    })?;
    let root = Planned {
        kind,
        project: proj,
        version,
        file,
        dependency: false,
    };
    let mut roots = vec![root];
    // A paired project comes with the chosen one like a required dependency („minimapa bez niego
    // nie ma sensu” – Xaero's Minimap always with its World Map). Without a fitting version the pair is left out,
    // never a problem: the chosen project still installs.
    for pair in paired(&roots[0].project.id) {
        if installed.contains(*pair) {
            continue;
        }
        let Some(pp) = api.project(pair).await? else {
            continue;
        };
        let version = match pinned(api, pins, &pp.id, Kind::Mod, target).await? {
            Some(v) => Some(v),
            None => best(api, &pp.id, Kind::Mod, target).await?,
        };
        if let Some((version, file)) =
            version.and_then(|v| v.primary_file().cloned().map(|f| (v, f)))
        {
            roots.push(Planned {
                kind: Kind::Mod,
                project: pp,
                version,
                file,
                dependency: true,
            });
        }
    }
    resolve(api, target, &installed, roots, &mut plan, pins).await?;
    if kind == Kind::Shader
        && target.modded()
        && !target.forge
        && target.shader_loader.is_none()
        && !plan.items.iter().any(|p| p.project.id == IRIS_PROJECT)
        && !iris_present(&scan, target)
    {
        plan.offers.push(Offer {
            kind: Kind::Mod,
            project: IRIS_PROJECT.into(),
            reason: OfferReason::ShaderLoader,
        });
    }
    Ok(plan)
}

/// Adds `roots` and their required dependencies to `plan` (breadth first, each project once).
async fn resolve(
    api: &Modrinth,
    target: &Target,
    installed: &HashSet<String>,
    roots: Vec<Planned>,
    plan: &mut InstallPlan,
    pins: &Pins,
) -> Result<()> {
    let mut seen: HashSet<String> = roots.iter().map(|r| r.project.id.clone()).collect();
    let mut queue: VecDeque<Planned> = roots.into();
    while let Some(p) = queue.pop_front() {
        for dep in &p.version.dependencies {
            if dep.dependency_type != DependencyType::Required {
                continue;
            }
            let by = || p.project.title.clone();
            // A dependency named only by a version: its project comes from that version.
            let pinned = match &dep.version_id {
                Some(id) => api.version(id).await?,
                None => None,
            };
            let Some(pid) = dep
                .project_id
                .clone()
                .or_else(|| pinned.as_ref().map(|v| v.project_id.clone()))
            else {
                plan.problems.push(Problem::NotFound {
                    project: dep.version_id.clone().unwrap_or_default(),
                    required_by: by(),
                });
                continue;
            };
            if installed.contains(&pid) {
                if !plan.already.contains(&pid) {
                    plan.already.push(pid);
                }
                continue;
            }
            if !seen.insert(pid.clone()) {
                continue;
            }
            let Some(proj) = api.project(&pid).await? else {
                plan.problems.push(Problem::NotFound {
                    project: pid,
                    required_by: by(),
                });
                continue;
            };
            let Some(kind) = Kind::from_project_type(&proj.project_type) else {
                plan.problems.push(Problem::UnsupportedKind {
                    project: proj.title,
                    project_type: proj.project_type,
                    required_by: by(),
                });
                continue;
            };
            // The pack's pin, else the version Modrinth's dependency pins, when it fits this instance, else the
            // newest that does.
            let pack_pin = match target.loader_for(kind) {
                Ok(_) => self::pinned(api, pins, &proj.id, kind, target).await?,
                Err(_) => None,
            };
            let version = match pack_pin
                .or_else(|| pinned.filter(|v| v.project_id == proj.id && fits(v, kind, target)))
            {
                Some(v) => Some(v),
                None if target.loader_for(kind).is_ok() => {
                    best(api, &proj.id, kind, target).await?
                }
                None => None,
            };
            let Some((version, file)) =
                version.and_then(|v| v.primary_file().cloned().map(|f| (v, f)))
            else {
                if other_loaders_dependency(&p.version, &proj, target.loaders_for(kind).ok()) {
                    continue;
                }
                plan.problems.push(Problem::NoCompatibleVersion {
                    project: proj.title,
                    required_by: by(),
                });
                continue;
            };
            queue.push_back(Planned {
                kind,
                project: proj,
                version,
                file,
                dependency: true,
            });
        }
        plan.items.push(p);
    }
    // Declared incompatibilities with what is installed or planned.
    let planned: HashSet<&str> = plan.items.iter().map(|p| p.project.id.as_str()).collect();
    for p in &plan.items {
        for dep in &p.version.dependencies {
            if dep.dependency_type == DependencyType::Incompatible
                && let Some(pid) = &dep.project_id
                && (installed.contains(pid) || planned.contains(pid.as_str()))
            {
                let name = plan
                    .items
                    .iter()
                    .find(|q| &q.project.id == pid)
                    .map(|q| q.project.title.clone())
                    .unwrap_or_else(|| pid.clone());
                plan.problems.push(Problem::Incompatible {
                    project: name,
                    declared_by: p.project.title.clone(),
                });
            }
        }
    }
    Ok(())
}

static STAGE_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Files downloaded under a hidden name, waiting to be renamed into place; dropped unrenamed, they are removed.
#[derive(Debug)]
pub(super) struct Staged(pub(super) Vec<(PathBuf, PathBuf)>);

impl Drop for Staged {
    fn drop(&mut self) {
        for (staged, _) in &self.0 {
            let _ = fs::remove_file(staged);
        }
    }
}

/// How old another process's staged file must be before a later stage in the same folder deletes it: a hard kill or
/// a power cut between the download and the rename skipped [`Staged`]'s drop.
const ORPHAN_AGE: std::time::Duration = std::time::Duration::from_secs(3600);

/// Deletes the staged files a crashed run left in `dir` (`.pgl-staging.<pid>.<n>.<name>` of another process, older
/// than [`ORPHAN_AGE`]): hidden from the launcher's scan, they would otherwise stay in the mods folder for good (a
/// `.jar` the game's loader may even read where a dot does not hide a file). Returns how many went.
pub(super) fn remove_orphan_stages(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let own = std::process::id();
    let mut removed = 0;
    for e in entries.flatten() {
        let name = e.file_name();
        let Some(rest) = name.to_str().and_then(|n| n.strip_prefix(".pgl-staging.")) else {
            continue;
        };
        let mut parts = rest.splitn(3, '.');
        let (Some(pid), Some(n), Some(_)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let (Ok(pid), Ok(_)) = (pid.parse::<u32>(), n.parse::<u64>()) else {
            continue;
        };
        let old = e
            .metadata()
            .ok()
            .filter(|m| m.is_file())
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age >= ORPHAN_AGE);
        if pid != own && old && fs::remove_file(e.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Downloads `p`'s file (verified) to a staging name in its folder; returns the staged path.
pub(super) async fn stage(api: &Modrinth, target: &Target, p: &Planned) -> Result<PathBuf> {
    let name = safe_segment(&p.file.filename)?;
    let dir = target.folder(p.kind);
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(io_err(&dir))?;
    remove_orphan_stages(&dir);
    let staged = dir.join(format!(
        ".pgl-staging.{}.{}.{name}",
        std::process::id(),
        STAGE_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    api.dl
        .fetch(&Download {
            url: p.file.url.clone(),
            dest: staged.clone(),
            hash: Hash::Sha512(p.file.hashes.sha512.to_ascii_lowercase()),
            size: Some(p.file.size),
            executable: false,
        })
        .await?;
    Ok(staged)
}

pub(super) fn exists(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

/// What an install, an update or a fix did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    /// The items written (new, replaced, or recorded as they were).
    pub items: Vec<Item>,
    /// Mods that went in at another version than asked (or than they had): the solver stepped them back.
    pub steps: Vec<solve::Step>,
    /// Updates that were not made: the newer version does not work with the rest.
    pub kept: Vec<solve::Step>,
    /// Titles (or file names) of the mods a fix disabled.
    pub disabled: Vec<String>,
}

/// Stages `items` (each with the entry it replaces) through the guard; `on_progress(done, total)` after each.
async fn stage_all(
    api: &Modrinth,
    target: &Target,
    items: Vec<(Planned, Option<Entry>)>,
    guard: &mut Staged,
    on_progress: &dyn Fn(usize, usize),
) -> Result<Vec<(Planned, PathBuf, Option<Entry>)>> {
    let total = items.len();
    on_progress(0, total);
    let mut out = Vec::new();
    for (i, (p, replaces)) in items.into_iter().enumerate() {
        let s = stage(api, target, &p).await?;
        guard.0.push((s.clone(), s.clone()));
        out.push((p, s, replaces));
        on_progress(i + 1, total);
    }
    Ok(out)
}

/// Solves the mods among `staged` (the others pass as they are) and writes the result.
async fn solve_and_commit(
    api: &Modrinth,
    target: &Target,
    scan: &Scan,
    recorded: Vec<Item>,
    staged: Vec<(Planned, PathBuf, Option<Entry>)>,
    mut guard: Staged,
) -> Result<Applied> {
    let (mods, others): (Vec<_>, Vec<_>) = staged
        .into_iter()
        .partition(|(p, _, _)| p.kind == Kind::Mod);
    let solution = solve::run(api, target, scan, solve::Mode::Change, mods).await?;
    let applied = commit(target, scan, recorded, solution, others)?;
    guard.0.clear();
    Ok(applied)
}

/// Writes a solution: each new file into place (the replaced one moved to `<instance>/.pgl-previous/<kind>/`, the
/// item's earlier previous file removed), the disables, and the record once. Names are checked before anything
/// moves.
pub(super) fn commit(
    target: &Target,
    scan: &Scan,
    recorded: Vec<Item>,
    solution: solve::Solution,
    others: Vec<(Planned, PathBuf, Option<Entry>)>,
) -> Result<Applied> {
    let solve::Solution {
        changes,
        disables,
        steps,
        kept,
        rejected: _rejected,
    } = solution;
    let all: Vec<(Planned, PathBuf, Option<Entry>)> = changes
        .into_iter()
        .map(|c| (c.planned, c.staged, c.replaces))
        .chain(others)
        .collect();
    let mut moves = Vec::new();
    for (p, staged, replaces) in &all {
        let name = safe_segment(&p.file.filename)?;
        let enabled = replaces.as_ref().is_none_or(|e| e.enabled);
        let dir = target.folder(p.kind);
        let dest = dir.join(disk_name(name, enabled));
        for taken in [name.to_string(), format!("{name}{DISABLED}")] {
            let replaced = replaces.as_ref().is_some_and(|o| o.disk_name() == taken);
            if !replaced && exists(&dir.join(&taken)) {
                return Err(Error::Config(format!(
                    "{} is already there and is a different file: remove or rename it first",
                    dir.join(&taken).display()
                )));
            }
        }
        moves.push((p, staged, replaces, dest, enabled));
    }
    // Every rename is journaled and undone on a failure (the last first), and the item's earlier previous file
    // goes only once the record is written: the folder and the record never part.
    let mut journal: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut drop_later: Vec<PathBuf> = Vec::new();
    let written = write_moves(
        target,
        scan,
        recorded,
        moves,
        &disables,
        &mut journal,
        &mut drop_later,
    );
    match written {
        Ok((items, disabled)) => {
            for p in drop_later {
                let _ = fs::remove_file(p);
            }
            // A resource pack or shader pack whose new version has another file name stays on, in its place.
            for (p, _, replaces) in &all {
                if let Some(old) = replaces
                    && p.kind != Kind::Mod
                    && old.file_name != p.file.filename
                {
                    carry_choice(target, &old.file_name, &p.file.filename);
                }
            }
            Ok(Applied {
                items,
                steps,
                kept,
                disabled,
            })
        }
        Err(e) => {
            for (from, to) in journal.iter().rev() {
                if let Err(back) = fs::rename(to, from) {
                    eprintln!(
                        "modrinth: could not move {} back to {}: {back}",
                        to.display(),
                        from.display()
                    );
                }
            }
            Err(e)
        }
    }
}

type Move<'a> = (&'a Planned, &'a PathBuf, &'a Option<Entry>, PathBuf, bool);

/// [`commit`]'s renames and the record; each rename done is pushed to `journal` (from, to).
fn write_moves(
    target: &Target,
    scan: &Scan,
    recorded: Vec<Item>,
    moves: Vec<Move<'_>>,
    disables: &[Entry],
    journal: &mut Vec<(PathBuf, PathBuf)>,
    drop_later: &mut Vec<PathBuf>,
) -> Result<(Vec<Item>, Vec<String>)> {
    let mut mv = |from: PathBuf, to: PathBuf| -> Result<()> {
        fs::rename(&from, &to).map_err(io_err(&to))?;
        journal.push((from, to));
        Ok(())
    };
    let mut record = scan.record();
    let mut items = Vec::new();
    for (p, staged, replaces, dest, enabled) in moves {
        let mut previous = None;
        if let Some(old) = replaces {
            let prev_dir = target.dir.join(PREVIOUS_DIR).join(p.kind.folder());
            fs::create_dir_all(&prev_dir).map_err(io_err(&prev_dir))?;
            // Only the last one is kept: the item's earlier previous file goes (after the record is written).
            if let Some(earlier) = old.item.as_ref().and_then(|i| i.previous.as_ref())
                && earlier.file_name != old.file_name
            {
                drop_later.push(prev_dir.join(&earlier.file_name));
            }
            let from = target.folder(p.kind).join(old.disk_name());
            mv(from, prev_dir.join(&old.file_name))?;
            previous = old.item.clone().map(|mut i| {
                i.previous = None;
                i.enabled = true;
                Box::new(i)
            });
        }
        mv(staged.clone(), dest)?;
        let mut item = p.item(enabled);
        item.previous = previous;
        items.push(item);
    }
    let mut disabled = Vec::new();
    for e in disables {
        let dir = target.folder(e.kind);
        mv(
            dir.join(&e.file_name),
            dir.join(disk_name(&e.file_name, false)),
        )?;
        disabled.push(
            e.item
                .as_ref()
                .map_or_else(|| e.file_name.clone(), |i| i.title.clone()),
        );
        for i in &mut record.items {
            if i.kind == e.kind && i.file_name == e.file_name {
                i.enabled = false;
            }
        }
    }
    items.extend(recorded);
    let ids: HashSet<(Kind, &str)> = items
        .iter()
        .map(|i| (i.kind, i.project_id.as_str()))
        .collect();
    record
        .items
        .retain(|i| !ids.contains(&(i.kind, i.project_id.as_str())));
    record.items.extend(items.iter().cloned());
    record.save(target)?;
    Ok((items, disabled))
}

/// Installs a plan's files and records them; `on_progress(done, total)` after each file. A blocked plan, or a
/// file name already taken by a different file (one placed by hand), fails before anything is downloaded.
pub async fn apply_install(
    api: &Modrinth,
    target: &Target,
    plan: &InstallPlan,
    on_progress: impl Fn(usize, usize),
) -> Result<Vec<Item>> {
    Ok(apply_install_solved(api, target, plan, &on_progress)
        .await?
        .items)
}

/// [`apply_install`], with what the solver changed: the mods are checked together with the folder's after the
/// download, and a mod in a conflict stepped back to an older version (`solve`); none that works refuses the
/// install ([`Error::Incompatible`]) and nothing is left behind.
pub async fn apply_install_solved(
    api: &Modrinth,
    target: &Target,
    plan: &InstallPlan,
    on_progress: &dyn Fn(usize, usize),
) -> Result<Applied> {
    if plan.is_blocked() {
        return Err(plan.blocked_error());
    }
    let scan = scan_async(target).await?;
    let mut recorded = Vec::new();
    let mut downloads = Vec::new();
    for p in &plan.items {
        let name = safe_segment(&p.file.filename)?;
        let sha = p.file.hashes.sha512.to_ascii_lowercase();
        // The same file there already (enabled or not): kept, only recorded.
        if let Some(e) = scan
            .entries
            .iter()
            .find(|e| e.kind == p.kind && e.file_name == name && e.sha512 == sha)
        {
            recorded.push(p.item(e.enabled));
            continue;
        }
        let dir = target.folder(p.kind);
        for taken in [dir.join(name), dir.join(format!("{name}{DISABLED}"))] {
            if exists(&taken) {
                return Err(Error::Config(format!(
                    "{} is already there and is a different file: remove or rename it first",
                    taken.display()
                )));
            }
        }
        downloads.push((p.clone(), None));
    }
    let mut guard = Staged(Vec::new());
    let staged = stage_all(api, target, downloads, &mut guard, on_progress).await?;
    solve_and_commit(api, target, &scan, recorded, staged, guard).await
}

/// Newer versions of the installed Modrinth items: Modrinth's lookup by hash (one call per kind), then our own
/// choice ([`pick_version`]: a release before a beta) when Modrinth's answer is not a release. Only a version
/// published after the installed one is offered. Local files are not checked.
pub async fn check_updates(api: &Modrinth, target: &Target) -> Result<Vec<Update>> {
    let scan = scan_async(target).await?;
    let mut out = Vec::new();
    for kind in Kind::ALL {
        if target.loader_for(kind).is_err() {
            continue;
        }
        let items: Vec<&Item> = scan
            .entries
            .iter()
            .filter_map(|e| e.item.as_ref())
            .filter(|i| i.kind == kind)
            .collect();
        let hashes: Vec<String> = items.iter().map(|i| i.sha512.clone()).collect();
        let latest = api.latest_for_hashes(&hashes, kind, target).await?;
        for item in items {
            let Some(v) = latest.get(&item.sha512) else {
                continue;
            };
            if v.id == item.version_id {
                continue;
            }
            let cand = if v.version_type == super::VersionType::Release && fits(v, kind, target) {
                Some(v.clone())
            } else {
                best(api, &item.project_id, kind, target).await?
            };
            let Some(cand) =
                cand.filter(|c| c.id != item.version_id && c.date_published > item.published)
            else {
                continue;
            };
            let Some(file) = cand.primary_file().cloned() else {
                continue;
            };
            out.push(Update {
                item: item.clone(),
                version: cand,
                file,
            });
        }
    }
    Ok(out)
}

/// Applies updates: each new file replaces the old one (keeping it disabled if it was; the old file kept as the
/// item's previous), and required dependencies the new versions bring are installed. The mods are solved with the
/// folder's (`solve`): an update that does not work with the rest goes back to an older version, or to the
/// installed one (then it is in [`Applied::kept`]). Blocking problems fail before anything is downloaded.
/// Returns the new items (updated ones and added dependencies).
pub async fn apply_update(
    api: &Modrinth,
    target: &Target,
    updates: &[Update],
) -> Result<Vec<Item>> {
    Ok(apply_update_solved(api, target, updates).await?.items)
}

/// [`apply_update`] with what the solver changed.
pub async fn apply_update_solved(
    api: &Modrinth,
    target: &Target,
    updates: &[Update],
) -> Result<Applied> {
    let (scan, staged, guard) = prepare_update(api, target, updates).await?;
    solve_and_commit(api, target, &scan, Vec::new(), staged, guard).await
}

/// What „Aktualizuj” would do, without doing it: the updates' files are downloaded (verified) and solved with the
/// folder's mods as an update would be, then removed again. [`Applied::items`] are the versions that would go in,
/// [`Applied::kept`] the updates held back (with the mod they do not work with), [`Applied::steps`] the ones that
/// would go in at an older version than offered.
pub async fn preview_updates(
    api: &Modrinth,
    target: &Target,
    updates: &[Update],
) -> Result<Applied> {
    let (scan, staged, _guard) = prepare_update(api, target, updates).await?;
    let (mods, others): (Vec<_>, Vec<_>) = staged
        .into_iter()
        .partition(|(p, _, _)| p.kind == Kind::Mod);
    let solution = solve::run(api, target, &scan, solve::Mode::Change, mods).await?;
    let mut items: Vec<Item> = solution
        .changes
        .iter()
        .map(|c| c.planned.item(true))
        .collect();
    items.extend(others.iter().map(|(p, _, _)| p.item(true)));
    for c in &solution.changes {
        let _ = fs::remove_file(&c.staged);
    }
    Ok(Applied {
        items,
        steps: solution.steps.clone(),
        kept: solution.kept.clone(),
        disabled: Vec::new(),
    })
}

/// The update's plan (dependencies the new versions bring included), its names checked, its files staged.
#[allow(clippy::type_complexity)]
async fn prepare_update(
    api: &Modrinth,
    target: &Target,
    updates: &[Update],
) -> Result<(Scan, Vec<(Planned, PathBuf, Option<Entry>)>, Staged)> {
    let scan = scan_async(target).await?;
    let installed: HashSet<String> = scan
        .entries
        .iter()
        .filter_map(|e| e.item.as_ref().map(|i| i.project_id.clone()))
        .collect();
    let mut roots = Vec::new();
    for u in updates {
        let Some(old) = scan.entries.iter().find(|e| {
            e.item
                .as_ref()
                .is_some_and(|i| i.project_id == u.item.project_id)
        }) else {
            return Err(Error::Config(format!(
                "{} is no longer installed",
                u.item.title
            )));
        };
        roots.push((
            old.clone(),
            Planned {
                kind: u.item.kind,
                project: Project {
                    id: u.item.project_id.clone(),
                    slug: u.item.slug.clone(),
                    title: u.item.title.clone(),
                    description: String::new(),
                    icon_url: u.item.icon_url.clone(),
                    project_type: u.item.kind.project_type().into(),
                    downloads: 0,
                    loaders: Vec::new(),
                    ..Project::default()
                },
                version: u.version.clone(),
                file: u.file.clone(),
                dependency: u.item.dependency,
            },
        ));
    }
    let mut plan = InstallPlan::default();
    resolve(
        api,
        target,
        &installed,
        roots.iter().map(|(_, p)| p.clone()).collect(),
        &mut plan,
        &Pins::new(),
    )
    .await?;
    if plan.is_blocked() {
        return Err(plan.blocked_error());
    }
    let items: Vec<(Planned, Option<Entry>)> = (plan.items.into_iter())
        .map(|p| {
            let old = (roots.iter())
                .find(|(_, r)| r.project.id == p.project.id)
                .map(|(e, _)| e.clone());
            (p, old)
        })
        .collect();
    // Names the new files take must be free, or be the old file they replace (checked again at the commit).
    for (p, old) in &items {
        let name = safe_segment(&p.file.filename)?;
        let dir = target.folder(p.kind);
        for taken in [name.to_string(), format!("{name}{DISABLED}")] {
            let replaced = old.as_ref().is_some_and(|o| o.disk_name() == taken);
            if !replaced && exists(&dir.join(&taken)) {
                return Err(Error::Config(format!(
                    "{} is already there and is a different file: remove or rename it first",
                    dir.join(&taken).display()
                )));
            }
        }
    }
    let mut guard = Staged(Vec::new());
    let staged = stage_all(api, target, items, &mut guard, &|_, _| {}).await?;
    Ok((scan, staged, guard))
}

/// The one entry `key` names (project id, slug or file name).
fn one<'a>(scan: &'a Scan, key: &str) -> Result<&'a Entry> {
    match scan.find(key).as_slice() {
        [e] => Ok(e),
        [] => Err(Error::Config(format!("nothing installed matches {key:?}"))),
        many => Err(Error::Config(format!(
            "{key:?} matches several files: {}",
            many.iter()
                .map(|e| e.disk_name())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

/// Plans removing the entry `key` names: who still needs it, and which dependencies nothing else would need
/// (also those only the other orphans needed).
pub fn plan_remove(target: &Target, key: &str) -> Result<RemovePlan> {
    let scan = super::content::scan(target)?;
    let entry = one(&scan, key)?.clone();
    let items: Vec<&Item> = scan
        .entries
        .iter()
        .filter_map(|e| e.item.as_ref())
        .collect();
    let mut gone: HashSet<String> = HashSet::new();
    let mut needed_by = Vec::new();
    if let Some(i) = &entry.item {
        gone.insert(i.project_id.clone());
        needed_by = items
            .iter()
            .filter(|o| o.project_id != i.project_id && o.requires.contains(&i.project_id))
            .map(|o| o.title.clone())
            .collect();
    }
    let mut orphans: Vec<Item> = Vec::new();
    loop {
        let next: Vec<&Item> = items
            .iter()
            .copied()
            .filter(|d| d.dependency && !gone.contains(&d.project_id))
            .filter(|d| {
                // Was needed by something that goes, and is needed by nothing that stays.
                items
                    .iter()
                    .any(|o| gone.contains(&o.project_id) && o.requires.contains(&d.project_id))
                    && !items.iter().any(|o| {
                        !gone.contains(&o.project_id) && o.requires.contains(&d.project_id)
                    })
            })
            .collect();
        if next.is_empty() {
            break;
        }
        for d in next {
            gone.insert(d.project_id.clone());
            orphans.push(d.clone());
        }
    }
    Ok(RemovePlan {
        entry,
        needed_by,
        orphans,
    })
}

/// The game's own choice of a pack file follows its rename by an update (`packopts::renamed`; best effort: a
/// settings file the launcher cannot read is left alone and said in the log).
fn carry_choice(target: &Target, old: &str, new: &str) {
    let era = crate::packopts::era(&target.minecraft);
    let loaders = [
        crate::packopts::ShaderLoader::Iris,
        crate::packopts::ShaderLoader::Oculus,
        crate::packopts::ShaderLoader::OptiFine,
    ];
    if let Err(e) = crate::packopts::renamed(&target.game_dir, era, &loaders, old, new) {
        eprintln!("modrinth: {old} → {new} in the game's settings: {e}");
    }
}

/// A removed resource pack leaves the game's list, a removed shader pack in use switches shaders off (best effort).
fn forget_choice(target: &Target, kind: Kind, file: &str) {
    use crate::packopts::{self as po, ShaderLoader as L};
    let r = match kind {
        Kind::Mod => Ok(()),
        Kind::ResourcePack => match po::era(&target.minecraft) {
            po::Era::TexturePacks => Ok(()),
            era => po::switched(&target.game_dir, era, None).and_then(|st| {
                if st.resource_packs.iter().any(|f| f == file) {
                    po::set_resource_pack(&target.game_dir, era, file, false)
                } else {
                    Ok(())
                }
            }),
        },
        Kind::Shader => [L::Iris, L::Oculus, L::OptiFine]
            .into_iter()
            .try_for_each(|l| {
                let st = po::switched(&target.game_dir, po::Era::TexturePacks, Some(l))?;
                match st.shader.as_deref() == Some(file) {
                    true => po::set_shader(&target.game_dir, l, None),
                    false => Ok(()),
                }
            }),
    };
    if let Err(e) = r {
        eprintln!("modrinth: {file} out of the game's settings: {e}");
    }
}

/// Removes the planned entry (a local file too: the player asked for it by name) and, when `with_orphans`,
/// the orphaned dependencies; writes the record. Files that changed since the plan are left alone.
pub fn apply_remove(target: &Target, plan: &RemovePlan, with_orphans: bool) -> Result<Vec<String>> {
    let scan = super::content::scan(target)?;
    let mut doomed: Vec<&Entry> = Vec::new();
    let same = |e: &&Entry, kind: Kind, name: &str, sha: &str| {
        e.kind == kind && e.file_name == name && e.sha512 == sha
    };
    let p = &plan.entry;
    doomed.extend(
        scan.entries
            .iter()
            .filter(|e| same(e, p.kind, &p.file_name, &p.sha512)),
    );
    if doomed.is_empty() {
        return Err(Error::Config(format!(
            "{} changed or is gone since the plan",
            p.file_name
        )));
    }
    if with_orphans {
        for o in &plan.orphans {
            doomed.extend(
                scan.entries
                    .iter()
                    .filter(|e| e.item.is_some() && same(e, o.kind, &o.file_name, &o.sha512)),
            );
        }
    }
    let mut removed = Vec::new();
    for e in &doomed {
        let path = target.folder(e.kind).join(e.disk_name());
        fs::remove_file(&path).map_err(io_err(&path))?;
        removed.push(e.disk_name());
        forget_choice(target, e.kind, &e.file_name);
    }
    let mut record = scan.record();
    record.items.retain(|i| {
        !doomed.iter().any(|d| {
            d.item
                .as_ref()
                .is_some_and(|x| x.kind == i.kind && x.project_id == i.project_id)
        })
    });
    record.save(target)?;
    Ok(removed)
}

/// „Przywróć poprzednią”: the entry `key` names goes back to the file its last update (or step back) replaced,
/// kept in `<instance>/.pgl-previous/`; the current file is kept there in turn (so it can be undone the same way).
/// The kept file must still be the one recorded (sha512). Returns the item as it is now.
pub fn restore_previous(target: &Target, key: &str) -> Result<Item> {
    let scan = super::content::scan(target)?;
    let entry = one(&scan, key)?.clone();
    let Some(current) = entry.item.clone() else {
        return Err(Error::Config(format!(
            "{}: a local file has no previous version",
            entry.file_name
        )));
    };
    let Some(prev) = current.previous.clone() else {
        return Err(Error::Config(format!(
            "{}: no previous version is kept",
            current.title
        )));
    };
    let prev_dir = target.dir.join(PREVIOUS_DIR).join(entry.kind.folder());
    let kept = prev_dir.join(&prev.file_name);
    if !kept.is_file() || super::content::sha512_file(&kept)? != prev.sha512 {
        return Err(Error::Config(format!(
            "{}: the kept previous file is gone or changed",
            current.title
        )));
    }
    let dir = target.folder(entry.kind);
    let dest = dir.join(disk_name(&prev.file_name, entry.enabled));
    let now = dir.join(entry.disk_name());
    if dest != now && exists(&dest) {
        return Err(Error::Config(format!(
            "{} is already there: remove one of the two first",
            dest.display()
        )));
    }
    let park = prev_dir.join(&current.file_name);
    // Both versions under one name: the kept one steps aside first.
    let kept = if park == kept {
        let aside = prev_dir.join(format!(".swap.{}", prev.file_name));
        fs::rename(&kept, &aside).map_err(io_err(&aside))?;
        aside
    } else {
        kept
    };
    fs::rename(&now, &park).map_err(io_err(&park))?;
    fs::rename(&kept, &dest).map_err(io_err(&dest))?;
    let mut back = *prev;
    back.enabled = entry.enabled;
    back.previous = Some(Box::new(Item {
        previous: None,
        enabled: true,
        ..current.clone()
    }));
    let mut record = scan.record();
    record
        .items
        .retain(|i| !(i.kind == back.kind && i.project_id == back.project_id));
    record.items.push(back.clone());
    record.save(target)?;
    if back.kind != Kind::Mod && back.file_name != current.file_name {
        carry_choice(target, &current.file_name, &back.file_name);
    }
    Ok(back)
}

/// Enables or disables the entry `key` names by renaming it to or from `<name>.disabled`. Returns the entry as
/// it is now.
pub fn set_enabled(target: &Target, key: &str, on: bool) -> Result<Entry> {
    let scan = super::content::scan(target)?;
    let mut entry = one(&scan, key)?.clone();
    if entry.enabled == on {
        return Ok(entry);
    }
    let dir = target.folder(entry.kind);
    let from = dir.join(entry.disk_name());
    let to = dir.join(disk_name(&entry.file_name, on));
    if exists(&to) {
        return Err(Error::Config(format!(
            "{} is already there: remove one of the two first",
            to.display()
        )));
    }
    fs::rename(&from, &to).map_err(io_err(&to))?;
    entry.enabled = on;
    if let Some(i) = &mut entry.item {
        i.enabled = on;
    }
    let mut record: Record = scan.record();
    for i in &mut record.items {
        if entry
            .item
            .as_ref()
            .is_some_and(|x| x.kind == i.kind && x.project_id == i.project_id)
        {
            i.enabled = on;
        }
    }
    if let Err(e) = record.save(target) {
        let _ = fs::rename(&to, &from);
        return Err(e);
    }
    Ok(entry)
}

/// Fills what a record written before [`Item::icon_url`] and [`Item::game_versions`] lacks, from Modrinth (one call
/// for the versions, one for the projects), and writes it once. Returns how many items got their game versions;
/// nothing is written when none did. Only the new fields change: files and `enabled` are left alone.
pub async fn fill_record(api: &Modrinth, target: &Target) -> Result<usize> {
    let mut record = Record::load(target)?;
    let lacking = |i: &Item| i.game_versions.is_empty();
    let want: Vec<String> = (record.items.iter())
        .filter(|i| lacking(i))
        .map(|i| i.version_id.clone())
        .collect();
    if want.is_empty() {
        return Ok(0);
    }
    let mut projects: Vec<String> = (record.items.iter())
        .filter(|i| lacking(i))
        .map(|i| i.project_id.clone())
        .collect();
    projects.sort();
    projects.dedup();
    let versions = api.versions(&want).await?;
    let projects = api.projects(&projects).await?;
    let mut filled = 0;
    for item in record.items.iter_mut().filter(|i| lacking(i)) {
        if let Some(v) = versions.iter().find(|v| v.id == item.version_id) {
            item.game_versions = v.game_versions.clone();
            item.loaders = v.loaders.clone();
            filled += 1;
        }
        if let Some(p) = projects.iter().find(|p| p.id == item.project_id) {
            item.icon_url = p.icon_url.clone();
        }
    }
    if filled > 0 {
        record.save(target)?;
    }
    Ok(filled)
}
