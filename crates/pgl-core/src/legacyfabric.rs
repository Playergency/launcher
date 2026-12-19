//! Legacy Fabric (Minecraft 1.3–1.13.2) and Babric (b1.7.3): Fabric Loader on old versions as loader choices beside
//! Ornithe's. Their mods are their own (Modrinth's `legacy-fabric` and `babric` loaders); our pad
//! jars are Ornithe-mapped and never go into such a game (`InstanceConfig::pad_loader`).
//!
//! - Meta: Fabric's meta API shape (`/v2/versions/game`, `/v2/versions/loader/<game>[/<loader>/profile/json]`) on
//!   `meta.legacyfabric.net` and `meta.babric.glass-launcher.net`.
//! - Files: Legacy Fabric's maven (`maven.legacyfabric.net`, which answers with a 302 to `repo.legacyfabric.net`: a
//!   profile's URLs are rewritten to the latter), Babric's (`maven.glass-launcher.net/babric`), Fabric's, Mojang's
//!   libraries and, for Babric only, Maven Central ([`extra_hosts`]). Every file against the hash its profile gives,
//!   else the checksum file the maven publishes next to it.
//! - The profile builds on Mojang's version JSON ([`adapt`]): the libraries it brings replace Mojang's of the same
//!   group and artifact (LWJGL 2 and its natives), launchwrapper and its ASM leave (Knot starts the game), and
//!   Babric's game arguments replace Mojang's old ones.

use crate::{
    error::{Error, Result},
    fabric::{LoaderRef, newest_first},
    layout::safe_segment,
    mojang::{args::ArgEntry, version::VersionJson},
    net::{AllowedHosts, Endpoints, JSON_MAX, get_bytes},
};
use serde::Deserialize;

/// Fabric Loader's client entry point: what both profiles start.
pub const MAIN_CLASS: &str = "net.fabricmc.loader.impl.launch.knot.KnotClient";

/// Which of the two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavour {
    LegacyFabric,
    Babric,
}

impl Flavour {
    pub fn name(self) -> &'static str {
        match self {
            Flavour::LegacyFabric => "Legacy Fabric",
            Flavour::Babric => "Babric",
        }
    }

    /// Modrinth's loader tag for its mods.
    pub fn modrinth(self) -> &'static str {
        match self {
            Flavour::LegacyFabric => "legacy-fabric",
            Flavour::Babric => "babric",
        }
    }

    fn meta(self, ep: &Endpoints) -> &str {
        match self {
            Flavour::LegacyFabric => &ep.legacyfabric_meta,
            Flavour::Babric => &ep.babric_meta,
        }
    }

    /// The maven URL a profile names and the base it is served from.
    fn maven(self, ep: &Endpoints) -> (&'static str, String) {
        match self {
            Flavour::LegacyFabric => (
                "https://maven.legacyfabric.net/",
                format!("{}/", ep.legacyfabric_maven.trim_end_matches('/')),
            ),
            Flavour::Babric => (
                "https://maven.glass-launcher.net/babric/",
                format!("{}/", ep.babric_maven.trim_end_matches('/')),
            ),
        }
    }
}

/// The hosts one install of `flavour` needs beyond every game's ([`Endpoints::allowed_hosts`]): Maven Central for
/// Babric.
pub fn extra_hosts(ep: &Endpoints, flavour: Flavour) -> AllowedHosts {
    match flavour {
        Flavour::Babric => AllowedHosts::of(&[ep.maven_central.as_str()]),
        Flavour::LegacyFabric => AllowedHosts::default(),
    }
}

fn segment(what: &str, s: &str) -> Result<()> {
    let ok = safe_segment(s).is_ok()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'));
    ok.then_some(())
        .ok_or_else(|| Error::Config(format!("invalid {what}: {s:?}")))
}

#[derive(Deserialize)]
struct GameEntry {
    version: String,
}

/// Every game version `flavour` has a loader for (one call).
pub async fn games(
    client: &reqwest::Client,
    ep: &Endpoints,
    flavour: Flavour,
) -> Result<Vec<String>> {
    let url = format!("{}/v2/versions/game", flavour.meta(ep));
    let body = get_bytes(client, &url, JSON_MAX).await?;
    let entries: Vec<GameEntry> = serde_json::from_slice(&body).map_err(|source| Error::Parse {
        what: format!("{} game versions", flavour.name()),
        source,
    })?;
    Ok(entries.into_iter().map(|e| e.version).collect())
}

#[derive(Deserialize)]
struct LoaderEntry {
    loader: LoaderInfo,
}

#[derive(Deserialize)]
struct LoaderInfo {
    version: String,
    #[serde(default)]
    stable: bool,
}

/// Loader versions `flavour` offers for `game`, newest first.
pub async fn loaders(
    client: &reqwest::Client,
    ep: &Endpoints,
    flavour: Flavour,
    game: &str,
) -> Result<Vec<LoaderRef>> {
    segment("game version", game)?;
    let url = format!("{}/v2/versions/loader/{game}", flavour.meta(ep));
    let body = get_bytes(client, &url, JSON_MAX).await?;
    let entries: Vec<LoaderEntry> =
        serde_json::from_slice(&body).map_err(|source| Error::Parse {
            what: format!("{} loaders for {game}", flavour.name()),
            source,
        })?;
    let mut l: Vec<LoaderRef> = entries
        .into_iter()
        .map(|e| LoaderRef {
            version: e.loader.version,
            stable: e.loader.stable,
        })
        .collect();
    newest_first(&mut l);
    Ok(l)
}

/// The launcher profile of `flavour` for `game` + `loader`, checked (it builds on `game` and starts Knot) and its
/// maven URLs pointed at the host that serves them.
pub async fn fetch_profile(
    client: &reqwest::Client,
    ep: &Endpoints,
    flavour: Flavour,
    game: &str,
    loader: &str,
) -> Result<VersionJson> {
    segment("game version", game)?;
    segment("loader version", loader)?;
    let url = format!(
        "{}/v2/versions/loader/{game}/{loader}/profile/json",
        flavour.meta(ep)
    );
    let body = get_bytes(client, &url, JSON_MAX).await?;
    let p: VersionJson = serde_json::from_slice(&body).map_err(|source| Error::Parse {
        what: format!("{} profile {game}/{loader}", flavour.name()),
        source,
    })?;
    adopt(p, ep, flavour, game)
}

/// [`fetch_profile`]'s checks and URL rewrites on a profile already read.
pub fn adopt(
    mut p: VersionJson,
    ep: &Endpoints,
    flavour: Flavour,
    game: &str,
) -> Result<VersionJson> {
    if p.inherits_from.as_deref() != Some(game) || p.main_class.as_deref() != Some(MAIN_CLASS) {
        return Err(Error::BadData(format!(
            "{} profile {} is not Fabric Loader on Minecraft {game}",
            flavour.name(),
            p.id
        )));
    }
    let (named, served) = flavour.maven(ep);
    let central = format!("{}/", ep.maven_central.trim_end_matches('/'));
    let swap = |u: &str| -> String {
        if let Some(rest) = u.strip_prefix(named) {
            format!("{served}{rest}")
        } else if let Some(rest) = u.strip_prefix("https://repo1.maven.org/maven2/") {
            format!("{central}{rest}")
        } else {
            u.to_string()
        }
    };
    for l in &mut p.libraries {
        if let Some(u) = &l.url {
            l.url = Some(swap(u));
        }
        if let Some(d) = &mut l.downloads {
            if let Some(a) = &mut d.artifact {
                a.url = swap(&a.url);
            }
            for a in d.classifiers.values_mut() {
                a.url = swap(&a.url);
            }
        }
    }
    Ok(p)
}

fn group_artifact(name: &str) -> String {
    let mut p = name.split(':');
    format!("{}:{}", p.next().unwrap_or(""), p.next().unwrap_or(""))
}

/// Mojang's version JSON `base` and the profile `child` made ready to resolve together: Mojang's libraries the
/// profile replaces (same group and artifact: LWJGL 2 and its natives) and launchwrapper with its ASM leave; a profile
/// with its own game arguments (Babric) gives the old format's arguments instead of adding to Mojang's, and its JVM
/// arguments the old format already has (`-cp`, the natives path) are left out.
pub fn adapt(base: &mut VersionJson, child: &mut VersionJson) {
    let brought: Vec<String> = child
        .libraries
        .iter()
        .map(|l| group_artifact(&l.name))
        .collect();
    base.libraries.retain(|l| {
        let ga = group_artifact(&l.name);
        !brought.contains(&ga) && ga != "net.minecraft:launchwrapper" && ga != "org.ow2.asm:asm-all"
    });
    if base.arguments.is_none()
        && let Some(a) = child.arguments.as_mut()
    {
        let plain: Vec<String> = (a.game.iter())
            .filter_map(|e| match e {
                ArgEntry::Plain(s) => Some(s.clone()),
                _ => None,
            })
            .collect();
        if !plain.is_empty() {
            base.minecraft_arguments = Some(plain.join(" "));
            a.game.clear();
        }
        let mut skip_next = false;
        a.jvm.retain(|e| {
            if skip_next {
                skip_next = false;
                return false;
            }
            match e {
                ArgEntry::Plain(s) if s == "-cp" => {
                    skip_next = true;
                    false
                }
                ArgEntry::Plain(s) if s.starts_with("-Djava.library.path=") => false,
                _ => true,
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mojang::resolve::resolve;
    use crate::mojang::rules::Env;
    use std::collections::HashMap;

    const B173: &[u8] = include_bytes!("../tests/fixtures/b1.7.3.json");
    const BABRIC: &[u8] = include_bytes!("../tests/fixtures/babric-b1.7.3-0.20.1.json");
    const V189: &[u8] = include_bytes!("../tests/fixtures/1.8.9.json");
    const LF189: &[u8] = include_bytes!("../tests/fixtures/legacyfabric-1.8.9-0.20.1.json");

    fn env() -> Env {
        Env::linux(HashMap::new())
    }

    /// An aarch64 build's resolve of an old Fabric profile: Legacy Fabric's LWJGL 2.9.4 class jars and natives jar,
    /// each pinned by `crate::arm64` (the natives jar carries the aarch64 .so files), no other natives, no other LWJGL.
    fn arm64_has_legacy_fabrics_lwjgl(r: &crate::mojang::resolve::ResolvedVersion) {
        let lf = "2.9.4+legacyfabric.18";
        let lwjgl: Vec<_> = (r.libraries.iter())
            .filter(|l| l.rel_path.starts_with("org/lwjgl/"))
            .collect();
        assert_eq!(lwjgl.len(), 2, "{lwjgl:#?}");
        for l in lwjgl {
            assert!(l.rel_path.contains(lf), "{}", l.rel_path);
            assert!(
                l.url
                    .starts_with("https://repo.legacyfabric.net/legacyfabric/")
            );
            assert!(matches!(l.hash, Some(crate::download::Hash::Sha1(_))) && l.size.is_some());
        }
        assert_eq!(r.natives.len(), 1, "{:#?}", r.natives);
        let n = &r.natives[0];
        assert_eq!(
            n.file.rel_path,
            format!("org/lwjgl/lwjgl/lwjgl-platform/{lf}/lwjgl-platform-{lf}-natives-linux.jar")
        );
        assert_eq!(
            n.file.hash,
            Some(crate::download::Hash::Sha1(
                "6ed724df87dac7e24441d4f4d5a3ae4d2f4d3835".into()
            ))
        );
        assert_eq!(n.exclude, ["META-INF/"]);
        assert!(
            r.natives_dir
                .as_deref()
                .is_some_and(|d| d.contains("natives-fabric-loader"))
        );
    }

    #[test]
    fn babric_on_mojangs_beta_starts_knot_with_its_own_lwjgl_and_arguments() {
        let ep = Endpoints::default();
        let mut base: VersionJson = serde_json::from_slice(B173).unwrap();
        let mut p = adopt(
            serde_json::from_slice(BABRIC).unwrap(),
            &ep,
            Flavour::Babric,
            "b1.7.3",
        )
        .unwrap();
        adapt(&mut base, &mut p);
        let r = resolve(&base, Some(&p), &env()).unwrap();
        assert_eq!(r.main_class, MAIN_CLASS);
        assert!(r.legacy);
        let has = |s: &str| r.libraries.iter().any(|l| l.rel_path.contains(s));
        assert!(!has("launchwrapper") && !has("asm-all"));
        assert!(!has("lwjgl-2.9.0") && !has("lwjgl-2.9.1"));
        assert!(has("intermediary-upstream") && has("fabric-loader-0.20.1"));
        assert_ne!(r.natives_dir.as_deref(), Some("b1.7.3/natives"));
        if !crate::arm64::ACTIVE {
            // x86_64: Babric's LWJGL and natives and Mojang's JInput, in a folder of their own.
            assert!(has("lwjgl-2.9.4-babric.1.jar"));
            let natives: Vec<&str> = r.natives.iter().map(|n| n.file.rel_path.as_str()).collect();
            assert!(
                natives.iter().any(|n| n.contains("2.9.4-babric.1")),
                "{natives:?}"
            );
            assert!(
                !natives
                    .iter()
                    .any(|n| n.contains("lwjgl-platform/2.9.") && !n.contains("babric")),
                "{natives:?}"
            );
            assert!(natives.iter().any(|n| n.contains("jinput-platform")));
        }
        // aarch64 (natively there, simulated here): Legacy Fabric's pinned LWJGL 2.9.4 with its aarch64 natives
        // replaces Babric's (which has none), JInput's x86_64 natives leave.
        arm64_has_legacy_fabrics_lwjgl(&crate::arm64::resolve_as_arm64(&base, Some(&p)).unwrap());
        // Babric's arguments, once: no tweaker, no doubled name.
        assert_eq!(
            r.game_args,
            [
                "${auth_player_name}",
                "${auth_session}",
                "--gameDir",
                "${game_directory}",
                "--assetsDir",
                "${game_assets}"
            ]
        );
        assert_eq!(r.jvm_args.iter().filter(|a| *a == "-cp").count(), 1);
        assert!(r.jvm_args.iter().any(|a| a.starts_with("-DFabricMcEmu=")));
        // Maven Central only through the Babric extra host, under the configured base.
        let tca = r
            .libraries
            .iter()
            .find(|l| l.rel_path.contains("terminalconsoleappender"))
            .unwrap();
        assert!(tca.url.starts_with("https://repo1.maven.org/maven2/"));
        // (An ARM64 build allows Maven Central for every game: its LWJGL arm64 natives, crate::arm64::extra_hosts.)
        assert_eq!(
            Endpoints::default()
                .allowed_hosts()
                .check(&tca.url)
                .is_err(),
            !crate::arm64::ACTIVE
        );
        extra_hosts(&ep, Flavour::Babric).check(&tca.url).unwrap();
    }

    #[test]
    fn legacy_fabric_on_189_rewrites_its_maven_and_unpacks_its_natives() {
        let ep = Endpoints::default();
        let mut base: VersionJson = serde_json::from_slice(V189).unwrap();
        let mut p = adopt(
            serde_json::from_slice(LF189).unwrap(),
            &ep,
            Flavour::LegacyFabric,
            "1.8.9",
        )
        .unwrap();
        adapt(&mut base, &mut p);
        let r = resolve(&base, Some(&p), &env()).unwrap();
        assert_eq!(r.main_class, MAIN_CLASS);
        let lf: Vec<_> = (r.libraries.iter())
            .filter(|l| l.url.contains("legacyfabric"))
            .collect();
        assert!(lf.len() >= 3, "{lf:#?}");
        for l in lf {
            assert!(
                l.url
                    .starts_with("https://repo.legacyfabric.net/legacyfabric/"),
                "{}",
                l.url
            );
        }
        let has = |s: &str| r.libraries.iter().any(|l| l.rel_path.contains(s));
        assert!(has("lwjgl-2.9.4+legacyfabric.18.jar") && !has("lwjgl-2.9.4-nightly"));
        let n = (r.natives.iter())
            .find(|n| n.file.rel_path.contains("lwjgl-platform"))
            .unwrap();
        assert_eq!(
            n.file.url,
            "https://repo.legacyfabric.net/legacyfabric/org/lwjgl/lwjgl/lwjgl-platform/2.9.4+legacyfabric.18/lwjgl-platform-2.9.4+legacyfabric.18-natives-linux.jar"
        );
        if !crate::arm64::ACTIVE {
            // x86_64: the maven's checksum file at install; Mojang's other natives (JInput) stay.
            assert!(n.file.hash.is_none(), "published at install");
            assert!(r.natives.len() > 1);
        }
        assert_eq!(n.exclude, ["META-INF/"]);
        // aarch64 (natively there, simulated here): the same jar, pinned (its aarch64 .so files), JInput's leave.
        arm64_has_legacy_fabrics_lwjgl(&crate::arm64::resolve_as_arm64(&base, Some(&p)).unwrap());
        assert!(
            !r.natives
                .iter()
                .any(|n| n.file.rel_path.contains("nightly"))
        );
        assert!(r.game_args.iter().any(|a| a == "--accessToken"));
        assert!(!r.game_args.iter().any(|a| a.contains("tweakClass")));
        assert_ne!(r.natives_dir.as_deref(), Some("1.8.9/natives"));
        Endpoints::default()
            .allowed_hosts()
            .check(&n.file.url)
            .unwrap();
    }

    #[test]
    fn a_profile_of_another_game_or_main_class_is_refused() {
        let ep = Endpoints::default();
        let p: VersionJson = serde_json::from_slice(LF189).unwrap();
        assert!(adopt(p.clone(), &ep, Flavour::LegacyFabric, "1.8.8").is_err());
        let mut q = p;
        q.main_class = Some("evil.Main".into());
        assert!(adopt(q, &ep, Flavour::LegacyFabric, "1.8.9").is_err());
    }
}
