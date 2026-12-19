//! „Dodaj grę” beside Modrinth: CurseForge's modpacks (only where this build carries
//! CurseForge's key: an official build; elsewhere the source is simply not offered) and ATLauncher's public packs.
//! The same pages and the same rules as Modrinth's packs (`addgame`): a pack becomes a game of the player's own, half
//! made is not made, `pgl-modpack.json` keeps what it wrote (its source too), updates replace only what the player
//! left unchanged.
//!
//! - Ids: a CurseForge pack is `cf:<project id>` and its versions `<file id>`; an ATLauncher pack `atl:<safe name>`
//!   and its versions ATLauncher's version names. Modrinth's ids have no prefix.
//! - Files the launcher may not fetch (a CurseForge mod whose author allows no app downloads, an ATLauncher
//!   `browser` or `direct` mod): the install stops before any game is made and answers [`Outcome::NeedFiles`]; the
//!   page „Pobierz ręcznie” lists them (a link, a QR code in gaming mode) and the install runs again once every one
//!   is in the Downloads folder (found by its published hash).
//! - CurseForge's terms (no caching of API data): its answers live in memory only, for this run; the pack zips
//!   downloaded for a preview are files, removed once their game is made.
//! - Every loader's packs (Fabric, Quilt, NeoForge, Forge) get exactly the loader version the pack names (as
//!   Prism; `RealGames::new_pack_game`), and an update moves the game to the new version's loader.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use pgl_core::atlauncher::{self, AtLauncher, PackLoader as L};
use pgl_core::curseforge::{self, CurseForge, LoaderType, pack as cfpack};
use pgl_core::instance;
use pgl_core::manual::{self, ManualFile};
use pgl_core::modrinth::mrpack::{Installed, Source};
use pgl_core::modrinth::{Kind, Target};

use super::addgame::{
    ManualInfo, PackHit, PackHits, PackPage, PackSource, PackUpdate, PackVersion, RealGames, lock,
    plain_text, shorten,
};
use super::{Loader, ModProgress, Outcome, PackItem};

/// The ATLauncher list is read again after this long (seconds): it changes a few times a year.
const ATL_LIST_TTL: u64 = 3600;
/// A CurseForge pack's versions shown (newest first).
const CF_VERSIONS: u32 = 30;
/// The description shown on a pack's page, at most (characters).
const ABOUT_MAX: usize = 420;

/// The two sources' clients and what this run keeps of them in memory.
pub struct Sources {
    pub cf: Option<CurseForge>,
    pub atl: AtLauncher,
    atl_list: Mutex<Option<(u64, Vec<atlauncher::PackSummary>)>>,
    /// ATLauncher's pack pictures (its file host's `files.json`), read with the list and as often.
    atl_pictures: Mutex<Option<(u64, HashMap<String, atlauncher::Picture>)>>,
    /// A failed picture of the list shown now is in `launcher.log` already (one line a list, never one a row).
    picture_logged: AtomicBool,
    /// Pack zips (CurseForge) downloaded for a preview or an install that waits for the player's files, by file id.
    cf_zips: Mutex<HashMap<String, PathBuf>>,
}

impl Sources {
    pub fn new(cf: Option<CurseForge>, atl: AtLauncher) -> Self {
        Self {
            cf,
            atl,
            atl_list: Mutex::new(None),
            atl_pictures: Mutex::new(None),
            picture_logged: AtomicBool::new(false),
            cf_zips: Mutex::new(HashMap::new()),
        }
    }

    /// The official build's: CurseForge with the compiled-in key (none without one), ATLauncher.
    pub fn official() -> Result<Self, String> {
        let ep = pgl_core::Endpoints::default();
        let opts = pgl_core::ClientOpts::default();
        Ok(Self::new(
            CurseForge::official(&ep, opts),
            AtLauncher::new(&ep, opts).map_err(|e| e.to_string())?,
        ))
    }
}

/// A pack id's source and its id there.
pub fn split(id: &str) -> (PackSource, &str) {
    if let Some(r) = id.strip_prefix("cf:") {
        (PackSource::CurseForge, r)
    } else if let Some(r) = id.strip_prefix("atl:") {
        (PackSource::AtLauncher, r)
    } else {
        (PackSource::Modrinth, id)
    }
}

/// A plan both sources share.
struct Planned {
    minecraft: String,
    loader: L,
    manual: Vec<ManualFile>,
    credits: Vec<(String, String)>,
}

fn day(unix: u64) -> String {
    // Civil date from Unix days (Howard Hinnant's algorithm).
    let z = (unix / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The CurseForge loaders whose packs install (every one the launcher has; LiteLoader and Cauldron not).
fn installable(l: &LoaderType) -> bool {
    matches!(
        l,
        LoaderType::Fabric | LoaderType::Quilt | LoaderType::NeoForge | LoaderType::Forge
    )
}

fn cf_version(f: &curseforge::File) -> PackVersion {
    let loaders = f.loaders();
    PackVersion {
        id: f.id.to_string(),
        number: if f.display_name.is_empty() {
            f.file_name.clone()
        } else {
            f.display_name.clone()
        },
        minecraft: f.minecraft(),
        installable: loaders.iter().any(installable),
        loaders: loaders.iter().map(|l| l.name().to_lowercase()).collect(),
        date: f.date().to_string(),
        beta: f.release_type != 1,
    }
}

impl RealGames {
    fn src_say(&self, what: &str, e: impl std::fmt::Display) -> String {
        format!("{what}: {}: {e}", self.say("nie udało się", "failed"))
    }

    fn cf(&self) -> Result<&CurseForge, String> {
        (self.sources.cf.as_ref())
            .ok_or_else(|| self.say(super::addgame::CF_SOON.0, super::addgame::CF_SOON.1))
    }

    fn cf_id(&self, id: &str) -> Result<u64, String> {
        id.parse().map_err(|_| format!("CurseForge: {id:?}"))
    }

    pub(crate) fn src_search(
        &self,
        source: PackSource,
        query: &str,
        minecraft: Option<&str>,
        all_loaders: bool,
        offset: u32,
    ) -> Result<PackHits, String> {
        // A new list: its first failed picture may be logged again.
        self.sources.picture_logged.store(false, Ordering::Relaxed);
        match source {
            PackSource::Modrinth => Err("Modrinth".into()),
            PackSource::CurseForge => {
                let cf = self.cf()?;
                let page = self
                    .rt
                    .block_on(cf.search(&curseforge::Search {
                        class: curseforge::CLASS_MODPACKS,
                        text: query.to_string(),
                        minecraft: minecraft.map(str::to_string),
                        loader: (!all_loaders).then_some(LoaderType::Fabric),
                        offset,
                        limit: super::addgame::PAGE,
                    }))
                    .map_err(|e| self.src_say("CurseForge", e))?;
                Ok(PackHits {
                    total: page.total,
                    hits: (page.hits.into_iter())
                        .map(|m| {
                            let loaders = m.loaders();
                            let ok = installable;
                            PackHit {
                                id: format!("cf:{}", m.id),
                                installable: loaders.is_empty() || loaders.iter().any(ok),
                                others: (loaders.iter())
                                    .filter(|l| !ok(l))
                                    .map(|l| l.name().to_string())
                                    .collect(),
                                newest: m.newest_minecraft().map(str::to_string),
                                author: m.author_names(),
                                description: m.summary.clone(),
                                downloads: Some(m.download_count.max(0.0) as u64),
                                icon: m.logo.as_ref().and_then(|l| l.thumbnail_url.clone()),
                                title: m.name,
                            }
                        })
                        .collect(),
                })
            }
            PackSource::AtLauncher => {
                let list = self.atl_list()?;
                let hits = atlauncher::search(&list, query);
                // One read of the picture list for the page, never one a row.
                let pictures = self.atl_pictures();
                Ok(PackHits {
                    total: hits.len() as u32,
                    hits: (hits.into_iter())
                        .skip(offset as usize)
                        .take(super::addgame::PAGE as usize)
                        .map(|p| PackHit {
                            id: format!("atl:{}", p.safe_name),
                            title: p.name.clone(),
                            author: "ATLauncher".into(),
                            description: String::new(),
                            // ATLauncher publishes no counts (`pgl_core::atlauncher` module docs).
                            downloads: None,
                            icon: (pictures.get(&p.safe_name.to_ascii_lowercase()))
                                .map(|p| p.url.clone()),
                            installable: true,
                            others: Vec::new(),
                            newest: None,
                        })
                        .collect(),
                })
            }
        }
    }

    fn atl_list(&self) -> Result<Vec<atlauncher::PackSummary>, String> {
        let now = (self.clock)();
        if let Some((at, list)) = lock(&self.sources.atl_list).as_ref()
            && now.saturating_sub(*at) < ATL_LIST_TTL
        {
            return Ok(list.clone());
        }
        let list = (self.rt.block_on(self.sources.atl.packs()))
            .map_err(|e| self.src_say("ATLauncher", e))?;
        *lock(&self.sources.atl_list) = Some((now, list.clone()));
        Ok(list)
    }

    /// ATLauncher's pictures by the pack's safe name in lower case: read once per [`ATL_LIST_TTL`]; unreadable is
    /// none (the rows show no picture; logged once, asked again on the next list).
    fn atl_pictures(&self) -> HashMap<String, atlauncher::Picture> {
        let now = (self.clock)();
        if let Some((at, map)) = lock(&self.sources.atl_pictures).as_ref()
            && now.saturating_sub(*at) < ATL_LIST_TTL
        {
            return map.clone();
        }
        match self.rt.block_on(self.sources.atl.pictures()) {
            Ok(map) => {
                *lock(&self.sources.atl_pictures) = Some((now, map.clone()));
                map
            }
            Err(e) => {
                self.picture_failed(&format!("atlauncher: pictures: {e}"));
                HashMap::new()
            }
        }
    }

    /// The picture of ATLauncher pack `safe_name`, when its file host lists one.
    /// ATLauncher pack `project`'s (`atl:<safe name>`) picture as a game's icon, kept as a Modrinth pack's is: the
    /// picture its file list names, against that list's sha1 and size, cropped and scaled as an upload is. Made once,
    /// when the game is (never re-checked: [`super::upstream::refresh_icon`] asks Modrinth only).
    pub(crate) fn atl_icon(&self, project: &str) -> Option<super::instances::ModrinthIcon> {
        use sha2::Digest;
        let (PackSource::AtLauncher, safe_name) = split(project) else {
            return None;
        };
        let picture = self
            .atl_pictures()
            .get(&safe_name.to_ascii_lowercase())?
            .clone();
        let bytes = self.rt.block_on(self.sources.atl.picture(&picture)).ok()?;
        let img = super::instances::logo_from_bytes(&bytes).ok()?;
        Some(super::instances::ModrinthIcon {
            meta: super::instances::ModrinthIconMeta {
                project: project.to_string(),
                url: picture.url,
                digest: hex::encode(sha2::Sha256::digest(&bytes)),
                checked: (self.clock)(),
            },
            pixels: super::IconPixels(std::sync::Arc::new(img.into_raw())),
        })
    }

    fn atl_picture_url(&self, safe_name: &str) -> Option<String> {
        (self.atl_pictures().get(&safe_name.to_ascii_lowercase())).map(|p| p.url.clone())
    }

    pub(crate) fn src_page(&self, source: PackSource, id: &str) -> Result<PackPage, String> {
        match source {
            PackSource::Modrinth => Err("Modrinth".into()),
            PackSource::CurseForge => {
                let cf = self.cf()?;
                let n = self.cf_id(id)?;
                let (m, about, files) = self
                    .rt
                    .block_on(async {
                        let m = cf.project(n).await?;
                        let about = cf.description(n).await.unwrap_or_default();
                        let files = cf.project_files(n, None, None, CF_VERSIONS).await?;
                        Ok::<_, pgl_core::Error>((m, about, files))
                    })
                    .map_err(|e| self.src_say("CurseForge", e))?;
                let m = m.ok_or_else(|| {
                    self.say(
                        "Tej paczki nie ma na CurseForge.",
                        "That pack is not on CurseForge.",
                    )
                })?;
                let about = format!("{} {}", m.summary.trim(), plain_text(&about));
                Ok(PackPage {
                    id: format!("cf:{}", m.id),
                    title: m.name.clone(),
                    about: shorten(about.trim(), ABOUT_MAX),
                    icon: m.logo.as_ref().and_then(|l| l.thumbnail_url.clone()),
                    picture: (m.screenshots.first())
                        .and_then(|s| s.url.clone())
                        .or_else(|| m.logo.as_ref().and_then(|l| l.url.clone())),
                    author: Some(m.author_names()),
                    link: m.page().map(str::to_string),
                    source: PackSource::CurseForge,
                    versions: files
                        .iter()
                        .filter(|f| f.is_available)
                        .map(cf_version)
                        .collect(),
                })
            }
            PackSource::AtLauncher => {
                let p = (self.rt.block_on(self.sources.atl.pack(id)))
                    .map_err(|e| self.src_say("ATLauncher", e))?
                    .ok_or_else(|| {
                        self.say(
                            "Tej paczki nie ma w ATLauncherze.",
                            "That pack is not on ATLauncher.",
                        )
                    })?;
                let about = p.description.as_deref().map(plain_text).unwrap_or_default();
                Ok(PackPage {
                    id: format!("atl:{}", p.safe_name),
                    title: p.name.clone(),
                    about: shorten(about.trim(), ABOUT_MAX),
                    icon: self.atl_picture_url(&p.safe_name),
                    picture: self.atl_picture_url(&p.safe_name),
                    author: None,
                    link: (p.website_url.clone())
                        .filter(|u| u.starts_with("https://"))
                        .or_else(|| Some(format!("https://atlauncher.com/pack/{}", p.safe_name))),
                    source: PackSource::AtLauncher,
                    versions: (p.versions.iter().take(super::addgame::VERSIONS_SHOWN))
                        .map(|v| PackVersion {
                            id: v.version.clone(),
                            number: v.version.clone(),
                            minecraft: vec![v.minecraft.clone()],
                            installable: true,
                            loaders: Vec::new(),
                            date: day(v.published),
                            beta: false,
                        })
                        .collect(),
                })
            }
        }
    }

    /// CurseForge pack file `version`'s zip: the one kept from this run's preview, else downloaded (its hash checked).
    fn cf_zip(&self, project: &str, version: &str) -> Result<PathBuf, String> {
        if let Some(p) = lock(&self.sources.cf_zips).get(version)
            && p.is_file()
        {
            return Ok(p.clone());
        }
        let cf = self.cf()?;
        let n = self.cf_id(version)?;
        let files =
            (self.rt.block_on(cf.files(&[n]))).map_err(|e| self.src_say("CurseForge", e))?;
        let f = (files.into_iter())
            .find(|f| f.id == n && f.mod_id.to_string() == project)
            .ok_or_else(|| {
                self.say(
                    "Tej wersji paczki nie ma na CurseForge.",
                    "That pack version is not on CurseForge.",
                )
            })?;
        let url = f.download_url.clone().filter(|u| cf.file_host_allows(u)).ok_or_else(|| {
            self.say(
                "Autor tej paczki nie pozwala pobierać jej przez aplikacje – pobierz ją ze strony CurseForge i dodaj przez Import.",
                "This pack's author allows no app downloads – download it from CurseForge and add it with Import.",
            )
        })?;
        let hash = f
            .hash()
            .ok_or_else(|| format!("CurseForge: {} has no hash", f.file_name))?;
        let to = self
            .layout
            .root()
            .join(format!(".pgl-cf-{}-{n}.zip", std::process::id()));
        (self
            .rt
            .block_on(cf.download(&url, &to, hash, f.file_length)))
        .map_err(|e| self.src_say("CurseForge", e))?;
        lock(&self.sources.cf_zips).insert(version.to_string(), to.clone());
        Ok(to)
    }

    /// The plan of pack `project` version `version` (the pack zip and two calls on CurseForge; Configs.json on
    /// ATLauncher), with the player's files looked for in the Downloads folder.
    fn plan(
        &self,
        source: PackSource,
        project: &str,
        version: &str,
        zip: Option<&Path>,
    ) -> Result<(Planned, PlanKind), String> {
        match source {
            PackSource::Modrinth => Err("Modrinth".into()),
            PackSource::CurseForge => {
                let cf = self.cf()?;
                let file = match zip {
                    Some(z) => z.to_path_buf(),
                    None => self.cf_zip(project, version)?,
                };
                let pack = cfpack::open(&file).map_err(|e| self.bad_pack_text(&e))?;
                let plan = (self.rt.block_on(pack.plan(cf))).map_err(|e| self.bad_pack_text(&e))?;
                Ok((
                    Planned {
                        minecraft: plan.minecraft.clone(),
                        loader: plan.loader.clone(),
                        manual: plan.manual.clone(),
                        credits: plan.credits.clone(),
                    },
                    PlanKind::Cf(Box::new(pack), Box::new(plan), file),
                ))
            }
            PackSource::AtLauncher => {
                let c = (self.rt.block_on(self.sources.atl.configs(project, version)))
                    .map_err(|e| self.src_say("ATLauncher", e))?;
                let plan = self
                    .sources
                    .atl
                    .plan(&c)
                    .map_err(|e| self.bad_pack_text(&e))?;
                Ok((
                    Planned {
                        minecraft: plan.minecraft.clone(),
                        loader: plan.loader.clone(),
                        manual: plan.manual.clone(),
                        credits: (plan.credits.iter())
                            .map(|(n, a)| (n.clone(), a.join(", ")))
                            .collect(),
                    },
                    PlanKind::Atl(Box::new(c), Box::new(plan), project.to_string()),
                ))
            }
        }
    }

    /// Where the player's own downloads are looked for: the Downloads folder (and the home's `Downloads`/`Pobrane`).
    fn download_dirs(&self) -> Vec<PathBuf> {
        let mut out = vec![self.out_dir.clone()];
        if let Some(h) = &self.home {
            for d in ["Downloads", "Pobrane"] {
                let p = h.join(d);
                if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
        out
    }

    fn manual_infos(&self, files: &[ManualFile]) -> (Vec<ManualInfo>, Vec<Option<PathBuf>>) {
        let found = manual::find(files, &self.download_dirs());
        let infos = (files.iter().zip(&found))
            .map(|(m, f)| ManualInfo {
                name: m.name.clone(),
                file_name: m.file_name.clone(),
                page: m.page.clone(),
                found: f.is_some(),
            })
            .collect();
        (infos, found)
    }

    /// The files of pack `id` version `version` the player downloads, and whether each is in Downloads yet.
    pub(crate) fn src_manual(&self, id: &str, version: &str) -> Result<Vec<ManualInfo>, String> {
        let (source, project) = split(id);
        let (planned, _) = self.plan(source, project, version, None)?;
        Ok(self.manual_infos(&planned.manual).0)
    }

    pub(crate) fn src_contents(&self, id: &str, version: &str) -> Result<Vec<PackItem>, String> {
        let (source, project) = split(id);
        let (planned, _) = self.plan(source, project, version, None)?;
        Ok((planned.credits.into_iter())
            .map(|(name, by)| PackItem {
                id: String::new(),
                name: if by.is_empty() {
                    name
                } else {
                    format!("{name} ({by})")
                },
                kind: Kind::Mod,
                pins: Default::default(),
                beta: false,
                active: None,
                options: Default::default(),
                shader_options: Default::default(),
                settings: Vec::new(),
                remove: Vec::new(),
            })
            .collect())
    }

    /// A new game for `planned` named `title`.
    fn game_for(&self, title: &str, planned: &Planned) -> Result<String, String> {
        let mc = &planned.minecraft;
        // The loader version the pack names, as Prism starts it, never the newest.
        let (loader, want) = pack_loader(&planned.loader);
        self.new_pack_game(title, mc, loader, want)
    }

    /// Installs `kind`'s plan into `t` (`previous`: an update's record).
    fn run(
        &self,
        kind: &PlanKind,
        found: &[PathBuf],
        t: &Target,
        previous: Option<&Installed>,
        progress: &dyn Fn(ModProgress),
    ) -> Result<Installed, String> {
        let step = |done: usize, total: usize| progress(ModProgress { done, total });
        match kind {
            PlanKind::Cf(pack, plan, _) => {
                let cf = self.cf()?;
                (self
                    .rt
                    .block_on(pack.install(cf, plan, found, t, previous, &step)))
                .map_err(|e| self.bad_pack_text(&e))
            }
            PlanKind::Atl(c, plan, safe) => (self.rt.block_on(
                self.sources
                    .atl
                    .install(safe, c, plan, found, t, previous, &t.dir, &step),
            ))
            .map_err(|e| self.bad_pack_text(&e)),
        }
    }

    pub(crate) fn src_install(
        &self,
        id: &str,
        version: &str,
        progress: &dyn Fn(ModProgress),
    ) -> (Option<String>, Outcome) {
        let (source, project) = split(id);
        progress(ModProgress { done: 0, total: 0 });
        self.install_planned(source, project, version, None, progress)
    }

    /// The install of a plan as a new game: [`Outcome::NeedFiles`] while a file the player downloads is missing (no
    /// game made); a failure removes the game.
    fn install_planned(
        &self,
        source: PackSource,
        project: &str,
        version: &str,
        zip: Option<&Path>,
        progress: &dyn Fn(ModProgress),
    ) -> (Option<String>, Outcome) {
        let (planned, kind) = match self.plan(source, project, version, zip) {
            Ok(p) => p,
            Err(why) => return (None, Outcome::Failed(why)),
        };
        let (infos, found) = self.manual_infos(&planned.manual);
        if infos.iter().any(|i| !i.found) {
            return (None, Outcome::NeedFiles(infos));
        }
        let found: Vec<PathBuf> = found.into_iter().flatten().collect();
        let title = match &kind {
            PlanKind::Cf(p, _, _) => p.manifest.name.clone(),
            PlanKind::Atl(..) => self
                .atl_list()
                .ok()
                .and_then(|l| {
                    l.into_iter()
                        .find(|p| p.safe_name == project)
                        .map(|p| p.name)
                })
                .unwrap_or_else(|| project.to_string()),
        };
        let id = match self.game_for(&super::addgame::clean_name(&title), &planned) {
            Ok(id) => id,
            Err(why) => return (None, Outcome::Failed(why)),
        };
        let done = (|| -> Result<Option<String>, String> {
            let t = self.target(&id)?;
            let mut installed = self.run(&kind, &found, &t, None, progress)?;
            if zip.is_none() {
                installed.project_id = Some(project.to_string());
                installed.version_id = Some(version.to_string());
            }
            installed.save(&t.dir).map_err(|e| e.to_string())?;
            Ok(self.finish(&id, &t))
        })();
        match done {
            Ok(note) => {
                if let PlanKind::Cf(_, _, file) = &kind
                    && zip.is_none()
                {
                    lock(&self.sources.cf_zips).remove(version);
                    let _ = std::fs::remove_file(file);
                }
                (Some(id), note.map_or(Outcome::Done, Outcome::Note))
            }
            Err(why) => {
                let _ = self.instances.remove(&id);
                (None, Outcome::Failed(why))
            }
        }
    }

    /// A CurseForge pack zip picked in Import: installed as a new game (no origin: no updates).
    pub(crate) fn src_import_cf(
        &self,
        path: &Path,
        progress: &dyn Fn(ModProgress),
    ) -> (Option<String>, Outcome) {
        if self.sources.cf.is_none() {
            return (None, Outcome::Failed(self.cf().err().unwrap_or_default()));
        }
        self.install_planned(PackSource::CurseForge, "", "", Some(path), progress)
    }

    /// Newer versions of the games' CurseForge and ATLauncher packs.
    pub(crate) fn src_updates(&self, out: &mut Vec<PackUpdate>) {
        for id in instance::list(&self.layout).unwrap_or_default() {
            let Ok(t) = self.target(&id) else { continue };
            let Some(old) = Installed::load(&t.dir) else {
                continue;
            };
            let (Some(project), Some(have)) = (old.project_id.clone(), old.version_id.clone())
            else {
                continue;
            };
            let newer = match old.source {
                Source::Modrinth => continue,
                Source::CurseForge => {
                    let Ok(cf) = self.cf() else { continue };
                    let Ok(n) = self.cf_id(&project) else {
                        continue;
                    };
                    let loader = match self.loader_of(&id) {
                        Some(l) => l,
                        None => continue,
                    };
                    let files = self
                        .rt
                        .block_on(cf.project_files(n, Some(&t.minecraft), Some(loader), 10))
                        .unwrap_or_default();
                    let have_date = (files.iter().find(|f| f.id.to_string() == have))
                        .map(|f| f.file_date.clone());
                    (files.iter())
                        .filter(|f| f.release_type == 1 && f.is_available)
                        .find(|f| {
                            f.id.to_string() != have
                                && have_date.as_ref().is_none_or(|d| f.file_date > *d)
                        })
                        .map(cf_version)
                }
                Source::AtLauncher => {
                    let Ok(Some(p)) = self.rt.block_on(self.sources.atl.pack(&project)) else {
                        continue;
                    };
                    (p.versions.first())
                        .filter(|v| v.version != have && v.minecraft == t.minecraft)
                        .map(|v| PackVersion {
                            id: v.version.clone(),
                            number: v.version.clone(),
                            minecraft: vec![v.minecraft.clone()],
                            installable: true,
                            loaders: Vec::new(),
                            date: day(v.published),
                            beta: false,
                        })
                }
            };
            if let Some(version) = newer {
                out.push(PackUpdate {
                    instance: id.clone(),
                    version,
                });
            }
        }
    }

    fn loader_of(&self, id: &str) -> Option<LoaderType> {
        let cfg = instance::load(&self.layout, id).ok()?;
        if cfg.neoforge.is_some() {
            return Some(LoaderType::NeoForge);
        }
        if cfg.forge.is_some() {
            return Some(LoaderType::Forge);
        }
        match cfg.loader {
            instance::LoaderKind::Quilt => Some(LoaderType::Quilt),
            _ if cfg.fabric_loader.is_some() => Some(LoaderType::Fabric),
            _ => None,
        }
    }

    /// Game `instance` (a CurseForge or ATLauncher pack) to pack version `version`: the content snapshot first, the
    /// same Minecraft and loader only, [`Outcome::NeedFiles`] while the player's files are missing.
    pub(crate) fn src_update(
        &self,
        instance: &str,
        old: Installed,
        version: &str,
        progress: &dyn Fn(ModProgress),
    ) -> Outcome {
        let source = match old.source {
            Source::CurseForge => PackSource::CurseForge,
            Source::AtLauncher => PackSource::AtLauncher,
            Source::Modrinth => return Outcome::Failed("Modrinth".into()),
        };
        let project = old.project_id.clone().unwrap_or_default();
        let t = match self.target(instance) {
            Ok(t) => t,
            Err(why) => return Outcome::Failed(why),
        };
        progress(ModProgress { done: 0, total: 0 });
        let (planned, kind) = match self.plan(source, &project, version, None) {
            Ok(p) => p,
            Err(why) => return Outcome::Failed(why),
        };
        if let Err(why) = self.same_game(instance, &t, &planned) {
            return Outcome::Failed(why);
        }
        // The game's loader version follows the pack's (installed at the next Play): checked now, saved only once
        // the update is in (waiting for the player's files or a failed update keep the old loader).
        let follow = match pack_loader(&planned.loader) {
            (loader, Some(want)) => match self.pack_loader_of(instance, loader, want) {
                Ok(v) => Some((loader, v)),
                Err(why) => return Outcome::Failed(why),
            },
            _ => None,
        };
        let (infos, found) = self.manual_infos(&planned.manual);
        if infos.iter().any(|i| !i.found) {
            return Outcome::NeedFiles(infos);
        }
        let found: Vec<PathBuf> = found.into_iter().flatten().collect();
        // The content as it was, for „Przywróć stan sprzed aktualizacji” and a failure.
        let _ = pgl_core::modrinth::snapshot::take(&t, "modpack update");
        let done = (|| -> Result<Option<String>, String> {
            let mut installed = match self.run(&kind, &found, &t, Some(&old), progress) {
                Ok(i) => i,
                Err(e) => {
                    let _ = pgl_core::modrinth::snapshot::restore(&t);
                    return Err(e);
                }
            };
            installed.project_id = Some(project.clone());
            installed.version_id = Some(version.to_string());
            installed.save(&t.dir).map_err(|e| e.to_string())?;
            if let Some((l, v)) = &follow {
                self.save_pack_loader(instance, *l, v)?;
            }
            Ok(self.finish(instance, &t))
        })();
        if let PlanKind::Cf(_, _, file) = &kind {
            lock(&self.sources.cf_zips).remove(version);
            let _ = std::fs::remove_file(file);
        }
        match done {
            Ok(note) => note.map_or(Outcome::Done, Outcome::Note),
            Err(why) => Outcome::Failed(why),
        }
    }

    /// An update keeps the game's Minecraft and loader: another one is a new game.
    fn same_game(&self, instance: &str, t: &Target, planned: &Planned) -> Result<(), String> {
        if planned.minecraft != t.minecraft {
            return Err(self.say(
                "Ta wersja paczki jest dla innego Minecrafta – dodaj ją jako nową grę.",
                "That pack version is for another Minecraft – add it as a new game.",
            ));
        }
        let cfg = instance::load(&self.layout, instance).map_err(|e| e.to_string())?;
        let quilt = cfg.loader == instance::LoaderKind::Quilt;
        let same = match &planned.loader {
            L::Fabric(_) => cfg.fabric_loader.is_some() && !quilt,
            L::Quilt(_) => quilt,
            L::NeoForge(_) => cfg.neoforge.is_some(),
            L::Vanilla => {
                cfg.fabric_loader.is_none() && cfg.neoforge.is_none() && cfg.forge.is_none()
            }
            L::Forge(_) => cfg.forge.is_some(),
        };
        if !same {
            return Err(self.say(
                "Ta wersja paczki jest dla innego loadera – dodaj ją jako nową grę.",
                "That pack version is for another loader – add it as a new game.",
            ));
        }
        Ok(())
    }

    /// A CurseForge picture (logo, screenshot) for a hit or a pack's page.
    pub(crate) fn src_picture(&self, url: &str, max: u64) -> Option<Vec<u8>> {
        // ATLauncher's: only a picture its file list names, against that list's sha1 and size (in every build, not
        // only one with CurseForge's key).
        let atl = (lock(&self.sources.atl_pictures).as_ref())
            .and_then(|(_, map)| map.values().find(|p| p.url == url).cloned());
        if let Some(p) = atl {
            return (self.rt.block_on(self.sources.atl.picture(&p)))
                .map_err(|e| self.picture_failed(&format!("atlauncher: picture: {e}")))
                .ok();
        }
        // Any other address (a Modrinth icon that failed on Mody's side) is not CurseForge's: none, and no log line.
        let cf = (self.sources.cf.as_ref()).filter(|cf| cf.picture_host_allows(url))?;
        (self.rt.block_on(cf.picture(url, max)))
            .map_err(|e| self.picture_failed(&format!("curseforge: picture: {e}")))
            .ok()
    }

    /// A list's picture that could not be had, in `launcher.log`: the first of each list only (a list of 25 rows
    /// whose host is down is one line). The row shows no picture.
    fn picture_failed(&self, line: &str) {
        if !self.sources.picture_logged.swap(true, Ordering::Relaxed) {
            crate::diag::launcher_log_line(&self.layout, line);
        }
    }

    /// Whether CurseForge is offered in this build.
    pub(crate) fn src_has_curseforge(&self) -> bool {
        self.sources.cf.is_some()
    }
}

/// The launcher's loader and the version a CurseForge or ATLauncher pack names (none: vanilla).
fn pack_loader(l: &L) -> (Loader, Option<&str>) {
    match l {
        L::Vanilla => (Loader::Vanilla, None),
        L::Fabric(v) => (Loader::Fabric, Some(v)),
        L::Quilt(v) => (Loader::Quilt, Some(v)),
        L::NeoForge(v) => (Loader::NeoForge, Some(v)),
        L::Forge(v) => (Loader::Forge, Some(v)),
    }
}

/// A source's plan with what its install needs.
enum PlanKind {
    Cf(Box<cfpack::Pack>, Box<cfpack::Plan>, PathBuf),
    Atl(Box<atlauncher::Configs>, Box<atlauncher::Plan>, String),
}

/// CurseForge pack zips an earlier run kept for a preview or an install that waited for the player's files: removed
/// (CurseForge's terms: nothing of theirs is kept beyond the session).
pub fn sweep(root: &Path) {
    let Ok(dir) = std::fs::read_dir(root) else {
        return;
    };
    let ours = format!(".pgl-cf-{}-", std::process::id());
    for e in dir.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with(".pgl-cf-")
            && name.ends_with(".zip")
            && !name.starts_with(&ours)
            && e.file_type().is_ok_and(|t| t.is_file())
        {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// „Pobierz ręcznie” on a desktop: a file's page in the browser (`https://` on CurseForge's or ATLauncher's pages,
/// or a mod's own site an ATLauncher pack names; `xdg-open` only, never a shell).
pub fn open_link(url: &str) -> Outcome {
    if !url.starts_with("https://") || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Outcome::Failed(format!("{url}: not an https address"));
    }
    match std::process::Command::new("xdg-open")
        .arg(url)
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
    use super::super::LangCell;
    use super::super::addgame::{GameSource, RealGames};
    use super::super::fake::FakeVersions;
    use super::super::instances::{GameDirs, GameInstances};
    use super::*;
    use crate::i18n::Lang;
    use pgl_core::download::Hash;
    use pgl_core::{ClientOpts, Endpoints, Layout};
    use std::sync::Arc;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn md5(b: &[u8]) -> String {
        Hash::Md5(String::new()).digest(b)
    }

    async fn serve(server: &MockServer, at: &str, body: Vec<u8>) {
        Mock::given(method("GET"))
            .and(path(at))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
            .mount(server)
            .await;
    }

    /// An icon Mody could not give (a Modrinth address) is never asked of CurseForge nor logged as its failure, in a
    /// build with CurseForge's key too.
    #[test]
    fn another_hosts_icon_is_not_curseforges_failure() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path().join("data"));
        let (ep, opts) = (Endpoints::default(), ClientOpts::default());
        let lang = Arc::new(LangCell::new(Lang::En));
        let cf = pgl_core::curseforge::CurseForge::new(&ep, opts, pgl_core::Secret::new("key"));
        let games = RealGames::with_api(
            GameDirs::core(layout.clone()),
            Arc::new(GameInstances::new(
                GameDirs::core(layout.clone()),
                lang.clone(),
            )),
            Arc::new(FakeVersions::default()),
            lang,
            None,
            pgl_core::modrinth::Modrinth::new(&ep, opts).unwrap(),
        )
        .unwrap()
        .with_sources(Sources::new(
            Some(cf.unwrap()),
            AtLauncher::new(&ep, opts).unwrap(),
        ));
        assert!(games.has_curseforge());
        assert!(
            games
                .icon("https://cdn.modrinth.com/data/AANobbMI/icon.png")
                .is_none()
        );
        assert!(!layout.logs().join("launcher.log").exists());
    }

    /// Dodaj grę → ATLauncher: the search reads the one list, the page the pack's versions; an install with a file
    /// the player downloads makes no game and names it with its page; once it is in Downloads the same install makes
    /// the game (the server mod from ATLauncher's host, the player's copy checked), recorded as ATLauncher's.
    #[test]
    fn an_atlauncher_pack_waits_for_the_players_file_then_installs() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path().join("data"));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let server = rt.block_on(MockServer::start());
        let env = |data: serde_json::Value| {
            serde_json::to_vec(
                &serde_json::json!({"error": false, "code": 200, "message": null, "data": data}),
            )
            .unwrap()
        };
        let mods = serde_json::json!([
            {"name": "Sodium", "version": "1", "url": "packs/Tiny/files/Sodium.jar", "file": "Sodium.jar",
             "download": "server", "md5": md5(b"sodium jar"), "filesize": 10, "type": "mods", "client": true,
             "optional": false, "authors": ["jellysquid3"]},
            {"name": "Hand", "version": "1", "url": "https://www.curseforge.com/minecraft/mc-mods/hand/files/1",
             "file": "Hand.jar", "download": "browser", "md5": md5(b"hand jar"), "filesize": 8, "type": "mods",
             "client": true, "optional": false,
             "website": "https://www.curseforge.com/minecraft/mc-mods/hand", "authors": ["Someone"]}
        ]);
        // ATLauncher's pictures are 266×150 banners.
        let banner = {
            let img = image::RgbaImage::from_pixel(266, 150, image::Rgba([200, 30, 30, 255]));
            let mut out = std::io::Cursor::new(Vec::new());
            img.write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        let sha1 = |b: &[u8]| pgl_core::download::Hash::Sha1(String::new()).digest(b);
        let configs = serde_json::json!({
            "version": "1.0.0", "minecraft": "1.20.1", "noConfigs": true,
            "loader": {"type": "fabric", "metadata": {"minecraft": "1.20.1", "loader": "0.16.7"}},
            "mods": mods
        });
        rt.block_on(async {
            serve(
                &server,
                "/packs/simple",
                env(serde_json::json!([
                    {"id": 1, "name": "Tiny Pack", "safeName": "Tiny", "type": "public"},
                    {"id": 2, "name": "Other", "safeName": "Other", "type": "public"}
                ])),
            )
            .await;
            serve(
                &server,
                "/pack/Tiny",
                env(serde_json::json!({"id": 1, "name": "Tiny Pack", "safeName": "Tiny", "type": "public",
                    "description": "<p>Small.</p>",
                    "versions": [{"version": "1.0.0", "minecraft": "1.20.1", "published": 1730036692}]})),
            )
            .await;
            serve(
                &server,
                "/packs/Tiny/versions/1.0.0/Configs.json",
                serde_json::to_vec(&configs).unwrap(),
            )
            .await;
            serve(&server, "/packs/Tiny/files/Sodium.jar", b"sodium jar".to_vec()).await;
            serve(
                &server,
                "/launcher/json/files.json",
                serde_json::to_vec(&serde_json::json!([
                    {"name": "tiny.png", "folder": "images", "size": banner.len(), "sha1": sha1(&banner)},
                    {"name": "other.png", "folder": "images", "size": 5, "sha1": sha1(b"other")}
                ]))
                .unwrap(),
            )
            .await;
            serve(&server, "/launcher/images/tiny.png", banner.clone()).await;
            serve(&server, "/launcher/images/other.png", b"wrong".to_vec()).await;
        });
        let ep = Endpoints::all(&server.uri());
        let opts = ClientOpts { allow_http: true };
        let lang = Arc::new(LangCell::new(Lang::En));
        let games = Arc::new(
            RealGames::with_api(
                GameDirs::core(layout.clone()),
                Arc::new(GameInstances::new(
                    GameDirs::core(layout.clone()),
                    lang.clone(),
                )),
                Arc::new(FakeVersions::default()),
                lang,
                None,
                pgl_core::modrinth::Modrinth::new(&ep, opts).unwrap(),
            )
            .unwrap()
            .with_sources(Sources::new(None, AtLauncher::new(&ep, opts).unwrap())),
        );
        assert!(!games.has_curseforge());
        // CurseForge without a key: not offered, and asked anyway it says so.
        assert!(
            games
                .search(PackSource::CurseForge, "", None, false, 0)
                .is_err()
        );

        let hits = games
            .search(PackSource::AtLauncher, "tiny", None, false, 0)
            .unwrap();
        assert_eq!(hits.total, 1);
        assert_eq!(hits.hits[0].id, "atl:Tiny");
        // ATLauncher publishes no counts: none, never a 0; its picture is the one its file list names, drawn whole
        // (letterboxed, the banner's top and bottom rows transparent), in a build without CurseForge's key too.
        assert_eq!(hits.hits[0].downloads, None);
        let url = hits.hits[0].icon.clone().expect("the pack's picture");
        assert!(url.ends_with("/launcher/images/tiny.png"), "{url}");
        // The list's icon is asked as every hit's is (`Request::Icon`): Mody's client has none of another host
        // (here the samples', which refuse every address but their own, as Modrinth's client does), so the pack
        // source answers it.
        let services = super::super::Services {
            games: games.clone(),
            ..super::super::Services::fake()
        };
        let answered = services.serve(super::super::Request::Icon { url: url.clone() });
        let [
            super::super::Event::Icon {
                icon: Some(icon), ..
            },
        ] = &answered[..]
        else {
            panic!("no picture for the list's row: {answered:?}");
        };
        assert_eq!(icon.bgra[3], 0, "the top row is padding");
        let mid = ((icon.size / 2) * icon.size * 4) as usize;
        assert_eq!(&icon.bgra[mid..mid + 4], &[30, 30, 200, 255]);
        // A picture that does not match its sha1 is not shown and leaves one line in launcher.log for the list,
        // not one a row; the next list may log again.
        let log =
            || std::fs::read_to_string(layout.logs().join("launcher.log")).unwrap_or_default();
        let all = games
            .search(PackSource::AtLauncher, "", None, false, 0)
            .unwrap();
        let other = (all.hits.iter())
            .find(|h| h.id == "atl:Other")
            .and_then(|h| h.icon.clone())
            .expect("Other's picture is listed");
        assert!(games.icon(&other).is_none());
        assert!(games.icon(&other).is_none());
        assert_eq!(
            log().matches("atlauncher: picture:").count(),
            1,
            "{}",
            log()
        );
        assert!(log().contains("sha1"), "{}", log());
        games
            .search(PackSource::AtLauncher, "", None, false, 0)
            .unwrap();
        assert!(games.icon(&other).is_none());
        assert_eq!(
            log().matches("atlauncher: picture:").count(),
            2,
            "{}",
            log()
        );
        // The installed game wears the same picture (kept as a Modrinth pack's icon); CurseForge's never.
        let worn = games.modpack_icon("atl:Tiny").expect("the game's icon");
        assert_eq!(worn.meta.project, "atl:Tiny");
        assert_eq!(worn.meta.url, url);
        assert!(games.modpack_icon("cf:100001").is_none());
        let page = games.page("atl:Tiny").unwrap();
        assert_eq!(page.icon.as_deref(), Some(url.as_str()));
        assert_eq!(page.source, PackSource::AtLauncher);
        assert_eq!(page.versions[0].id, "1.0.0");
        assert_eq!(page.versions[0].date, "2024-10-27");
        assert_eq!(page.about, "Small.");
        let items = games.contents("atl:Tiny", "1.0.0").unwrap();
        assert!(
            items.iter().any(|i| i.name == "Sodium (jellysquid3)"),
            "{items:?}"
        );

        let (id, outcome) = games.install("atl:Tiny", "1.0.0", &|_| {});
        assert_eq!(id, None, "nothing made while a file is missing");
        let Outcome::NeedFiles(files) = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "Hand");
        assert!(!files[0].found);
        // The exact file's page, not the project's.
        assert_eq!(
            files[0].page,
            "https://www.curseforge.com/minecraft/mc-mods/hand/files/1"
        );
        assert!(instance::list(&layout).unwrap_or_default().is_empty());

        // The player's download (another name, the same bytes) in Downloads.
        let downloads = layout.root().join("exports");
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::write(downloads.join("hand-1.20.1.jar"), b"hand jar").unwrap();
        assert!(games.manual("atl:Tiny", "1.0.0").unwrap()[0].found);
        let (id, outcome) = games.install("atl:Tiny", "1.0.0", &|_| {});
        let id = id.unwrap_or_else(|| panic!("{outcome:?}"));
        let t = games.target(&id).unwrap();
        assert_eq!(
            std::fs::read(t.game_dir.join("mods/Sodium.jar")).unwrap(),
            b"sodium jar"
        );
        assert_eq!(
            std::fs::read(t.game_dir.join("mods/Hand.jar")).unwrap(),
            b"hand jar"
        );
        let installed = Installed::load(&t.dir).unwrap();
        assert_eq!(installed.source, Source::AtLauncher);
        assert_eq!(installed.project_id.as_deref(), Some("Tiny"));
        assert_eq!(installed.version_id.as_deref(), Some("1.0.0"));
        let cfg = instance::load(&layout, &id).unwrap();
        assert_eq!(cfg.title.as_deref(), Some("Tiny Pack"));
        // The Fabric loader the pack names (as Prism; not the newest, 0.17.3).
        assert_eq!(cfg.fabric_loader.as_deref(), Some("0.16.7"));
        // Up to date: no update offered.
        assert!(games.updates().unwrap().is_empty());

        // Every loader's pack gets the version it names; one its list lacks fails plainly, never another instead.
        let made = |loader, want| {
            let id = games.new_pack_game("P", "1.20.1", loader, Some(want))?;
            Ok::<_, String>(instance::load(&layout, &id).unwrap())
        };
        let q = made(Loader::Quilt, "0.26.0").unwrap();
        assert_eq!(
            (q.fabric_loader.as_deref(), q.loader),
            (Some("0.26.0"), instance::LoaderKind::Quilt)
        );
        let f = made(Loader::Forge, "47.2.0").unwrap();
        assert_eq!(
            (f.forge.as_deref(), f.fabric_loader.as_deref()),
            (Some("1.20.1-47.2.0"), None)
        );
        let err = made(Loader::Fabric, "9.9.9").unwrap_err();
        assert!(err.contains("9.9.9"), "{err}");
        // An update follows the pack's loader version (installed at the next Play).
        games
            .follow_pack_loader(&id, Loader::Fabric, "0.16.9")
            .unwrap();
        assert_eq!(
            instance::load(&layout, &id)
                .unwrap()
                .fabric_loader
                .as_deref(),
            Some("0.16.9")
        );
        assert!(
            games
                .follow_pack_loader(&id, Loader::Fabric, "9.9.9")
                .is_err()
        );
        assert_eq!(
            instance::load(&layout, &id)
                .unwrap()
                .fabric_loader
                .as_deref(),
            Some("0.16.9")
        );

        // An update to a version on Fabric 0.16.8 that names one more file to download by hand: while it waits for the
        // player's file the game keeps its loader; once the update is in, the loader is the pack's.
        let mut mods2 = mods.as_array().unwrap().clone();
        mods2.push(serde_json::json!(
            {"name": "Extra", "version": "1", "url": "https://www.curseforge.com/minecraft/mc-mods/extra/files/2",
             "file": "Extra.jar", "download": "browser", "md5": md5(b"extra jar"), "filesize": 9, "type": "mods",
             "client": true, "optional": false, "authors": ["Someone"]}
        ));
        let configs2 = serde_json::json!({
            "version": "1.1.0", "minecraft": "1.20.1", "noConfigs": true,
            "loader": {"type": "fabric", "metadata": {"minecraft": "1.20.1", "loader": "0.16.8"}},
            "mods": mods2
        });
        rt.block_on(serve(
            &server,
            "/packs/Tiny/versions/1.1.0/Configs.json",
            serde_json::to_vec(&configs2).unwrap(),
        ));
        let loader = || instance::load(&layout, &id).unwrap().fabric_loader;
        let outcome = games.update(&id, "1.1.0", &|_| {});
        assert!(matches!(outcome, Outcome::NeedFiles(_)), "{outcome:?}");
        assert_eq!(
            loader().as_deref(),
            Some("0.16.9"),
            "unchanged while waiting"
        );
        std::fs::write(downloads.join("extra.jar"), b"extra jar").unwrap();
        let outcome = games.update(&id, "1.1.0", &|_| {});
        assert!(
            matches!(outcome, Outcome::Done | Outcome::Note(_)),
            "{outcome:?}"
        );
        assert_eq!(loader().as_deref(), Some("0.16.8"));
    }

    #[test]
    fn ids_name_their_source() {
        assert_eq!(split("cf:100001"), (PackSource::CurseForge, "100001"));
        assert_eq!(split("atl:Tiny"), (PackSource::AtLauncher, "Tiny"));
        assert_eq!(split("nJ2Rn3SV"), (PackSource::Modrinth, "nJ2Rn3SV"));
        assert_eq!(day(1730036692), "2024-10-27");
        assert_eq!(day(0), "1970-01-01");
    }

    #[test]
    fn an_earlier_runs_pack_zips_are_swept() {
        let d = tempfile::tempdir().unwrap();
        let old = d.path().join(".pgl-cf-1-200102.zip");
        let mine = d
            .path()
            .join(format!(".pgl-cf-{}-1.zip", std::process::id()));
        let other = d.path().join("keep.zip");
        for f in [&old, &mine, &other] {
            std::fs::write(f, b"z").unwrap();
        }
        sweep(d.path());
        assert!(!old.exists() && mine.exists() && other.exists());
    }

    #[test]
    fn only_https_links_open() {
        assert!(matches!(open_link("http://x"), Outcome::Failed(_)));
        assert!(matches!(open_link("https://a b"), Outcome::Failed(_)));
        assert!(matches!(open_link("file:///etc"), Outcome::Failed(_)));
    }
}
