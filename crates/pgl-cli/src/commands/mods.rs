//! `pgl mods …`: Modrinth content of an instance (mods, shader packs, resource packs), for trying the core by
//! hand before the UI has it.

use super::{layout, modrinth};
use crate::fail::Fail;
use pgl_core::modrinth::{
    self as mr, Entry, InstallPlan, Kind, OfferReason, SearchQuery, Target, content,
};
use pgl_core::{Layout, instance};

pub fn parse_kind(s: &str) -> Result<Kind, String> {
    s.parse()
}

fn target(layout: &Layout, name: &str) -> Result<Target, Fail> {
    let cfg = instance::load(layout, name)?;
    Ok(Target::for_instance(layout, &cfg)?)
}

pub async fn search(name: &str, query: &str, kind: Kind, page: u32) -> Result<(), Fail> {
    let t = target(&layout()?, name)?;
    let mut q = SearchQuery::new(query, kind);
    q.offset = page.saturating_mul(q.limit);
    let res = modrinth()?.search(&t, &q).await?;
    for h in &res.hits {
        println!(
            "{}  {}  by {}  ({} downloads)  [{}]",
            h.slug, h.title, h.author, h.downloads, h.project_id
        );
        println!("    {}", h.description);
    }
    let shown = res.offset + res.hits.len() as u32;
    println!(
        "{}–{} of {} for Minecraft {}",
        res.offset.min(shown),
        shown,
        res.total_hits,
        t.minecraft
    );
    Ok(())
}

fn print_plan(plan: &InstallPlan) {
    for p in &plan.items {
        println!(
            "  {} {} ({}){}",
            p.project.title,
            p.version.version_number,
            p.file.filename,
            if p.dependency { "  [dependency]" } else { "" }
        );
    }
    for a in &plan.already {
        println!("  already installed: {a}");
    }
    for p in &plan.problems {
        println!("  problem: {p}");
    }
}

pub async fn install(name: &str, project: &str, with_offers: bool) -> Result<(), Fail> {
    let layout = layout()?;
    let _lock = layout.lock()?;
    let t = target(&layout, name)?;
    let api = modrinth()?;
    let mut plans = vec![mr::plan_install(&api, &t, project).await?];
    for offer in plans[0].offers.clone() {
        let why = match offer.reason {
            OfferReason::ShaderLoader => {
                "shader packs need Iris (it brings Sodium; on NeoForge its NeoForge build)"
            }
        };
        if with_offers {
            println!("Also installing, as offered: {why}");
            plans.push(mr::plan_install(&api, &t, &offer.project).await?);
        } else {
            println!(
                "Offer: {why}. Run `pgl mods install {} --instance {name}`, or add --with-offers.",
                offer.project
            );
        }
    }
    for plan in &plans {
        print_plan(plan);
        if plan.is_blocked() {
            return Err(Fail::new("nothing installed: fix the problems above first"));
        }
    }
    for plan in &plans {
        let items = mr::apply_install(&api, &t, plan, |done, total| {
            if total > 0 {
                eprintln!("  downloaded {done}/{total}");
            }
        })
        .await?;
        for i in items {
            println!(
                "Installed {} {} into {}/{}",
                i.title,
                i.version_number,
                i.kind.folder(),
                i.file_name
            );
        }
    }
    Ok(())
}

fn line(e: &Entry) -> String {
    let state = if e.enabled { "on " } else { "off" };
    match &e.item {
        Some(i) => format!(
            "{state}  {:<12} {}  {}  {}{}",
            e.kind.project_type(),
            i.title,
            i.version_number,
            e.disk_name(),
            if i.dependency { "  [dependency]" } else { "" }
        ),
        None => format!(
            "{state}  {:<12} {}  [local, sha512 {}…]",
            e.kind.project_type(),
            e.disk_name(),
            &e.sha512[..12.min(e.sha512.len())]
        ),
    }
}

pub fn list(name: &str) -> Result<(), Fail> {
    let t = target(&layout()?, name)?;
    let scan = content::scan(&t)?;
    if scan.entries.is_empty() {
        println!("Nothing installed in {name}.");
    }
    for e in &scan.entries {
        println!("{}", line(e));
    }
    for m in &scan.missing {
        println!(
            "missing  {} {} ({})",
            m.title, m.version_number, m.file_name
        );
    }
    Ok(())
}

pub async fn update(name: &str, check_only: bool) -> Result<(), Fail> {
    let layout = layout()?;
    let _lock = layout.lock()?;
    let t = target(&layout, name)?;
    let api = modrinth()?;
    let ups = mr::check_updates(&api, &t).await?;
    if ups.is_empty() {
        println!("Everything is up to date.");
        return Ok(());
    }
    for u in &ups {
        println!(
            "  {} {} -> {}",
            u.item.title, u.item.version_number, u.version.version_number
        );
    }
    if check_only {
        return Ok(());
    }
    for i in mr::apply_update(&api, &t, &ups).await? {
        println!(
            "Installed {} {} ({})",
            i.title, i.version_number, i.file_name
        );
    }
    Ok(())
}

pub fn remove(name: &str, key: &str, with_orphans: bool) -> Result<(), Fail> {
    let layout = layout()?;
    let _lock = layout.lock()?;
    let t = target(&layout, name)?;
    let plan = mr::plan_remove(&t, key)?;
    for n in &plan.needed_by {
        println!("Warning: {n} needs it and may stop working.");
    }
    for f in mr::apply_remove(&t, &plan, with_orphans)? {
        println!("Removed {f}");
    }
    if !with_orphans {
        for o in &plan.orphans {
            println!(
                "Not needed any more: {} (`pgl mods remove {} --instance {name}`, or remove with --with-orphans)",
                o.title, o.slug
            );
        }
    }
    Ok(())
}

pub fn set_enabled(name: &str, key: &str, on: bool) -> Result<(), Fail> {
    let layout = layout()?;
    let _lock = layout.lock()?;
    let t = target(&layout, name)?;
    let e = mr::set_enabled(&t, key, on)?;
    println!("{}", line(&e));
    Ok(())
}

/// `pgl mods pack-pins`: see the command's help. Prints, per pack, what the solver stepped back and the pins.
pub async fn pack_pins(
    packs: &std::path::Path,
    fixtures: &std::path::Path,
    work: &std::path::Path,
    loader: &str,
    java: u32,
    write: bool,
) -> Result<(), Fail> {
    use pgl_core::Error;
    use std::collections::BTreeMap;
    let cfg = |e: String| Fail::from(Error::Config(e));
    let text =
        std::fs::read_to_string(packs).map_err(|e| cfg(format!("{}: {e}", packs.display())))?;
    let doc: toml::Value =
        toml::from_str(&text).map_err(|e| cfg(format!("{}: {e}", packs.display())))?;
    let list = doc
        .get("pack")
        .and_then(|p| p.as_array())
        .cloned()
        .unwrap_or_default();
    std::fs::create_dir_all(fixtures).map_err(|e| cfg(format!("{}: {e}", fixtures.display())))?;
    let api = modrinth()?;
    let mut lines: BTreeMap<String, String> = BTreeMap::new();
    for pack in &list {
        let id = pack
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        if pack.get("loader").and_then(|v| v.as_str()) == Some("vanilla") {
            continue;
        }
        let mc = pack
            .get("minecraft")
            .and_then(|v| v.as_str())
            .unwrap_or("26.3");
        let dir = work.join(&id);
        let _ = std::fs::remove_dir_all(&dir);
        let mut t = Target::new(&dir, mc, true);
        t.loader_version = Some(loader.to_string());
        t.java = Some(java);
        println!("{id} (Minecraft {mc}, Fabric {loader}, Java {java})");
        let items = pack
            .get("items")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for item in items {
            let project = item.get("id").and_then(|v| v.as_str()).unwrap_or_default();
            let plan = mr::plan_install(&api, &t, project).await?;
            if plan.is_blocked() || plan.items.is_empty() {
                println!("  {project}: nothing to install ({:?})", plan.problems);
                continue;
            }
            match mr::apply_install_solved(&api, &t, &plan, &|_, _| {}).await {
                Ok(a) => {
                    for s in &a.steps {
                        println!(
                            "  stepped back: {} {} -> {} (with {})",
                            s.title, s.from, s.to, s.because
                        );
                    }
                }
                Err(e) => println!("  {project}: refused: {e}"),
            }
        }
        let record = content::Record::load(&t)?;
        let mut pins = BTreeMap::new();
        let mut betas = Vec::new();
        for i in &record.items {
            pins.insert(i.project_id.clone(), i.version_id.clone());
            if i.beta {
                betas.push(format!("\"{}\"", i.project_id));
            }
            println!(
                "  {} {} [{}]{}",
                i.title,
                i.version_number,
                i.version_id,
                if i.beta { " beta" } else { "" }
            );
            if i.kind == Kind::Mod {
                let jar = t.folder(Kind::Mod).join(&i.file_name);
                if let Some(v) =
                    pgl_core::modcheck::fixture_of_jar(&jar).map_err(|e| cfg(e.to_string()))?
                {
                    let out = fixtures.join(format!("{}.json", i.version_id));
                    let mut body = serde_json::to_vec_pretty(&v).map_err(|e| cfg(e.to_string()))?;
                    body.push(b'\n');
                    std::fs::write(&out, body)
                        .map_err(|e| cfg(format!("{}: {e}", out.display())))?;
                }
            }
        }
        let found = pgl_core::modcheck::check(
            &pgl_core::modcheck::scan_dir(&t.folder(Kind::Mod)),
            &t.env(),
        );
        for f in &found {
            println!("  STILL A CONFLICT: {f}");
        }
        let inline: Vec<String> = pins.iter().map(|(k, v)| format!("{k} = \"{v}\"")).collect();
        let mut line = format!("pins = {{ {} }}", inline.join(", "));
        if !betas.is_empty() {
            betas.sort();
            line.push_str(&format!("\nbetas = [{}]", betas.join(", ")));
        }
        println!("  {line}");
        lines.insert(id, line);
        let _ = std::fs::remove_dir_all(&dir);
    }
    if write {
        // Each pack's `pins = …` line replaced (or put after its `loader` line).
        let mut out = Vec::new();
        let mut current: Option<String> = None;
        for l in text.lines() {
            if let Some(rest) = l.strip_prefix("id = \"") {
                current = rest.strip_suffix('"').map(str::to_string);
            }
            if l.starts_with("pins = ") || l.starts_with("betas = ") {
                continue;
            }
            out.push(l.to_string());
            if l.starts_with("loader = ")
                && let Some(line) = current.as_ref().and_then(|c| lines.get(c))
            {
                out.push(line.clone());
            }
        }
        let mut body = out.join("\n");
        body.push('\n');
        std::fs::write(packs, body).map_err(|e| cfg(format!("{}: {e}", packs.display())))?;
        println!("written: {}", packs.display());
    }
    Ok(())
}

/// The rig's pack-move check (`rig/measure/packmove/packmove.sh`): a ready pack's game made on the
/// old version at the pins of the frozen rig set `from_set` (the launcher's solver, real Modrinth, every file
/// verified), one world in it, then moved by `pgl_core::packmove` – the launcher's own move – to the pack's version
/// and pins in `packs`. PASS needs: the config on the new version, the content exactly the rig's `pack-<id>` set
/// (by sha512; what session then plays), our pad mod for the new version, the world in the kept worlds, nothing
/// of the move left. The game files are left out (the rig plays its own game).
pub async fn pack_move_check(
    packs: &std::path::Path,
    pack: &str,
    mods_toml: &std::path::Path,
    from_set: &str,
    from: &str,
    loader: &str,
    work: &std::path::Path,
) -> Result<(), Fail> {
    use pgl_core::packmove;
    use std::collections::{BTreeMap, BTreeSet};
    let bad = |e: String| Fail::from(pgl_core::Error::Config(e));
    let read = |p: &std::path::Path| -> Result<toml::Value, Fail> {
        let text = std::fs::read_to_string(p).map_err(|e| bad(format!("{}: {e}", p.display())))?;
        toml::from_str(&text).map_err(|e| bad(format!("{}: {e}", p.display())))
    };
    let doc = read(packs)?;
    let p = (doc
        .get("pack")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten())
    .find(|p| p.get("id").and_then(|v| v.as_str()) == Some(pack))
    .ok_or_else(|| bad(format!("no pack {pack}")))?;
    // A pinned pack (the VR pack on 26.3) never moves: the launcher's move refuses it, so the check does too.
    if let Some(why) = p.get("pinned").and_then(|v| v.as_str()) {
        return Err(bad(format!("{pack} is pinned to its version: {why}")));
    }
    let to = p
        .get("minecraft")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let pins: BTreeMap<String, String> = (p
        .get("pins")
        .and_then(|v| v.as_table())
        .into_iter()
        .flatten())
    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
    .collect();
    let projects: Vec<String> = (p
        .get("items")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten())
    .filter_map(|i| Some(i.get("id")?.as_str()?.to_string()))
    .collect();
    // The rig's sets: the old one's (project, version) from its Modrinth URLs, the new one's file hashes.
    let mods = read(mods_toml)?;
    let mut old: BTreeMap<String, String> = BTreeMap::new();
    let mut want: BTreeMap<String, String> = BTreeMap::new();
    for m in mods
        .get("mod")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
    {
        let field = |k: &str| m.get(k).and_then(|v| v.as_str()).unwrap_or_default();
        if field("set") == from_set {
            let url = field("url");
            let after = |key: &str| url.split(key).nth(1).and_then(|r| r.split('/').next());
            if let (Some(project), Some(version)) = (after("/data/"), after("/versions/")) {
                old.insert(project.to_string(), version.to_string());
            }
        } else if field("set") == format!("pack-{pack}") {
            want.insert(field("sha512").to_string(), field("name").to_string());
        }
    }
    if old.is_empty() || want.is_empty() {
        return Err(bad(format!(
            "no set {from_set} or pack-{pack} in {}",
            mods_toml.display()
        )));
    }
    let _ = std::fs::remove_dir_all(work);
    let layout = Layout::new(work.join("data"));
    let (ep, opts) = super::endpoints();
    let ctx = pgl_core::Ctx::new(layout.clone(), ep, opts)?;
    let api = modrinth()?;
    let mut cfg = instance::InstanceConfig::new("pack", from);
    cfg.fabric_loader = Some(loader.to_string());
    cfg.pack = Some(pack.to_string());
    instance::create(&layout, &cfg)?;
    let t = Target::for_instance(&layout, &cfg)?;
    let t0 = std::time::Instant::now();
    let old_pins: mr::Pins = old.clone().into_iter().collect();
    for project in old.keys() {
        let plan = mr::plan_install_pinned(&api, &t, project, &old_pins).await?;
        if plan.is_blocked() {
            return Err(bad(format!(
                "{project} does not install on {from}: {:?}",
                plan.problems
            )));
        }
        mr::apply_install_solved(&api, &t, &plan, &|_, _| {}).await?;
    }
    let world = t.game_dir.join("saves/PM world");
    std::fs::create_dir_all(world.join("region")).map_err(|e| bad(e.to_string()))?;
    std::fs::write(world.join("level.dat"), b"pm").map_err(|e| bad(e.to_string()))?;
    std::fs::write(world.join("region/r.0.0.mca"), vec![1u8; 8192])
        .map_err(|e| bad(e.to_string()))?;
    println!(
        "pack-move-check: {pack} on {from} at the {from_set} pins ({} projects) in {} s",
        old.len(),
        t0.elapsed().as_secs()
    );
    let mv = packmove::Move {
        pack: pack.to_string(),
        to_minecraft: to.clone(),
        to_loader: Some(loader.to_string()),
        pins,
        projects,
        edited: false,
        game_files: false,
        extra_files: Vec::new(),
        old_title: format!("PM ({from})"),
    };
    let free = |p: &std::path::Path| pgl_core::os::free_bytes(p);
    let t1 = std::time::Instant::now();
    let moved = packmove::run(&ctx, &api, "pack", &mv, &free).await?;
    println!(
        "pack-move-check: moved {} -> {} in {} s; left out: {}",
        moved.from,
        moved.to,
        t1.elapsed().as_secs(),
        moved.dropped.join(", ")
    );
    let mut fails: Vec<String> = Vec::new();
    let now = instance::load(&layout, "pack")?;
    if now.minecraft != to {
        fails.push(format!("the config is on {}, not {to}", now.minecraft));
    }
    let t2 = Target::for_instance(&layout, &now)?;
    let scan = content::scan(&t2)?;
    let have: BTreeSet<&str> = (scan.entries.iter())
        .filter(|e| e.enabled)
        .map(|e| e.sha512.as_str())
        .collect();
    for (sha, name) in &want {
        if !have.contains(sha.as_str()) {
            fails.push(format!("{name} of pack-{pack} is not in the moved game"));
        }
    }
    for e in scan
        .entries
        .iter()
        .filter(|e| e.enabled && !want.contains_key(&e.sha512))
    {
        fails.push(format!(
            "{} is in the moved game but not in pack-{pack}",
            e.file_name
        ));
    }
    let pad = std::fs::read_dir(t2.game_dir.join("mods"))
        .map_err(|e| bad(e.to_string()))?
        .flatten()
        .any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(pgl_core::pad::PREFIX)
        });
    if !pad {
        fails.push("no pad mod in the moved game".into());
    }
    // The old version stays as a game of its own with the world as it was; the moved game keeps its world too.
    match &moved.kept_game {
        Some((id, _)) => {
            let old_cfg = pgl_core::instance::load(&layout, id)?;
            let old_game = pgl_core::modrinth::Target::for_instance(&layout, &old_cfg)?.game_dir;
            if old_cfg.minecraft != from || old_cfg.pack.is_some() {
                fails.push(format!(
                    "the kept game {id} is on {} (pack {:?})",
                    old_cfg.minecraft, old_cfg.pack
                ));
            }
            if !old_game.join("saves/PM world/region/r.0.0.mca").is_file() {
                fails.push(format!("the world is not in the kept game {id}"));
            }
        }
        None => fails.push("no copy of the old version kept".into()),
    }
    if !world.join("region/r.0.0.mca").is_file() {
        fails.push("the moved game lost its world".into());
    }
    let dir = layout.instance("pack")?;
    for gone in [packmove::JOURNAL, packmove::WORK] {
        if dir.join(gone).exists() {
            fails.push(format!("{gone} left"));
        }
    }
    if fails.is_empty() {
        println!(
            "pack-move-check: PASS ({} files at the pack-{pack} pins, pad mod, the old version kept as a game with its world)",
            want.len()
        );
        Ok(())
    } else {
        Err(bad(format!("FAIL - {}", fails.join("; "))))
    }
}
