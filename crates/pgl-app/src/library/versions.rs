//! The real Wersja gry: Mojang's version manifest and Fabric's list of game versions (one call
//! each, kept for the launcher's run), the instance's version from its `instance.toml`. Choosing
//! one resolves Fabric's newest stable loader for it (before 1.14 Ornithe's, always– the
//! launcher picks it, the player never has to); the backend saves the instance
//! (`Cmd::SaveInstance`), and the next Play installs it.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use pgl_core::{ClientOpts, Ctx, Endpoints, Layout, instance};

use super::{GameVersion, LangCell, Loader, VersionCatalog, VersionKind};
use crate::i18n::Lang;

/// The oldest snapshot era listed: the snapshots published since this release (every
/// release, Beta and Alpha are listed; the snapshots stay as before, about 500 since 1.14).
pub const OLDEST: &str = "1.14";

type Others = (HashSet<String>, Vec<String>, Vec<String>);

pub struct GameVersions {
    ctx: Ctx,
    rt: tokio::runtime::Runtime,
    lang: Arc<LangCell>,
    /// The versions and Fabric's games, once read.
    known: Mutex<Option<(Vec<GameVersion>, HashSet<String>)>>,
    /// Quilt's games, NeoForge's and Forge's listings, once read; each empty when its meta could not be read
    /// (offline: the version list stays, only that loader is not offered this run).
    others: Mutex<Option<Others>>,
    /// Legacy Fabric's and Babric's games, once read (as `others`).
    old: Mutex<Option<(HashSet<String>, HashSet<String>)>>,
    /// Where each game's folder is (its mods, for „Wersja loadera”); `None`: `<instance>/.minecraft`.
    dirs: Option<super::instances::GameDirs>,
}

impl GameVersions {
    pub fn new(layout: Layout, ep: Endpoints, lang: Arc<LangCell>) -> Result<Self, String> {
        let ctx = Ctx::new(layout, ep, ClientOpts::default()).map_err(|e| e.to_string())?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            ctx,
            rt,
            lang,
            known: Mutex::new(None),
            others: Mutex::new(None),
            old: Mutex::new(None),
            dirs: None,
        })
    }

    /// The game folders as the Library's other services see them (the dev build's differ).
    pub fn with_dirs(mut self, dirs: super::instances::GameDirs) -> Self {
        self.dirs = Some(dirs);
        self
    }

    fn say(&self, pl: &str, en: &str) -> String {
        match self.lang.get() {
            Lang::Pl => pl.into(),
            Lang::En => en.into(),
        }
    }

    fn known(&self) -> Result<(Vec<GameVersion>, HashSet<String>), String> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(k) = known.as_ref() {
            return Ok(k.clone());
        }
        let ctx = &self.ctx;
        let (manifest, fabric) = self
            .rt
            .block_on(async {
                let m = pgl_core::mojang::manifest::fetch_manifest(&ctx.client, &ctx.ep).await?;
                let f = pgl_core::fabric::fabric_games(&ctx.client, &ctx.ep).await?;
                Ok::<_, pgl_core::Error>((m, f))
            })
            .map_err(|e| {
                format!(
                    "{}: {e}",
                    self.say(
                        "Nie udało się wczytać wersji",
                        "The versions could not be read"
                    )
                )
            })?;
        let k = (listed(&manifest.versions), fabric.into_iter().collect());
        *known = Some(k.clone());
        Ok(k)
    }

    /// Quilt's game list and NeoForge's listing (one call each, both at once, kept for the run). A meta that cannot be
    /// read leaves its loader out for this run; the version list and Fabric do not depend on it.
    fn others(&self) -> Others {
        let mut others = self.others.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(o) = others.as_ref() {
            return o.clone();
        }
        let ctx = &self.ctx;
        let (q, n, f) = self.rt.block_on(async {
            tokio::join!(
                pgl_core::quilt::quilt_games(&ctx.client, &ctx.ep),
                pgl_core::neoforge::neoforge_listing(&ctx.client, &ctx.ep),
                pgl_core::forge::forge_listing(&ctx.client, &ctx.ep)
            )
        });
        // Kept only when both came: a failed one (offline, a blip at start) leaves its loader out of this list and is
        // asked again at the next one, as the version list itself.
        let ok = q.is_ok() && n.is_ok() && f.is_ok();
        let o = (
            q.map(|g| g.into_iter().collect()).unwrap_or_default(),
            n.unwrap_or_default(),
            f.unwrap_or_default(),
        );
        if ok {
            *others = Some(o.clone());
        }
        o
    }

    /// Legacy Fabric's and Babric's game lists (one call each, kept for the run once both came).
    fn old(&self) -> (HashSet<String>, HashSet<String>) {
        let mut old = self.old.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(o) = old.as_ref() {
            return o.clone();
        }
        let ctx = &self.ctx;
        use pgl_core::legacyfabric::{Flavour, games};
        let (l, b) = self.rt.block_on(async {
            tokio::join!(
                games(&ctx.client, &ctx.ep, Flavour::LegacyFabric),
                games(&ctx.client, &ctx.ep, Flavour::Babric)
            )
        });
        let ok = l.is_ok() && b.is_ok();
        let o = (
            l.map(|g| g.into_iter().collect()).unwrap_or_default(),
            b.map(|g| g.into_iter().collect()).unwrap_or_default(),
        );
        if ok {
            *old = Some(o.clone());
        }
        o
    }
}

/// Every release, Beta and Alpha of Mojang's list, and the snapshots published since [`OLDEST`], as the screen
/// lists them (other types, none today, are left out).
pub fn listed(versions: &[pgl_core::mojang::manifest::VersionRef]) -> Vec<GameVersion> {
    let oldest = (versions.iter())
        .filter(|v| v.kind == "release" && v.id == OLDEST)
        .map(|v| v.release_time.clone())
        .next()
        .unwrap_or_default();
    (versions.iter())
        .filter_map(|v| {
            let kind = match v.kind.as_str() {
                "release" => VersionKind::Release,
                "snapshot" if v.release_time >= oldest => VersionKind::Snapshot,
                "old_beta" => VersionKind::Beta,
                "old_alpha" => VersionKind::Alpha,
                _ => return None,
            };
            Some(GameVersion {
                id: v.id.clone(),
                kind,
                released: v.release_time.get(..10).unwrap_or_default().to_string(),
            })
        })
        .collect()
}

impl VersionCatalog for GameVersions {
    fn versions(&self) -> Result<Vec<GameVersion>, String> {
        Ok(self.known()?.0)
    }

    fn current(&self, name: &str) -> Result<(String, Loader), String> {
        // The chosen game's own (found with multi-instance part B: every game read the default's).
        let cfg = instance::load(&self.ctx.layout, name).map_err(|_| {
            self.say(
                "Gra nie jest jeszcze zainstalowana: wybierz Graj, a potem wróć tutaj.",
                "The game is not installed yet: choose Play, then come back here.",
            )
        })?;
        Ok((cfg.minecraft.clone(), Loader::of(&cfg)))
    }

    /// Fabric's own list, or a version before 1.14 that Ornithe maps or we map (the embedded tables: no request) and
    /// whose module is released (`ornithe_game`).
    fn fabric_supports(&self, version: &str) -> bool {
        ornithe_game(version) || self.known().is_ok_and(|k| k.1.contains(version))
    }

    fn quilt_supports(&self, version: &str) -> bool {
        self.others().0.contains(version)
    }

    fn old_fabric_supports(&self, version: &str, babric: bool) -> bool {
        let (l, b) = self.old();
        if babric {
            b.contains(version)
        } else {
            l.contains(version)
        }
    }

    fn neoforge_supports(&self, version: &str) -> Option<bool> {
        let listing = self.others().1;
        let list = pgl_core::neoforge::versions_for(&listing, version).ok()?;
        pgl_core::neoforge::pick(&list).map(|v| pgl_core::neoforge::is_beta(&v.version))
    }

    fn forge_supports(&self, version: &str) -> bool {
        pgl_core::forge::available(&self.others().2, version)
    }

    fn forge_version(&self, version: &str, want: &str) -> Result<String, String> {
        if !super::forge_offered(version) {
            return Err(self.say(
                "Forge nie jest dostępny dla tej wersji gry.",
                "Forge is not offered for this game version.",
            ));
        }
        let ctx = &self.ctx;
        (self.rt)
            .block_on(pgl_core::forge::resolve_version(
                &ctx.client,
                &ctx.ep,
                version,
                want,
            ))
            .map_err(|e| format!("Forge: {e}"))
    }

    fn loader_findings(&self, name: &str) -> Vec<pgl_core::modcheck::Finding> {
        use pgl_core::modcheck::{Finding, GamePart};
        let layout = &self.ctx.layout;
        let game_dir = match &self.dirs {
            Some(d) => d.game(name).ok(),
            None => layout.instance(name).ok().map(|d| d.join(".minecraft")),
        };
        let Some(Some(crate::backend::BackendEvent::ModsBlocked { findings, .. })) =
            game_dir.map(|g| crate::backend::mods_blocked(layout, name, &g))
        else {
            return Vec::new();
        };
        (findings.into_iter())
            .filter(|f| {
                matches!(
                    f,
                    Finding::Game {
                        part: GamePart::Loader | GamePart::LoaderOf(_),
                        ..
                    }
                )
            })
            .collect()
    }

    fn loader_list(&self, name: &str) -> Result<super::loaderpick::LoaderList, String> {
        let layout = &self.ctx.layout;
        let cfg = instance::load(layout, name).map_err(|e| e.to_string())?;
        let list = (self.rt)
            .block_on(pgl_core::loaderfit::versions(&self.ctx, &cfg))
            .map_err(|e| {
                format!(
                    "{}: {e}",
                    self.say(
                        "Nie udało się wczytać wersji loadera",
                        "The loader versions could not be read"
                    )
                )
            })?;
        let game_dir = match &self.dirs {
            Some(d) => d.game(name)?,
            None => layout
                .instance(name)
                .map_err(|e| e.to_string())?
                .join(".minecraft"),
        };
        let fit = pgl_core::loaderfit::fit(layout, &cfg, &game_dir, &list).ok_or_else(|| {
            self.say(
                "Ta gra nie ma loadera modów (Vanilla).",
                "This game has no mod loader (Vanilla).",
            )
        })?;
        Ok(super::loaderpick::list(
            name,
            &cfg.minecraft,
            &fit,
            pgl_core::loaderfit::pack_version(layout, name),
        ))
    }

    fn pack_loader(&self, version: &str, loader: Loader, want: &str) -> Result<String, String> {
        let ctx = &self.ctx;
        let found = match loader {
            Loader::Forge => return self.forge_version(version, want),
            // NeoForge's as the pack names it (its installer is fetched by that version: one it lacks fails there).
            Loader::NeoForge => return Ok(want.to_string()),
            Loader::Quilt => self
                .rt
                .block_on(pgl_core::instance::resolve_quilt(ctx, version, want)),
            Loader::LegacyFabric | Loader::Babric => {
                let f = (loader.kind().old_fabric())
                    .unwrap_or(pgl_core::legacyfabric::Flavour::LegacyFabric);
                self.rt.block_on(pgl_core::instance::resolve_old_fabric(
                    ctx, f, version, want,
                ))
            }
            Loader::Fabric | Loader::Vanilla => self
                .rt
                .block_on(pgl_core::instance::resolve_versions(ctx, version, want))
                .and_then(|(_, l)| {
                    l.ok_or_else(|| pgl_core::Error::Config(format!("Fabric {want}: no loader")))
                }),
        };
        found.map_err(|e| {
            format!(
                "{}: {e}",
                self.say(
                    "Paczka wymaga wersji loadera, której nie ma na jego liście",
                    "The pack needs a loader version its list does not have"
                )
            )
        })
    }

    /// Before 1.14 the loader is Ornithe's newest stable one whatever `loader` says (no vanilla choice there) where the
    /// version's module is released; else the game is vanilla (`ornithe_game`).
    fn resolve(&self, version: &str, loader: Loader) -> Result<Option<String>, String> {
        // Legacy Fabric's or Babric's newest stable loader, where its meta lists the version (never Ornithe's).
        if let Some(f) = loader.kind().old_fabric() {
            if !self.old_fabric_supports(version, loader == Loader::Babric) {
                return Err(self.say(
                    &format!("{} nie jest dostępny dla tej wersji gry.", f.name()),
                    &format!("{} is not offered for this game version.", f.name()),
                ));
            }
            let ctx = &self.ctx;
            let loaders = (self.rt)
                .block_on(pgl_core::legacyfabric::loaders(
                    &ctx.client,
                    &ctx.ep,
                    f,
                    version,
                ))
                .map_err(|e| format!("{}: {e}", f.name()))?;
            return (loaders.into_iter().find(|l| l.stable))
                .map(|l| Some(l.version))
                .ok_or_else(|| {
                    self.say(
                        &format!("{} nie ma stabilnej wersji dla tej gry.", f.name()),
                        &format!("{} has no stable loader for this game version.", f.name()),
                    )
                });
        }
        let ornithe = ornithe_game(version);
        if loader == Loader::Vanilla && !ornithe {
            return Ok(None);
        }
        let ctx = &self.ctx;
        // Forge: its recommended build, else its latest promoted, else its newest (pgl_core::forge::resolve_version),
        // on every version it has one for, Ornithe's or not (Forge is its own loader).
        if loader == Loader::Forge {
            return self.forge_version(version, "recommended").map(Some);
        }
        // NeoForge: the version this launcher release pins where our NeoForge jar is embedded, else NeoForge's newest
        // stable (else beta) one (pgl_core::neoforge::resolve_version, `latest`).
        if loader == Loader::NeoForge && !ornithe {
            if !super::neoforge_offered(version) {
                return Err(self.say(
                    "NeoForge nie jest dostępny dla tej wersji gry.",
                    "NeoForge is not offered for this game version.",
                ));
            }
            return (self.rt)
                .block_on(pgl_core::neoforge::resolve_version(
                    &ctx.client,
                    &ctx.ep,
                    version,
                    "latest",
                ))
                .map(Some)
                .map_err(|e| format!("NeoForge: {e}"));
        }
        // Quilt's newest stable loader, where Quilt's meta lists the version.
        if loader == Loader::Quilt && !ornithe {
            if !self.quilt_supports(version) {
                return Err(self.say(
                    "Quilt nie jest dostępny dla tej wersji gry.",
                    "Quilt is not offered for this game version.",
                ));
            }
            let loaders = (self.rt)
                .block_on(pgl_core::quilt::quilt_loaders(
                    &ctx.client,
                    &ctx.ep,
                    version,
                ))
                .map_err(|e| format!("Quilt: {e}"))?;
            return (loaders.into_iter().find(|l| l.stable))
                .map(|l| Some(l.version))
                .ok_or_else(|| {
                    self.say(
                        "Quilt nie ma stabilnej wersji dla tej gry.",
                        "Quilt has no stable loader for this game version.",
                    )
                });
        }
        let loaders = (self.rt)
            .block_on(async {
                if ornithe {
                    pgl_core::ornithe::ornithe_loaders(&ctx.client, &ctx.ep, version).await
                } else {
                    pgl_core::fabric::fabric_loaders(&ctx.client, &ctx.ep, version).await
                }
            })
            .map_err(|e| format!("Fabric: {e}"))?;
        (loaders.into_iter().find(|l| l.stable))
            .map(|l| Some(l.version))
            .ok_or_else(|| {
                self.say(
                    "Fabric nie ma stabilnej wersji dla tej gry.",
                    "Fabric has no stable loader for this game version.",
                )
            })
    }
}

/// Whether a new game of `version` (before 1.14) is put on Ornithe's loader: only for our pad, so only where the version's
/// module is released (`pgl_core::modules`; release 1.0: every other version runs vanilla).
fn ornithe_game(version: &str) -> bool {
    pgl_core::ornithe::has_loader(version) && pgl_core::pad::has_module(version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pgl_core::mojang::manifest::VersionRef;

    fn v(id: &str, kind: &str, time: &str) -> VersionRef {
        VersionRef {
            id: id.into(),
            kind: kind.into(),
            url: String::new(),
            sha1: String::new(),
            release_time: time.into(),
        }
    }

    #[test]
    fn every_release_beta_and_alpha_and_the_snapshots_since_1_14_are_listed() {
        let all = [
            v("26.3", "release", "2026-10-21T10:00:00+00:00"),
            v("26.4-snapshot-1", "snapshot", "2026-11-04T10:00:00+00:00"),
            v("1.14", "release", "2019-04-23T14:52:44+00:00"),
            v("19w14a", "snapshot", "2019-04-03T13:37:22+00:00"),
            v("1.13.2", "release", "2018-10-22T11:41:07+00:00"),
            v("b1.7.3", "old_beta", "2011-07-07T22:00:00+00:00"),
            v("a1.2.6", "old_alpha", "2010-12-02T22:00:00+00:00"),
            v("x1", "pending", "2026-11-04T10:00:00+00:00"),
        ];
        let ids: Vec<(String, VersionKind, String)> = (listed(&all).into_iter())
            .map(|g| (g.id, g.kind, g.released))
            .collect();
        assert_eq!(
            ids,
            [
                ("26.3".into(), VersionKind::Release, "2026-10-21".into()),
                (
                    "26.4-snapshot-1".into(),
                    VersionKind::Snapshot,
                    "2026-11-04".into()
                ),
                ("1.14".into(), VersionKind::Release, "2019-04-23".into()),
                ("1.13.2".into(), VersionKind::Release, "2018-10-22".into()),
                ("b1.7.3".into(), VersionKind::Beta, "2011-07-07".into()),
                ("a1.2.6".into(), VersionKind::Alpha, "2010-12-02".into()),
            ]
        );
    }

    /// Mojang's whole list (the real manifest): 103 releases, 26 Betas, 35 Alphas.
    #[test]
    fn the_real_manifest_lists_every_old_version() {
        let m: pgl_core::mojang::manifest::VersionManifest = serde_json::from_slice(
            include_bytes!("../../../pgl-core/tests/fixtures/version_manifest_full.json"),
        )
        .unwrap();
        let l = listed(&m.versions);
        let n = |k: VersionKind| l.iter().filter(|g| g.kind == k).count();
        assert_eq!(n(VersionKind::Release), 103);
        assert_eq!(n(VersionKind::Beta), 26);
        assert_eq!(n(VersionKind::Alpha), 35);
        assert!(n(VersionKind::Snapshot) > 400);
        assert!(
            l.iter()
                .any(|g| g.id == "b1.7.3" && g.kind == VersionKind::Beta)
        );
        assert!(
            l.iter()
                .any(|g| g.id == "1.12.2" && g.kind == VersionKind::Release)
        );
    }
}
