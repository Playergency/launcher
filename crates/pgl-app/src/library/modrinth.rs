//! The real Mody screen: the content of the game folder Play starts, and Modrinth to add to it
//! (`pgl_core::modrinth`). Served off the UI thread (every call but none is quick: a scan hashes
//! the files, the rest is the network); this service owns a small tokio runtime for core's async
//! calls. One change at a time ([`ModrinthMods::write`]): each of core's changes is a scan, the
//! files, then the record, and two at once would lose entries of the record.
//!
//! The record and the folders: each call names its instance; its game folder comes from
//! [`GameDirs`] (core's `instances/<id>/.minecraft`, the dev build's kept session's
//! `home/minecraft`) and the record lies beside that folder. The game version and loader are read
//! from the instance's `instance.toml` at each call (Wersja gry changes them).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use pgl_core::modcheck::{self, Finding};
use pgl_core::modrinth::{
    self, InstallPlan, Modrinth, Planned, Problem, SearchQuery, Target, Update, solve,
};
use pgl_core::{ClientOpts, Endpoints, Layout, instance};

use super::instances::GameDirs;
use super::{
    ContentKind, HitPage, ICON_PX, Icon, InstalledMod, LangCell, Loader, ModFix, ModHit, ModPlan,
    ModProgress, ModSource, ModUpdate, Modpack, Outcome, PackItem, PlanLine, RemoveInfo, Text,
    loaded,
};
use crate::i18n::Lang;

/// Hits per page.
pub const PAGE: u32 = 20;

/// A plan kept between the question and its answer.
struct Kept {
    plan: InstallPlan,
    /// What the offer (Iris for a shader pack) would install.
    offer: Option<InstallPlan>,
}

pub struct ModrinthMods {
    dirs: GameDirs,
    layout: Layout,
    api: Modrinth,
    /// Game files for a pack's version move (`pgl_core::packmove`).
    ctx: pgl_core::Ctx,
    rt: tokio::runtime::Runtime,
    lang: Arc<LangCell>,
    plans: Mutex<HashMap<u64, Kept>>,
    next: AtomicU64,
    /// The last update check, for „Aktualizuj”, and the instance it was made for.
    updates: Mutex<(String, Vec<Update>)>,
    write: Mutex<()>,
    /// The instances whose old record's fill was tried in this run (once each: offline it is not
    /// asked on every listing).
    filled: Mutex<std::collections::HashSet<String>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ModrinthMods {
    pub fn new(
        dirs: GameDirs,
        ep: &Endpoints,
        opts: ClientOpts,
        lang: Arc<LangCell>,
    ) -> Result<Self, String> {
        let api = Modrinth::new(ep, opts).map_err(|e| e.to_string())?;
        let ctx = pgl_core::Ctx::new(dirs.layout().clone(), ep.clone(), opts)
            .map_err(|e| e.to_string())?;
        // Its own two workers: the screens' requests run on several background threads at once.
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("pgl-modrinth")
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            layout: dirs.layout().clone(),
            dirs,
            api,
            ctx,
            rt,
            lang,
            plans: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
            updates: Mutex::new((String::new(), Vec::new())),
            write: Mutex::new(()),
            filled: Mutex::new(Default::default()),
        })
    }

    /// [`ModService::recover_move`] under the write lock; the error text when the game's folder is not whole.
    fn recover_move_locked(&self, instance: &str) -> Result<(), String> {
        match pgl_core::packmove::recover(&self.layout, instance) {
            Ok(Some(done)) => eprintln!(
                "modrinth: {instance}: a killed version move {}",
                if done { "finished" } else { "undone" }
            ),
            Ok(None) => {}
            Err(e) => {
                eprintln!("modrinth: {instance}: a killed version move not recovered: {e}");
                if matches!(e, pgl_core::Error::HalfMoved { .. }) {
                    return Err(self.failed(&e));
                }
            }
        }
        Ok(())
    }

    fn say(&self, pl: &str, en: &str) -> String {
        match self.lang.get() {
            Lang::Pl => pl.into(),
            Lang::En => en.into(),
        }
    }

    /// After „Przywróć stan sprzed aktualizacji”: when the change after the snapshot moved the game to another
    /// Minecraft (a pack's update across versions), the game goes back to the versions the restored content ran on
    /// (`snapshot::game_was`) and the answer says so, with the way to the worlds' copies.
    fn restore_versions(&self, instance: &str, t: &modrinth::Target) -> Outcome {
        let Some(was) = modrinth::snapshot::game_was(&t.dir) else {
            return Outcome::Done;
        };
        let Ok(cfg) = instance::load(&self.layout, instance) else {
            return Outcome::Done;
        };
        if cfg.minecraft == was.minecraft {
            return Outcome::Done;
        }
        let now = cfg.minecraft.clone();
        let back = instance::InstanceConfig {
            minecraft: was.minecraft.clone(),
            loader: was.loader,
            fabric_loader: was.fabric_loader,
            neoforge: was.neoforge,
            forge: was.forge,
            ..cfg
        };
        if let Err(e) = instance::save(&self.layout, &back) {
            return Outcome::Failed(self.failed(&e));
        }
        // The game is that version of its pack again (the newer one is offered again).
        if let Err(e) = modrinth::snapshot::restore_pack_record(&t.dir) {
            return Outcome::Failed(self.failed(&e));
        }
        Outcome::Note(self.say(
            &format!(
                "Przywrócono stan sprzed aktualizacji: gra wróciła na Minecraft {}. Świat otwarty już w {now} przywrócisz z kopii: Światy → Kopie.",
                was.minecraft
            ),
            &format!(
                "The state from before the update is back: the game is on Minecraft {} again. A world already opened in {now} comes back from its copy: Worlds → Backups.",
                was.minecraft
            ),
        ))
    }

    fn failed(&self, e: &pgl_core::Error) -> String {
        if let pgl_core::Error::SolverBudget { mib, secs } = e {
            return match self.lang.get() {
                Lang::Pl => format!(
                    "Szukanie działającej wersji przerwane po {mib}\u{a0}MB i\u{a0}{secs}\u{a0}s: zmień mniej modów naraz \
                     albo wyłącz jeden z\u{a0}nich. Nic nie zostało zmienione."
                ),
                Lang::En => format!(
                    "Looking for a working version stopped after {mib} MB and {secs} s: change fewer mods at once \
                     or disable one of them. Nothing was changed."
                ),
            };
        }
        if let pgl_core::Error::HalfMoved { .. } = e {
            return crate::i18n::t(self.lang.get(), crate::i18n::Str::ErrHalfMoved).to_string();
        }
        if let pgl_core::Error::Incompatible { by, other } = e {
            return format!(
                "{by} {}{other}{}",
                self.say("nie działa z\u{a0}", "does not work with "),
                self.say(
                    ", a\u{a0}żadna starsza wersja żadnego z\u{a0}nich tego nie naprawia.",
                    ", and no older version of either fixes it."
                )
            );
        }
        format!(
            "{}: {e}",
            self.say("Modrinth: nie udało się", "Modrinth: failed")
        )
    }

    /// `name`'s game folder and versions, as core's operations see them.
    fn target(&self, name: &str) -> Result<Target, String> {
        let cfg = instance::load(&self.layout, name).map_err(|_| {
            self.say(
                "Gra nie jest jeszcze zainstalowana: wybierz Graj, a potem wróć tutaj.",
                "The game is not installed yet: choose Play, then come back here.",
            )
        })?;
        let game_dir = self.dirs.game(name)?;
        let dir = (game_dir.parent())
            .map(PathBuf::from)
            .unwrap_or_else(|| game_dir.clone());
        let mut t = Target::new(dir, cfg.minecraft.clone(), false);
        t.game_dir = game_dir;
        t.java = pgl_core::modcheck::env_for(&self.layout, name).java;
        // Fabric, Quilt (it runs Fabric's mods too) or NeoForge, read as core reads it.
        t.set_loader(&self.layout, &cfg);
        Ok(t)
    }

    /// The automatic loader fix of game `name` (`pgl_core::loaderfit`): its loader's list from that loader's meta, its
    /// mods read from its folder. `None` when the list cannot be read (offline) or the game's own version fits.
    fn loader_fix(&self, name: &str) -> Option<ModFix> {
        let cfg = instance::load(&self.layout, name).ok()?;
        let list = (self.rt)
            .block_on(pgl_core::loaderfit::versions(&self.ctx, &cfg))
            .ok()?;
        let game_dir = self.dirs.game(name).ok()?;
        let fit = pgl_core::loaderfit::fit(&self.layout, &cfg, &game_dir, &list)?;
        super::loaderpick::fix_of(&fit)
    }

    /// Shader packs on a NeoForge game run only where Iris has a NeoForge build (Modrinth's own data, asked once per
    /// list: 26.3 had one, 26.4 none). `None` when they can be added (or Modrinth cannot be asked: the
    /// search itself then says so).
    fn no_shader_loader(&self, target: &Target, kind: ContentKind) -> Option<String> {
        if kind == ContentKind::Shader && target.forge && target.shader_loader.is_none() {
            return Some(self.say(
                "Shadery z\u{a0}Modrinth działają z\u{a0}Iris, a Iris nie ma wersji dla Forge. Mody działają.",
                "Shader packs from Modrinth run with Iris, and Iris has no Forge build. Mods work.",
            ));
        }
        if kind != ContentKind::Shader || !target.neoforge {
            return None;
        }
        let ready = (self.rt).block_on(modrinth::shader_loader_ready(&self.api, target));
        (!ready.unwrap_or(true)).then(|| {
            self.say(
                &format!(
                    "Iris nie ma jeszcze wersji dla NeoForge na Minecraft {mc}: shadery ruszą, gdy ją wyda. \
                     Mody działają.",
                    mc = target.minecraft
                ),
                &format!(
                    "Iris has no NeoForge build for Minecraft {mc} yet: shader packs run once it has one. \
                     Mods work.",
                    mc = target.minecraft
                ),
            )
        })
    }

    /// Why Modrinth can add nothing of `kind` to this game, in the player's words: mods and shaders
    /// need a mod loader, Fabric, Quilt or NeoForge (a vanilla game, and every version before 1.14,
    /// Beta and Alpha, has none); resource packs came with 1.6.1 (before it the game has texture packs).
    fn refusal(&self, target: &Target, kind: ContentKind) -> Option<String> {
        match kind {
            ContentKind::Mod | ContentKind::Shader if !target.modded() => Some(self.say(
                "Ta gra jest bez Fabric, więc nie da się do niej dodać modów ani shaderów. Fabric działa \
                 od Minecraft 1.14: na starszej wersji (także Beta i\u{a0}Alpha) gra jest czysta.",
                "This game has no Fabric, so mods and shaders cannot be added to it. Fabric runs from \
                 Minecraft 1.14 on: an older version (Beta and Alpha too) plays vanilla.",
            )),
            ContentKind::ResourcePack
                if !pgl_core::modrinth::resource_packs_supported(&target.minecraft) =>
            {
                Some(self.say(
                    "Ta wersja gry ma jeszcze paczki tekstur, nie paczki zasobów (te są od 1.6.1), \
                     więc z\u{a0}Modrinth nic tu nie pasuje.",
                    "This game version still has texture packs, not resource packs (those came with \
                     1.6.1), so nothing from Modrinth fits here.",
                ))
            }
            _ => None,
        }
    }
    /// A ready pack's game: its shader and resource packs are the pack's (applied again at every update), never
    /// switched or ordered here.
    fn ready_pack_refusal(&self, instance: &str) -> Option<Outcome> {
        let ready = instance::load(&self.layout, instance).is_ok_and(|c| c.pack.is_some());
        ready.then(|| {
            Outcome::Failed(self.say(
                "W\u{a0}gotowej paczce shadery i\u{a0}paczki zasobów ustawia paczka.",
                "In a ready pack, its shader and resource packs are set by the pack.",
            ))
        })
    }

    /// Resource pack or shader pack `file` switched on or off in the game's own settings (`pgl_core::packopts`): a
    /// resource pack on top of the list or off it; a shader pack the one in use, or shaders off. A file switched off
    /// by its name (`.disabled`) is switched on as a file first. `Ok(Some(note))`: done, with something to say (a
    /// shader pack chosen in a game without a shader loader yet).
    fn switch_pack(
        &self,
        t: &Target,
        kind: ContentKind,
        file: &str,
        on: bool,
    ) -> Result<Option<String>, String> {
        use pgl_core::packopts::{self as po, Era, ShaderLoader};
        if on {
            modrinth::set_enabled(t, file, true).map_err(|e| self.failed(&e))?;
        }
        match kind {
            ContentKind::ResourcePack => {
                let era = po::era(&t.minecraft);
                if era == Era::TexturePacks {
                    return Err(self.say(
                        "Ta wersja gry ma paczki tekstur, nie paczki zasobów: launcher ich nie włącza.",
                        "This game version has texture packs, not resource packs: the launcher does not switch them.",
                    ));
                }
                po::set_resource_pack(&t.game_dir, era, file, on).map_err(|e| self.failed(&e))?;
                Ok((on && era == Era::Single).then(|| {
                    self.say(
                        "Minecraft 1.6 używa jednej paczki zasobów naraz: ta zastąpiła poprzednią.",
                        "Minecraft 1.6 uses one resource pack at a time: this one replaced the previous one.",
                    )
                }))
            }
            ContentKind::Shader => {
                // The loader as it is now (Iris may have come with this install).
                let found = po::shader_loader_in_folder(&t.folder(ContentKind::Mod));
                let loader = found.unwrap_or(ShaderLoader::Iris);
                let now = po::switched(&t.game_dir, Era::TexturePacks, Some(loader))
                    .map_err(|e| self.failed(&e))?;
                match on {
                    true => po::set_shader(&t.game_dir, loader, Some(file)),
                    // Off only when it is the one in use: another shader pack stays.
                    false if now.shader.as_deref() == Some(file) => {
                        po::set_shader(&t.game_dir, loader, None)
                    }
                    false => Ok(()),
                }
                .map_err(|e| self.failed(&e))?;
                Ok((on && found.is_none()).then(|| {
                    self.say(
                        "Shader jest wybrany, ale ta gra nie ma jeszcze Iris: ruszy, gdy dodasz Iris (Przeglądaj → mody).",
                        "The shader pack is chosen, but this game has no Iris yet: it runs once you add Iris (Browse → mods).",
                    )
                }))
            }
            ContentKind::Mod => Ok(None),
        }
    }

    fn line(p: &Planned) -> PlanLine {
        PlanLine {
            name: p.project.title.clone(),
            version: p.version.version_number.clone(),
            dependency: p.dependency,
        }
    }

    fn problem(&self, p: &Problem) -> String {
        match p {
            Problem::NoCompatibleVersion {
                project,
                required_by,
            } => format!(
                "{required_by} {} {project}{}",
                self.say("potrzebuje", "needs"),
                self.say(
                    ", który nie ma wersji dla tej gry",
                    ", which has no version for this game"
                )
            ),
            Problem::NotFound {
                project,
                required_by,
            } => format!(
                "{required_by} {} {project}{}",
                self.say("potrzebuje", "needs"),
                self.say(
                    ", którego Modrinth nie zna",
                    ", which Modrinth does not know"
                )
            ),
            Problem::UnsupportedKind {
                project,
                project_type,
                required_by,
            } => format!(
                "{required_by} {} {project} ({project_type}){}",
                self.say("potrzebuje", "needs"),
                self.say(
                    ": tego launcher nie instaluje",
                    ": the launcher does not install that"
                )
            ),
            Problem::Incompatible {
                project,
                declared_by,
            } => format!(
                "{declared_by} {}{project}",
                self.say("nie działa z\u{a0}", "does not work with ")
            ),
        }
    }

    /// The plan with its offer's items first (Iris before the shader pack), each project once.
    fn merged(kept: &Kept, with_offer: bool) -> InstallPlan {
        let mut plan = kept.plan.clone();
        if with_offer && let Some(offer) = &kept.offer {
            let mut items = offer.items.clone();
            items.extend(
                (plan.items.into_iter())
                    .filter(|p| !offer.items.iter().any(|o| o.project.id == p.project.id)),
            );
            plan.items = items;
            plan.problems.extend(offer.problems.iter().cloned());
            plan.offers.clear();
        }
        plan
    }

    /// The whole content kept before a batch of changes („Przywróć stan sprzed aktualizacji”); a snapshot
    /// that cannot be made is logged and never blocks the change.
    fn snapshot_before(&self, target: &Target, reason: &str) {
        if let Err(e) = modrinth::snapshot::take(target, reason) {
            eprintln!("modrinth: content snapshot before {reason}: {e}");
        }
    }

    /// What the solver changed, one line each (`None`: nothing, the plan went in as shown).
    fn steps_note(&self, a: &modrinth::Applied) -> Option<String> {
        let mut lines: Vec<String> = Vec::new();
        for st in &a.steps {
            lines.push(match self.lang.get() {
                Lang::Pl => format!(
                    "{}: {} zamiast {} (nowsza nie działa z\u{a0}{})",
                    st.title, st.to, st.from, st.because
                ),
                Lang::En => format!(
                    "{}: {} instead of {} (the newer one does not work with {})",
                    st.title, st.to, st.from, st.because
                ),
            });
        }
        for k in &a.kept {
            lines.push(match self.lang.get() {
                Lang::Pl => format!(
                    "{} {}: pominięta, nie działa z\u{a0}{}",
                    k.title, k.from, k.because
                ),
                Lang::En => format!(
                    "{} {}: skipped, does not work with {}",
                    k.title, k.from, k.because
                ),
            });
        }
        for d in &a.disabled {
            lines.push(format!("{d}: {}", self.say("wyłączony", "disabled")));
        }
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    fn outcome(&self, done: pgl_core::Result<modrinth::Applied>) -> Outcome {
        match done {
            Ok(a) => match self.steps_note(&a) {
                Some(note) => Outcome::Note(note),
                None => Outcome::Done,
            },
            Err(e) => Outcome::Failed(self.failed(&e)),
        }
    }

    /// Installs one project with its dependencies; `Ok(None)` when it is there already.
    async fn install_one(
        &self,
        target: &Target,
        id: &str,
        pins: &modrinth::Pins,
    ) -> pgl_core::Result<Option<modrinth::Applied>> {
        let plan = modrinth::plan_install_pinned(&self.api, target, id, pins).await?;
        if plan.is_blocked() {
            return Err(pgl_core::Error::Unsupported(
                plan.problems
                    .iter()
                    .map(|p| p.to_string())
                    .collect::<Vec<_>>()
                    .join("; "),
            ));
        }
        if plan.items.is_empty() {
            return Ok(None);
        }
        Ok(Some(
            modrinth::apply_install_solved(&self.api, target, &plan, &|_, _| {}).await?,
        ))
    }
}

/// The Modrinth projects whose file is in the game folder now (on or off): the record's items
/// whose file is there. The record alone is not enough: an item whose jar the player deleted by
/// hand stays in it, and a hit marked „zainstalowane” would then be one the plan offers to
/// install. No hashing (a search page would hash every file): a file replaced by hand still counts,
/// and the plan's scan says the rest. Nothing when the record cannot be read.
impl ModrinthMods {
    /// A pinned version Modrinth no longer has.
    fn pin_gone(&self, title: &str) -> String {
        self.say(
            &format!("Wersji z paczki dla {title} nie ma już na Modrinth."),
            &format!("The pack's version of {title} is no longer on Modrinth."),
        )
    }

    /// The strict sync refused: a content folder is a link (review 3).
    fn not_a_folder(&self, dir: &std::path::Path) -> String {
        let d = dir.display();
        self.say(
            &format!("Paczki nie da się wyrównać: {d} jest linkiem, a nie zwykłym folderem gry. Nic nie zostało usunięte."),
            &format!("The pack cannot be put right: {d} is a link, not a plain game folder. Nothing was removed."),
        )
    }

    /// A ready pack that could not be brought exactly to its pins this time.
    fn not_at_pins(&self, plan: &PackSync) -> String {
        let n = plan.missing.len() + plan.behind.len() + plan.extra.len() + plan.disabled.len();
        self.say(
            &format!("Paczka nie jest jeszcze taka, jak ją zaplanowaliśmy ({n} do poprawy); spróbuję przy następnym Graj."),
            &format!("The pack is not as planned yet ({n} to put right); it is tried again on the next Play."),
        )
    }
}

/// A ready pack's install that ended with the folder exactly at its pins says so in the memo
/// (`synced`), so the start's migration knows the folder as the pack's from then on.
fn mark_synced_if_exact(target: &Target, items: &[PackItem]) {
    let Ok(scan) = modrinth::content::scan(target) else {
        return;
    };
    let before = SyncMemo::load(&target.dir);
    let mut memo = before.clone().judged_for(&target.minecraft, items);
    let mut plan = pack_sync_plan(&scan.entries, items);
    plan.missing.retain(|id| !memo.skipped.contains(id));
    if plan.is_empty() {
        memo.at_pins(items_pins(items));
        memo.save_if_changed(&before, &target.dir);
        activate(target, items);
    }
}

/// Note 18: the pack's shader pack and resource packs switched on in the game's settings, once per
/// pin set and choice (`pgl_core::packact`): only for a folder at its pins with every named file
/// installed (else the next Play tries again). A failure is logged and never stops a Play.
fn activate(target: &Target, items: &[PackItem]) {
    let Ok(scan) = modrinth::content::scan(target) else {
        return;
    };
    let file_of = |i: &PackItem| {
        (scan.entries.iter())
            .find(|e| e.enabled && e.item.as_ref().is_some_and(|x| x.project_id == i.id))
            .map(|e| e.file_name.clone())
    };
    let mut act = pgl_core::packact::Activation::default();
    let mut ranked: Vec<(u8, String)> = Vec::new();
    for i in items.iter().filter(|i| i.active.is_some()) {
        let Some(file) = file_of(i) else {
            return;
        };
        match i.kind {
            ContentKind::Shader => {
                act.shader = Some(file);
                act.shader_options = (i.shader_options.iter())
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
            }
            ContentKind::ResourcePack => ranked.push((i.active.unwrap_or(0), file)),
            ContentKind::Mod => {}
        }
    }
    ranked.sort();
    act.resource_packs = ranked.into_iter().map(|(_, f)| f).collect();
    act.options = (items.first().into_iter())
        .flat_map(|i| i.options.iter())
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    act.settings = items
        .first()
        .map(|i| i.settings.clone())
        .unwrap_or_default();
    act.remove = items.first().map(|i| i.remove.clone()).unwrap_or_default();
    if act.is_empty() {
        return;
    }
    let pins: String = (items_pins(items).iter())
        .map(|(p, v)| format!("{p}={v},"))
        .collect();
    let key = pgl_core::packact::key(&pins, &act);
    if let Err(e) = pgl_core::packact::apply(&target.game_dir, &target.dir, &key, &act) {
        eprintln!("modrinth: pack activation: {e}");
    }
}

/// Where the strict sync may delete (review 3): the game folder and each content folder that
/// exists (`mods/`, `resourcepacks/`, `shaderpacks/`) are real folders inside the instance, never
/// links – a link would point the strip at the player's other files. `Err` names the first that
/// is not.
fn content_dirs_are_real(target: &Target) -> Result<(), PathBuf> {
    let inside = target.game_dir.parent() == Some(target.dir.as_path());
    let real = (std::fs::symlink_metadata(&target.game_dir)).is_ok_and(|m| m.is_dir());
    if !inside || !real {
        return Err(target.game_dir.clone());
    }
    for kind in [
        ContentKind::Mod,
        ContentKind::ResourcePack,
        ContentKind::Shader,
    ] {
        let dir = target.folder(kind);
        match std::fs::symlink_metadata(&dir) {
            Ok(m) if m.is_dir() => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err(dir),
        }
    }
    Ok(())
}

/// The pack's whole pin set (the dependencies included).
fn items_pins(items: &[PackItem]) -> std::collections::BTreeMap<String, String> {
    items.first().map(|i| i.pins.clone()).unwrap_or_default()
}

/// The strict sync's local part: the files no pin names removed (a local file too: a ready pack
/// is kept as shipped, and the restore point taken before has it), the pinned items switched
/// off switched on; the record written once.
fn strip_and_enable(
    target: &Target,
    scan: &modrinth::content::Scan,
    plan: &PackSync,
) -> pgl_core::Result<()> {
    let io = |path: PathBuf| move |source| pgl_core::Error::Io { path, source };
    let mut record = scan.record();
    for (kind, disk) in &plan.extra {
        let path = target.folder(*kind).join(disk);
        std::fs::remove_file(&path).map_err(io(path.clone()))?;
        let entry = (scan.entries.iter()).find(|e| e.kind == *kind && e.disk_name() == *disk);
        if let Some(i) = entry.and_then(|e| e.item.as_ref()) {
            record
                .items
                .retain(|x| !(x.kind == i.kind && x.project_id == i.project_id));
        }
    }
    record.save(target)?;
    for (kind, file) in &plan.disabled {
        let from = target
            .folder(*kind)
            .join(format!("{file}{}", modrinth::content::DISABLED));
        let to = target.folder(*kind).join(file);
        std::fs::rename(&from, &to).map_err(io(from.clone()))?;
        if let Some(x) = (record.items.iter_mut()).find(|x| x.kind == *kind && x.file_name == *file)
        {
            x.enabled = true;
        }
    }
    record.save(target)
}

fn installed_projects(target: &Target) -> std::collections::HashSet<String> {
    let record = modrinth::Record::load(target).unwrap_or_default();
    (record.items.into_iter())
        .filter(|i| {
            let dir = target.folder(i.kind);
            dir.join(&i.file_name).is_file()
                || dir
                    .join(format!("{}{}", i.file_name, modrinth::content::DISABLED))
                    .is_file()
        })
        .map(|i| i.project_id)
        .collect()
}

impl ModSource for ModrinthMods {
    fn installed(&self, instance: &str, kind: ContentKind) -> Result<Vec<InstalledMod>, String> {
        let target = self.target(instance)?;
        let mut scan = modrinth::content::scan(&target).map_err(|e| self.failed(&e))?;
        // A record from before the icons and game versions: filled once from Modrinth (two calls),
        // under the write lock as every record change. Offline it stays as it is, and is asked again
        // on the next visit.
        // Once per run, and never waiting behind an install: the list is shown as it is meanwhile.
        if (scan.entries.iter())
            .any(|e| e.item.as_ref().is_some_and(|i| i.game_versions.is_empty()))
            && !lock(&self.filled).contains(instance)
            && let Ok(_one) = self.write.try_lock()
        {
            lock(&self.filled).insert(instance.to_string());
            let filled = self.rt.block_on(modrinth::fill_record(&self.api, &target));
            if filled.is_ok_and(|n| n > 0) {
                scan = modrinth::content::scan(&target).map_err(|e| self.failed(&e))?;
            }
        }
        // What the last game loaded, for the enabled mods (`loaded`: nothing when that game was
        // before one of them was written).
        let mods = target.folder(ContentKind::Mod);
        let enabled: Vec<&str> = (scan.entries.iter())
            .filter(|e| kind == ContentKind::Mod && e.kind == ContentKind::Mod && e.enabled)
            .map(|e| e.file_name.as_str())
            .collect();
        let jars: Vec<PathBuf> = enabled.iter().map(|f| mods.join(f)).collect();
        let game = if target.neoforge {
            loaded::Game::NeoForge
        } else if target.quilt {
            loaded::Game::Quilt
        } else {
            loaded::Game::Fabric
        };
        // Forge's own mod list is not read (its jars are no Fabric or NeoForge mods): no marks there.
        let marks = (!jars.is_empty() && !target.forge)
            .then(|| loaded::marks(&self.layout.logs(), instance, &jars, game))
            .flatten()
            .unwrap_or_default();
        let mark = |file: &str| {
            (enabled.iter().position(|f| *f == file)).and_then(|i| marks.get(i).cloned().flatten())
        };
        // What the game uses (its shader loader's pack, the game's resource pack list, top first), read in the game's
        // own era of `options.txt`; a file the launcher cannot read shows nothing in use.
        let current = switched_now(&target).map(|s| pgl_core::packact::Activation {
            shader: s.shader,
            resource_packs: s.resource_packs,
            ..Default::default()
        });
        let in_use = |file: &str| in_use(current.as_ref(), kind, file);
        let mut out: Vec<InstalledMod> = (scan.entries.iter())
            .filter(|e| e.kind == kind)
            .map(|e| {
                let loaded = mark(&e.file_name);
                let e = e.clone();
                let summary = match &e.item {
                    None => Text::new("własny plik", "own file"),
                    Some(i) if i.dependency => {
                        Text::new("zależność · Modrinth", "dependency · Modrinth")
                    }
                    Some(_) => Text::new("Modrinth", "Modrinth"),
                };
                InstalledMod {
                    name: e
                        .item
                        .as_ref()
                        .map_or_else(|| e.file_name.clone(), |i| i.title.clone()),
                    version: (e.item.as_ref())
                        .map(|i| i.version_number.clone())
                        .unwrap_or_default(),
                    // A pack's switch is the game's own: on its list (a resource pack) or the shader in use.
                    enabled: match kind {
                        ContentKind::Mod => e.enabled,
                        _ => e.enabled && in_use(&e.file_name).is_some(),
                    },
                    local: e.item.is_none(),
                    icon: e.item.as_ref().and_then(|i| i.icon_url.clone()),
                    // Mods only: shader and resource packs are listed for few versions and mostly
                    // work on others; the game itself warns about an old resource pack.
                    other_version: kind == ContentKind::Mod
                        && (e.item.as_ref()).and_then(|i| i.made_for(&target)) == Some(false),
                    beta: e.item.as_ref().is_some_and(|i| i.beta),
                    previous: (e.item.as_ref())
                        .and_then(|i| i.previous.as_ref())
                        .map(|p| p.version_number.clone()),
                    in_use: in_use(&e.file_name),
                    project: e.item.as_ref().map(|i| i.project_id.clone()),
                    pending: false,
                    id: e.file_name,
                    summary,
                    kind,
                    loaded,
                }
            })
            .collect();
        // The packs in use first, in the game's order (top first), then the rest by name.
        out.sort_by_key(|m| (m.in_use.unwrap_or(u32::MAX), m.name.to_lowercase()));
        Ok(out)
    }

    fn add_file(&self, instance: &str, path: &Path) -> Outcome {
        use pgl_core::modfile::Refused;
        let _one = lock(&self.write);
        let target = match self.target(instance) {
            Ok(t) => t,
            Err(why) => return Outcome::Failed(why),
        };
        let cfg = match instance::load(&self.layout, instance) {
            Ok(c) => c,
            Err(e) => return Outcome::Failed(self.failed(&e)),
        };
        // A ready pack's game stays as its pack has it („Zrób z tego swoją grę” is the way).
        if cfg.pack.is_some() {
            return Outcome::Failed(self.say(
                "To gra z\u{a0}gotowej paczki: najpierw „Zrób z\u{a0}tego swoją grę”.",
                "This is a ready pack’s game: first “Make it your own game”.",
            ));
        }
        let why = match pgl_core::modfile::add(path, &target.folder(ContentKind::Mod), &cfg) {
            Ok(_) => return Outcome::Done,
            Err(why) => why,
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Outcome::Failed(match why {
            Refused::NotAJar => self.say(
                &format!("„{name}” to nie plik .jar."),
                &format!("“{name}” is not a .jar file."),
            ),
            Refused::TooLarge => self.say(
                &format!("„{name}” jest za duży na mod."),
                &format!("“{name}” is too large for a mod."),
            ),
            Refused::NotAZip => self.say(
                &format!("„{name}” nie jest archiwum .jar."),
                &format!("“{name}” is not a .jar archive."),
            ),
            Refused::NoMod => self.say(
                &format!("„{name}” nie jest modem: nie ma w\u{a0}nim opisu moda."),
                &format!("“{name}” is not a mod: it has no mod description."),
            ),
            Refused::OtherLoader(l) => {
                let game = if cfg.neoforge.is_some() {
                    "NeoForge"
                } else {
                    cfg.loader.name()
                };
                self.say(
                    &format!("„{name}” to mod dla {l}, a\u{a0}ta gra działa na {game}."),
                    &format!("“{name}” is a mod for {l}, and this game runs on {game}."),
                )
            }
            Refused::Vanilla => self.say(
                "Ta gra nie ma loadera modów.",
                "This game has no mod loader.",
            ),
            Refused::Exists => self.say(
                &format!("„{name}” już jest w\u{a0}modach tej gry."),
                &format!("“{name}” is in this game’s mods already."),
            ),
            Refused::Ours => self.say(
                "Mod pada dodaje launcher.",
                "The launcher adds the pad mod itself.",
            ),
            Refused::Io(e) => self.say(
                &format!("Nie udało się dodać pliku: {e}"),
                &format!("The file could not be added: {e}"),
            ),
        })
    }

    fn set_enabled(&self, instance: &str, id: &str, on: bool) -> Outcome {
        let _one = lock(&self.write);
        let kind = (self.target(instance).ok())
            .and_then(|t| modrinth::content::scan(&t).ok())
            .and_then(|s| s.entries.into_iter().find(|e| e.file_name == id))
            .map(|e| e.kind);
        if let Some(kind @ (ContentKind::ResourcePack | ContentKind::Shader)) = kind {
            if let Some(no) = self.ready_pack_refusal(instance) {
                return no;
            }
            return match self
                .target(instance)
                .and_then(|t| self.switch_pack(&t, kind, id, on))
            {
                Ok(None) => Outcome::Done,
                Ok(Some(note)) => Outcome::Note(note),
                Err(why) => Outcome::Failed(why),
            };
        }
        match self.target(instance) {
            Ok(t) => match modrinth::set_enabled(&t, id, on) {
                Ok(_) => Outcome::Done,
                Err(e) => Outcome::Failed(self.failed(&e)),
            },
            Err(why) => Outcome::Failed(why),
        }
    }

    fn order_pack(&self, instance: &str, id: &str, up: bool) -> Outcome {
        let _one = lock(&self.write);
        if let Some(no) = self.ready_pack_refusal(instance) {
            return no;
        }
        let run = || -> Result<(), String> {
            let t = self.target(instance)?;
            let era = pgl_core::packopts::era(&t.minecraft);
            pgl_core::packopts::move_resource_pack(&t.game_dir, era, id, up)
                .map_err(|e| self.failed(&e))?;
            Ok(())
        };
        match run() {
            Ok(()) => Outcome::Done,
            Err(why) => Outcome::Failed(why),
        }
    }

    fn plan_remove(&self, instance: &str, id: &str) -> Result<RemoveInfo, String> {
        let target = self.target(instance)?;
        let plan = modrinth::plan_remove(&target, id).map_err(|e| self.failed(&e))?;
        Ok(RemoveInfo {
            id: plan.entry.file_name.clone(),
            name: (plan.entry.item.as_ref())
                .map_or_else(|| plan.entry.file_name.clone(), |i| i.title.clone()),
            needed_by: plan.needed_by,
            orphans: plan.orphans.into_iter().map(|o| o.title).collect(),
        })
    }

    fn remove(&self, instance: &str, id: &str, with_orphans: bool) -> Outcome {
        let _one = lock(&self.write);
        let run = || -> Result<(), String> {
            let target = self.target(instance)?;
            let plan = modrinth::plan_remove(&target, id).map_err(|e| self.failed(&e))?;
            modrinth::apply_remove(&target, &plan, with_orphans).map_err(|e| self.failed(&e))?;
            Ok(())
        };
        match run() {
            Ok(()) => Outcome::Done,
            Err(why) => Outcome::Failed(why),
        }
    }

    fn updates(&self, instance: &str) -> Result<Vec<ModUpdate>, String> {
        let target = self.target(instance)?;
        let found = (self.rt)
            .block_on(modrinth::check_updates(&self.api, &target))
            .map_err(|e| self.failed(&e))?;
        // What „Aktualizuj” would do, worked out with the real files (the mods only, under the write lock: the
        // preview stages files in mods/); a failed preview holds nothing back (the update is solved again anyway).
        let held: Vec<modrinth::solve::Step> =
            match found.iter().any(|u| u.item.kind == ContentKind::Mod) {
                true => match self.write.try_lock() {
                    Ok(_one) => (self.rt)
                        .block_on(modrinth::preview_updates(&self.api, &target, &found))
                        .map(|a| a.kept)
                        .unwrap_or_default(),
                    Err(_) => Vec::new(),
                },
                false => Vec::new(),
            };
        let out = (found.iter())
            .map(|u| ModUpdate {
                id: u.item.file_name.clone(),
                version: u.version.version_number.clone(),
                held: (held.iter())
                    .find(|k| k.project == u.item.project_id)
                    .map(|k| match self.lang.get() {
                        Lang::Pl => format!(
                            "wstrzymana: nie działa z\u{a0}{}; zaktualizuje się, gdy wyjdzie zgodna wersja",
                            k.because
                        ),
                        Lang::En => format!(
                            "held back: does not work with {}; it updates once a compatible version is out",
                            k.because
                        ),
                    }),
            })
            .collect();
        let offered: Vec<Update> = (found.into_iter())
            .filter(|u| !held.iter().any(|k| k.project == u.item.project_id))
            .collect();
        *lock(&self.updates) = (instance.to_string(), offered);
        Ok(out)
    }

    fn update(&self, instance: &str, ids: &[String], progress: &dyn Fn(ModProgress)) -> Outcome {
        let _one = lock(&self.write);
        let target = match self.target(instance) {
            Ok(t) => t,
            Err(why) => return Outcome::Failed(why),
        };
        let checked = |u: &(String, Vec<Update>)| u.0 == instance && !u.1.is_empty();
        if !checked(&lock(&self.updates))
            && let Err(why) = self.updates(instance)
        {
            return Outcome::Failed(why);
        }
        let chosen: Vec<Update> = (lock(&self.updates).1.iter())
            .filter(|u| ids.is_empty() || ids.contains(&u.item.file_name))
            .cloned()
            .collect();
        let total = chosen.len();
        progress(ModProgress { done: 0, total });
        self.snapshot_before(&target, "update");
        let done = (self.rt).block_on(modrinth::apply_update_solved(&self.api, &target, &chosen));
        if done.is_ok() {
            progress(ModProgress { done: total, total });
            lock(&self.updates).1.clear();
        }
        self.outcome(done)
    }

    fn search(
        &self,
        instance: &str,
        kind: ContentKind,
        query: &str,
        offset: u32,
    ) -> Result<HitPage, String> {
        let target = self.target(instance)?;
        if let Some(why) = self.refusal(&target, kind) {
            return Err(why);
        }
        if offset == 0
            && let Some(why) = self.no_shader_loader(&target, kind)
        {
            return Err(why);
        }
        let q = SearchQuery {
            offset,
            limit: PAGE,
            ..SearchQuery::new(query, kind)
        };
        let page = (self.rt)
            .block_on(self.api.search(&target, &q))
            .map_err(|e| self.failed(&e))?;
        let installed = installed_projects(&target);
        Ok(HitPage {
            total: page.total_hits,
            hits: (page.hits.into_iter())
                .map(|h| ModHit {
                    installed: installed.contains(&h.project_id),
                    summary: Text::new(h.description.clone(), h.description),
                    id: h.project_id,
                    name: h.title,
                    author: h.author,
                    downloads: h.downloads,
                    icon: h.icon_url.filter(|u| !u.is_empty()),
                })
                .collect(),
        })
    }

    fn plan(&self, instance: &str, kind: ContentKind, id: &str) -> Result<ModPlan, String> {
        let target = self.target(instance)?;
        if let Some(why) = self.refusal(&target, kind) {
            return Err(why);
        }
        if let Some(why) = self.no_shader_loader(&target, kind) {
            return Err(why);
        }
        let (plan, offer) = self
            .rt
            .block_on(async {
                let plan = modrinth::plan_install(&self.api, &target, id).await?;
                let offer = match plan.offers.first() {
                    Some(o) => Some(modrinth::plan_install(&self.api, &target, &o.project).await?),
                    None => None,
                };
                Ok::<_, pgl_core::Error>((plan, offer))
            })
            .map_err(|e| self.failed(&e))?;
        let name = (plan.items.first())
            .filter(|p| !p.dependency)
            .map(|p| p.project.title.clone())
            .or_else(|| plan.already.first().cloned())
            .unwrap_or_else(|| id.to_string());
        if plan.items.is_empty() {
            return Err(format!(
                "„{name}” {}",
                self.say("jest już zainstalowany.", "is installed already.")
            ));
        }
        let token = self.next.fetch_add(1, Ordering::Relaxed);
        let view = ModPlan {
            token,
            name,
            kind,
            items: plan.items.iter().map(Self::line).collect(),
            already: plan.already.clone(),
            problems: plan.problems.iter().map(|p| self.problem(p)).collect(),
            offer: (offer.as_ref())
                .filter(|o| !o.is_blocked() && !o.items.is_empty())
                .map(|o| o.items.iter().map(Self::line).collect()),
        };
        let mut plans = lock(&self.plans);
        // Only the last few questions can still be answered.
        if plans.len() > 8 {
            let keep = token.saturating_sub(8);
            plans.retain(|t, _| *t > keep);
        }
        plans.insert(token, Kept { plan, offer });
        Ok(view)
    }

    fn install(
        &self,
        instance: &str,
        token: u64,
        with_offer: bool,
        progress: &dyn Fn(ModProgress),
    ) -> Outcome {
        let _one = lock(&self.write);
        let Some(kept) = lock(&self.plans).remove(&token) else {
            return Outcome::Failed(self.say(
                "Ten plan jest już nieaktualny: wybierz pozycję jeszcze raz.",
                "That plan is out of date: choose the item again.",
            ));
        };
        let target = match self.target(instance) {
            Ok(t) => t,
            Err(why) => return Outcome::Failed(why),
        };
        let plan = Self::merged(&kept, with_offer);
        self.snapshot_before(&target, "install");
        let done = (self.rt).block_on(modrinth::apply_install_solved(
            &self.api,
            &target,
            &plan,
            &|done, total| progress(ModProgress { done, total }),
        ));
        // A resource pack or shader pack the player chose is switched on at once (never its dependencies, never a
        // modpack's: those keep their author's settings). With Iris just added the loader is read again.
        let chosen =
            (kept.plan.items.first()).filter(|p| !p.dependency && p.kind != ContentKind::Mod);
        let note = match (&done, chosen) {
            (Ok(a), Some(p)) => (a.items.iter())
                .find(|i| i.kind == p.kind && i.project_id == p.project.id)
                .and_then(|i| {
                    let t = self.target(instance).ok()?;
                    match self.switch_pack(&t, p.kind, &i.file_name, true) {
                        Ok(note) => note,
                        Err(why) => Some(why),
                    }
                }),
            _ => None,
        };
        match (self.outcome(done), note) {
            (Outcome::Done, Some(n)) => Outcome::Note(n),
            (Outcome::Note(a), Some(n)) => Outcome::Note(format!("{a} {n}")),
            (o, _) => o,
        }
    }

    fn install_pack(
        &self,
        instance: &str,
        items: &[PackItem],
        progress: &dyn Fn(ModProgress),
    ) -> Outcome {
        let _one = lock(&self.write);
        let target = match self.target(instance) {
            Ok(t) => t,
            Err(why) => return Outcome::Failed(why),
        };
        let total = items.len();
        self.snapshot_before(&target, "pack");
        let mut skipped: Vec<String> = Vec::new();
        let mut notes: Vec<String> = Vec::new();
        let mut added = 0;
        for (i, item) in items.iter().enumerate() {
            progress(ModProgress { done: i, total });
            let pins: modrinth::Pins = item.pins.clone().into_iter().collect();
            match self.rt.block_on(self.install_one(&target, &item.id, &pins)) {
                Ok(Some(a)) => {
                    added += 1;
                    notes.extend(self.steps_note(&a));
                }
                Ok(None) => {}
                // Refused by the solver: named with the reason, the rest of the pack goes in.
                Err(e @ pgl_core::Error::Incompatible { .. }) => {
                    skipped.push(format!("{} ({})", item.name, self.failed(&e)))
                }
                Err(_) => skipped.push(item.name.clone()),
            }
        }
        progress(ModProgress { done: total, total });
        mark_synced_if_exact(&target, items);
        if skipped.is_empty() {
            return match notes.is_empty() {
                true => Outcome::Done,
                false => Outcome::Note(notes.join("\n")),
            };
        }
        if added == 0 && skipped.len() == total {
            return Outcome::Failed(self.say(
                "Nie udało się dodać niczego z paczki (sieć albo brak wersji dla tej gry).",
                "Nothing of the pack could be added (the network, or no version for this game).",
            ));
        }
        Outcome::Note(format!(
            "{} {}",
            self.say("Paczka dodana; pominięto:", "Pack added; skipped:"),
            skipped.join(", ")
        ))
    }

    fn sync_pack(
        &self,
        instance: &str,
        items: &[PackItem],
        progress: &dyn Fn(ModProgress),
    ) -> Outcome {
        let _one = lock(&self.write);
        // Only a ready pack's game: an own game's mods are the player's and never change by
        // themselves (the Library asks for no sync there either; this holds it at the service).
        let cfg = instance::load(&self.layout, instance).ok();
        if cfg.and_then(|c| c.pack).is_none() {
            return Outcome::Done;
        }
        let target = match self.target(instance) {
            Ok(t) => t,
            Err(why) => return Outcome::Failed(why),
        };
        let scan = match modrinth::content::scan(&target) {
            Ok(s) => s,
            Err(e) => return Outcome::Failed(self.failed(&e)),
        };
        let pins: modrinth::Pins = (items.first())
            .map(|i| i.pins.clone().into_iter().collect())
            .unwrap_or_default();
        let before = SyncMemo::load(&target.dir);
        let mut memo = before.clone().judged_for(&target.minecraft, items);
        let mut plan = pack_sync_plan(&scan.entries, items);
        memo.prune(&plan);
        // A pack project that cannot go into this game (no version for it, refused by the solver)
        // is not asked again until the pack's pins or the game version change.
        plan.missing.retain(|id| !memo.skipped.contains(id));
        // Everything as pinned (the usual Play): the folder was read, nothing else.
        if plan.is_empty() {
            memo.at_pins(items_pins(items));
            memo.save_if_changed(&before, &target.dir);
            activate(&target, items);
            return Outcome::Done;
        }
        if let Err(dir) = content_dirs_are_real(&target) {
            return Outcome::Failed(self.not_a_folder(&dir));
        }
        memo.set_out(items_pins(items), &target.dir);
        // Strict: a ready pack is brought exactly to its pins – files no pin
        // names go, pinned items switched off come on, versions go to their pins (newer or
        // older), missing projects come back. The restore point is taken right before the first
        // real change, never for a Play that changes nothing.
        let mut snapped = false;
        let mut snap = |this: &Self| {
            if !snapped {
                snapped = true;
                this.snapshot_before(&target, "pack");
            }
        };
        let mut notes: Vec<String> = Vec::new();
        let mut failed: Option<String> = None;
        if !plan.extra.is_empty() || !plan.disabled.is_empty() {
            snap(self);
            if let Err(e) = strip_and_enable(&target, &scan, &plan) {
                failed.get_or_insert_with(|| self.failed(&e));
            }
        }
        // Off their pin, either way. A pin that cannot be looked up now (no network) waits for
        // the next Play.
        let mut updates: Vec<Update> = Vec::new();
        for (item, pin) in &plan.behind {
            match self.rt.block_on(self.api.version(pin)) {
                Ok(Some(version)) if version.project_id == item.project_id => {
                    match version.primary_file().cloned() {
                        Some(file) => updates.push(Update {
                            item: item.clone(),
                            version,
                            file,
                        }),
                        None => {
                            failed.get_or_insert_with(|| self.pin_gone(&item.title));
                        }
                    }
                }
                Ok(_) => {
                    failed.get_or_insert_with(|| self.pin_gone(&item.title));
                }
                Err(e) => {
                    failed.get_or_insert_with(|| self.failed(&e));
                }
            }
        }
        let total = plan.missing.len() + 1;
        for (i, id) in plan.missing.iter().enumerate() {
            progress(ModProgress { done: i, total });
            let done = self.rt.block_on(async {
                let planned = modrinth::plan_install_pinned(&self.api, &target, id, &pins).await?;
                if planned.is_blocked() || planned.items.is_empty() {
                    return Ok((planned, None));
                }
                snap(self);
                let applied =
                    modrinth::apply_install_solved(&self.api, &target, &planned, &|_, _| {})
                        .await?;
                Ok::<_, pgl_core::Error>((planned, Some(applied)))
            });
            match done {
                Ok((_, Some(a))) => notes.extend(self.steps_note(&a)),
                Ok((planned, None)) if planned.is_blocked() => {
                    memo.skipped.insert(id.clone());
                    notes.extend(planned.problems.iter().map(|p| self.problem(p)));
                }
                Ok(_) => {}
                // Never installable here (no version for this game, refused by the solver): said
                // once, skipped from now on; the rest goes on.
                Err(
                    e @ (pgl_core::Error::Unsupported(_) | pgl_core::Error::Incompatible { .. }),
                ) => {
                    memo.skipped.insert(id.clone());
                    notes.push(self.failed(&e));
                }
                // The network or the disk: tried again on the next Play.
                Err(e) => {
                    failed.get_or_insert_with(|| self.failed(&e));
                }
            }
        }
        if !updates.is_empty() {
            snap(self);
            let done =
                (self.rt).block_on(modrinth::apply_update_solved(&self.api, &target, &updates));
            match done {
                Ok(_) => {}
                Err(e) => {
                    failed.get_or_insert_with(|| self.failed(&e));
                }
            }
        }
        // Only a folder exactly at its pins counts as brought there (an update the solver held
        // back or stepped elsewhere is no pin): else the next Play tries again.
        let now = modrinth::content::scan(&target).map(|s| {
            let mut p = pack_sync_plan(&s.entries, items);
            p.missing.retain(|id| !memo.skipped.contains(id));
            p
        });
        match now {
            Ok(p) if p.is_empty() => {
                memo.at_pins(items_pins(items));
                activate(&target, items);
            }
            Ok(p) => {
                failed.get_or_insert_with(|| self.not_at_pins(&p));
            }
            Err(e) => {
                failed.get_or_insert_with(|| self.failed(&e));
            }
        }
        memo.save_if_changed(&before, &target.dir);
        progress(ModProgress { done: total, total });
        if let Some(why) = failed {
            return Outcome::Failed(why);
        }
        match notes.is_empty() {
            true => Outcome::Done,
            false => Outcome::Note(notes.join("\n")),
        }
    }

    fn move_pack(
        &self,
        instance: &str,
        packs: &[Modpack],
        progress: &dyn Fn(ModProgress),
    ) -> Outcome {
        use pgl_core::packmove;
        let _one = lock(&self.write);
        if let Err(why) = self.recover_move_locked(instance) {
            return Outcome::Failed(why);
        }
        let Ok(cfg) = instance::load(&self.layout, instance) else {
            return Outcome::Done;
        };
        let Ok(dir) = self.layout.instance(instance) else {
            return Outcome::Done;
        };
        // A ready pack's game follows its pack; a game made the player's own from one follows the pack it came from.
        let origin = packmove::Origin::load(&dir);
        let (pack_id, edited) = match (&cfg.pack, &origin) {
            (Some(p), _) => (p.clone(), false),
            (None, Some(o)) => (o.pack.clone(), true),
            (None, None) => return Outcome::Done,
        };
        let Some(pack) = packs.iter().find(|p| p.id == pack_id) else {
            return Outcome::Done;
        };
        // A pinned pack (the VR pack on 26.3 until Vivecraft has a 26.4 build) never moves its games, whatever version
        // it names: checked before the version, so a pin holds even where the pack's version is newer.
        if pack.pinned.is_some() {
            return Outcome::Done;
        }
        if !packmove::newer(&pack.minecraft, &cfg.minecraft) {
            return Outcome::Done;
        }
        let (from, to) = (cfg.minecraft.clone(), pack.minecraft.clone());
        let failed = |why: String| {
            Outcome::Failed(self.say(
                &format!("Paczka zostaje na Minecraft {from}: przejście na {to} się nie udało ({why}). Spróbuję przy następnym Graj."),
                &format!("The pack stays on Minecraft {from}: the move to {to} did not go through ({why}). It is tried again on the next Play."),
            ))
        };
        progress(ModProgress { done: 0, total: 2 });
        let loader = match pack.loader {
            Loader::Vanilla => None,
            _ => {
                let found = self.rt.block_on(pgl_core::fabric::fabric_loaders(
                    &self.ctx.client,
                    &self.ctx.ep,
                    &to,
                ));
                match found.map(|l| l.into_iter().find(|l| l.stable)) {
                    Ok(Some(l)) => Some(l.version),
                    Ok(None) => return failed("Fabric".into()),
                    Err(e) => return failed(self.failed(&e)),
                }
            }
        };
        let pins = items_pins(&pack.items);
        // The sync memo for the new pins goes in with the switch, so the next start's migration sees the moved
        // folder as the pack's (a copy of the player's own has none).
        let mut extra_files = Vec::new();
        if !edited {
            let mut memo = SyncMemo::default().judged_for(&to, &pack.items);
            memo.at_pins(pins.clone());
            match serde_json::to_vec_pretty(&memo) {
                Ok(b) => extra_files.push((SYNC_MEMO.to_string(), b)),
                Err(e) => return failed(e.to_string()),
            }
        }
        let mv = packmove::Move {
            pack: pack.id.clone(),
            to_minecraft: to.clone(),
            to_loader: loader,
            pins,
            projects: pack.items.iter().map(|i| i.id.clone()).collect(),
            edited,
            game_files: true,
            extra_files,
            // The old version stays as a game of its own, named with its version.
            old_title: self.say(
                &format!("{} ({from})", pack.title.get(crate::i18n::Lang::Pl)),
                &format!("{} ({from})", pack.title.get(crate::i18n::Lang::En)),
            ),
        };
        let free = |p: &std::path::Path| pgl_core::os::free_bytes(p);
        let run = packmove::run(&self.ctx, &self.api, instance, &mv, &free);
        let outcome = match self.rt.block_on(run) {
            Ok(m) => {
                eprintln!(
                    "modrinth: {instance} moved from {} to {}: {m:?}",
                    m.from, m.to
                );
                Outcome::Done
            }
            Err(pgl_core::Error::NoSpace { need, free }) => {
                let mb = |b: u64| b.div_ceil(1 << 20);
                Outcome::Failed(self.say(
                    &format!("Paczka zostaje na Minecraft {from}: przed przejściem na {to} zostawiam kopię wersji {from} jako osobną grę, a na dysku jest za mało miejsca (potrzeba {}\u{a0}MB, wolne {}\u{a0}MB).", mb(need), mb(free)),
                    &format!("The pack stays on Minecraft {from}: a copy of the {from} version is kept as a game of its own before the move to {to}, and the disk has too little space ({}\u{a0}MB needed, {}\u{a0}MB free).", mb(need), mb(free)),
                ))
            }
            Err(e @ pgl_core::Error::HalfMoved { .. }) => Outcome::Failed(self.failed(&e)),
            Err(e) => failed(self.failed(&e)),
        };
        progress(ModProgress { done: 2, total: 2 });
        outcome
    }

    fn recover_move(&self, instance: &str) -> bool {
        let _one = lock(&self.write);
        self.recover_move_locked(instance).is_ok()
    }

    fn pack_changed(&self, instance: &str, items: &[PackItem]) -> bool {
        let Ok(target) = self.target(instance) else {
            return false;
        };
        if !target.game_dir.is_dir() {
            return false;
        }
        // A linked content folder is never judged (nor stripped): its files may not be the
        // pack's at all (review 3).
        if let Err(dir) = content_dirs_are_real(&target) {
            eprintln!(
                "modrinth: {instance} kept as a ready pack, not migrated: {} is a link",
                dir.display()
            );
            return false;
        }
        let Ok(scan) = modrinth::content::scan(&target) else {
            return false;
        };
        pack_changed_in(&scan.entries, &SyncMemo::load(&target.dir), items)
    }

    fn icon(&self, url: &str) -> Option<Icon> {
        let bytes = self.rt.block_on(self.api.icon(url)).ok()?;
        decode_icon(&bytes)
    }

    fn fixes(&self, instance: &str, findings: &[Finding]) -> Result<Vec<ModFix>, String> {
        let target = self.target(instance)?;
        // The state before the last change, while no game has run on the new one.
        let restore = modrinth::snapshot::info(&target).is_some_and(|i| !i.tested);
        let Some(first) = findings.first() else {
            return Ok(if restore {
                vec![ModFix::Restore]
            } else {
                Vec::new()
            });
        };
        let fits = if target.neoforge {
            pgl_core::pad::neoforge_jar_for(&target.minecraft).is_some()
        } else {
            pgl_core::pad::applies(&target.minecraft, target.loader_version.as_deref())
        };
        let pad_on = fits && pgl_core::pad::pad_active(&target.dir);
        // A mod needs another loader version: the newest that fits every mod (and our pad) first, or why none does.
        let loader = (findings.iter())
            .any(|f| {
                matches!(
                    f,
                    Finding::Game {
                        part: modcheck::GamePart::Loader | modcheck::GamePart::LoaderOf(_),
                        ..
                    }
                )
            })
            .then(|| self.loader_fix(instance))
            .flatten();
        if let Some(mut only) = controller_fixes(first, pad_on) {
            if restore {
                only.push(ModFix::Restore);
            }
            only.splice(0..0, loader);
            return Ok(only);
        }
        let mut out: Vec<ModFix> = loader.into_iter().collect();
        // The solver stages versions in mods/: one change at a time, as every write.
        let _one = lock(&self.write);
        if let Finding::Needs { id, have: None, .. } = first {
            let found = self.rt.block_on(async {
                let p = self.api.project(id).await.ok().flatten()?;
                let versions = (self.api)
                    .project_versions(&p.id, ContentKind::Mod, &target)
                    .await
                    .ok()
                    .flatten()?;
                modrinth::pick_version(&versions, ContentKind::Mod, &target)?;
                Some(p)
            });
            if let Some(p) = found.filter(|p| p.project_type == "mod") {
                out.push(ModFix::Install {
                    project: p.id,
                    name: p.title,
                });
            }
        } else if let Ok(Some(fix)) = (self.rt).block_on(solve::propose(&self.api, &target))
            && !fix.steps.is_empty()
        {
            out.push(ModFix::StepBack(fix));
        }
        // Disabling one of the two, when the rest then loads (nothing new comes up): the other mod first.
        let mods = modcheck::scan_dir(&target.folder(ContentKind::Mod));
        let env = target.env();
        let before = modcheck::check(&mods, &env);
        for side in [first.other(), Some(first.by())].into_iter().flatten() {
            let Some(file) = &side.file else { continue };
            if file.starts_with(pgl_core::pad::PREFIX) {
                continue;
            }
            let rest: Vec<_> = mods.iter().filter(|m| &m.file != file).cloned().collect();
            let after = modcheck::check(&rest, &env);
            if after.iter().all(|f| f != first && before.contains(f)) {
                out.push(ModFix::Disable {
                    file: file.clone(),
                    name: side.name.clone(),
                });
                break;
            }
        }
        if restore {
            out.push(ModFix::Restore);
        }
        Ok(out)
    }

    fn fix(&self, instance: &str, fix: &ModFix, _progress: &dyn Fn(ModProgress)) -> Outcome {
        let _one = lock(&self.write);
        let target = match self.target(instance) {
            Ok(t) => t,
            Err(why) => return Outcome::Failed(why),
        };
        // The loader's version only: instance.toml, never the game's files (the next Play installs it).
        match fix {
            ModFix::ChangeLoader { to, .. } => {
                return match super::loaderpick::save_loader(&self.layout, instance, to) {
                    Ok(()) => Outcome::Done,
                    Err(why) => Outcome::Failed(why),
                };
            }
            ModFix::LoaderConflict(_) => return Outcome::Done,
            _ => {}
        }
        if *fix != ModFix::Restore {
            self.snapshot_before(&target, "fix");
        }
        match fix {
            ModFix::Restore => match modrinth::snapshot::restore(&target) {
                Ok(()) => self.restore_versions(instance, &target),
                Err(e) => Outcome::Failed(self.failed(&e)),
            },
            ModFix::StepBack(fix) => {
                let done = (self.rt).block_on(solve::apply_fix(&self.api, &target, fix));
                match done {
                    Ok(_) => Outcome::Done,
                    Err(e) => Outcome::Failed(self.failed(&e)),
                }
            }
            ModFix::Disable { file, .. } => match modrinth::set_enabled(&target, file, false) {
                Ok(_) => Outcome::Done,
                Err(e) => Outcome::Failed(self.failed(&e)),
            },
            ModFix::Install { project, .. } => {
                match (self.rt).block_on(self.install_one(&target, project, &modrinth::Pins::new()))
                {
                    Ok(Some(a)) => self.outcome(Ok(a)),
                    Ok(None) => Outcome::Done,
                    Err(e) => Outcome::Failed(self.failed(&e)),
                }
            }
            ModFix::ChangeLoader { .. } | ModFix::LoaderConflict(_) => Outcome::Done,
        }
    }

    fn snapshot(&self, instance: &str) -> bool {
        self.target(instance)
            .is_ok_and(|t| modrinth::snapshot::info(&t).is_some())
    }

    fn restore_snapshot(&self, instance: &str) -> Outcome {
        let _one = lock(&self.write);
        match self.target(instance) {
            Ok(t) => match modrinth::snapshot::restore(&t) {
                Ok(()) => self.restore_versions(instance, &t),
                Err(e) => Outcome::Failed(self.failed(&e)),
            },
            Err(why) => Outcome::Failed(why),
        }
    }

    fn restore_previous(&self, instance: &str, id: &str) -> Outcome {
        let _one = lock(&self.write);
        match self.target(instance) {
            Ok(t) => match modrinth::restore_previous(&t, id) {
                Ok(_) => Outcome::Done,
                Err(e) => Outcome::Failed(self.failed(&e)),
            },
            Err(why) => Outcome::Failed(why),
        }
    }
}

/// An icon's bytes (PNG, JPEG or WebP) as a [`ICON_PX`]-square BGRA picture; `None` when it does
/// not decode or is larger than 2048 px a side.
/// `img` fitted whole into a `side`² square, centred on transparent pixels: a square icon fills it, a wide banner
/// (ATLauncher's pack pictures, 266×150) is never squashed.
fn letterbox(img: &image::DynamicImage, side: u32) -> image::RgbaImage {
    use image::GenericImageView;
    let (w, h) = img.dimensions();
    if w == h || w == 0 || h == 0 {
        return (img.resize_exact(side, side, image::imageops::FilterType::Triangle)).to_rgba8();
    }
    let (fw, fh) = if w > h {
        (
            side,
            ((u64::from(side) * u64::from(h)) / u64::from(w)).max(1) as u32,
        )
    } else {
        (
            ((u64::from(side) * u64::from(w)) / u64::from(h)).max(1) as u32,
            side,
        )
    };
    let fitted = img
        .resize_exact(fw, fh, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let mut out = image::RgbaImage::new(side, side);
    image::imageops::overlay(
        &mut out,
        &fitted,
        i64::from((side - fw) / 2),
        i64::from((side - fh) / 2),
    );
    out
}

pub fn decode_icon(bytes: &[u8]) -> Option<Icon> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(64 << 20);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let small = letterbox(&img, ICON_PX);
    let mut bgra = small.into_raw();
    for px in bgra.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    Some(Icon {
        size: ICON_PX,
        bgra,
    })
}

/// A mod that needs another controller mod while ours is on: the pad sync disables that one on every start, so
/// installing it would loop. The only fix is disabling the mod that needs it (`Some(vec![])` when that is the pad
/// jar itself); `None` for every other finding.
fn controller_fixes(first: &Finding, pad_on: bool) -> Option<Vec<ModFix>> {
    let Finding::Needs {
        by, id, have: None, ..
    } = first
    else {
        return None;
    };
    if !pad_on || !pgl_core::pad::OTHER_CONTROLLER_MODS.contains(&id.as_str()) {
        return None;
    }
    Some(
        (by.file
            .clone()
            .filter(|f| !f.starts_with(pgl_core::pad::PREFIX)))
        .map(|file| ModFix::Disable {
            file,
            name: by.name.clone(),
        })
        .into_iter()
        .collect(),
    )
}

/// What bringing a ready pack's game exactly to its tested set takes: the
/// pack's projects that are not in the folder, the installed items whose version is not their pin
/// (newer or older), the files no pin names (by kind and name on disk: a local file, a project
/// off the pack) and the pinned items switched off (by kind and file name). Read from the folder
/// alone. Iris's settings beside a shader pack (`<pack>.txt` in `shaderpacks/`) are the game's
/// own and never count.
#[derive(Debug, Default, PartialEq)]
pub struct PackSync {
    pub missing: Vec<String>,
    pub behind: Vec<(modrinth::Item, String)>,
    pub extra: Vec<(ContentKind, String)>,
    pub disabled: Vec<(ContentKind, String)>,
}

impl PackSync {
    pub fn is_empty(&self) -> bool {
        self.missing.is_empty()
            && self.behind.is_empty()
            && self.extra.is_empty()
            && self.disabled.is_empty()
    }
}

/// A file the game writes beside our content, never one of ours: Iris's per-pack settings.
pub fn games_own_file(e: &modrinth::content::Entry) -> bool {
    e.kind == ContentKind::Shader && e.file_name.ends_with(".txt")
}

/// What earlier Plays of a ready pack's game found out, so the next Play reads the folder only:
/// the pack projects that cannot go into this game, judged against the pack's whole pin set and
/// the game version (`judged`: either changing asks again, as an item's refusal can come from
/// another item's pin), and the pin set the folder was last brought to exactly (`synced`: what
/// the start's migration compares the folder with, so a launcher with new pins never takes the
/// player's game for changed). Kept as `.pgl-pack-sync.json` beside the record; unreadable means
/// empty (asked again). An older memo's `kept` (packs-ux3's "kept newer") is read and dropped.
#[derive(Debug, Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SyncMemo {
    #[serde(default)]
    pub judged: String,
    #[serde(default)]
    pub skipped: std::collections::BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced: Option<std::collections::BTreeMap<String, String>>,
    /// The pin sets syncs since `synced` set out for and did not finish (review 1): recorded on
    /// disk before a sync changes anything, cleared once a folder is found exactly at its pins.
    /// A folder between `synced` and these is the launcher's half-done work, not the player's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub target: Vec<std::collections::BTreeMap<String, String>>,
}

pub const SYNC_MEMO: &str = ".pgl-pack-sync.json";

impl SyncMemo {
    pub fn load(dir: &std::path::Path) -> Self {
        (std::fs::read(dir.join(SYNC_MEMO)).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// The pin set `judged` names (`<minecraft>;<project>=<version>,…`): the pins the last sync
    /// worked against, for a memo from before `synced`.
    pub fn judged_pins(&self) -> Option<std::collections::BTreeMap<String, String>> {
        let (_, rest) = self.judged.split_once(';')?;
        let pins: std::collections::BTreeMap<String, String> = (rest.split(','))
            .filter(|p| !p.is_empty())
            .filter_map(|p| p.split_once('='))
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        (!pins.is_empty()).then_some(pins)
    }

    /// The memo for `minecraft` and the pack's pins now: the skipped ones forgotten when either
    /// changed.
    fn judged_for(mut self, minecraft: &str, items: &[PackItem]) -> Self {
        let mut judged = format!("{minecraft};");
        if let Some(first) = items.first() {
            for (project, version) in &first.pins {
                judged.push_str(&format!("{project}={version},"));
            }
        }
        if self.judged != judged {
            self.judged = judged;
            self.skipped.clear();
        }
        self
    }

    /// The folder found exactly at `pins`: the reference from now on, no sync half done.
    fn at_pins(&mut self, pins: std::collections::BTreeMap<String, String>) {
        self.synced = Some(pins);
        self.target.clear();
    }

    /// A sync is about to change the folder towards `pins`: said on disk first, so a cut-off
    /// sync leaves a memo the start's migration reads right (review 1).
    fn set_out(&mut self, pins: std::collections::BTreeMap<String, String>, dir: &std::path::Path) {
        if self.target.last() != Some(&pins) {
            self.target.retain(|p| *p != pins);
            self.target.push(pins);
        }
        self.write(dir);
    }

    /// Forgets a skipped project installed after all.
    fn prune(&mut self, plan: &PackSync) {
        self.skipped.retain(|id| plan.missing.contains(id));
    }

    /// Written only when it changed (a Play that finds nothing new writes nothing); a failed
    /// write is logged and only means asking again.
    pub fn save_if_changed(&self, before: &Self, dir: &std::path::Path) {
        if self != before {
            self.write(dir);
        }
    }

    fn write(&self, dir: &std::path::Path) {
        let written = serde_json::to_vec_pretty(self)
            .map_err(|e| e.to_string())
            .and_then(|b| {
                pgl_core::write_atomic(&dir.join(SYNC_MEMO), &b, 0o644).map_err(|e| e.to_string())
            });
        if let Err(e) = written {
            eprintln!("modrinth: pack sync memo: {e}");
        }
    }
}

/// Note 17's migration rule: a ready pack's folder the player changed. Compared with the pin set
/// the folder was last brought to exactly (`synced`), else – for a memo from before `synced` with
/// no sync of this launcher since – the one its last sync worked against (`judged`), so a launcher
/// with new pins never takes the player's game for changed. No reference (no memo: a game
/// installed under an older launcher, or one this launcher never saw at its pins) never
/// migrates: the next sync brings it to the pins (review 2). A sync cut off on its way to newer
/// pins (`target`) leaves each item at its old or its new pin, a dropped project gone, a new one
/// in: none of that counts (review 1). Extra files, a project no reference pins, a version no
/// reference names and items switched off count; a missing project counts only after a sync or
/// install was seen to end exactly at its pins with none half done since (else it may be an
/// install cut off by the network, which the next sync completes), and never one the memo knows
/// cannot go in. A pack item the reference pins do not name (new in the pack) is not missing.
pub fn pack_changed_in(
    entries: &[modrinth::content::Entry],
    memo: &SyncMemo,
    items: &[PackItem],
) -> bool {
    let old = match (&memo.synced, memo.target.is_empty()) {
        (Some(pins), _) => pins.clone(),
        (None, true) => match memo.judged_pins() {
            Some(pins) => pins,
            None => return false,
        },
        (None, false) => return false,
    };
    let sets: Vec<&std::collections::BTreeMap<String, String>> =
        std::iter::once(&old).chain(memo.target.iter()).collect();
    let at_a_pin = |x: &modrinth::Item| {
        (sets.iter()).any(|pins| pins.get(&x.project_id) == Some(&x.version_id))
    };
    let theirs = (entries.iter())
        .filter(|e| !games_own_file(e))
        .any(|e| !e.enabled || !e.item.as_ref().is_some_and(&at_a_pin));
    if theirs {
        return true;
    }
    if memo.synced.is_none() || !memo.target.is_empty() {
        return false;
    }
    let installed =
        |id: &str| (entries.iter()).any(|e| e.item.as_ref().is_some_and(|x| x.project_id == id));
    (items.iter())
        .map(|i| i.id.as_str())
        .filter(|id| old.contains_key(*id) && !memo.skipped.contains(*id))
        .any(|id| !installed(id))
}

/// [`PackSync`] of a folder's entries against the pack's items and their pins.
pub fn pack_sync_plan(entries: &[modrinth::content::Entry], items: &[PackItem]) -> PackSync {
    let pins = items_pins(items);
    plan_against(entries, items.iter().map(|i| i.id.as_str()), &pins)
}

/// [`PackSync`] against `pins`, the pack's own projects being `projects`.
pub fn plan_against<'a>(
    entries: &[modrinth::content::Entry],
    projects: impl Iterator<Item = &'a str>,
    pins: &std::collections::BTreeMap<String, String>,
) -> PackSync {
    let entries: Vec<&modrinth::content::Entry> =
        entries.iter().filter(|e| !games_own_file(e)).collect();
    let installed =
        |id: &str| (entries.iter()).any(|e| e.item.as_ref().is_some_and(|x| x.project_id == id));
    let mut plan = PackSync {
        missing: projects
            .filter(|id| !installed(id))
            .map(String::from)
            .collect(),
        ..PackSync::default()
    };
    for e in entries {
        match e
            .item
            .as_ref()
            .and_then(|x| Some((x, pins.get(&x.project_id)?)))
        {
            None => plan.extra.push((e.kind, e.disk_name())),
            Some((x, pin)) => {
                if *pin != x.version_id {
                    plan.behind.push((x.clone(), pin.clone()));
                }
                if !e.enabled {
                    plan.disabled.push((e.kind, e.file_name.clone()));
                }
            }
        }
    }
    plan
}

/// What game `t` has switched on now, in its own era and with its own shader loader (Iris's settings when it has
/// none: a pack's game before Iris is in); `None` when its settings cannot be read.
fn switched_now(t: &Target) -> Option<pgl_core::packopts::Switched> {
    use pgl_core::packopts as po;
    let loader = t.shader_loader.unwrap_or(po::ShaderLoader::Iris);
    po::switched(&t.game_dir, po::era(&t.minecraft), Some(loader)).ok()
}

/// Whether the game uses `file` of `kind` by what it has switched on (`act`, `packact::read_current`): `Some(1)` the
/// shader pack Iris uses, a resource pack's place on the game's list counted from the top, `None` otherwise.
fn in_use(
    act: Option<&pgl_core::packact::Activation>,
    kind: ContentKind,
    file: &str,
) -> Option<u32> {
    let act = act?;
    match kind {
        ContentKind::Shader => (act.shader.as_deref() == Some(file)).then_some(1),
        ContentKind::ResourcePack => (act.resource_packs.iter())
            .position(|p| p == file)
            .map(|i| i as u32 + 1),
        _ => None,
    }
}

#[cfg(test)]
mod in_use_tests {
    use super::*;

    /// A game's own files as the game writes them: options.txt lists resource packs bottom first with `file/`, Iris's
    /// config names the shader pack.
    #[test]
    fn the_packs_in_use_are_read_from_options_and_iris_with_the_top_pack_first() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path();
        std::fs::create_dir_all(game.join("config")).unwrap();
        std::fs::write(
            game.join("options.txt"),
            "version:4189\nresourcePacks:[\"vanilla\",\"file/Low.zip\",\"file/High.zip\"]\n",
        )
        .unwrap();
        std::fs::write(
            game.join("config/iris.properties"),
            "enableShaders=true\nshaderPack=Complementary.zip\n",
        )
        .unwrap();
        let act = pgl_core::packact::read_current(game).map(|(_, a)| a);
        let act = act.as_ref();
        assert_eq!(in_use(act, ContentKind::ResourcePack, "High.zip"), Some(1));
        assert_eq!(in_use(act, ContentKind::ResourcePack, "Low.zip"), Some(2));
        assert_eq!(in_use(act, ContentKind::ResourcePack, "Other.zip"), None);
        assert_eq!(
            in_use(act, ContentKind::Shader, "Complementary.zip"),
            Some(1)
        );
        assert_eq!(in_use(act, ContentKind::Shader, "Other.zip"), None);
        assert_eq!(in_use(act, ContentKind::Mod, "High.zip"), None);
        // Shaders switched off: no shader pack in use.
        std::fs::write(
            game.join("config/iris.properties"),
            "enableShaders=false\nshaderPack=Complementary.zip\n",
        )
        .unwrap();
        let act = pgl_core::packact::read_current(game).map(|(_, a)| a);
        assert_eq!(
            in_use(act.as_ref(), ContentKind::Shader, "Complementary.zip"),
            None
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An addon that needs Controlify, with our pad on: disabling the addon, never installing Controlify (the pad
    /// sync would disable it again on the next start). With the pad off, or another missing mod, the usual fixes.
    #[test]
    fn a_missing_controller_mod_is_never_installed_beside_the_pad() {
        let need = |id: &str| Finding::Needs {
            by: modcheck::Side {
                id: "addon".into(),
                name: "Addon".into(),
                version: "1.0".into(),
                file: Some("addon-1.0.jar".into()),
            },
            id: id.into(),
            predicate: "*".into(),
            have: None,
        };
        assert_eq!(
            controller_fixes(&need("controlify"), true),
            Some(vec![ModFix::Disable {
                file: "addon-1.0.jar".into(),
                name: "Addon".into()
            }])
        );
        assert_eq!(controller_fixes(&need("controlify"), false), None);
        assert_eq!(controller_fixes(&need("fabric-api"), true), None);
    }

    /// A record item, as core writes it, for `file` with the hash `sha512`.
    fn item(project: &str, file: &str, sha512: &str) -> serde_json::Value {
        serde_json::json!({
            "kind": "mod", "project_id": project, "slug": project, "title": project,
            "version_id": "v1", "version_number": "1.0", "file_name": file, "sha512": sha512,
            "url": "https://cdn.modrinth.com/x", "size": 1, "side": null,
            "published": "2026-11-01T00:00:00Z", "enabled": true, "dependency": false,
            "requires": []
        })
    }

    /// Ready packs are brought exactly to their pins before Play: a pack project not in the
    /// folder is installed, an item (a dependency too) off its pin either way goes to it, a file
    /// no pin names goes, a pinned item switched off comes on; Iris's settings file beside a shader
    /// pack is the game's and never counts. A folder as pinned needs nothing.
    #[test]
    fn a_pack_sync_plans_the_folder_exactly_to_the_pins() {
        use modrinth::content::Entry;
        let rec = |project: &str, version: &str| -> modrinth::Item {
            let mut v = item(project, &format!("{project}.jar"), "h");
            v["version_id"] = version.into();
            serde_json::from_value(v).unwrap()
        };
        let entry = |kind, file: &str, enabled, item: Option<modrinth::Item>| Entry {
            kind,
            file_name: file.into(),
            enabled,
            sha512: "h".into(),
            size: 1,
            item,
        };
        let pins: std::collections::BTreeMap<String, String> = [
            ("AAAAAAAA", "a2"),
            ("BBBBBBBB", "b1"),
            ("DEPDEPDE", "d3"),
            ("CCCCCCCC", "c1"),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
        let pack = |id: &str| PackItem {
            id: id.into(),
            name: id.into(),
            kind: ContentKind::Mod,
            pins: pins.clone(),
            beta: false,
            active: None,
            options: Default::default(),
            shader_options: Default::default(),
            settings: Default::default(),
            remove: Default::default(),
        };
        let items = [pack("AAAAAAAA"), pack("BBBBBBBB"), pack("CCCCCCCC")];
        let m =
            |p: &str, v: &str| entry(ContentKind::Mod, &format!("{p}.jar"), true, Some(rec(p, v)));
        let mut c1 = m("CCCCCCCC", "c1");
        c1.enabled = false;
        let folder = [
            m("AAAAAAAA", "a3"),
            m("DEPDEPDE", "d3"),
            m("OWNOWNOW", "o1"),
            c1,
            entry(ContentKind::Mod, "reczny.jar", true, None),
            entry(ContentKind::Shader, "pack.zip.txt", true, None),
        ];
        let plan = pack_sync_plan(&folder, &items);
        assert_eq!(plan.missing, ["BBBBBBBB"]);
        assert_eq!(plan.behind, [(rec("AAAAAAAA", "a3"), "a2".to_string())]);
        assert_eq!(
            plan.extra,
            [
                (ContentKind::Mod, "OWNOWNOW.jar".to_string()),
                (ContentKind::Mod, "reczny.jar".to_string())
            ]
        );
        assert_eq!(
            plan.disabled,
            [(ContentKind::Mod, "CCCCCCCC.jar".to_string())]
        );
        let exact = [
            m("AAAAAAAA", "a2"),
            m("BBBBBBBB", "b1"),
            m("CCCCCCCC", "c1"),
            m("DEPDEPDE", "d3"),
            entry(ContentKind::Shader, "pack.zip.txt", true, None),
        ];
        assert!(pack_sync_plan(&exact, &items).is_empty());
    }

    /// the AMD test machine's game folder: only our pad jar, no record. Then a record whose Fabric API
    /// jar was deleted by hand: the hit is not „zainstalowany” (the plan would install it).
    #[test]
    fn a_hit_is_installed_only_when_its_file_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let target = Target::new(dir.path().join("inst"), "26.3", true);
        let mods = target.game_dir.join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("playergency-pad-0.1.0.jar"), b"pad").unwrap();
        assert!(installed_projects(&target).is_empty());
        // The hashes as the scan reads them, while both jars are there; then Fabric API's goes.
        std::fs::write(mods.join("sodium.jar"), b"sodium").unwrap();
        std::fs::write(mods.join("fabric-api.jar"), b"fabric api").unwrap();
        let scan = modrinth::content::scan(&target).unwrap();
        let hash = |f: &str| scan.find(f)[0].sha512.clone();
        let record = serde_json::json!({"format": 1, "items": [
            item("P7dR8mSH", "fabric-api.jar", &hash("fabric-api.jar")),
            item("AANobbMI", "sodium.jar", &hash("sodium.jar")),
        ]});
        std::fs::remove_file(mods.join("fabric-api.jar")).unwrap();
        std::fs::write(target.record_path(), record.to_string()).unwrap();
        assert!(
            modrinth::Record::load(&target)
                .unwrap()
                .find("P7dR8mSH")
                .is_some()
        );
        let installed = installed_projects(&target);
        assert!(installed.contains("AANobbMI"));
        assert!(!installed.contains("P7dR8mSH"), "its jar is gone");
    }

    /// A NeoForge game in the Library: Mody and Shadery open on it, ask Modrinth for NeoForge
    /// builds, and Shadery says why where Iris has no NeoForge build; a vanilla game keeps its refusal.
    #[test]
    fn a_neoforge_game_browses_neoforge_mods_and_shaders_where_iris_runs() {
        use wiremock::matchers::{method, path, query_param};
        use wiremock::{Mock, ResponseTemplate};
        let rig = SyncRig::new();
        let layout = rig.mods.layout.clone();
        let mut neo = instance::InstanceConfig::new("neo", PACK_MC);
        neo.neoforge = Some("26.3.0.119".into());
        instance::create(&layout, &neo).unwrap();
        instance::create(&layout, &instance::InstanceConfig::new("plain", PACK_MC)).unwrap();
        let t = rig.target("neo");
        assert!(t.neoforge && !t.fabric);
        assert_eq!(rig.mods.refusal(&t, ContentKind::Mod), None);
        assert_eq!(rig.mods.refusal(&t, ContentKind::Shader), None);
        let plain = rig.target("plain");
        assert!(rig.mods.refusal(&plain, ContentKind::Mod).is_some());
        let empty = serde_json::json!({"hits": [], "offset": 0, "limit": 20, "total_hits": 0});
        for facets in [
            r#"[["project_type:mod"],["versions:26.3"],["categories:neoforge"]]"#,
            r#"[["project_type:shader"],["versions:26.3"],["categories:iris"]]"#,
        ] {
            rig.rt.block_on(
                Mock::given(method("GET"))
                    .and(path("/search"))
                    .and(query_param("facets", facets))
                    .respond_with(ResponseTemplate::new(200).set_body_json(&empty))
                    .mount(&rig.server),
            );
        }
        let iris = |loaders: &[&str]| {
            let v: Vec<serde_json::Value> = (loaders.iter())
                .map(|l| {
                    serde_json::json!({
                        "id": format!("iris-{l}"), "project_id": modrinth::IRIS_PROJECT, "name": "Iris",
                        "version_number": "1.12.3", "version_type": "release",
                        "date_published": "2026-12-01T00:00:00Z", "game_versions": [PACK_MC],
                        "loaders": [l], "status": "listed", "dependencies": [],
                        "files": [{"hashes": {"sha512": "00", "sha1": "00"}, "url": "https://cdn.modrinth.com/x.jar",
                            "filename": "iris.jar", "primary": true, "size": 1, "file_type": null}]
                    })
                })
                .collect();
            Mock::given(method("GET"))
                .and(path(format!("/project/{}/version", modrinth::IRIS_PROJECT)))
                .respond_with(ResponseTemplate::new(200).set_body_json(v))
        };
        assert!(rig.mods.search("neo", ContentKind::Mod, "", 0).is_ok());
        // Iris for Fabric only: Shadery says why, before any search.
        rig.rt.block_on(iris(&["fabric"]).mount(&rig.server));
        let why = rig
            .mods
            .search("neo", ContentKind::Shader, "", 0)
            .unwrap_err();
        assert!(
            why.contains("Iris has no NeoForge build for Minecraft 26.3"),
            "{why}"
        );
        assert!(rig.mods.plan("neo", ContentKind::Shader, "x").is_err());
        // Iris for NeoForge: the shader list opens.
        rig.rt.block_on(rig.server.reset());
        rig.rt.block_on(
            Mock::given(method("GET"))
                .and(path("/search"))
                .and(query_param(
                    "facets",
                    r#"[["project_type:shader"],["versions:26.3"],["categories:iris"]]"#,
                ))
                .respond_with(ResponseTemplate::new(200).set_body_json(&empty))
                .mount(&rig.server),
        );
        rig.rt
            .block_on(iris(&["fabric", "neoforge"]).mount(&rig.server));
        assert!(rig.mods.search("neo", ContentKind::Shader, "", 0).is_ok());
    }

    /// A new NeoForge game's Mody list stayed empty until its first Play when Nowa gra
    /// made a Quilt or NeoForge game vanilla and saved its loader afterwards (model → backend save queue), while Mody
    /// opened at once and searched a game that was still vanilla. Each game, Fabric, Quilt and NeoForge, is browsed
    /// right after it is made, with nothing else applied: the search asks Modrinth for the game's own loader.
    #[test]
    fn a_new_game_browses_its_loaders_mods_right_after_it_is_made() {
        use super::super::instances::{GameInstances, InstanceStore};
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};
        let rig = SyncRig::new();
        let store = GameInstances::new(
            GameDirs::core(rig.mods.layout.clone()),
            Arc::new(LangCell::new(Lang::En)),
        );
        let empty = serde_json::json!({"hits": [], "offset": 0, "limit": 20, "total_hits": 0});
        rig.rt.block_on(
            Mock::given(method("GET"))
                .and(path("/search"))
                .respond_with(ResponseTemplate::new(200).set_body_json(&empty))
                .mount(&rig.server),
        );
        for (title, loader, version, facet) in [
            ("Fab", Loader::Fabric, "0.18.1", r#"["categories:fabric"]"#),
            (
                "Qui",
                Loader::Quilt,
                "0.30.2",
                r#"["categories:quilt","categories:fabric"]"#,
            ),
            (
                "Neo",
                Loader::NeoForge,
                "26.3.0.119",
                r#"["categories:neoforge"]"#,
            ),
        ] {
            let id = store
                .create_own(title, PACK_MC, loader, Some(version.into()))
                .unwrap();
            let hits = rig.mods.search(&id, ContentKind::Mod, "", 0);
            assert!(hits.is_ok(), "{title}: {hits:?}");
            let asked = rig.rt.block_on(rig.server.received_requests()).unwrap();
            let url = asked.last().unwrap().url.clone();
            let facets = (url.query_pairs())
                .find(|(k, _)| k == "facets")
                .map(|(_, v)| v.into_owned())
                .unwrap_or_default();
            assert!(facets.ends_with(&format!("{facet}]")), "{title}: {facets}");
            let cfg = instance::load(&rig.mods.layout, &id).unwrap();
            assert_eq!(
                (cfg.fabric_loader.is_some(), cfg.neoforge.is_some()),
                (loader != Loader::NeoForge, loader == Loader::NeoForge),
                "{title}"
            );
        }
    }

    /// The same for a NeoForge `.mrpack` (Dodaj grę → a file): the game it makes browses NeoForge's mods at once.
    #[test]
    fn a_neoforge_mrpack_game_browses_neoforge_mods_right_after_it_is_made() {
        use super::super::addgame::{GameSource, RealGames};
        use super::super::fake::FakeVersions;
        use super::super::instances::GameInstances;
        use std::io::Write as _;
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};
        let rig = SyncRig::new();
        let layout = rig.mods.layout.clone();
        let lang = Arc::new(LangCell::new(Lang::En));
        let games = RealGames::with_api(
            GameDirs::core(layout.clone()),
            Arc::new(GameInstances::new(
                GameDirs::core(layout.clone()),
                lang.clone(),
            )),
            Arc::new(FakeVersions::default()),
            lang,
            None,
            Modrinth::new(
                &Endpoints::all(&rig.server.uri()),
                ClientOpts { allow_http: true },
            )
            .unwrap(),
        )
        .unwrap();
        let empty = serde_json::json!({"hits": [], "offset": 0, "limit": 20, "total_hits": 0});
        rig.rt.block_on(
            Mock::given(method("GET"))
                .and(path("/search"))
                .respond_with(ResponseTemplate::new(200).set_body_json(&empty))
                .mount(&rig.server),
        );
        let index = serde_json::json!({
            "formatVersion": 1, "game": "minecraft", "versionId": "1.0", "name": "Neo Pack", "files": [],
            "dependencies": {"minecraft": PACK_MC, "neoforge": "26.3.0.119"},
        });
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file(
            "modrinth.index.json",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(index.to_string().as_bytes()).unwrap();
        let file = rig.mods.layout.root().join("neo.mrpack");
        std::fs::write(&file, zip.finish().unwrap().into_inner()).unwrap();
        let (id, outcome) = games.import(&file, &|_| {});
        let id = id.unwrap_or_else(|| panic!("{outcome:?}"));
        assert_eq!(
            instance::load(&layout, &id).unwrap().neoforge.as_deref(),
            Some("26.3.0.119")
        );
        assert!(rig.mods.search(&id, ContentKind::Mod, "", 0).is_ok());
        let asked = rig.rt.block_on(rig.server.received_requests()).unwrap();
        let url = &asked
            .iter()
            .rfind(|r| r.url.path() == "/search")
            .unwrap()
            .url;
        assert!(
            url.query_pairs()
                .any(|(k, v)| k == "facets" && v.ends_with(r#"["categories:neoforge"]]"#)),
            "{url}"
        );
    }

    /// A Quilt `.mrpack` (Modrinth's `quilt-loader`): Import accepts it and Dodaj grę makes a Quilt game on exactly
    /// the pack's Quilt Loader, as a CurseForge Quilt pack does.
    #[test]
    fn a_quilt_mrpack_installs_as_a_quilt_game() {
        use super::super::addgame::{GameSource, RealGames};
        use super::super::fake::FakeVersions;
        use super::super::instances::GameInstances;
        use std::io::Write as _;
        let rig = SyncRig::new();
        let layout = rig.mods.layout.clone();
        let lang = Arc::new(LangCell::new(Lang::En));
        let games = RealGames::with_api(
            GameDirs::core(layout.clone()),
            Arc::new(GameInstances::new(
                GameDirs::core(layout.clone()),
                lang.clone(),
            )),
            Arc::new(FakeVersions::default()),
            lang,
            None,
            Modrinth::new(
                &Endpoints::all(&rig.server.uri()),
                ClientOpts { allow_http: true },
            )
            .unwrap(),
        )
        .unwrap();
        let index = serde_json::json!({
            "formatVersion": 1, "game": "minecraft", "versionId": "1.0", "name": "Quilt Pack", "files": [],
            "dependencies": {"minecraft": PACK_MC, "quilt-loader": "0.29.1"},
        });
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file(
            "modrinth.index.json",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(index.to_string().as_bytes()).unwrap();
        let file = rig.mods.layout.root().join("quilt.mrpack");
        std::fs::write(&file, zip.finish().unwrap().into_inner()).unwrap();
        let info = games.detect(&file).unwrap();
        assert!(info.refused.is_none(), "{info:?}");
        let (id, outcome) = games.import(&file, &|_| {});
        let id = id.unwrap_or_else(|| panic!("{outcome:?}"));
        let cfg = instance::load(&layout, &id).unwrap();
        assert_eq!(cfg.loader, instance::LoaderKind::Quilt);
        assert_eq!(cfg.fabric_loader.as_deref(), Some("0.29.1"));
    }

    /// An archive refused whole over one file name says which file, in the player's words, made safe to show: a
    /// `.mrpack`'s override, a zipped game folder's entry, a MultiMC/Prism zip's jar mod (in Import's look and in the
    /// import itself). Nothing is left behind.
    #[test]
    fn an_import_refused_over_one_name_names_it() {
        use super::super::addgame::{GameSource, RealGames};
        use super::super::fake::FakeVersions;
        use super::super::instances::GameInstances;
        use std::io::Write as _;
        let rig = SyncRig::new();
        let layout = rig.mods.layout.clone();
        let lang = Arc::new(LangCell::new(Lang::Pl));
        let games = RealGames::with_api(
            GameDirs::core(layout.clone()),
            Arc::new(GameInstances::new(
                GameDirs::core(layout.clone()),
                lang.clone(),
            )),
            Arc::new(FakeVersions::default()),
            lang.clone(),
            None,
            Modrinth::new(
                &Endpoints::all(&rig.server.uri()),
                ClientOpts { allow_http: true },
            )
            .unwrap(),
        )
        .unwrap();
        let zip_of = |name: &str, entries: &[(&str, &[u8])]| {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            for (n, b) in entries {
                zip.start_file(*n, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(b).unwrap();
            }
            let file = layout.root().join(name);
            std::fs::write(&file, zip.finish().unwrap().into_inner()).unwrap();
            file
        };
        let games_now = || instance::list(&layout).unwrap_or_default().len();
        let before = games_now();

        // A .mrpack with an override Windows cannot hold, a control character in its name.
        let index = serde_json::json!({
            "formatVersion": 1, "game": "minecraft", "versionId": "1.0", "name": "Evil", "files": [],
            "dependencies": {"minecraft": PACK_MC, "fabric-loader": "0.17.2"},
        });
        let pack = zip_of(
            "evil.mrpack",
            &[
                ("modrinth.index.json", index.to_string().as_bytes()),
                ("overrides/config/nul\u{7}.txt", b"x"),
            ],
        );
        let said = "Tego nie da się zaimportować: plik „config/nul.txt” ma niedozwoloną nazwę.";
        assert_eq!(games.detect(&pack).unwrap_err(), said);
        let (id, outcome) = games.import(&pack, &|_| {});
        assert_eq!(id, None);
        assert_eq!(outcome, Outcome::Failed(said.into()));
        // The same pack from Modrinth (an install, not an import) says it as a pack's install.
        let e = pgl_core::modrinth::mrpack::open(&pack).err().unwrap();
        assert_eq!(
            games.bad_pack_text(&e),
            "Paczki nie da się zainstalować: plik „config/nul.txt” ma niedozwoloną nazwę."
        );

        // A zipped game folder with one name Windows cannot hold.
        let game = zip_of(
            "world.zip",
            &[("saves/w/level.dat", b"w"), ("saves/w/a:b.dat", b"x")],
        );
        assert!(games.detect(&game).is_ok());
        let (id, outcome) = games.import(&game, &|_| {});
        assert_eq!(id, None);
        assert_eq!(
            outcome,
            Outcome::Failed(
                "Tego nie da się zaimportować: plik „saves/w/a:b.dat” ma niedozwoloną nazwę."
                    .into()
            )
        );

        // A MultiMC/Prism zip with a jar mod at a reserved device name: refused in Import's look already.
        let mmc_pack = br#"{"formatVersion":1,"components":[{"uid":"net.minecraft","version":"b1.7.3"},{"uid":"custom.x"}]}"#;
        let mmc = zip_of(
            "inst.zip",
            &[
                ("mmc-pack.json", mmc_pack),
                ("instance.cfg", b"InstanceType=OneSix\nname=X\n"),
                ("patches/custom.x.json", br#"{"uid":"custom.x","name":"X"}"#),
                ("jarmods/AUX.jar", b"j"),
            ],
        );
        let said = "Tego nie da się zaimportować: plik „jarmods/AUX.jar” ma niedozwoloną nazwę.";
        assert_eq!(games.detect(&mmc).unwrap_err(), said);
        assert_eq!(games.import(&mmc, &|_| {}).1, Outcome::Failed(said.into()));

        // English too.
        lang.set(Lang::En);
        assert_eq!(
            games.detect(&mmc).unwrap_err(),
            "That cannot be imported: the file “jarmods/AUX.jar” has a name the launcher does not allow."
        );
        assert_eq!(games_now(), before, "a refused import left a game behind");
    }

    /// Import's confirmation adds one line exactly for an instance whose patches take a library from JitPack or
    /// start a main class of their own (Better than Adventure); never for the same instance without them, a plain
    /// game zip or a refused instance. Information only: such an instance is not refused.
    #[test]
    fn import_says_when_an_instance_replaces_part_of_the_game() {
        use super::super::addgame::{CHANGES_GAME, GameSource, RealGames};
        use super::super::fake::FakeVersions;
        use super::super::instances::GameInstances;
        use std::io::Write as _;
        const PACK: &[u8] =
            include_bytes!("../../../pgl-core/tests/fixtures/bta-8_0_1-mmc-pack.json");
        const MC: &str =
            include_str!("../../../pgl-core/tests/fixtures/bta-8_0_1-net.minecraft.json");
        const LWJGL: &[u8] =
            include_bytes!("../../../pgl-core/tests/fixtures/bta-8_0_1-org.lwjgl.json");
        const JARMOD: &[u8] =
            include_bytes!("../../../pgl-core/tests/fixtures/bta-8_0_1-custom.jarmod.bta.json");
        let rig = SyncRig::new();
        let layout = rig.mods.layout.clone();
        let lang = Arc::new(LangCell::new(Lang::Pl));
        let games = RealGames::with_api(
            GameDirs::core(layout.clone()),
            Arc::new(GameInstances::new(
                GameDirs::core(layout.clone()),
                lang.clone(),
            )),
            Arc::new(FakeVersions::default()),
            lang,
            None,
            Modrinth::new(
                &Endpoints::all(&rig.server.uri()),
                ClientOpts { allow_http: true },
            )
            .unwrap(),
        )
        .unwrap();
        let zip_of = |name: &str, entries: &[(&str, &[u8])]| {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            for (n, b) in entries {
                zip.start_file(*n, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(b).unwrap();
            }
            let file = layout.root().join(name);
            std::fs::write(&file, zip.finish().unwrap().into_inner()).unwrap();
            file
        };
        let jar = {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            w.start_file(
                "net/minecraft/client/Minecraft.class",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            w.write_all(b"bta").unwrap();
            w.finish().unwrap().into_inner()
        };
        let bta = |name: &str, mc: &str, jarmod: &[u8]| {
            zip_of(
                name,
                &[
                    ("mmc-pack.json", PACK),
                    ("instance.cfg", b"InstanceType=OneSix\nname=BTA\n"),
                    ("patches/net.minecraft.json", mc.as_bytes()),
                    ("patches/org.lwjgl.json", LWJGL),
                    ("patches/custom.jarmod.bta.json", JARMOD),
                    ("jarmods/bta.jar", jarmod),
                ],
            )
        };
        let line = || Some(Text::new(CHANGES_GAME.0, CHANGES_GAME.1));
        // Better than Adventure as published: its libraries from JitPack.
        let info = games.detect(&bta("bta.zip", MC, &jar)).unwrap();
        assert!(info.refused.is_none(), "{info:?}");
        assert_eq!(info.note, line());
        // The same instance with its libraries from Maven Central: no line.
        let central = MC.replace(
            "https://jitpack.io/",
            "https://repo.maven.apache.org/maven2/",
        );
        let info = games.detect(&bta("central.zip", &central, &jar)).unwrap();
        assert!(info.refused.is_none(), "{info:?}");
        assert_eq!(info.note, None);
        // A main class of its own, without JitPack: the line.
        let mut v: serde_json::Value = serde_json::from_str(&central).unwrap();
        v["mainClass"] = "com.example.Start".into();
        let info = games
            .detect(&bta("main.zip", &v.to_string(), &jar))
            .unwrap();
        assert!(info.refused.is_none(), "{info:?}");
        assert_eq!(info.note, line());
        // A refused instance (BTA's updater) says why it is refused, nothing more.
        let updater = {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            w.start_file(
                "b100/installer/Main.class",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            w.write_all(b"x").unwrap();
            w.finish().unwrap().into_inner()
        };
        let info = games.detect(&bta("updater.zip", MC, &updater)).unwrap();
        assert!(info.refused.is_some() && info.note.is_none(), "{info:?}");
        // A plain zipped game folder: no line.
        let plain = zip_of("plain.zip", &[("saves/w/level.dat", b"w")]);
        assert_eq!(games.detect(&plain).unwrap().note, None);
    }

    /// A Modrinth pack published on both Quilt and Fabric: its Quilt game is offered the pack's newer `quilt` version
    /// (never the newest Fabric one), a Fabric version is refused as an update of the Quilt game and a Quilt version
    /// as an update of the Fabric game (each a new game, as `same_game` does for CurseForge), and the Quilt update
    /// moves the game to the pack's Quilt Loader.
    #[test]
    fn a_quilt_game_updates_on_quilt_only_and_a_fabric_game_on_fabric_only() {
        use super::super::addgame::{GameSource, RealGames};
        use super::super::fake::FakeVersions;
        use super::super::instances::GameInstances;
        use std::io::Write as _;
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};
        let rig = SyncRig::new();
        let layout = rig.mods.layout.clone();
        let lang = Arc::new(LangCell::new(Lang::En));
        let games = RealGames::with_api(
            GameDirs::core(layout.clone()),
            Arc::new(GameInstances::new(
                GameDirs::core(layout.clone()),
                lang.clone(),
            )),
            Arc::new(FakeVersions::default()),
            lang,
            None,
            Modrinth::new(
                &Endpoints::all(&rig.server.uri()),
                ClientOpts { allow_http: true },
            )
            .unwrap(),
        )
        .unwrap();
        let base = rig.server.uri();
        // (id, Modrinth loader, index dependency, loader version, published), newest first as Modrinth lists them.
        let versions = [
            ("fab2", "fabric", "fabric-loader", "0.18.1", "2026-12-05"),
            ("qui2", "quilt", "quilt-loader", "0.30.2", "2026-12-03"),
            ("qui1", "quilt", "quilt-loader", "0.29.1", "2026-12-01"),
        ];
        let mut listed = Vec::new();
        for (id, loader, dep, at, date) in versions {
            let index = serde_json::json!({
                "formatVersion": 1, "game": "minecraft", "versionId": id, "name": "Both Pack", "files": [],
                "dependencies": {"minecraft": PACK_MC, dep: at},
            });
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            zip.start_file(
                "modrinth.index.json",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            zip.write_all(index.to_string().as_bytes()).unwrap();
            let body = zip.finish().unwrap().into_inner();
            listed.push(serde_json::json!({
                "id": id, "project_id": "BothPack", "name": id, "version_number": id,
                "version_type": "release", "date_published": format!("{date}T00:00:00Z"),
                "game_versions": [PACK_MC], "loaders": [loader],
                "files": [{
                    "hashes": {"sha512": sha512_of(&body), "sha1": "0".repeat(40)},
                    "url": format!("{base}/files/{id}.mrpack"), "filename": format!("{id}.mrpack"),
                    "primary": true, "size": body.len(),
                }],
            }));
            rig.rt.block_on(
                Mock::given(method("GET"))
                    .and(path(format!("/files/{id}.mrpack")))
                    .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
                    .mount(&rig.server),
            );
        }
        rig.rt.block_on(
            Mock::given(method("GET"))
                .and(path("/project/BothPack/version"))
                .respond_with(ResponseTemplate::new(200).set_body_json(&listed))
                .mount(&rig.server),
        );
        let (quilt, outcome) = games.install("BothPack", "qui1", &|_| {});
        let quilt = quilt.unwrap_or_else(|| panic!("{outcome:?}"));
        let (fabric, outcome) = games.install("BothPack", "fab2", &|_| {});
        let fabric = fabric.unwrap_or_else(|| panic!("{outcome:?}"));
        let cfg = |id: &str| instance::load(&layout, id).unwrap();
        assert_eq!(cfg(&quilt).loader, instance::LoaderKind::Quilt);
        assert_eq!(cfg(&fabric).loader, instance::LoaderKind::Fabric);
        // The offer: the Quilt game its pack's newer Quilt version, the Fabric game nothing (no newer Fabric one).
        let offered: Vec<(String, String)> = (games.updates().unwrap().into_iter())
            .map(|u| (u.instance, u.version.id))
            .collect();
        assert_eq!(offered, [(quilt.clone(), "qui2".to_string())]);
        // Across loaders: refused, the game untouched.
        for (game, other) in [(&quilt, "fab2"), (&fabric, "qui2")] {
            let Outcome::Failed(why) = games.update(game, other, &|_| {}) else {
                panic!("{other} updated a game of the other loader");
            };
            assert!(why.contains("another loader"), "{why}");
        }
        assert_eq!(
            (cfg(&quilt).loader, cfg(&quilt).fabric_loader.as_deref()),
            (instance::LoaderKind::Quilt, Some("0.29.1"))
        );
        assert_eq!(cfg(&fabric).loader, instance::LoaderKind::Fabric);
        // On its own loader: updated, and the game follows the pack's Quilt Loader.
        let outcome = games.update(&quilt, "qui2", &|_| {});
        assert!(!matches!(outcome, Outcome::Failed(_)), "{outcome:?}");
        assert_eq!(
            (cfg(&quilt).loader, cfg(&quilt).fabric_loader.as_deref()),
            (instance::LoaderKind::Quilt, Some("0.30.2"))
        );
        assert!(games.updates().unwrap().is_empty());
    }

    /// A Modrinth pack with a release for a newer Minecraft: the game is offered it (its own Minecraft's update kept
    /// beside, an older Minecraft's later patch never); without the player's word it is refused; with it the worlds
    /// are copied first (no room: nothing changes), the game moves to the pack's Minecraft and loader, and „Przywróć
    /// stan sprzed aktualizacji” brings the old versions back with the content.
    #[test]
    fn a_packs_update_moves_the_game_to_a_newer_minecraft_after_copying_its_worlds() {
        use super::super::addgame::{GameSource, RealGames};
        use super::super::fake::FakeVersions;
        use super::super::instances::GameInstances;
        use std::io::Write as _;
        use std::sync::atomic::{AtomicU64, Ordering};
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};
        let rig = SyncRig::new();
        let layout = rig.mods.layout.clone();
        let lang = Arc::new(LangCell::new(Lang::En));
        let room = Arc::new(AtomicU64::new(u64::MAX));
        let free = room.clone();
        let games = RealGames::with_api(
            GameDirs::core(layout.clone()),
            Arc::new(GameInstances::new(
                GameDirs::core(layout.clone()),
                lang.clone(),
            )),
            Arc::new(FakeVersions::default()),
            lang,
            None,
            Modrinth::new(
                &Endpoints::all(&rig.server.uri()),
                ClientOpts { allow_http: true },
            )
            .unwrap(),
        )
        .unwrap()
        .with_free(Arc::new(move |_| Some(free.load(Ordering::SeqCst))));
        let base = rig.server.uri();
        // (id, Minecraft, Fabric Loader, published), newest first as Modrinth lists them.
        let versions = [
            ("old", "26.2", "0.18.0", "2026-12-12"),
            ("n1", "26.4", "0.19.0", "2026-12-10"),
            ("s2", "26.3", "0.18.2", "2026-12-08"),
            ("s1", "26.3", "0.18.1", "2026-12-01"),
        ];
        let mut listed = Vec::new();
        for (id, mc, at, date) in versions {
            let index = serde_json::json!({
                "formatVersion": 1, "game": "minecraft", "versionId": id, "name": "Moving Pack", "files": [],
                "dependencies": {"minecraft": mc, "fabric-loader": at},
            });
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            let opts = zip::write::SimpleFileOptions::default();
            zip.start_file("modrinth.index.json", opts).unwrap();
            zip.write_all(index.to_string().as_bytes()).unwrap();
            zip.start_file("overrides/config/pack.txt", opts).unwrap();
            zip.write_all(id.as_bytes()).unwrap();
            let body = zip.finish().unwrap().into_inner();
            listed.push(serde_json::json!({
                "id": id, "project_id": "MovingPack", "name": id, "version_number": id,
                "version_type": "release", "date_published": format!("{date}T00:00:00Z"),
                "game_versions": [mc], "loaders": ["fabric"],
                "files": [{
                    "hashes": {"sha512": sha512_of(&body), "sha1": "0".repeat(40)},
                    "url": format!("{base}/files/{id}.mrpack"), "filename": format!("{id}.mrpack"),
                    "primary": true, "size": body.len(),
                }],
            }));
            rig.rt.block_on(
                Mock::given(method("GET"))
                    .and(path(format!("/files/{id}.mrpack")))
                    .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
                    .mount(&rig.server),
            );
        }
        rig.rt.block_on(
            Mock::given(method("GET"))
                .and(path("/project/MovingPack/version"))
                .respond_with(ResponseTemplate::new(200).set_body_json(&listed))
                .mount(&rig.server),
        );
        let (game, outcome) = games.install("MovingPack", "s1", &|_| {});
        let game = game.unwrap_or_else(|| panic!("{outcome:?}"));
        let cfg = || instance::load(&layout, &game).unwrap();
        let versions_of = || (cfg().minecraft, cfg().fabric_loader);
        assert_eq!(versions_of(), ("26.3".into(), Some("0.18.1".into())));
        let game_dir = GameDirs::core(layout.clone()).game(&game).unwrap();
        let level = game_dir.join("saves/Alfa/level.dat");
        std::fs::create_dir_all(level.parent().unwrap()).unwrap();
        std::fs::write(&level, b"alfa on 26.3").unwrap();
        let pack_file = || std::fs::read_to_string(game_dir.join("config/pack.txt")).unwrap();
        assert_eq!(pack_file(), "s1");
        // The offer: the newest overall, on the newer Minecraft, with the own Minecraft's update beside it; the
        // ready pack's game and the plain own game of the rig get none.
        let offered = games.updates().unwrap();
        assert_eq!(offered.len(), 1, "{offered:?}");
        assert_eq!(
            (
                offered[0].instance.as_str(),
                offered[0].version.id.as_str(),
                offered[0].minecraft.as_deref(),
                offered[0].stay.as_ref().map(|v| v.id.as_str()),
            ),
            (game.as_str(), "n1", Some("26.4"), Some("s2"))
        );
        // Without the player's word a version for another Minecraft is a new game; an older one always.
        for (version, moving) in [("n1", false), ("old", true), ("old", false)] {
            let outcome = match moving {
                true => games.update_moving(&game, version, &|_| {}),
                false => games.update(&game, version, &|_| {}),
            };
            let Outcome::Failed(why) = outcome else {
                panic!("{version} (moving {moving}) updated the game");
            };
            assert!(why.contains("another Minecraft"), "{why}");
        }
        let copies = layout.root().join("backups").join(&game);
        assert!(!copies.exists());
        // No room for the worlds' copy: refused, nothing changed.
        room.store(1000, Ordering::SeqCst);
        let Outcome::Failed(why) = games.update_moving(&game, "n1", &|_| {}) else {
            panic!("updated without a copy");
        };
        assert!(
            why.contains("Not enough room") && why.contains("not updated"),
            "{why}"
        );
        assert_eq!(versions_of(), ("26.3".into(), Some("0.18.1".into())));
        assert_eq!(pack_file(), "s1");
        assert!(!copies.exists());
        assert_eq!(games.updates().unwrap().len(), 1);
        // With room: the worlds copied, then the pack's content, Minecraft and loader.
        room.store(u64::MAX, Ordering::SeqCst);
        let Outcome::Note(said) = games.update_moving(&game, "n1", &|_| {}) else {
            panic!("no note");
        };
        assert!(
            said.contains("Minecraft 26.4") && said.contains("Worlds → Backups"),
            "{said}"
        );
        assert_eq!(versions_of(), ("26.4".into(), Some("0.19.0".into())));
        assert_eq!(pack_file(), "n1");
        let zips: Vec<std::path::PathBuf> = (std::fs::read_dir(&copies).unwrap())
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(zips.len(), 1, "{zips:?}");
        let name = zips[0].file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name.starts_with("Alfa-") && name.ends_with("-pack-update.zip"),
            "{name}"
        );
        let mut z = zip::ZipArchive::new(std::fs::File::open(&zips[0]).unwrap()).unwrap();
        let mut body = String::new();
        std::io::Read::read_to_string(&mut z.by_name("Alfa/level.dat").unwrap(), &mut body)
            .unwrap();
        assert_eq!(body, "alfa on 26.3");
        assert_eq!(std::fs::read(&level).unwrap(), b"alfa on 26.3");
        assert!(games.updates().unwrap().is_empty());
        // „Przywróć stan sprzed aktualizacji”: the versions the restored content ran on come back with it.
        let Outcome::Note(said) = rig.mods.restore_snapshot(&game) else {
            panic!("no note");
        };
        assert!(
            said.contains("Minecraft 26.3 again") && said.contains("Worlds → Backups"),
            "{said}"
        );
        assert_eq!(versions_of(), ("26.3".into(), Some("0.18.1".into())));
        // Restored once more: the game is on those versions already, nothing more to say.
        assert_eq!(rig.mods.restore_snapshot(&game), Outcome::Done);
        // It is version s1 of its pack again: the move is offered again at once (the answer kept for the floor's
        // two minutes was for what the games had then), and a day later.
        let offered = games.updates().unwrap();
        assert_eq!(
            (offered.len(), offered[0].version.id.as_str()),
            (1, "n1"),
            "{offered:?}"
        );
        let tomorrow = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 86_400;
        let later = games.with_clock(Arc::new(move || tomorrow));
        let offered = later.updates().unwrap();
        assert_eq!(
            (
                offered.len(),
                offered[0].version.id.as_str(),
                offered[0].minecraft.as_deref()
            ),
            (1, "n1", Some("26.4"))
        );
        // The pre-flight's „Przywróć” after a failed first start on the new Minecraft goes the same way.
        let Outcome::Note(_) = later.update_moving(&game, "n1", &|_| {}) else {
            panic!("no note");
        };
        assert_eq!(versions_of(), ("26.4".into(), Some("0.19.0".into())));
        let Outcome::Note(said) = rig.mods.fix(&game, &ModFix::Restore, &|_| {}) else {
            panic!("no note");
        };
        assert!(said.contains("Minecraft 26.3 again"), "{said}");
        assert_eq!(versions_of(), ("26.3".into(), Some("0.18.1".into())));
    }

    /// „Dodaj plik moda”: a Fabric mod goes into the own game's `mods/` and is listed as an own file (no updates);
    /// a ready pack's game and a mod of another loader are refused with the reason.
    #[test]
    fn an_own_mod_file_is_added_to_an_own_game_only() {
        let rig = SyncRig::new();
        let dir = tempfile::tempdir().unwrap();
        let entries = |f: &str| vec![(f.to_string(), b"{}".to_vec())];
        let fab = dir.path().join("my-mod.jar");
        std::fs::write(
            &fab,
            pgl_core::modcheck::testjar::zip_stored(&entries("fabric.mod.json")),
        )
        .unwrap();
        let neo = dir.path().join("neo-mod.jar");
        std::fs::write(
            &neo,
            pgl_core::modcheck::testjar::zip_stored(&entries("META-INF/neoforge.mods.toml")),
        )
        .unwrap();
        assert_eq!(rig.mods.add_file("own", &fab), Outcome::Done);
        let listed = rig.mods.installed("own", ContentKind::Mod).unwrap();
        let m = listed.iter().find(|m| m.id == "my-mod.jar").unwrap();
        assert!(m.local && m.enabled && m.summary.en == "own file", "{m:?}");
        let Outcome::Failed(why) = rig.mods.add_file("own", &neo) else {
            panic!("a NeoForge mod in a Fabric game");
        };
        assert!(why.contains("NeoForge") && why.contains("Fabric"), "{why}");
        let Outcome::Failed(why) = rig.mods.add_file("ready", &fab) else {
            panic!("a ready pack's game");
        };
        assert!(why.contains("ready pack"), "{why}");
        assert!(
            !rig.target("ready")
                .game_dir
                .join("mods/my-mod.jar")
                .exists()
        );
    }

    /// The ready pack's game the sync tests play: a stub Modrinth (wiremock) whose every request
    /// is counted, and the service pointed at it.
    struct SyncRig {
        _dir: tempfile::TempDir,
        rt: tokio::runtime::Runtime,
        server: wiremock::MockServer,
        mods: ModrinthMods,
    }

    const PACK_MC: &str = "26.3";

    impl SyncRig {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let layout = Layout::new(dir.path().join("data"));
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .unwrap();
            let server = rt.block_on(wiremock::MockServer::start());
            let mods = ModrinthMods::new(
                GameDirs::core(layout.clone()),
                &Endpoints::all(&server.uri()),
                ClientOpts { allow_http: true },
                Arc::new(LangCell::new(Lang::En)),
            )
            .unwrap();
            for (id, pack) in [("ready", Some("split")), ("own", None)] {
                let mut cfg = instance::InstanceConfig::new(id, PACK_MC);
                cfg.fabric_loader = Some("0.18.1".into());
                cfg.pack = pack.map(String::from);
                instance::create(&layout, &cfg).unwrap();
            }
            SyncRig {
                _dir: dir,
                rt,
                server,
                mods,
            }
        }

        fn calls(&self) -> usize {
            (self.rt.block_on(self.server.received_requests())).map_or(0, |r| r.len())
        }

        fn target(&self, id: &str) -> Target {
            self.mods.target(id).unwrap()
        }

        /// `files` (project, version id, published) as installed: their jars and the record.
        fn put(&self, id: &str, files: &[(&str, &str, &str)]) {
            let target = self.target(id);
            let mods = target.game_dir.join("mods");
            std::fs::create_dir_all(&mods).unwrap();
            for (project, ..) in files {
                std::fs::write(mods.join(format!("{project}.jar")), jar(project)).unwrap();
            }
            let scan = modrinth::content::scan(&target).unwrap();
            let items: Vec<serde_json::Value> = (files.iter())
                .map(|(project, version, published)| {
                    let file = format!("{project}.jar");
                    let mut v = item(project, &file, &scan.find(&file)[0].sha512);
                    v["version_id"] = (*version).into();
                    v["published"] = (*published).into();
                    v
                })
                .collect();
            let record = serde_json::json!({"format": 1, "items": items});
            std::fs::write(target.record_path(), record.to_string()).unwrap();
        }

        /// A project of the stub: its versions (id, published), each with its jar served.
        fn project(&self, id: &str, versions: &[(&str, &str)]) {
            use wiremock::matchers::{method, path};
            use wiremock::{Mock, ResponseTemplate};
            let body = jar(id);
            let sha = sha512_of(&body);
            let list: Vec<serde_json::Value> = (versions.iter())
                .map(|(v, date)| {
                    serde_json::json!({
                        "id": v, "project_id": id, "name": v, "version_number": v,
                        "version_type": "release", "date_published": date,
                        "game_versions": [PACK_MC], "loaders": ["fabric"],
                        "environment": "client_only", "status": "listed", "dependencies": [],
                        "files": [{
                            "hashes": {"sha512": sha, "sha1": "00"},
                            "url": format!("{}/files/{id}.jar", self.server.uri()),
                            "filename": format!("{id}.jar"), "primary": true,
                            "size": body.len(), "file_type": null
                        }]
                    })
                })
                .collect();
            let proj = serde_json::json!({
                "id": id, "slug": id, "title": format!("Title {id}"), "description": "d",
                "icon_url": null, "project_type": "mod", "downloads": 5, "loaders": ["fabric"]
            });
            self.rt.block_on(async {
                let mount = |p: String, r: ResponseTemplate| {
                    Mock::given(method("GET")).and(path(p)).respond_with(r)
                };
                mount(
                    format!("/project/{id}"),
                    ResponseTemplate::new(200).set_body_json(&proj),
                )
                .mount(&self.server)
                .await;
                mount(
                    format!("/project/{id}/version"),
                    ResponseTemplate::new(200).set_body_json(&list),
                )
                .mount(&self.server)
                .await;
                for v in &list {
                    mount(
                        format!("/version/{}", v["id"].as_str().unwrap()),
                        ResponseTemplate::new(200).set_body_json(v),
                    )
                    .mount(&self.server)
                    .await;
                }
                mount(
                    format!("/files/{id}.jar"),
                    ResponseTemplate::new(200).set_body_bytes(body.clone()),
                )
                .mount(&self.server)
                .await;
            });
        }

        fn sync(&self, id: &str, pins: &[(&str, &str)], projects: &[&str]) -> Outcome {
            self.mods
                .sync_pack(id, &Self::items(pins, projects), &|_| {})
        }

        /// The start's migration question for `id` under the pack's `pins` now.
        fn changed(&self, id: &str, pins: &[(&str, &str)], projects: &[&str]) -> bool {
            self.mods.pack_changed(id, &Self::items(pins, projects))
        }

        fn items(pins: &[(&str, &str)], projects: &[&str]) -> Vec<PackItem> {
            let pins: std::collections::BTreeMap<String, String> = (pins.iter())
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect();
            (projects.iter())
                .map(|p| PackItem {
                    id: p.to_string(),
                    name: p.to_string(),
                    kind: ContentKind::Mod,
                    pins: pins.clone(),
                    beta: false,
                    active: None,
                    options: Default::default(),
                    shader_options: Default::default(),
                    settings: Default::default(),
                    remove: Default::default(),
                })
                .collect()
        }

        /// A tested restore point made by the player's own update: a sync that changes nothing
        /// must leave it as it is.
        fn players_snapshot(&self, id: &str) {
            let target = self.target(id);
            modrinth::snapshot::take(&target, "update").unwrap();
            modrinth::snapshot::mark_tested(&target.dir);
        }

        fn snapshot_reason(&self, id: &str) -> Option<String> {
            modrinth::snapshot::info(&self.target(id)).map(|i| i.reason)
        }
    }

    fn jar(project: &str) -> Vec<u8> {
        format!("jar of {project}").into_bytes()
    }

    /// The sha512 the scan reads for `body` (no hashing crate in this one's tree).
    fn sha512_of(body: &[u8]) -> String {
        let dir = tempfile::tempdir().unwrap();
        let target = Target::new(dir.path().join("x"), PACK_MC, true);
        let mods = target.game_dir.join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("a.jar"), body).unwrap();
        modrinth::content::scan(&target).unwrap().find("a.jar")[0]
            .sha512
            .clone()
    }

    const OLD: &str = "2026-10-01T00:00:00Z";
    const NEW: &str = "2026-11-20T00:00:00Z";

    /// The usual Play of a ready pack's game: everything at its pin, no request at all and the
    /// player's restore point kept.
    #[test]
    fn a_pack_as_pinned_syncs_without_the_network_or_a_restore_point() {
        let r = SyncRig::new();
        r.put("ready", &[("AAAAAAAA", "a1", OLD), ("BBBBBBBB", "b1", OLD)]);
        r.players_snapshot("ready");
        let pins = [("AAAAAAAA", "a1"), ("BBBBBBBB", "b1")];
        assert_eq!(
            r.sync("ready", &pins, &["AAAAAAAA", "BBBBBBBB"]),
            Outcome::Done
        );
        assert_eq!(r.calls(), 0);
        assert_eq!(r.snapshot_reason("ready").as_deref(), Some("update"));
    }

    /// Strict (note 17): a version newer than its pin goes back to the pin, a project off the
    /// pack and a local jar go, a pinned item switched off comes on; one restore point is taken
    /// before, the memo says the folder is at its pins, and the next Play asks nothing.
    #[test]
    fn a_ready_pack_goes_back_exactly_to_its_pins() {
        let r = SyncRig::new();
        r.project("AAAAAAAA", &[("a1", OLD), ("a2", NEW)]);
        r.put(
            "ready",
            &[
                ("AAAAAAAA", "a2", NEW),
                ("BBBBBBBB", "b1", OLD),
                ("XXXXXXXX", "x1", OLD),
            ],
        );
        let target = r.target("ready");
        let mods = target.game_dir.join("mods");
        std::fs::write(mods.join("reczny.jar"), b"local").unwrap();
        std::fs::rename(
            mods.join("BBBBBBBB.jar"),
            mods.join("BBBBBBBB.jar.disabled"),
        )
        .unwrap();
        r.players_snapshot("ready");
        let pins = [("AAAAAAAA", "a1"), ("BBBBBBBB", "b1")];
        let out = r.sync("ready", &pins, &["AAAAAAAA", "BBBBBBBB"]);
        assert!(matches!(out, Outcome::Done | Outcome::Note(_)), "{out:?}");
        let record = modrinth::Record::load(&target).unwrap();
        assert_eq!(record.find("AAAAAAAA").unwrap().version_id, "a1");
        assert!(record.find("XXXXXXXX").is_none());
        assert!(!mods.join("XXXXXXXX.jar").exists() && !mods.join("reczny.jar").exists());
        assert!(mods.join("BBBBBBBB.jar").is_file());
        assert_eq!(r.snapshot_reason("ready").as_deref(), Some("pack"));
        let memo = SyncMemo::load(&target.dir);
        assert_eq!(memo.synced.as_ref().map(|p| p.len()), Some(2));
        let asked = r.calls();
        assert_eq!(
            r.sync("ready", &pins, &["AAAAAAAA", "BBBBBBBB"]),
            Outcome::Done
        );
        assert_eq!(r.calls(), asked, "the next Play asks nothing");
    }

    /// A pack project not in the folder (deleted by the player, or new in the pack) comes back
    /// at its pin; one that has no version for this game is said once, skipped, and the next
    /// Play asks nothing (until the pack's pins change).
    #[test]
    fn a_missing_project_is_installed_and_one_that_never_fits_is_skipped() {
        let r = SyncRig::new();
        r.project("CCCCCCCC", &[("c1", OLD)]);
        r.project("DDDDDDDD", &[]);
        r.put("ready", &[("AAAAAAAA", "a1", OLD)]);
        r.players_snapshot("ready");
        let pins = [("AAAAAAAA", "a1"), ("CCCCCCCC", "c1")];
        let all = ["AAAAAAAA", "CCCCCCCC", "DDDDDDDD"];
        let first = r.sync("ready", &pins, &all);
        assert!(matches!(first, Outcome::Note(_)), "{first:?}");
        let record = modrinth::Record::load(&r.target("ready")).unwrap();
        assert_eq!(record.find("CCCCCCCC").unwrap().version_id, "c1");
        assert!(
            r.target("ready")
                .game_dir
                .join("mods/CCCCCCCC.jar")
                .is_file()
        );
        assert_eq!(r.snapshot_reason("ready").as_deref(), Some("pack"));
        let asked = r.calls();
        assert!(asked > 0);
        assert_eq!(r.sync("ready", &pins, &all), Outcome::Done);
        assert_eq!(r.calls(), asked, "the next Play asks nothing");
        // Only the never-fitting one left: no restore point over the player's either.
        let r = SyncRig::new();
        r.project("DDDDDDDD", &[]);
        r.put("ready", &[("AAAAAAAA", "a1", OLD)]);
        r.players_snapshot("ready");
        let pins = [("AAAAAAAA", "a1")];
        assert!(matches!(
            r.sync("ready", &pins, &["AAAAAAAA", "DDDDDDDD"]),
            Outcome::Note(_)
        ));
        assert_eq!(r.snapshot_reason("ready").as_deref(), Some("update"));
        let asked = r.calls();
        assert_eq!(
            r.sync("ready", &pins, &["AAAAAAAA", "DDDDDDDD"]),
            Outcome::Done
        );
        assert_eq!(r.calls(), asked);
        // A new pin set judges it again.
        r.sync(
            "ready",
            &[("AAAAAAAA", "a1"), ("EEEEEEEE", "e1")],
            &["AAAAAAAA", "DDDDDDDD"],
        );
        assert!(r.calls() > asked, "asked again under new pins");
    }

    /// An own game is the player's: never synced, whatever is asked of the service.
    #[test]
    fn an_own_game_is_never_synced() {
        let r = SyncRig::new();
        r.project("CCCCCCCC", &[("c1", OLD)]);
        r.put("own", &[("AAAAAAAA", "a2", NEW)]);
        let pins = [("AAAAAAAA", "a1"), ("CCCCCCCC", "c1")];
        assert_eq!(
            r.sync("own", &pins, &["AAAAAAAA", "CCCCCCCC"]),
            Outcome::Done
        );
        assert_eq!(r.calls(), 0);
        assert!(!r.target("own").game_dir.join("mods/CCCCCCCC.jar").exists());
        assert_eq!(r.snapshot_reason("own"), None);
    }

    /// Review 1: a sync under a launcher update's new pins cut off half way (one project
    /// updated, one dropped from the pack stripped, one new installed, then the network fails
    /// for the last) leaves a folder between the old pins and the new ones: the next start
    /// never takes it for the player's. A jar of his on top still counts.
    #[test]
    fn a_sync_cut_off_between_two_pin_sets_is_not_the_players_change() {
        let r = SyncRig::new();
        r.project("AAAAAAAA", &[("a1", OLD), ("a2", NEW)]);
        r.project("CCCCCCCC", &[("c1", NEW)]);
        // BBBBBBBB's new pin cannot be fetched (no network for it).
        r.put(
            "ready",
            &[
                ("AAAAAAAA", "a1", OLD),
                ("BBBBBBBB", "b1", OLD),
                ("DDDDDDDD", "d1", OLD),
            ],
        );
        let old = [("AAAAAAAA", "a1"), ("BBBBBBBB", "b1"), ("DDDDDDDD", "d1")];
        let all_old = ["AAAAAAAA", "BBBBBBBB", "DDDDDDDD"];
        assert_eq!(r.sync("ready", &old, &all_old), Outcome::Done);
        let new = [("AAAAAAAA", "a2"), ("BBBBBBBB", "b2"), ("CCCCCCCC", "c1")];
        let all_new = ["AAAAAAAA", "BBBBBBBB", "CCCCCCCC"];
        let out = r.sync("ready", &new, &all_new);
        assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
        let mods = r.target("ready").game_dir.join("mods");
        let record = modrinth::Record::load(&r.target("ready")).unwrap();
        assert_eq!(record.find("AAAAAAAA").unwrap().version_id, "a2");
        assert_eq!(record.find("BBBBBBBB").unwrap().version_id, "b1");
        assert!(mods.join("CCCCCCCC.jar").is_file() && !mods.join("DDDDDDDD.jar").exists());
        assert!(
            !r.changed("ready", &new, &all_new),
            "between the two pin sets"
        );
        std::fs::write(mods.join("moj.jar"), b"his").unwrap();
        assert!(r.changed("ready", &new, &all_new), "his jar on top");
    }

    /// Review 2: a ready pack's game installed under an older launcher has no memo: it is never
    /// migrated, whatever the pins now; nor after a first sync under new pins that the network
    /// cut off before anything changed (an older memo's `judged` overwritten).
    #[test]
    fn a_pack_with_no_memo_is_never_migrated() {
        let r = SyncRig::new();
        r.put("ready", &[("AAAAAAAA", "a1", OLD), ("BBBBBBBB", "b1", OLD)]);
        let new = [("AAAAAAAA", "a2"), ("BBBBBBBB", "b2")];
        let all = ["AAAAAAAA", "BBBBBBBB"];
        assert!(!r.changed("ready", &new, &all), "no memo");
        std::fs::write(
            r.target("ready").dir.join(SYNC_MEMO),
            r#"{"judged":"26.3;AAAAAAAA=a1,BBBBBBBB=b1,","skipped":[]}"#,
        )
        .unwrap();
        assert!(!r.changed("ready", &new, &all), "an older memo's pins");
        assert!(matches!(r.sync("ready", &new, &all), Outcome::Failed(_)));
        assert!(
            !r.changed("ready", &new, &all),
            "after a sync that changed nothing"
        );
    }

    #[cfg(unix)]
    /// Review 3: a content folder that is a link (here `mods/` pointing at the player's other
    /// folder) is never stripped: the sync refuses and says so, the start never migrates it,
    /// and the foreign jar stays.
    #[test]
    fn a_linked_mods_folder_is_never_stripped() {
        let r = SyncRig::new();
        r.put("ready", &[("AAAAAAAA", "a1", OLD)]);
        let target = r.target("ready");
        let mods = target.game_dir.join("mods");
        let elsewhere = r._dir.path().join("elsewhere");
        std::fs::rename(&mods, &elsewhere).unwrap();
        std::fs::write(elsewhere.join("obcy.jar"), b"foreign").unwrap();
        std::os::unix::fs::symlink(&elsewhere, &mods).unwrap();
        std::fs::write(
            target.dir.join(SYNC_MEMO),
            r#"{"synced":{"AAAAAAAA":"a1"}}"#,
        )
        .unwrap();
        let pins = [("AAAAAAAA", "a1")];
        assert!(!r.changed("ready", &pins, &["AAAAAAAA"]));
        let out = r.sync("ready", &pins, &["AAAAAAAA"]);
        assert!(
            matches!(&out, Outcome::Failed(why) if why.contains("link")),
            "{out:?}"
        );
        assert!(elsewhere.join("obcy.jar").is_file());
        assert!(elsewhere.join("AAAAAAAA.jar").is_file());
    }
    /// Note 17's migration rule, case by case: what the player did counts, what the launcher or
    /// the game did never does.
    #[test]
    fn only_the_players_changes_make_a_ready_pack_his_own() {
        use modrinth::content::Entry;
        let map = |p: &[(&str, &str)]| -> std::collections::BTreeMap<String, String> {
            p.iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect()
        };
        let m = |p: &str, v: &str| {
            let mut x = item(p, &format!("{p}.jar"), "h");
            x["version_id"] = v.into();
            Entry {
                kind: ContentKind::Mod,
                file_name: format!("{p}.jar"),
                enabled: true,
                sha512: "h".into(),
                size: 1,
                item: Some(serde_json::from_value(x).unwrap()),
            }
        };
        let items = |pins: &[(&str, &str)], ids: &[&str]| -> Vec<PackItem> {
            (ids.iter())
                .map(|id| PackItem {
                    id: id.to_string(),
                    name: id.to_string(),
                    kind: ContentKind::Mod,
                    pins: map(pins),
                    beta: false,
                    active: None,
                    options: Default::default(),
                    shader_options: Default::default(),
                    settings: Default::default(),
                    remove: Default::default(),
                })
                .collect()
        };
        let synced = |p: &[(&str, &str)]| SyncMemo {
            synced: Some(map(p)),
            ..SyncMemo::default()
        };
        // Pins bumped by a launcher update: the folder is at the pins it was brought to.
        let now = items(
            &[("AAAAAAAA", "a2"), ("BBBBBBBB", "b1")],
            &["AAAAAAAA", "BBBBBBBB"],
        );
        let memo = synced(&[("AAAAAAAA", "a1"), ("BBBBBBBB", "b1")]);
        assert!(!pack_changed_in(
            &[m("AAAAAAAA", "a1"), m("BBBBBBBB", "b1")],
            &memo,
            &now
        ));
        // ... a project new in the pack is not missing either.
        let more = items(
            &[("AAAAAAAA", "a2"), ("CCCCCCCC", "c1")],
            &["AAAAAAAA", "CCCCCCCC"],
        );
        assert!(!pack_changed_in(
            &[m("AAAAAAAA", "a1")],
            &synced(&[("AAAAAAAA", "a1")]),
            &more
        ));
        // A project that can never go in (the memo's skipped) is not missing.
        let pins = [("AAAAAAAA", "a1"), ("BBBBBBBB", "b1")];
        let pack = items(&pins, &["AAAAAAAA", "BBBBBBBB"]);
        let mut memo = synced(&pins);
        memo.skipped.insert("BBBBBBBB".into());
        assert!(!pack_changed_in(&[m("AAAAAAAA", "a1")], &memo, &pack));
        // An install cut off by the network (never seen at its pins): missing does not count.
        assert!(!pack_changed_in(
            &[m("AAAAAAAA", "a1")],
            &SyncMemo::default(),
            &pack
        ));
        // ... once seen at its pins, a removed project does.
        assert!(pack_changed_in(
            &[m("AAAAAAAA", "a1")],
            &synced(&pins),
            &pack
        ));
        // Iris's settings beside a shader pack are the game's.
        let txt = Entry {
            kind: ContentKind::Shader,
            file_name: "Complementary.zip.txt".into(),
            enabled: true,
            sha512: "t".into(),
            size: 1,
            item: None,
        };
        let exact = [m("AAAAAAAA", "a1"), m("BBBBBBBB", "b1"), txt];
        assert!(!pack_changed_in(&exact, &synced(&pins), &pack));
        // The player's own: another version, a jar of his, an item switched off.
        assert!(pack_changed_in(
            &[m("AAAAAAAA", "a9"), m("BBBBBBBB", "b1")],
            &synced(&pins),
            &pack
        ));
        let mut local = m("ZZZZZZZZ", "z1");
        local.item = None;
        assert!(pack_changed_in(
            &[m("AAAAAAAA", "a1"), m("BBBBBBBB", "b1"), local],
            &synced(&pins),
            &pack
        ));
        let mut off = m("BBBBBBBB", "b1");
        off.enabled = false;
        assert!(pack_changed_in(
            &[m("AAAAAAAA", "a1"), off],
            &synced(&pins),
            &pack
        ));
        // A memo from before `synced`: the pins its last sync worked against.
        let old = SyncMemo {
            judged: "26.3;AAAAAAAA=a1,BBBBBBBB=b1,".into(),
            ..SyncMemo::default()
        };
        assert_eq!(old.judged_pins(), Some(map(&pins)));
        let bumped = items(
            &[("AAAAAAAA", "a2"), ("BBBBBBBB", "b1")],
            &["AAAAAAAA", "BBBBBBBB"],
        );
        assert!(!pack_changed_in(
            &[m("AAAAAAAA", "a1"), m("BBBBBBBB", "b1")],
            &old,
            &bumped
        ));
        // No memo at all: never the player's (review 2), whatever the folder.
        assert!(!pack_changed_in(
            &[m("AAAAAAAA", "a9")],
            &SyncMemo::default(),
            &pack
        ));
        // Half way from the synced pins to new ones (review 1): each at either pin, a project
        // dropped by the new pins gone, a new one in; a version neither names still counts.
        let half = SyncMemo {
            target: vec![map(&[("AAAAAAAA", "a2"), ("CCCCCCCC", "c1")])],
            ..synced(&pins)
        };
        let now = items(
            &[("AAAAAAAA", "a2"), ("CCCCCCCC", "c1")],
            &["AAAAAAAA", "CCCCCCCC"],
        );
        assert!(!pack_changed_in(
            &[m("AAAAAAAA", "a2"), m("BBBBBBBB", "b1")],
            &half,
            &now
        ));
        assert!(!pack_changed_in(
            &[m("AAAAAAAA", "a1"), m("CCCCCCCC", "c1")],
            &half,
            &now
        ));
        assert!(pack_changed_in(
            &[m("AAAAAAAA", "a3"), m("CCCCCCCC", "c1")],
            &half,
            &now
        ));
        // A sync of this launcher set out with no folder ever seen at its pins: never.
        let first = SyncMemo {
            target: vec![map(&pins)],
            ..old.clone()
        };
        assert!(!pack_changed_in(&[m("AAAAAAAA", "a9")], &first, &pack));
        // An older memo's kept-newer list reads (and is dropped).
        let read: SyncMemo =
            serde_json::from_str(r#"{"judged":"x","skipped":[],"kept":{"A":["a","b"]}}"#).unwrap();
        assert_eq!(read.judged, "x");
    }

    struct Catalog(Vec<super::super::Modpack>);
    impl super::super::ModpackCatalog for Catalog {
        fn packs(&self) -> Result<Vec<super::super::Modpack>, String> {
            Ok(self.0.clone())
        }
    }

    /// The start's migration on a real instance store: the changed ready pack's game becomes the
    /// player's own in place (same id, so the favourite follows; its name „… (moja)”, the pack's
    /// picture, its files kept, no pack memory); the unchanged one stays a ready pack; it runs
    /// once, before the first listing; the ready pack is no longer installed.
    #[test]
    fn a_changed_ready_pack_becomes_the_players_own_at_start() {
        use super::super::{Request, Services, instances::GameInstances};
        let r = SyncRig::new();
        let layout = Layout::new(r._dir.path().join("data"));
        let mut cfg = instance::InstanceConfig::new("ready2", PACK_MC);
        cfg.fabric_loader = Some("0.18.1".into());
        cfg.pack = Some("split".into());
        instance::create(&layout, &cfg).unwrap();
        r.put("ready", &[("AAAAAAAA", "a2", NEW)]);
        r.put("ready2", &[("AAAAAAAA", "a1", OLD)]);
        let saves = r.target("ready").game_dir.join("saves/Świat");
        std::fs::create_dir_all(&saves).unwrap();
        let memo = r.target("ready").dir.join(SYNC_MEMO);
        std::fs::write(&memo, r#"{"synced":{"AAAAAAAA":"a1"}}"#).unwrap();
        let mut pack = (super::super::packs::ready().unwrap().into_iter())
            .find(|p| p.id == "split")
            .unwrap();
        let pins: std::collections::BTreeMap<String, String> =
            [("AAAAAAAA".to_string(), "a1".to_string())].into();
        pack.items = vec![PackItem {
            id: "AAAAAAAA".into(),
            name: "A".into(),
            kind: ContentKind::Mod,
            pins,
            beta: false,
            active: None,
            options: Default::default(),
            shader_options: Default::default(),
            settings: Default::default(),
            remove: Default::default(),
        }];
        let lang = Arc::new(LangCell::new(Lang::Pl));
        let mods = ModrinthMods::new(
            GameDirs::core(layout.clone()),
            &Endpoints::all(&r.server.uri()),
            ClientOpts { allow_http: true },
            lang.clone(),
        )
        .unwrap();
        let svc = Services {
            mods: Arc::new(mods),
            instances: Arc::new(GameInstances::new(GameDirs::core(layout.clone()), lang)),
            packs: Arc::new(Catalog(vec![pack])),
            ..Services::fake()
        };
        let events = svc.serve(Request::Instances);
        let Some(super::super::Event::Instances(Ok(list))) = events.last() else {
            panic!("{events:?}");
        };
        let of = |id: &str| list.iter().find(|i| i.id == id).unwrap().clone();
        let own = of("ready");
        assert!(own.own && own.pack.is_none());
        assert_eq!(own.name.pl, "Lekka (moja)");
        assert!(saves.is_dir(), "everything in it kept");
        assert!(
            r.target("ready")
                .game_dir
                .join("mods/AAAAAAAA.jar")
                .is_file()
        );
        assert!(!memo.exists(), "no pack memory left");
        assert_eq!(of("ready2").pack.as_deref(), Some("split"));
        // Once per run: a later change is not migrated in the same run.
        r.put("ready2", &[("AAAAAAAA", "a2", NEW)]);
        svc.serve(Request::Instances);
        assert_eq!(svc.instances.pack_of("ready2").as_deref(), Some("split"));
    }
    /// Note 18 at the service: a ready pack's folder at its pins gets its shader pack switched on
    /// in Iris's settings (the game folder's `config/`), once per pin set; a named file not
    /// installed switches nothing on and writes no marker.
    #[test]
    fn a_ready_packs_shader_is_switched_on_once_per_pin_set() {
        let dir = tempfile::tempdir().unwrap();
        let target = Target::new(dir.path().join("inst"), PACK_MC, true);
        let shaders = target.game_dir.join("shaderpacks");
        std::fs::create_dir_all(&shaders).unwrap();
        let items = |pin: &str| {
            vec![PackItem {
                id: "SHADERSS".into(),
                name: "S".into(),
                kind: ContentKind::Shader,
                pins: [("SHADERSS".to_string(), pin.to_string())].into(),
                beta: false,
                active: Some(0),
                options: Default::default(),
                shader_options: Default::default(),
                settings: Default::default(),
                remove: Default::default(),
            }]
        };
        activate(&target, &items("s1"));
        assert!(!target.game_dir.join("config/iris.properties").exists());
        assert!(!target.dir.join(pgl_core::packact::MARKER).exists());
        std::fs::write(shaders.join("Pack_r1.zip"), b"zip").unwrap();
        let sha = sha512_of(b"zip");
        let mut v = item("SHADERSS", "Pack_r1.zip", &sha);
        v["kind"] = "shader".into();
        let record = serde_json::json!({"format": 1, "items": [v]});
        std::fs::write(target.record_path(), record.to_string()).unwrap();
        activate(&target, &items("s1"));
        let iris = target.game_dir.join("config/iris.properties");
        assert_eq!(
            std::fs::read_to_string(&iris).unwrap(),
            "enableShaders=true\nshaderPack=Pack_r1.zip\n"
        );
        std::fs::write(&iris, "enableShaders=false\nshaderPack=Pack_r1.zip\n").unwrap();
        activate(&target, &items("s1"));
        assert!(
            std::fs::read_to_string(&iris)
                .unwrap()
                .contains("enableShaders=false")
        );
        // New pins: the pack's choice again (the pack wins over an in-game change).
        activate(&target, &items("s2"));
        assert!(
            std::fs::read_to_string(&iris)
                .unwrap()
                .contains("enableShaders=true")
        );
    }

    /// Płynne shadery's shader project changes (Complementary Unbound to Mellow): in an installed copy the strict
    /// sync plans Unbound's zip away and Mellow in, never Iris's settings file beside the old zip; once Mellow is
    /// there the activation switches it on with the pack's three settings, over the old pin set's marker.
    #[test]
    fn plynne_moves_from_unbound_to_mellow() {
        use modrinth::content::Entry;
        let items = (super::super::packs::ready().unwrap().into_iter())
            .find(|p| p.id == "shadery-plynne")
            .unwrap()
            .items;
        let shader = |project: &str, file: &str| -> modrinth::Item {
            let mut v = item(project, file, "h");
            v["kind"] = "shader".into();
            serde_json::from_value(v).unwrap()
        };
        let entry = |file: &str, item: Option<modrinth::Item>| Entry {
            kind: ContentKind::Shader,
            file_name: file.into(),
            enabled: true,
            sha512: "h".into(),
            size: 1,
            item,
        };
        let unbound = "ComplementaryUnbound_r5.10.1.zip";
        let folder = [
            entry(unbound, Some(shader("R6NEzAwj", unbound))),
            entry(&format!("{unbound}.txt"), None),
        ];
        let plan = pack_sync_plan(&folder, &items);
        assert_eq!(plan.extra, [(ContentKind::Shader, unbound.to_string())]);
        assert!(plan.missing.iter().any(|p| p == "BUxf36AP"), "{plan:?}");

        let dir = tempfile::tempdir().unwrap();
        let target = Target::new(dir.path().join("inst"), PACK_MC, true);
        let shaders = target.game_dir.join("shaderpacks");
        std::fs::create_dir_all(&shaders).unwrap();
        std::fs::write(target.dir.join(pgl_core::packact::MARKER), "unbound-key\n").unwrap();
        let mellow = "Mellow v3.5.1.zip";
        std::fs::write(shaders.join(mellow), b"zip").unwrap();
        let mut v = item("BUxf36AP", mellow, &sha512_of(b"zip"));
        v["kind"] = "shader".into();
        let record = serde_json::json!({"format": 1, "items": [v]});
        std::fs::write(target.record_path(), record.to_string()).unwrap();
        activate(&target, &items);
        let iris = std::fs::read_to_string(target.game_dir.join("config/iris.properties")).unwrap();
        assert_eq!(iris, "enableShaders=true\nshaderPack=Mellow\\ v3.5.1.zip\n");
        let txt = std::fs::read_to_string(shaders.join(format!("{mellow}.txt"))).unwrap();
        let mut lines: Vec<&str> = txt.lines().collect();
        lines.sort();
        assert_eq!(
            lines,
            [
                "COLOR_SCHEME=4",
                "GRASS_SHADOWS=false",
                "SHADOW_FILTER=3",
                "TAA_MODE=3"
            ]
        );
    }

    /// A version move that cannot be undone yet: the pack step says so and touches nothing (no new move, no sync over
    /// half a folder), and the start's migration is told not to judge the folder.
    #[test]
    fn a_half_moved_game_is_left_alone_with_a_clear_message() {
        use pgl_core::packmove::{JOURNAL, WORK};
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path().join("data"));
        let uri = "http://127.0.0.1:9";
        let mods = ModrinthMods::new(
            GameDirs::core(layout.clone()),
            &Endpoints::all(uri),
            ClientOpts { allow_http: true },
            Arc::new(LangCell::new(Lang::Pl)),
        )
        .unwrap();
        let packs = super::super::packs::ready().unwrap();
        let mut cfg = instance::InstanceConfig::new("p", "26.3");
        cfg.pack = Some("shadery-plynne".into());
        instance::create(&layout, &cfg).unwrap();
        let inst = layout.instance("p").unwrap();
        let aside = inst.join(WORK).join("old/mods/a.jar");
        std::fs::create_dir_all(aside.parent().unwrap()).unwrap();
        std::fs::write(&aside, b"jar").unwrap();
        std::fs::write(inst.join(JOURNAL), b"\0").unwrap();
        assert!(!mods.recover_move("p"));
        let out = mods.move_pack("p", &packs, &|_| {});
        let text = crate::i18n::t(Lang::Pl, crate::i18n::Str::ErrHalfMoved);
        assert_eq!(out, Outcome::Failed(text.into()));
        assert!(aside.is_file());
        let journal = r#"{"from":"26.3","to":"26.4"}"#;
        std::fs::write(inst.join(JOURNAL), journal).unwrap();
        assert!(mods.recover_move("p"));
        assert!(inst.join(".minecraft/mods/a.jar").is_file());
    }

    /// The VR pack's pin: its game never moves, even where the pack names a newer version than the game's
    /// (the pin is checked before the version) and nothing is asked of the network; the same pack unpinned moves.
    #[test]
    fn a_pinned_packs_game_never_moves() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path().join("data"));
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let server = rt.block_on(wiremock::MockServer::start());
        let mods = ModrinthMods::new(
            GameDirs::core(layout.clone()),
            &Endpoints::all(&server.uri()),
            ClientOpts { allow_http: true },
            Arc::new(LangCell::new(Lang::En)),
        )
        .unwrap();
        let mut cfg = instance::InstanceConfig::new("vr", "26.3");
        cfg.pack = Some("vr".into());
        instance::create(&layout, &cfg).unwrap();
        let mut vr = (super::super::packs::ready().unwrap().into_iter())
            .find(|p| p.id == "vr")
            .unwrap();
        assert!(vr.pinned.is_some());
        // As shipped (26.3, the game's version) and as if bumped to 26.4 with the pin left in: no move either way.
        for minecraft in ["26.3", "26.4"] {
            vr.minecraft = minecraft.into();
            let out = mods.move_pack("vr", std::slice::from_ref(&vr), &|_| {});
            assert_eq!(out, Outcome::Done, "{minecraft}");
            assert_eq!(instance::load(&layout, "vr").unwrap().minecraft, "26.3");
            let dir = layout.instance("vr").unwrap();
            assert!(!dir.join(pgl_core::packmove::JOURNAL).exists());
            assert!(rt.block_on(server.received_requests()).unwrap().is_empty());
        }
        // Without the pin the same pack's newer version is a move (it fails here: the mock serves no Fabric list).
        vr.pinned = None;
        let out = mods.move_pack("vr", std::slice::from_ref(&vr), &|_| {});
        assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
        assert!(!rt.block_on(server.received_requests()).unwrap().is_empty());
        assert_eq!(instance::load(&layout, "vr").unwrap().minecraft, "26.3");
    }

    /// Mody's switches for packs are the game's own: a resource pack on the list (on top) or off it, the order
    /// buttons, one shader pack in use in Iris's settings; every other line of the files stays. Without a shader
    /// loader the choice is written and the answer says Iris is missing.
    #[test]
    fn pack_switches_write_the_games_own_settings() {
        let rig = SyncRig::new();
        let t = rig.target("own");
        let g = &t.game_dir;
        for (dir, f) in [
            ("resourcepacks", "A.zip"),
            ("resourcepacks", "B.zip"),
            ("shaderpacks", "S1.zip"),
            ("shaderpacks", "S2.zip"),
        ] {
            std::fs::create_dir_all(g.join(dir)).unwrap();
            std::fs::write(g.join(dir).join(f), f.as_bytes()).unwrap();
        }
        let opts = g.join("options.txt");
        std::fs::write(
            &opts,
            "lang:pl_pl\r\nresourcePacks:[\"vanilla\",\"file/A.zip\"]\r\n",
        )
        .unwrap();
        let on = |kind| -> Vec<(String, bool, Option<u32>)> {
            (rig.mods.installed("own", kind).unwrap().into_iter())
                .map(|m| (m.id, m.enabled, m.in_use))
                .collect()
        };
        assert_eq!(
            on(ContentKind::ResourcePack),
            [
                ("A.zip".into(), true, Some(1)),
                ("B.zip".into(), false, None)
            ]
        );
        assert_eq!(rig.mods.set_enabled("own", "B.zip", true), Outcome::Done);
        assert_eq!(
            std::fs::read_to_string(&opts).unwrap(),
            "lang:pl_pl\r\nresourcePacks:[\"vanilla\",\"file/A.zip\",\"file/B.zip\"]\r\n"
        );
        assert_eq!(rig.mods.order_pack("own", "B.zip", false), Outcome::Done);
        assert_eq!(
            on(ContentKind::ResourcePack),
            [
                ("A.zip".into(), true, Some(1)),
                ("B.zip".into(), true, Some(2))
            ]
        );
        assert_eq!(rig.mods.set_enabled("own", "A.zip", false), Outcome::Done);
        assert_eq!(
            std::fs::read_to_string(&opts).unwrap(),
            "lang:pl_pl\r\nresourcePacks:[\"vanilla\",\"file/B.zip\"]\r\n"
        );
        // No Iris yet: chosen, and said.
        let out = rig.mods.set_enabled("own", "S1.zip", true);
        assert!(
            matches!(&out, Outcome::Note(n) if n.contains("Iris")),
            "{out:?}"
        );
        // With Iris (a jar of its own id): one shader pack in use, switched to another, off.
        let iris = {
            let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            z.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut z, br#"{"id":"iris","version":"1.11.7"}"#).unwrap();
            z.finish().unwrap().into_inner()
        };
        std::fs::create_dir_all(g.join("mods")).unwrap();
        std::fs::write(g.join("mods/iris.jar"), iris).unwrap();
        assert_eq!(rig.mods.set_enabled("own", "S2.zip", true), Outcome::Done);
        assert_eq!(
            on(ContentKind::Shader),
            [
                ("S2.zip".into(), true, Some(1)),
                ("S1.zip".into(), false, None)
            ]
        );
        // Off for a pack not in use changes nothing; off for the one in use turns shaders off.
        assert_eq!(rig.mods.set_enabled("own", "S1.zip", false), Outcome::Done);
        assert_eq!(rig.mods.set_enabled("own", "S2.zip", false), Outcome::Done);
        assert_eq!(
            std::fs::read_to_string(g.join("config/iris.properties")).unwrap(),
            "enableShaders=false\nshaderPack=S2.zip\n"
        );
        assert!(on(ContentKind::Shader).iter().all(|(_, on, _)| !on));
    }
}
