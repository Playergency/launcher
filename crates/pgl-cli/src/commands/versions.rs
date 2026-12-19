use super::ctx;
use crate::fail::Fail;
use pgl_core::mojang::manifest::fetch_manifest;

const LIMIT: usize = 20;

pub async fn run(snapshots: bool) -> Result<(), Fail> {
    let ctx = ctx()?;
    let m = fetch_manifest(&ctx.client, &ctx.ep).await?;
    // Mojang serves the list newest first.
    let shown = m
        .versions
        .iter()
        .filter(|v| v.kind == "release" || (snapshots && v.kind == "snapshot"))
        .take(LIMIT);
    for v in shown {
        println!("{:<20} {}", v.id, v.kind);
    }
    Ok(())
}

/// `pgl loader-versions`: the loader's list for `mc`, each version judged against the jars of `mods`
/// (`pgl_core::loaderfit`), then one line: `pick <version>` (the newest stable that fits every mod; a beta only where
/// no stable does), `keep <version>` (the game's own fits) or `conflict …`.
pub async fn loaders(
    mc: &str,
    loader: &str,
    current: Option<&str>,
    mods: Option<&std::path::Path>,
) -> Result<(), Fail> {
    use pgl_core::instance::{InstanceConfig, LoaderKind};
    use pgl_core::loaderfit::{self, Loader, Pick};
    let ctx = ctx()?;
    let mut cfg = InstanceConfig::new("loader-versions", mc);
    let kind = match loader {
        "quilt" => LoaderKind::Quilt,
        "legacy-fabric" => LoaderKind::LegacyFabric,
        "babric" => LoaderKind::Babric,
        _ => LoaderKind::Fabric,
    };
    cfg.loader = kind;
    // A placeholder until the list is read: only which loader it is matters to `versions`.
    let placeholder = Some("0".to_string());
    match loader {
        "forge" => cfg.forge = placeholder,
        "neoforge" => cfg.neoforge = placeholder,
        _ => cfg.fabric_loader = placeholder,
    }
    let list = loaderfit::versions(&ctx, &cfg).await?;
    let Some((which, _)) = Loader::of(&cfg) else {
        return Err(Fail::new("no loader"));
    };
    let current = current
        .map(str::to_string)
        .or_else(|| list.first().map(|l| l.version.clone()))
        .unwrap_or_default();
    let needs = mods.map_or_else(Vec::new, |m| loaderfit::needs(m, which));
    let rows = loaderfit::rows(&list, &needs, mc, &|_| None);
    for r in &rows {
        let why = match r.refused_by.first() {
            Some(&i) => format!("refused by {} ({})", needs[i].name, needs[i].text),
            None => "fits".into(),
        };
        let mark = if r.version == current { " current" } else { "" };
        println!(
            "{:<28} {:<6} {why}{mark}",
            r.version,
            if r.stable { "stable" } else { "beta" }
        );
    }
    match loaderfit::pick(&rows, &current) {
        Pick::Keep => println!("keep {current}"),
        Pick::Change(v) => println!("pick {v}"),
        Pick::Conflict { a, b, .. } => println!(
            "conflict {}{}",
            needs.get(a).map_or("?", |n| n.name.as_str()),
            b.and_then(|b| needs.get(b))
                .map_or(String::new(), |n| format!(" vs {}", n.name))
        ),
    }
    Ok(())
}
