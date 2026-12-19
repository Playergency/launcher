//! The compatibility solver: the mods an install, an update or a fix would leave in the game folder are checked
//! with [`crate::modcheck`] after their files are downloaded (hash-verified, under staging names), and a mod in a
//! conflict is stepped back to its older versions until the set loads (Sodium 0.9.3,
//! the newest release, breaks Iris 1.11.7, the newest release; Modrinth's dependency data does not say so).
//!
//! - Only the release channel of a project is stepped through (its betas when it has no release for this game,
//!   its alphas when it has neither), newest first, [`MAX_TRIES`] versions per mod and conflict.
//! - The mod that declares the rule (`breaks`, a dependency's version) is stepped back first, then the other.
//!   A version some planned item pins in its Modrinth dependencies (Iris pins Sodium 0.9.2) is tried first.
//! - A step can bring a new conflict (Sodium 0.9.2 is broken by More Culling 1.9.2): it is solved the same way,
//!   at most [`MAX_ROUNDS`] in all. What cannot be solved is refused ([`Error::Incompatible`]) – except in a fix
//!   the player chose ([`Mode::Fix`]), where a mod in a conflict the fix itself brought is disabled instead (the
//!   fix's label says so).
//! - A missing dependency is no step's work: Modrinth's required dependencies bring them at install, and the
//!   pre-flight before Play offers to install one.

use std::collections::HashSet;
use std::path::PathBuf;

use super::{
    Kind, Modrinth, Project, Target, Version, VersionType,
    content::{Entry, Scan},
    ops::{Applied, Planned, Staged, commit, scan_async, stage},
    pick::fits,
};
use crate::{
    error::{Error, Result},
    modcheck::{self, Finding, JarMod, ModMeta},
};

/// Older versions tried for one mod in one conflict.
pub const MAX_TRIES: usize = 4;
/// Conflicts solved in one run (each may need a few downloads).
pub const MAX_ROUNDS: usize = 8;
/// What one run may download while trying older versions: in bytes (by the versions' published sizes) and in
/// time since the run began. Past either the run is refused ([`Error::SolverBudget`]): on a slow line or with
/// many big mods the player is told to change fewer at once instead of waiting.
pub const MAX_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_TIME: std::time::Duration = std::time::Duration::from_secs(180);

/// What a run is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Installing or updating: only conflicts that involve what changes count (an old conflict of the folder is
    /// the pre-flight's), and an unsolvable one refuses the change.
    Change,
    /// A fix of the folder's own conflicts, before Play: every conflict counts.
    Fix,
}

/// One mod that ends at another version than it was asked for, or than it had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub project: String,
    pub title: String,
    /// The installed version, or the one the plan asked for.
    pub from: String,
    pub to: String,
    pub version_id: String,
    /// The mod it did not work with.
    pub because: String,
    /// The installed file it replaces (`None` for a mod the plan brings).
    pub replaces: Option<String>,
}

/// A file going in: the version, its staged download, and the installed entry it replaces.
#[derive(Debug)]
pub struct Change {
    pub planned: Planned,
    pub staged: PathBuf,
    pub replaces: Option<Entry>,
}

/// What a run decided.
#[derive(Debug)]
pub struct Solution {
    pub changes: Vec<Change>,
    /// Installed mods to disable ([`Mode::Fix`] only).
    pub disables: Vec<Entry>,
    pub steps: Vec<Step>,
    /// Updates that went back to the installed version: nothing to change for them.
    pub kept: Vec<Step>,
    /// The staged files of rejected versions (removed when this is dropped).
    pub(super) rejected: Staged,
}

#[derive(Debug, Clone)]
struct Slot {
    project: String,
    slug: String,
    title: String,
    dependency: bool,
    /// The installed entry it replaces (or keeps while `planned` is `None`).
    installed: Option<Entry>,
    /// The version going in, downloaded; `None`: the installed file stays.
    planned: Option<(Planned, PathBuf)>,
    /// What the plan asked for (for the step's "from").
    asked: Option<String>,
    file: String,
    meta: Option<ModMeta>,
    version_id: String,
    version_number: String,
    published: String,
    older: Option<Vec<Version>>,
}

/// The key a conflict is known by across steps (versions change, the rule's parties do not).
fn key(f: &Finding) -> (u8, String, String) {
    match f {
        Finding::Breaks { by, other, .. } => (0, by.id.clone(), other.id.clone()),
        Finding::Game { by, part, .. } => (1, by.id.clone(), format!("{part:?}")),
        Finding::Needs { by, id, .. } => (2, by.id.clone(), id.clone()),
    }
}

struct Run<'a> {
    api: &'a Modrinth,
    target: &'a Target,
    mode: Mode,
    /// The enabled mods on disk (entry, mod), before any change.
    disk: Vec<(Entry, JarMod)>,
    slots: Vec<Slot>,
    disabled: Vec<Entry>,
    /// Staged downloads not (yet) part of the answer: removed when the run ends without one.
    rejected: Staged,
    /// Bytes downloaded so far, and when the run began ([`MAX_BYTES`], [`MAX_TIME`]).
    fetched: u64,
    began: std::time::Instant,
    max_bytes: u64,
    max_time: std::time::Duration,
}

impl Run<'_> {
    fn set(&self) -> Vec<JarMod> {
        let taken: HashSet<&str> = (self.slots.iter())
            .filter_map(|s| s.installed.as_ref().map(|e| e.file_name.as_str()))
            .chain(self.disabled.iter().map(|e| e.file_name.as_str()))
            .collect();
        let mut out: Vec<JarMod> = (self.disk.iter())
            .filter(|(e, _)| !taken.contains(e.file_name.as_str()))
            .map(|(_, j)| j.clone())
            .collect();
        out.extend(self.slots.iter().filter_map(|s| {
            Some(JarMod {
                file: s.file.clone(),
                meta: s.meta.clone()?,
            })
        }));
        out
    }

    fn check(&self) -> Vec<Finding> {
        modcheck::check(&self.set(), &self.target.env())
    }

    fn relevant(&self, f: &Finding) -> bool {
        if self.mode == Mode::Fix {
            return true;
        }
        let changed: HashSet<&str> = (self.slots.iter())
            .filter(|s| s.planned.is_some())
            .map(|s| s.file.as_str())
            .collect();
        [
            f.by().file.as_deref(),
            f.other().and_then(|o| o.file.as_deref()),
        ]
        .into_iter()
        .flatten()
        .any(|file| changed.contains(file))
    }

    /// The slot of the mod in `file`, made from the disk when it is not one yet; `None` when it cannot be stepped
    /// (a local jar Modrinth does not know, the launcher's pad mod, the game's own ids).
    async fn slot_of(&mut self, file: Option<&str>) -> Result<Option<usize>> {
        let Some(file) = file else { return Ok(None) };
        if let Some(i) = self.slots.iter().position(|s| s.file == file) {
            return Ok(Some(i));
        }
        let Some((entry, jm)) = self.disk.iter().find(|(e, _)| e.file_name == file).cloned() else {
            return Ok(None);
        };
        let (project, slug, title, vid, vnum, published, dependency) = match &entry.item {
            Some(i) => (
                i.project_id.clone(),
                i.slug.clone(),
                i.title.clone(),
                i.version_id.clone(),
                i.version_number.clone(),
                i.published.clone(),
                i.dependency,
            ),
            None => match self.api.version_from_hash(&entry.sha512).await {
                Ok(Some(v)) => (
                    v.project_id.clone(),
                    v.project_id.clone(),
                    jm.meta.name.clone(),
                    v.id.clone(),
                    v.version_number.clone(),
                    v.date_published.clone(),
                    false,
                ),
                _ => return Ok(None),
            },
        };
        self.slots.push(Slot {
            project,
            slug,
            title,
            dependency,
            installed: Some(entry),
            planned: None,
            asked: None,
            file: jm.file.clone(),
            meta: Some(jm.meta),
            version_id: vid,
            version_number: vnum,
            published,
            older: None,
        });
        Ok(Some(self.slots.len() - 1))
    }

    /// The next older version of slot `i` in its channel (fetched once), a pinned one first.
    async fn next_older(&mut self, i: usize) -> Result<Option<Version>> {
        if self.slots[i].older.is_none() {
            let s = &self.slots[i];
            let all = self
                .api
                .project_versions(&s.project, Kind::Mod, self.target)
                .await?
                .unwrap_or_default();
            let fitting: Vec<Version> = all
                .into_iter()
                .filter(|v| fits(v, Kind::Mod, self.target))
                .collect();
            let rank = |t: VersionType| match t {
                VersionType::Release => 0,
                VersionType::Beta => 1,
                VersionType::Alpha => 2,
            };
            let channel = fitting.iter().map(|v| rank(v.version_type)).min();
            let mut older: Vec<Version> = fitting
                .into_iter()
                .filter(|v| Some(rank(v.version_type)) == channel)
                .filter(|v| v.id != s.version_id && v.date_published < s.published)
                .collect();
            older.sort_by(|a, b| b.date_published.cmp(&a.date_published));
            let pins: HashSet<String> = (self.slots.iter())
                .filter_map(|o| o.planned.as_ref())
                .flat_map(|(p, _)| p.version.dependencies.iter())
                .filter(|d| d.project_id.as_deref() == Some(&self.slots[i].project))
                .filter_map(|d| d.version_id.clone())
                .collect();
            older.sort_by_key(|v| !pins.contains(&v.id));
            self.slots[i].older = Some(older);
        }
        let older = self.slots[i]
            .older
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default();
        let mut it = older.into_iter();
        let next = it.next();
        self.slots[i].older = Some(it.collect());
        Ok(next)
    }

    /// Puts version `v` into slot `i`: the installed file when it is that version, else its download.
    async fn put(&mut self, i: usize, v: Version) -> Result<()> {
        let installed_same = (self.slots[i].installed.as_ref())
            .and_then(|e| e.item.as_ref())
            .is_some_and(|it| it.version_id == v.id);
        if installed_same {
            let entry = self.slots[i].installed.clone();
            let Some(entry) = entry else { return Ok(()) };
            let path = self.target.folder(Kind::Mod).join(entry.disk_name());
            let s = &mut self.slots[i];
            s.planned = None;
            s.file = entry.file_name.clone();
            s.meta = read_meta(self.target, &path);
            s.version_id = v.id.clone();
            s.version_number = v.version_number.clone();
            s.published = v.date_published.clone();
            return Ok(());
        }
        let Some(file) = v.primary_file().cloned() else {
            return Ok(());
        };
        let s = &self.slots[i];
        let planned = Planned {
            kind: Kind::Mod,
            project: Project {
                id: s.project.clone(),
                slug: s.slug.clone(),
                title: s.title.clone(),
                description: String::new(),
                icon_url: None,
                project_type: "mod".into(),
                downloads: 0,
                loaders: Vec::new(),
                ..Project::default()
            },
            version: v.clone(),
            file: file.clone(),
            dependency: s.dependency,
        };
        if self.fetched.saturating_add(file.size) > self.max_bytes
            || self.began.elapsed() > self.max_time
        {
            return Err(Error::SolverBudget {
                mib: self.fetched / (1024 * 1024),
                secs: self.began.elapsed().as_secs(),
            });
        }
        self.fetched = self.fetched.saturating_add(file.size);
        let staged = stage(self.api, self.target, &planned).await?;
        self.rejected.0.push((staged.clone(), staged.clone()));
        let meta = read_meta(self.target, &staged);
        let s = &mut self.slots[i];
        s.planned = Some((planned, staged));
        s.file = file.filename.clone();
        s.meta = meta;
        s.version_id = v.id.clone();
        s.version_number = v.version_number.clone();
        s.published = v.date_published.clone();
        Ok(())
    }

    async fn solve(mut self) -> Result<Solution> {
        let mut ignored: HashSet<(u8, String, String)> = HashSet::new();
        let mut first: Option<(u8, String, String)> = None;
        let mut because: Vec<(String, String)> = Vec::new();
        for round in 0.. {
            let found = self.check();
            let Some(f) = found
                .iter()
                .find(|f| self.relevant(f) && !ignored.contains(&key(f)))
                .cloned()
            else {
                break;
            };
            let k = key(&f);
            let by_name = || format!("{} {}", f.by().name, f.by().version);
            let other_name = || {
                f.other()
                    .map(|o| format!("{} {}", o.name, o.version))
                    .unwrap_or_else(|| match &f {
                        Finding::Needs { id, .. } => id.clone(),
                        Finding::Game { part, have, .. } => format!("{part:?} {have}"),
                        Finding::Breaks { other, .. } => other.name.clone(),
                    })
            };
            if round >= MAX_ROUNDS {
                return Err(Error::Incompatible {
                    by: by_name(),
                    other: other_name(),
                });
            }
            first.get_or_insert_with(|| k.clone());
            if matches!(f, Finding::Needs { have: None, .. }) {
                ignored.insert(k);
                continue;
            }
            let mut candidates = Vec::new();
            for file in [f.by().file.clone(), f.other().and_then(|o| o.file.clone())] {
                if let Some(i) = self.slot_of(file.as_deref()).await?
                    && !candidates.contains(&i)
                {
                    candidates.push(i);
                }
            }
            let mut solved = false;
            for i in candidates {
                let before = self.slots[i].clone();
                for _ in 0..MAX_TRIES {
                    let Some(v) = self.next_older(i).await? else {
                        break;
                    };
                    self.put(i, v).await?;
                    if !self.check().iter().any(|g| key(g) == k) {
                        solved = true;
                        break;
                    }
                }
                if solved {
                    let other = if f.by().file.as_deref() == Some(&before.file) {
                        other_name()
                    } else {
                        by_name()
                    };
                    because.push((self.slots[i].project.clone(), other));
                    break;
                }
                // Its versions are spent for this conflict; the slot goes back to what it was.
                let older = self.slots[i].older.take();
                self.slots[i] = before;
                self.slots[i].older = older;
            }
            if solved {
                continue;
            }
            let disable = (self.mode == Mode::Fix && first.as_ref() != Some(&k))
                .then(|| f.by().file.clone())
                .flatten()
                // The pad jar is the launcher's, never a fix's to disable.
                .filter(|file| !file.starts_with(crate::pad::PREFIX))
                .and_then(|file| {
                    self.disk
                        .iter()
                        .find(|(e, _)| e.file_name == file)
                        .map(|(e, _)| e.clone())
                });
            match disable {
                Some(e) => {
                    self.slots.retain(|s| s.file != e.file_name);
                    self.disabled.push(e);
                }
                None => {
                    return Err(Error::Incompatible {
                        by: by_name(),
                        other: other_name(),
                    });
                }
            }
        }
        let mut changes = Vec::new();
        let mut steps = Vec::new();
        let mut kept = Vec::new();
        let why = |project: &str| {
            because
                .iter()
                .rev()
                .find(|(p, _)| p == project)
                .map(|(_, o)| o.clone())
                .unwrap_or_default()
        };
        let installed_number = |s: &Slot| {
            (s.installed.as_ref())
                .and_then(|e| e.item.as_ref())
                .map(|i| i.version_number.clone())
        };
        for s in self.slots {
            let step = |from: String| Step {
                project: s.project.clone(),
                title: s.title.clone(),
                from,
                to: s.version_number.clone(),
                version_id: s.version_id.clone(),
                because: why(&s.project),
                replaces: s.installed.as_ref().map(|e| e.file_name.clone()),
            };
            match s.planned.clone() {
                Some((planned, staged)) => {
                    let from = s.asked.clone().or_else(|| installed_number(&s));
                    if let Some(from) = from.filter(|f| *f != s.version_number) {
                        steps.push(step(from));
                    }
                    self.rejected.0.retain(|(r, _)| *r != staged);
                    changes.push(Change {
                        planned,
                        staged,
                        replaces: s.installed.clone(),
                    });
                }
                None => {
                    if let Some(asked) = s.asked.clone() {
                        kept.push(step(asked));
                    }
                }
            }
        }
        Ok(Solution {
            changes,
            disables: self.disabled,
            steps,
            kept,
            rejected: Staged(std::mem::take(&mut self.rejected.0)),
        })
    }
}

/// A jar's `fabric.mod.json` as the check reads it, on a Fabric (or Quilt) game only. A NeoForge game is never judged
/// by Fabric's rules: a jar for both loaders (Controlify's universal jar requires Fabric API in its `fabric.mod.json`)
/// would be refused for a dependency NeoForge never asks for. NeoForge's own `neoforge.mods.toml` rules are not read
/// (fail open, as everything this check does not understand); the game itself still says what it refuses.
fn read_meta(target: &Target, jar: &std::path::Path) -> Option<ModMeta> {
    target
        .fabric
        .then(|| modcheck::read_jar(jar).ok().flatten())
        .flatten()
}

/// The enabled mods on disk with their entries (the scan's), read for the check. Jars that are no mod are left
/// out; the launcher's pad mod is read too (Fabric loads it), though no scan entry names it.
fn disk_mods(target: &Target, scan: &Scan) -> Vec<(Entry, JarMod)> {
    let dir = target.folder(Kind::Mod);
    let mut out: Vec<(Entry, JarMod)> = (scan.entries.iter())
        .filter(|e| e.kind == Kind::Mod && e.enabled && modcheck::loads(&e.file_name))
        .filter_map(|e| {
            let meta = modcheck::read_jar(&dir.join(&e.file_name)).ok().flatten()?;
            Some((
                e.clone(),
                JarMod {
                    file: e.file_name.clone(),
                    meta,
                },
            ))
        })
        .collect();
    for jm in modcheck::scan_dir(&dir) {
        if !out.iter().any(|(e, _)| e.file_name == jm.file) {
            out.push((
                Entry {
                    kind: Kind::Mod,
                    file_name: jm.file.clone(),
                    enabled: true,
                    sha512: String::new(),
                    size: 0,
                    item: None,
                },
                jm,
            ));
        }
    }
    out
}

#[cfg(test)]
thread_local! {
    /// A test's smaller budget (bytes, time) for the runs on its thread.
    pub(super) static TEST_BUDGET: std::cell::Cell<Option<(u64, std::time::Duration)>> =
        const { std::cell::Cell::new(None) };
}

fn budget() -> (u64, std::time::Duration) {
    #[cfg(test)]
    if let Some(b) = TEST_BUDGET.with(std::cell::Cell::get) {
        return b;
    }
    (MAX_BYTES, MAX_TIME)
}

/// Solves the folder with `changes` going in (planned mods already downloaded to their staging paths, each with
/// the installed entry it replaces). Non-mod items are no business of this.
pub(super) async fn run(
    api: &Modrinth,
    target: &Target,
    scan: &Scan,
    mode: Mode,
    changes: Vec<(Planned, PathBuf, Option<Entry>)>,
) -> Result<Solution> {
    let mut run = Run {
        api,
        target,
        mode,
        disk: if target.fabric {
            disk_mods(target, scan)
        } else {
            Vec::new()
        },
        slots: Vec::new(),
        disabled: Vec::new(),
        fetched: 0,
        began: std::time::Instant::now(),
        max_bytes: budget().0,
        max_time: budget().1,
        rejected: Staged(Vec::new()),
    };
    for (planned, staged, replaces) in changes {
        run.rejected.0.push((staged.clone(), staged.clone()));
        let meta = read_meta(target, &staged);
        run.slots.push(Slot {
            project: planned.project.id.clone(),
            slug: planned.project.slug.clone(),
            title: planned.project.title.clone(),
            dependency: planned.dependency,
            installed: replaces,
            asked: Some(planned.version.version_number.clone()),
            file: planned.file.filename.clone(),
            meta,
            version_id: planned.version.id.clone(),
            version_number: planned.version.version_number.clone(),
            published: planned.version.date_published.clone(),
            older: None,
            planned: Some((planned, staged)),
        });
    }
    run.solve().await
}

/// A fix of the folder's conflicts the player can choose before Play: mods stepped back (and, when a step brought
/// a conflict no older version solves, mods disabled).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    pub steps: Vec<Step>,
    /// `(file, title)` of the mods it disables.
    pub disables: Vec<(String, String)>,
}

/// The stepping-back fix of the folder's conflicts, worked out with the versions' real files (downloaded,
/// verified, then removed again): `None` when the folder has no conflict, an error when stepping back cannot
/// solve it ([`Error::Incompatible`]: the caller offers disabling instead).
pub async fn propose(api: &Modrinth, target: &Target) -> Result<Option<Fix>> {
    let scan = scan_async(target).await?;
    let solution = run(api, target, &scan, Mode::Fix, Vec::new()).await?;
    // Only the versions are kept: the fix downloads them again when it is chosen.
    for c in &solution.changes {
        let _ = std::fs::remove_file(&c.staged);
    }
    if solution.changes.is_empty() && solution.disables.is_empty() {
        return Ok(None);
    }
    Ok(Some(Fix {
        steps: solution.steps.clone(),
        disables: (solution.disables.iter())
            .map(|e| {
                (
                    e.file_name.clone(),
                    e.item
                        .as_ref()
                        .map_or_else(|| e.file_name.clone(), |i| i.title.clone()),
                )
            })
            .collect(),
    }))
}

/// Applies a [`propose`]d fix: each step's version downloaded again (verified) in place of the file it names, the
/// replaced file kept as the previous one, the disables made, the record written once.
pub async fn apply_fix(api: &Modrinth, target: &Target, fix: &Fix) -> Result<Applied> {
    let scan = scan_async(target).await?;
    let mut guard = Staged(Vec::new());
    let mut changes = Vec::new();
    for step in &fix.steps {
        if (step.replaces.as_deref()).is_some_and(|f| f.starts_with(crate::pad::PREFIX)) {
            return Err(Error::Config(
                "the gamepad mod is the launcher's own".into(),
            ));
        }
        let entry = (scan.entries.iter())
            .find(|e| e.kind == Kind::Mod && Some(&e.file_name) == step.replaces.as_ref())
            .cloned();
        let v = api.version(&step.version_id).await?.ok_or_else(|| {
            Error::Config(format!(
                "{}: version {} is gone",
                step.title, step.version_id
            ))
        })?;
        let file = v.primary_file().cloned().ok_or_else(|| {
            Error::BadData(format!("{}: version {} has no file", step.title, v.id))
        })?;
        let item = entry.as_ref().and_then(|e| e.item.as_ref());
        let planned = Planned {
            kind: Kind::Mod,
            project: Project {
                id: v.project_id.clone(),
                slug: item.map_or_else(|| v.project_id.clone(), |i| i.slug.clone()),
                title: step.title.clone(),
                description: String::new(),
                icon_url: item.and_then(|i| i.icon_url.clone()),
                project_type: "mod".into(),
                downloads: 0,
                loaders: Vec::new(),
                ..Project::default()
            },
            version: v,
            file,
            dependency: item.is_some_and(|i| i.dependency),
        };
        let staged = stage(api, target, &planned).await?;
        guard.0.push((staged.clone(), staged.clone()));
        changes.push(Change {
            planned,
            staged,
            replaces: entry,
        });
    }
    let disables = (fix.disables.iter())
        .filter_map(|(file, _)| {
            (scan.entries.iter())
                .filter(|e| !e.file_name.starts_with(crate::pad::PREFIX))
                .find(|e| e.kind == Kind::Mod && e.enabled && &e.file_name == file)
                .cloned()
        })
        .collect();
    let solution = Solution {
        changes,
        disables,
        steps: fix.steps.clone(),
        kept: Vec::new(),
        rejected: Staged(Vec::new()),
    };
    let applied = commit(target, &scan, Vec::new(), solution, Vec::new())?;
    guard.0.clear();
    Ok(applied)
}
