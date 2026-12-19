use super::ctx;
use crate::fail::Fail;
use pgl_core::{Error, GamescopeOpts, InstanceConfig, instance, instance::LoaderKind};
use std::io::Write;

/// `WIDTHxHEIGHT@REFRESH`, all positive whole numbers, nothing else.
pub fn parse_gamescope(s: &str) -> Result<GamescopeOpts, String> {
    let bad = || format!("expected WIDTHxHEIGHT@REFRESH, for example 1920x1080@60 (got {s:?})");
    let (size, refresh) = s.split_once('@').ok_or_else(bad)?;
    let (w, h) = size.split_once('x').ok_or_else(bad)?;
    let num = |t: &str| -> Result<u32, String> {
        if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad());
        }
        t.parse::<u32>().ok().filter(|n| *n > 0).ok_or_else(bad)
    };
    Ok(GamescopeOpts {
        enabled: true,
        width: num(w)?,
        height: num(h)?,
        refresh: num(refresh)?,
        ..GamescopeOpts::default()
    })
}

/// The loader `pgl instance new` was asked for: Fabric's (`fabric`, `none` for vanilla), or one of Quilt, Legacy
/// Fabric, Babric, NeoForge and Forge (clap keeps those apart).
pub struct Loaders<'a> {
    pub fabric: &'a str,
    pub neoforge: Option<&'a str>,
    pub forge: Option<&'a str>,
    pub quilt: Option<&'a str>,
    pub legacy_fabric: Option<&'a str>,
    pub babric: Option<&'a str>,
}

pub async fn new(
    name: &str,
    mc: &str,
    loaders: Loaders<'_>,
    heap: Option<u32>,
    gamescope: Option<GamescopeOpts>,
) -> Result<(), Fail> {
    let Loaders {
        fabric,
        neoforge,
        forge,
        quilt,
        legacy_fabric,
        babric,
    } = loaders;
    let ctx = ctx()?;
    // The core's texts are written for this command: show them without the "configuration:"
    // prefix.
    let plain = |e: Error| match e {
        Error::Config(text) => Fail::new(text),
        other => other.into(),
    };
    let mut cfg;
    use pgl_core::legacyfabric::Flavour;
    let old_fabric = (legacy_fabric.map(|v| (Flavour::LegacyFabric, v)))
        .or(babric.map(|v| (Flavour::Babric, v)));
    if let Some((flavour, want)) = old_fabric {
        let (mc, _) = instance::resolve_versions(&ctx, mc, "none")
            .await
            .map_err(plain)?;
        cfg = InstanceConfig::new(name, &mc);
        cfg.fabric_loader = Some(
            instance::resolve_old_fabric(&ctx, flavour, &mc, want)
                .await
                .map_err(plain)?,
        );
        cfg.loader = match flavour {
            Flavour::LegacyFabric => LoaderKind::LegacyFabric,
            Flavour::Babric => LoaderKind::Babric,
        };
    } else if let Some(want) = quilt {
        let (mc, _) = instance::resolve_versions(&ctx, mc, "none")
            .await
            .map_err(plain)?;
        cfg = InstanceConfig::new(name, &mc);
        cfg.fabric_loader = Some(
            instance::resolve_quilt(&ctx, &mc, want)
                .await
                .map_err(plain)?,
        );
        cfg.loader = LoaderKind::Quilt;
    } else {
        // A NeoForge game has no Fabric loader.
        let fabric = if neoforge.is_some() || forge.is_some() {
            "none"
        } else {
            fabric
        };
        let (mc, loader) = instance::resolve_versions(&ctx, mc, fabric)
            .await
            .map_err(plain)?;
        cfg = InstanceConfig::new(name, &mc);
        cfg.fabric_loader = loader;
        if let Some(want) = neoforge {
            cfg.neoforge = Some(
                pgl_core::neoforge::resolve_version(&ctx.client, &ctx.ep, &mc, want)
                    .await
                    .map_err(plain)?,
            );
        }
        if let Some(want) = forge {
            cfg.forge = Some(
                pgl_core::forge::resolve_version(&ctx.client, &ctx.ep, &mc, want)
                    .await
                    .map_err(plain)?,
            );
        }
    }
    let mc = cfg.minecraft.clone();
    cfg.java_heap_mb = heap;
    if let Some(g) = gamescope {
        cfg.gamescope = g;
    }
    instance::create(&ctx.layout, &cfg)?;
    match (&cfg.neoforge, &cfg.forge) {
        (Some(neo), _) => println!("Created instance {name}: Minecraft {mc}, NeoForge {neo}"),
        (_, Some(f)) => println!("Created instance {name}: Minecraft {mc}, Forge {f}"),
        _ => println!(
            "Created instance {name}: Minecraft {mc}, {} {}",
            cfg.loader.name(),
            cfg.fabric_loader.as_deref().unwrap_or("none")
        ),
    }
    Ok(())
}

/// `pgl instance import PATH NAME`: a MultiMC/Prism instance with patches or jar mods (pgl_core::mmc).
pub fn import(path: &std::path::Path, name: &str) -> Result<(), Fail> {
    let layout = super::layout()?;
    let _lock = layout.lock()?;
    let found = pgl_core::import::detect(path)?;
    let title = found.name.clone();
    pgl_core::import::create_custom(&layout, &found, name)?;
    println!("Imported {title} as instance {name}");
    Ok(())
}

pub fn list() -> Result<(), Fail> {
    let layout = super::layout()?;
    for name in instance::list(&layout)? {
        match instance::load(&layout, &name) {
            Ok(c) => {
                let installed = instance::installed(&layout, &name)?.is_some();
                let (loader, version) = match (&c.neoforge, &c.forge) {
                    (Some(neo), _) => ("NeoForge", neo.as_str()),
                    (_, Some(f)) => ("Forge", f.as_str()),
                    _ => (
                        c.loader.name(),
                        c.fabric_loader.as_deref().unwrap_or("none"),
                    ),
                };
                println!(
                    "{name}  Minecraft {}  {loader} {version}  {}",
                    c.minecraft,
                    if installed {
                        "installed"
                    } else {
                        "not installed"
                    }
                );
            }
            Err(e) => println!("{name}  (unreadable: {e})"),
        }
    }
    Ok(())
}

pub async fn install(name: &str) -> Result<(), Fail> {
    let ctx = ctx()?;
    let _lock = ctx.layout.lock()?;
    let result = instance::install(&ctx, name, progress_line).await;
    println!();
    result?;
    println!("Installed {name}.");
    Ok(())
}

/// One updating line of install progress.
pub fn progress_line(p: pgl_core::Progress) {
    use pgl_core::Phase;
    let what = match p.phase {
        Phase::Metadata => "Reading version lists",
        Phase::Libraries => "Game and libraries",
        Phase::Assets => "Assets",
        Phase::Runtime => "Java runtime",
        Phase::Finishing => "Finishing",
    };
    print!(
        "\r\x1b[2K{what}: {}/{} files, {} MB",
        p.done,
        p.total,
        p.bytes / 1_000_000
    );
    let _ = std::io::stdout().flush();
}

#[cfg(test)]
mod tests {
    use super::parse_gamescope;

    #[test]
    fn gamescope_parses_strictly() {
        let g = parse_gamescope("1920x1080@144").unwrap();
        assert_eq!(
            (g.width, g.height, g.refresh, g.enabled),
            (1920, 1080, 144, true)
        );
        for bad in [
            "",
            "1920x1080",
            "1920@60",
            "x1080@60",
            "0x1080@60",
            "1920x1080@",
            "+1x2@3",
            "1x2@3 ",
            "-1x2@3",
            "1X2@3",
        ] {
            assert!(parse_gamescope(bad).is_err(), "{bad:?}");
        }
    }
}
