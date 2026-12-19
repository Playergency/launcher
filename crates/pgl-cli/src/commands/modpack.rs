//! `pgl modpack …`: Modrinth modpacks (`.mrpack`) as new instances, and an instance written out as one, for trying
//! the core by hand (and the rig's real install) before the UI has it.

use super::{atlauncher, ctx, layout, modrinth};
use crate::fail::Fail;
use pgl_core::modrinth::mrpack::{self, ExportInfo, Installed, PackLoader};
use pgl_core::modrinth::{Target, VersionType};
use pgl_core::{InstanceConfig, instance};
use std::path::Path;

/// A new game's config for a pack on `loader` (ATLauncher's/CurseForge's loader type, which a `.mrpack`'s maps onto):
/// exactly the loader version the pack names, checked against that loader's own list (as Prism
/// starts a pack, never the newest; a version the list lacks fails plainly). Forge's build as its maven version.
pub async fn pack_config(
    ctx: &pgl_core::Ctx,
    name: &str,
    minecraft: &str,
    loader: &pgl_core::atlauncher::PackLoader,
) -> Result<InstanceConfig, pgl_core::Error> {
    use pgl_core::atlauncher::PackLoader as L;
    let fabric = match loader {
        L::Fabric(v) => v.as_str(),
        _ => "none",
    };
    let (mc, fabric) = instance::resolve_versions(ctx, minecraft, fabric).await?;
    let mut cfg = InstanceConfig::new(name, &mc);
    cfg.fabric_loader = fabric;
    match loader {
        L::Vanilla | L::Fabric(_) => {}
        L::Quilt(v) => {
            cfg.fabric_loader = Some(instance::resolve_quilt(ctx, &mc, v).await?);
            cfg.loader = instance::LoaderKind::Quilt;
        }
        L::NeoForge(v) => {
            pgl_core::neoforge::offered(&mc)?;
            cfg.neoforge = Some(v.clone());
        }
        L::Forge(v) => {
            pgl_core::forge::offered(&mc)?;
            cfg.forge = Some(pgl_core::forge::resolve_version(&ctx.client, &ctx.ep, &mc, v).await?);
        }
    }
    cfg.validate()?;
    Ok(cfg)
}

pub async fn search(query: &str, mc: Option<&str>, all_loaders: bool) -> Result<(), Fail> {
    let page = modrinth()?
        .search_modpacks(query, mc, !all_loaders, 0, 20)
        .await?;
    for h in &page.hits {
        let fabric = (h.categories.iter())
            .any(|c| pgl_core::modrinth::api::PACK_LOADERS.contains(&c.as_str()));
        println!(
            "{}  {}  by {}  ({} downloads){}  [{}]",
            h.slug,
            h.title,
            h.author,
            h.downloads,
            if fabric {
                ""
            } else {
                "  [not Fabric, NeoForge or Forge: unsupported]"
            },
            h.project_id
        );
    }
    println!("{} of {}", page.hits.len(), page.total_hits);
    Ok(())
}

/// A new instance `name` from `source`: a `.mrpack` file, or a Modrinth project (id or slug) whose newest Fabric
/// release (or `version`) is downloaded.
pub async fn install(source: &str, name: &str, version: Option<&str>) -> Result<(), Fail> {
    let ctx = ctx()?;
    let _lock = ctx.layout.lock()?;
    let api = modrinth()?;
    if instance::list(&ctx.layout)?.iter().any(|n| n == name) {
        return Err(Fail::new(format!("instance {name} exists already")));
    }
    // A downloaded pack lies in the data folder while it is installed, then goes.
    let fetched = ctx
        .layout
        .root()
        .join(format!(".pgl-modpack-{}.mrpack", std::process::id()));
    let result = install_from(&ctx, &api, source, name, version, &fetched).await;
    let _ = std::fs::remove_file(&fetched);
    result
}

async fn install_from(
    ctx: &pgl_core::Ctx,
    api: &pgl_core::modrinth::Modrinth,
    source: &str,
    name: &str,
    version: Option<&str>,
    fetched: &Path,
) -> Result<(), Fail> {
    let (file, project, version_id) = if Path::new(source).is_file() {
        (Path::new(source).to_path_buf(), None, None)
    } else {
        let versions = (api.all_versions(source).await?)
            .ok_or_else(|| Fail::new(format!("no Modrinth project {source}")))?;
        let v = match version {
            Some(id) => versions
                .into_iter()
                .find(|v| v.id == id || v.version_number == id),
            None => (versions.into_iter())
                .filter(|v| {
                    (v.loaders.iter())
                        .any(|l| pgl_core::modrinth::api::PACK_LOADERS.contains(&l.as_str()))
                })
                .find(|v| v.version_type == VersionType::Release),
        }
        .ok_or_else(|| Fail::new("no fitting version"))?;
        mrpack::fetch(api, &v, fetched).await?;
        (
            fetched.to_path_buf(),
            Some(v.project_id.clone()),
            Some(v.id.clone()),
        )
    };
    let pack = mrpack::open(&file)?;
    let mc = pack.index.minecraft().unwrap_or_default().to_string();
    use pgl_core::atlauncher::PackLoader as L;
    let loader = match pack.index.loader() {
        PackLoader::Other(l) => return Err(Fail::new(format!("{l} packs are not supported"))),
        PackLoader::NeoForge(v) => L::NeoForge(v),
        PackLoader::Forge(v) => L::Forge(v),
        PackLoader::Fabric(v) => L::Fabric(v),
        PackLoader::Quilt(v) => L::Quilt(v),
        PackLoader::Vanilla => L::Vanilla,
    };
    // Exactly the loader version the pack names (Modrinth's pack format), never the newest.
    let mut cfg = pack_config(ctx, name, &mc, &loader).await?;
    let mc = cfg.minecraft.clone();
    cfg.title = Some(pack.index.name.clone());
    instance::create(&ctx.layout, &cfg)?;
    let done = async {
        let t = Target::for_instance(&ctx.layout, &cfg)?;
        let mut installed = mrpack::install(api, &pack, &t, None, &|d, n| {
            eprintln!("  {d}/{n}");
        })
        .await?;
        installed.project_id = project;
        installed.version_id = version_id;
        installed.save(&t.dir)?;
        let named = mrpack::adopt(api, &t).await.unwrap_or(0);
        let pad = pgl_core::pad::sync_instance(&ctx.layout, &cfg)?;
        Ok::<_, pgl_core::Error>((installed, named, pad))
    }
    .await;
    match done {
        Ok((i, named, pad)) => {
            println!(
                "Created {name} from {} {}: Minecraft {mc}, {}, {} files ({named} named on Modrinth)",
                i.name,
                i.version_number,
                match (&cfg.neoforge, &cfg.forge) {
                    (Some(n), _) => format!("NeoForge {n}"),
                    (_, Some(f)) => format!("Forge {f}"),
                    _ => format!("Fabric {}", cfg.fabric_loader.as_deref().unwrap_or("none")),
                },
                i.files.len()
            );
            if let Some((_, en)) = pad.note() {
                println!("{en}");
            }
            Ok(())
        }
        Err(e) => {
            let _ = instance::remove(&ctx.layout, name);
            Err(e.into())
        }
    }
}

pub async fn export(name: &str, out: &Path, worlds: bool) -> Result<(), Fail> {
    let layout = layout()?;
    let cfg = instance::load(&layout, name)?;
    let t = Target::for_instance(&layout, &cfg)?;
    let installed = Installed::load(&t.dir);
    let info = ExportInfo {
        name: cfg.title.clone().unwrap_or_else(|| name.to_string()),
        version: installed.map_or_else(|| "1.0".to_string(), |i| i.version_number),
        minecraft: cfg.minecraft.clone(),
        fabric_loader: cfg.fabric_loader.clone(),
        neoforge: cfg.neoforge.clone(),
        forge: cfg.forge.clone(),
        worlds,
    };
    let done = mrpack::export(&modrinth()?, &t, &info, out).await?;
    println!(
        "Wrote {}: {} files from Modrinth, {} in overrides",
        out.display(),
        done.downloads,
        done.overrides
    );
    Ok(())
}

pub async fn atl_search(query: &str) -> Result<(), Fail> {
    let list = atlauncher()?.packs().await?;
    let hits = pgl_core::atlauncher::search(&list, query);
    for p in &hits {
        println!("{}  {}", p.safe_name, p.name);
    }
    println!("{} of {}", hits.len(), list.len());
    Ok(())
}

/// A new instance `name` from ATLauncher pack `pack` (its newest version, or `version`); files to download by hand
/// are looked for in `downloads` (by hash) and named with their pages when missing.
pub async fn atl_install(
    pack: &str,
    name: &str,
    version: Option<&str>,
    downloads: Option<&Path>,
) -> Result<(), Fail> {
    let ctx = ctx()?;
    let _lock = ctx.layout.lock()?;
    let api = atlauncher()?;
    if instance::list(&ctx.layout)?.iter().any(|n| n == name) {
        return Err(Fail::new(format!("instance {name} exists already")));
    }
    let info =
        (api.pack(pack).await?).ok_or_else(|| Fail::new(format!("no ATLauncher pack {pack}")))?;
    let v = match version {
        Some(want) => info.versions.iter().find(|v| v.version == want),
        None => info.versions.first(),
    }
    .ok_or_else(|| Fail::new("no such version"))?;
    let configs = api.configs(&info.safe_name, &v.version).await?;
    let plan = api.plan(&configs)?;
    let dirs: Vec<std::path::PathBuf> = match downloads {
        Some(d) => vec![d.to_path_buf()],
        None => std::env::var_os("HOME")
            .map(|h| vec![Path::new(&h).join("Downloads")])
            .unwrap_or_default(),
    };
    let found = pgl_core::manual::find(&plan.manual, &dirs);
    let missing: Vec<String> = (plan.manual.iter().zip(&found))
        .filter(|(_, f)| f.is_none())
        .map(|(m, _)| format!("  {} ({}): {}", m.name, m.file_name, m.page))
        .collect();
    if !missing.is_empty() {
        return Err(Fail::new(format!(
            "download these by hand first (the pack's author allows no app downloads), then run again:\n{}",
            missing.join("\n")
        )));
    }
    let found: Vec<std::path::PathBuf> = found.into_iter().flatten().collect();
    // The pack's own loader version, as Prism and ATLauncher start it.
    let mut cfg = pack_config(&ctx, name, &plan.minecraft, &plan.loader).await?;
    let mc = cfg.minecraft.clone();
    cfg.title = Some(info.name.clone());
    instance::create(&ctx.layout, &cfg)?;
    let done = async {
        let t = Target::for_instance(&ctx.layout, &cfg)?;
        let installed = api
            .install(
                &info.safe_name,
                &configs,
                &plan,
                &found,
                &t,
                None,
                &t.dir,
                &|d, n| eprintln!("  {d}/{n}"),
            )
            .await?;
        installed.save(&t.dir)?;
        let pad = pgl_core::pad::sync_instance(&ctx.layout, &cfg)?;
        Ok::<_, pgl_core::Error>((installed, pad))
    }
    .await;
    match done {
        Ok((i, pad)) => {
            println!(
                "Created {name} from ATLauncher {} {}: Minecraft {mc}, {:?}, {} files",
                info.name,
                i.version_number,
                plan.loader,
                i.files.len()
            );
            if let Some((_, en)) = pad.note() {
                println!("{en}");
            }
            Ok(())
        }
        Err(e) => {
            let _ = instance::remove(&ctx.layout, name);
            Err(e.into())
        }
    }
}
