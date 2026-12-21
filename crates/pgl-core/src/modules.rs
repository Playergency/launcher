//! Version modules. A module is one Minecraft version: its pad
//! jar(s), its play-check sessions and its support icons. The launcher gives a version our pad, split screen and LAN
//! only when its module is **released**: listed so in `data/modules.toml`, compiled in here, so the list changes only
//! with a launcher update. Every other version runs vanilla: no pad jar ([`crate::pad::jar_for`], the join jars), no
//! move onto a loader, no server of ours (`legacyserver::lan_hostable`), no icons
//! ([`crate::support::support_of`]) and no per-game switches. The code and jars of the other modules stay in the
//! repository, tested by their own sessions on demand.
//!
//! What a module *can* do (the rules as built, released or not) is still asked through the same functions, inside
//! [`built`]: the support table's "later" column and the rig's progress matrix read it that way.
//!
//! The rig (`pgl-rig`) and the dev build (`pgl-dev`) run every module ([`enable_all`]); the shipped launcher never
//! does (the guard test below pins the callers). pgl-core's own unit tests run every module too (they test the modules'
//! code, which stays), except where they ask for the released scope ([`scoped`]).

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// The module list as the repository keeps it.
pub const DATA: &str = include_str!("../data/modules.toml");

/// One version module.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Module {
    /// The Mojang id the support table shows.
    pub version: String,
    /// The Mojang ids it covers (empty: just `version`).
    #[serde(default)]
    ids: Vec<String>,
    /// Whether the launcher ships its support.
    pub released: bool,
    /// The mod loaders the launcher offers for it with our mod (empty: Fabric only). Quilt is listed only where its
    /// sessions are green (`crate::quilt::with_our_mod`).
    #[serde(default)]
    loaders: Vec<String>,
}

impl Module {
    /// The Mojang ids the module covers.
    pub fn ids(&self) -> Vec<&str> {
        if self.ids.is_empty() {
            vec![self.version.as_str()]
        } else {
            self.ids.iter().map(String::as_str).collect()
        }
    }

    /// The mod loaders it is offered with (`fabric` when the list names none).
    pub fn loaders(&self) -> Vec<&str> {
        if self.loaders.is_empty() {
            vec!["fabric"]
        } else {
            self.loaders.iter().map(String::as_str).collect()
        }
    }
}

/// How firm a feature of the update roadmap is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Will come in an update.
    Planned,
    /// Decided after the release, by interest (our own internet play).
    Considered,
}

/// A feature of the update roadmap, in English and Polish.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Planned {
    pub status: Status,
    pub en: String,
    pub pl: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Data {
    module: Vec<Module>,
    #[serde(default)]
    planned: Vec<Planned>,
}

fn data() -> &'static Data {
    static DATA_READ: OnceLock<Data> = OnceLock::new();
    // The file is compiled in and a test reads it: a failure here is a broken build, never a player's state.
    DATA_READ.get_or_init(|| toml::from_str(DATA).expect("data/modules.toml reads"))
}

/// Every module of the list, released or not, in the list's order.
pub fn modules() -> &'static [Module] {
    &data().module
}

/// The update roadmap's features, in the list's order.
pub fn planned() -> &'static [Planned] {
    &data().planned
}

/// The released modules' versions, in the list's order (26.3, 26.4 and 26.4.1).
pub fn released_versions() -> Vec<&'static str> {
    (modules().iter())
        .filter(|m| m.released)
        .map(|m| m.version.as_str())
        .collect()
}

/// Whether Mojang id `minecraft` belongs to a released module (the list alone, whatever the scope).
pub fn is_released(minecraft: &str) -> bool {
    (modules().iter()).any(|m| m.released && m.ids().contains(&minecraft))
}

/// Whether the module of Mojang id `minecraft` lists `loader` (the list alone, released or not; a version of no module
/// lists none).
pub fn has_loader(minecraft: &str, loader: &str) -> bool {
    (modules().iter()).any(|m| m.ids().contains(&minecraft) && m.loaders().contains(&loader))
}

static ALL: AtomicBool = AtomicBool::new(false);

thread_local! {
    static THREAD: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Every module runs in this process from now on: the rig and the dev build only (the guard test pins the callers).
pub fn enable_all() {
    ALL.store(true, Ordering::SeqCst);
}

/// Whether this thread runs every module (the rig, the dev build, [`built`]) rather than the released ones.
pub fn every_module() -> bool {
    THREAD
        .with(Cell::get)
        .unwrap_or_else(|| ALL.load(Ordering::SeqCst) || cfg!(test))
}

/// Whether the launcher gives Minecraft `minecraft` our support now: a released module's id, or any id where every
/// module runs.
pub fn released(minecraft: &str) -> bool {
    every_module() || is_released(minecraft)
}

/// `f` with every module on, on this thread: what the modules can do as built, released or not (the support table's
/// "later", the progress matrix).
pub fn built<R>(f: impl FnOnce() -> R) -> R {
    with_scope(true, f)
}

/// `f` in the scope a test names: `all` true runs every module, false only the released ones (as the shipped launcher).
#[cfg(any(test, feature = "test-support"))]
pub fn scoped<R>(all: bool, f: impl FnOnce() -> R) -> R {
    with_scope(all, f)
}

fn with_scope<R>(all: bool, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<bool>);
    impl Drop for Restore {
        fn drop(&mut self) {
            THREAD.with(|t| t.set(self.0));
        }
    }
    let _restore = Restore(THREAD.with(|t| t.replace(Some(all))));
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_reads_and_releases_26_3_and_26_4_only() {
        assert_eq!(released_versions(), ["26.3", "26.4", "26.4.1"]);
        for m in modules() {
            assert!(!m.version.is_empty());
            assert!(m.ids().contains(&m.version.as_str()), "{}", m.version);
        }
        assert!(is_released("26.3") && is_released("26.4") && is_released("26.4.1"));
        // Exact ids: a pre-release or snapshot of a released version is not released, nor a candidate.
        for id in [
            "26.4-pre-1",
            "26.4-rc-2",
            "26.4-snapshot-9",
            "26.3-pre-3",
            "1.20.1",
            "1.8.9",
            "b1.7.3",
        ] {
            assert!(!is_released(id), "{id}");
        }
    }

    /// Quilt for 1.0 on 26.3 only (26.4 had no Quilt release); every module runs Fabric.
    #[test]
    fn quilt_is_listed_for_26_3_only_and_fabric_everywhere() {
        let quilt: Vec<&str> = (modules().iter())
            .filter(|m| m.loaders().contains(&"quilt"))
            .map(|m| m.version.as_str())
            .collect();
        assert_eq!(quilt, ["26.3"]);
        assert!(modules().iter().all(|m| m.loaders().contains(&"fabric")));
        assert!(
            has_loader("26.3", "quilt")
                && !has_loader("26.4", "quilt")
                && !has_loader("26.4.1", "quilt")
        );
        assert!(!has_loader("26.3-pre-3", "quilt") && !has_loader("26.3", "neoforge"));
        assert!(crate::quilt::with_our_mod("26.3") && !crate::quilt::with_our_mod("26.4"));
        scoped(false, || {
            assert!(crate::quilt::with_our_mod("26.3") && !crate::quilt::with_our_mod("1.20.1"))
        });
    }

    #[test]
    fn the_scope_follows_the_thread_and_is_restored() {
        assert!(every_module(), "pgl-core's own tests run every module");
        scoped(false, || {
            assert!(!every_module());
            assert!(released("26.4") && !released("1.8.9"));
            built(|| assert!(released("1.8.9")));
            assert!(!every_module(), "restored after built");
        });
        assert!(every_module());
    }

    #[test]
    fn online_play_is_considered_not_planned() {
        let online = (planned().iter())
            .find(|p| p.en.contains("Online play"))
            .expect("online play is on the roadmap");
        assert_eq!(online.status, Status::Considered);
        assert!(planned().iter().any(|p| p.status == Status::Planned));
        assert!(
            planned()
                .iter()
                .all(|p| !p.en.is_empty() && !p.pl.is_empty())
        );
    }

    /// Only the rig and the dev build turn every module on; never the shipped launcher (pgl-app, pgl-cli, pgl-update) or
    /// pgl-core itself.
    #[test]
    fn only_the_rig_and_the_dev_build_enable_every_module() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut found = Vec::new();
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.ends_with("pgl-core/src/modules.rs") {
                    // This file names it in its own text.
                } else if p.extension().is_some_and(|x| x == "rs")
                    && std::fs::read_to_string(&p)
                        .is_ok_and(|t| t.contains("modules::enable_all()"))
                {
                    found.push(
                        p.strip_prefix(&root)
                            .unwrap()
                            .to_string_lossy()
                            .replace('\\', "/"),
                    );
                }
            }
        }
        // Each as (crate without its `pgl-` prefix, file stem): the offline guard reads crate paths in pgl-core as a
        // launch path, so they are not spelled here.
        let mut found: Vec<(String, String)> = found
            .iter()
            .map(|p| {
                let parts: Vec<&str> = p.split('/').collect();
                let stem = parts.last().unwrap().trim_end_matches(".rs");
                (
                    parts[0].trim_start_matches("pgl-").to_string(),
                    stem.to_string(),
                )
            })
            .collect();
        found.sort();
        // The public tree has neither crate (scripts/public-export): there no caller at all.
        let want: Vec<(String, String)> =
            [("dev", "main"), ("rig", "main"), ("rig", "parity_matrix")]
                .into_iter()
                .filter(|(c, _)| root.join(format!("pgl-{c}")).is_dir())
                .map(|(c, f)| (c.to_string(), f.to_string()))
                .collect();
        assert_eq!(found, want);
    }
}
