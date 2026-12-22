//! Forge: a loader choice for every Minecraft version Forge has an installer with a launcher
//! profile for (1.6.1 on), from Forge's own maven (`maven.minecraftforge.net`) only; its recommended build from
//! Forge's promotions (`files.minecraftforge.net`, a JSON list, never a file host). Our pad mod is not built for
//! Forge: a Forge game is played without it (as any version without our module).
//!
//! The era is read from the installer's `install_profile.json`, never from the Minecraft version:
//! - **legacy** (`versionInfo`, 1.6.x to early 1.12.2): a launcher profile inside the install profile, Forge's universal
//!   jar (`install.filePath`) inside the installer, every other library from Forge's maven or Mojang's library host,
//!   each against its profile `checksums` sha1 or the `.sha1` published beside it. No processors. The profile's
//!   `minecraftArguments` (with FML's `--tweakClass`) replace Mojang's.
//! - **processors** (spec 0: late 1.12.2 to 1.16.5; spec 1: 1.17 on): the engine NeoForge's install runs
//!   ([`crate::neoforge::read_with`], Forge's own [`FORGE_FLAVOR`]): `version.json`, the install profile's libraries
//!   (the installer carries Forge's own jars under `maven/`), the client processors run by the launcher itself with
//!   the game's Java. `DOWNLOAD_MOJMAPS` is never run: Mojang's client mappings come from Mojang's version JSON
//!   against its sha1 (as NeoForge's), and the processors after it are checked against the profile's `*_SHA`.
//! - **jar mods** (1.5.2 and older): Forge patched `minecraft.jar` itself, its installer (where there is one) has no
//!   launcher profile to inherit from; not offered ([`offered`]).
//!
//! The installer jar is checked against the strongest checksum Forge publishes beside it (`.sha512`).

use crate::{
    error::{Error, Result},
    fabric::LoaderRef,
    layout::safe_segment,
    mojang::{resolve::maven_path, version::VersionJson},
    neoforge::{Flavor, Installer},
    net::{Endpoints, JSON_MAX, get_bytes},
};
use std::{collections::HashMap, fs, io::Read, path::Path};

/// Forge's artifact on its maven.
const FORGE: &str = "net.minecraftforge:forge";
/// The largest `install_profile.json` read out of an installer (1.20.1's is 39 kB).
const PROFILE_MAX: u64 = 1 << 20;
/// The largest jar read out of a legacy installer (1.7.10's universal jar is 3 MB).
const JAR_MAX: u64 = 64 << 20;

/// The processor jars and installertools tasks a Forge client install may run (1.13–26.x, sampled per era): anything
/// else fails closed. `CREATE_PARENTS` (1.13.x) only makes its output's folder, which the engine makes anyway.
pub(crate) static FORGE_FLAVOR: Flavor = Flavor {
    name: "Forge",
    tools: &[
        "net.minecraftforge:installertools",
        "net.minecraftforge:jarsplitter",
        "net.minecraftforge:binarypatcher",
        "net.minecraftforge:ForgeAutoRenamingTool",
        "net.md-5:SpecialSource",
    ],
    tasks: &["MCP_DATA", "MERGE_MAPPING"],
    skipped: &["CREATE_PARENTS"],
    data_sha: true,
};

/// The main classes of Forge profiles that load Minecraft from `libraries/` themselves (the patched client jar), so
/// Mojang's client jar must not be on the classpath: BootstrapLauncher (1.17–1.20.x) and Forge's own bootstrap
/// (1.20.2 on). launchwrapper (to 1.12.2) and modlauncher (1.13–1.16.5) take it there.
const OWN_CLIENT_MAINS: &[&str] = &[
    "cpw.mods.bootstraplauncher.BootstrapLauncher",
    "net.minecraftforge.bootstrap.ForgeBootstrap",
];

/// Whether Mojang's client jar goes on the classpath of a game installed with `forge` (None: not Forge) whose profile
/// starts `main_class` ([`OWN_CLIENT_MAINS`]). The launcher and the rig both ask this.
pub fn client_on_classpath(forge: Option<&str>, main_class: &str) -> bool {
    !(forge.is_some() && OWN_CLIENT_MAINS.contains(&main_class))
}

/// Forge's whole version list (its maven's `maven-metadata.xml`, one call): `<mc>-<build>[-<branch>]`, in the order
/// served. [`versions_for`] reads one Minecraft's out of it.
pub async fn forge_listing(client: &reqwest::Client, ep: &Endpoints) -> Result<Vec<String>> {
    let url = format!(
        "{}/net/minecraftforge/forge/maven-metadata.xml",
        ep.forge_maven
    );
    let body = get_bytes(client, &url, JSON_MAX).await?;
    let text = String::from_utf8_lossy(&body);
    Ok(parse_metadata(&text))
}

/// The `<version>` values of a maven-metadata.xml.
pub fn parse_metadata(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<version>") {
        let after = &rest[start + "<version>".len()..];
        let Some(end) = after.find("</version>") else {
            break;
        };
        let v = after[..end].trim();
        if !v.is_empty() {
            out.push(v.to_string());
        }
        rest = &after[end..];
    }
    out
}

/// Forge's promotions (`promotions_slim.json`'s `promos`): `<mc>-recommended` and `<mc>-latest` to a build number.
pub async fn promotions(
    client: &reqwest::Client,
    ep: &Endpoints,
) -> Result<HashMap<String, String>> {
    let url = format!(
        "{}/net/minecraftforge/forge/promotions_slim.json",
        ep.forge_files
    );
    #[derive(serde::Deserialize)]
    struct Promos {
        promos: HashMap<String, String>,
    }
    let body = get_bytes(client, &url, JSON_MAX).await?;
    let p: Promos = serde_json::from_slice(&body).map_err(|source| Error::Parse {
        what: "Forge promotions".into(),
        source,
    })?;
    Ok(p.promos)
}

/// The build number of a Forge maven version for Minecraft `minecraft`: `1.7.10-10.13.4.1614-1.7.10` →
/// `10.13.4.1614`, `1.20.1-47.4.28` → `47.4.28`. `None` for another Minecraft's.
pub fn build_of<'a>(full: &'a str, minecraft: &str) -> Option<&'a str> {
    let rest = full.strip_prefix(minecraft)?.strip_prefix('-')?;
    let build = rest.split('-').next()?;
    parse_build(build).map(|_| build)
}

/// `47.4.28` → `[47, 4, 28]`; anything but dot-separated numbers is `None`.
fn parse_build(b: &str) -> Option<Vec<u64>> {
    let n: Vec<u64> = b
        .split('.')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    (n.len() >= 2).then_some(n)
}

/// The Forge versions (maven versions, [`LoaderRef::version`]) for one Minecraft version, newest build first; a build
/// on a side branch (`-1710ls`, `-new`) only where no plain one has its number.
pub fn versions_for(listing: &[String], minecraft: &str) -> Vec<LoaderRef> {
    let mut out: Vec<(Vec<u64>, String)> = Vec::new();
    for v in listing {
        let Some(b) = build_of(v, minecraft) else {
            continue;
        };
        let key = parse_build(b).unwrap_or_default();
        match out.iter_mut().find(|(k, _)| *k == key) {
            Some(e) if rank(v, minecraft) < rank(&e.1, minecraft) => e.1 = v.clone(),
            Some(_) => {}
            None => out.push((key, v.clone())),
        }
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out.into_iter()
        .map(|(_, version)| LoaderRef {
            version,
            stable: true,
        })
        .collect()
}

/// How plain a maven version is: `<mc>-<build>` 0, `<mc>-<build>-<mc>` 1, any other branch 2.
fn rank(full: &str, minecraft: &str) -> u8 {
    let rest = full
        .strip_prefix(minecraft)
        .and_then(|r| r.strip_prefix('-'))
        .unwrap_or(full);
    match rest.split_once('-') {
        None => 0,
        Some((_, s)) if s == minecraft => 1,
        _ => 2,
    }
}

/// The maven version of `want` for Minecraft `minecraft` in Forge's listing: a maven version itself, or a build number
/// (`47.4.28`, as Forge's promotions and modpack formats name it).
pub fn find(listing: &[String], minecraft: &str, want: &str) -> Option<String> {
    if listing.iter().any(|v| v == want) && build_of(want, minecraft).is_some() {
        return Some(want.to_string());
    }
    let key = parse_build(want)?;
    versions_for(listing, minecraft)
        .into_iter()
        .find(|v| build_of(&v.version, minecraft).and_then(parse_build) == Some(key.clone()))
        .map(|v| v.version)
}

/// The Forge a new game of Minecraft `minecraft` gets: Forge's recommended build, else its latest promoted one, else
/// the newest build in the listing. `None` when Forge has nothing for the version.
pub fn pick(
    listing: &[String],
    promos: &HashMap<String, String>,
    minecraft: &str,
) -> Option<String> {
    ["recommended", "latest"]
        .iter()
        .filter_map(|k| promos.get(&format!("{minecraft}-{k}")))
        .find_map(|b| find(listing, minecraft, b))
        .or_else(|| {
            versions_for(listing, minecraft)
                .into_iter()
                .next()
                .map(|v| v.version)
        })
}

/// Whether the listing has a Forge for Minecraft `minecraft` the launcher installs ([`offered`] and a build).
pub fn available(listing: &[String], minecraft: &str) -> bool {
    offered(minecraft).is_ok() && !versions_for(listing, minecraft).is_empty()
}

/// The Forge maven version a game of Minecraft `minecraft` gets for `want`: `latest` or `recommended` ([`pick`]), a
/// build number or a maven version of Forge's listing for this Minecraft. Refused where Forge is not [`offered`].
pub async fn resolve_version(
    client: &reqwest::Client,
    ep: &Endpoints,
    minecraft: &str,
    want: &str,
) -> Result<String> {
    offered(minecraft)?;
    let listing = forge_listing(client, ep).await?;
    let found = if matches!(want, "latest" | "recommended") {
        let promos = promotions(client, ep).await?;
        pick(&listing, &promos, minecraft)
    } else {
        find(&listing, minecraft, want)
    };
    found.ok_or_else(|| {
        Error::Config(format!(
            "Forge {want} is not a Forge version for Minecraft {minecraft}"
        ))
    })
}

/// Whether the launcher offers Forge for Minecraft `minecraft`: a release from 1.6.1 on (where Forge's installer
/// carries a launcher profile). 1.5.2 and older are jar mods (Forge patched `minecraft.jar`), not offered in 1.0;
/// snapshots and pre-releases have no Forge.
pub fn offered(minecraft: &str) -> Result<()> {
    let parts: Vec<&str> = minecraft.split('.').collect();
    let numeric = parts.iter().all(|p| {
        !p.is_empty()
            && p.bytes().all(|b| b.is_ascii_digit())
            && (p.len() == 1 || !p.starts_with('0'))
    });
    let n: Vec<u32> = parts.iter().filter_map(|p| p.parse().ok()).collect();
    let ok = numeric
        && match n.as_slice() {
            [1, m, ..] => *m >= 6,
            [m, _, ..] => *m >= 26,
            _ => false,
        };
    if ok {
        Ok(())
    } else {
        Err(Error::Unsupported(format!(
            "Forge is offered for Minecraft 1.6.1 and later releases only, not {minecraft} (Forge for 1.5.2 and \
             older patches the game's jar itself)"
        )))
    }
}

/// A Forge maven version as a path segment: letters, digits, dots, `-` and `_`.
fn check_version(full: &str) -> Result<()> {
    if safe_segment(full).is_ok()
        && full
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        Ok(())
    } else {
        Err(Error::Config(format!("invalid Forge version: {full:?}")))
    }
}

/// The installer jar of a Forge maven version: where it goes under `libraries/` and its URL.
pub fn installer(ep: &Endpoints, full: &str) -> Result<(String, String)> {
    check_version(full)?;
    let rel = maven_path(&format!("{FORGE}:{full}:installer"))?;
    Ok((rel.clone(), format!("{}/{rel}", ep.forge_maven)))
}

/// The id Forge's launcher profile has for a maven version: `1.20.1-47.4.28` → `1.20.1-forge-47.4.28`.
fn profile_id(minecraft: &str, full: &str) -> String {
    let rest = full
        .strip_prefix(minecraft)
        .and_then(|r| r.strip_prefix('-'))
        .unwrap_or(full);
    format!("{minecraft}-forge-{rest}")
}

/// What a Forge installer holds, read and checked.
#[derive(Debug, Clone)]
pub struct ForgeInstaller {
    /// The launcher profile to resolve on top of Mojang's version.
    pub profile: VersionJson,
    /// Files under `libraries/` the installer carries (Forge's universal jar, its own libraries), by path: written
    /// by the install, never downloaded.
    pub embedded: HashMap<String, Vec<u8>>,
    /// The processor engine (spec 0/1 installers); `None` for a legacy one.
    pub processors: Option<Installer>,
    /// The legacy profile's game arguments (`minecraftArguments` with FML's tweaker): they replace Mojang's.
    pub legacy_args: Option<String>,
}

/// Reads a downloaded (hash-checked) Forge installer for Minecraft `minecraft` and maven version `full`: the era from
/// its install profile's keys; everything must name exactly this Forge on this Minecraft. `libraries` and
/// `forge_maven` are the hosts a legacy profile's libraries come from (Mojang's library host for those without one).
pub fn read_installer(
    jar: &Path,
    minecraft: &str,
    full: &str,
    ep: &Endpoints,
) -> Result<ForgeInstaller> {
    offered(minecraft)?;
    let bad = |m: String| Error::BadData(format!("Forge {full}: {m}"));
    let f = fs::File::open(jar).map_err(|source| Error::Io {
        path: jar.to_path_buf(),
        source,
    })?;
    let mut z = zip::ZipArchive::new(f)
        .map_err(|e| Error::BadData(format!("{}: not a zip ({e})", jar.display())))?;
    let ip: serde_json::Value = serde_json::from_slice(&read_entry(
        &mut z,
        "install_profile.json",
        PROFILE_MAX,
        jar,
    )?)
    .map_err(|source| Error::Parse {
        what: format!("Forge {full} install_profile.json"),
        source,
    })?;
    if ip.get("versionInfo").is_none() {
        drop(z);
        let id = profile_id(minecraft, full);
        let inst = crate::neoforge::read_with(jar, &FORGE_FLAVOR, minecraft, &id, &id, &[0, 1])?;
        // A late 1.12.2 installer's version.json is still in the old format: its `minecraftArguments` (FML's tweaker)
        // replace Mojang's as a legacy profile's do (1.13 on: `arguments`, none here).
        return Ok(ForgeInstaller {
            profile: inst.profile.clone(),
            embedded: inst.embedded.clone(),
            legacy_args: inst.profile.minecraft_arguments.clone(),
            processors: Some(inst),
        });
    }
    // Legacy: `install` names the Forge and its jar in the installer, `versionInfo` is the launcher profile.
    let install = ip
        .get("install")
        .ok_or_else(|| bad("a legacy profile without install".into()))?;
    let s = |k: &str| install.get(k).and_then(|v| v.as_str()).unwrap_or_default();
    if s("minecraft") != minecraft {
        return Err(bad(format!(
            "the installer is for Minecraft {}, not {minecraft}",
            s("minecraft")
        )));
    }
    let build = build_of(full, minecraft).ok_or_else(|| bad("not a Forge version".into()))?;
    let path = s("path");
    let own = [
        format!("{FORGE}:{full}"),
        format!("net.minecraftforge:minecraftforge:{build}"),
    ];
    if !own.iter().any(|o| o == path) {
        return Err(bad(format!("the installer is {path}, not Forge {full}")));
    }
    if install.get("stripMeta").is_some() {
        return Err(bad(
            "a jar-mod installer (stripMeta): not offered".to_string()
        ));
    }
    let universal = read_entry(&mut z, s("filePath"), JAR_MAX, jar)?;
    let mut vi = ip
        .get("versionInfo")
        .cloned()
        .ok_or_else(|| bad("no versionInfo".into()))?;
    let rel = maven_path(path)?;
    crate::layout::safe_join(Path::new("libraries"), &rel)?;
    let id = profile_id(minecraft, full);
    let forge_host = crate::net::host_key(&ep.forge_maven);
    let obj = vi
        .as_object_mut()
        .ok_or_else(|| bad("versionInfo is not an object".into()))?;
    if let Some(inh) = obj.get("inheritsFrom").and_then(|v| v.as_str())
        && inh != minecraft
    {
        return Err(bad(format!("the profile inherits from {inh}")));
    }
    obj.insert("id".into(), id.into());
    obj.insert("inheritsFrom".into(), minecraft.into());
    let legacy_args = obj
        .get("minecraftArguments")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let mut libs = Vec::new();
    for lib in obj
        .get("libraries")
        .and_then(|l| l.as_array())
        .cloned()
        .unwrap_or_default()
    {
        let mut lib = lib;
        let Some(l) = lib.as_object_mut() else {
            return Err(bad("a library is not an object".into()));
        };
        // Natives and the old macOS-only LWJGL: Mojang's own entries of the version serve them.
        if l.contains_key("natives") {
            continue;
        }
        let name = l
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        if name == path {
            // Forge's own jar, carried by the installer (the maven has no such file): its hash is the bytes'.
            use sha1::{Digest, Sha1};
            l.remove("url");
            l.insert(
                "downloads".into(),
                serde_json::json!({"artifact": {
                    "path": rel,
                    "url": "",
                    "sha1": hex::encode(Sha1::digest(&universal)),
                    "size": universal.len(),
                }}),
            );
        } else {
            let url = l.get("url").and_then(|v| v.as_str()).unwrap_or_default();
            let base = if url.is_empty() {
                ep.libraries.clone()
            } else if crate::net::host_key(url).is_some() && crate::net::host_key(url) == forge_host
            {
                ep.forge_maven.clone()
            } else if url.contains("minecraftforge.net") {
                // `files.minecraftforge.net/maven/` in older profiles: the same repository.
                ep.forge_maven.clone()
            } else {
                url.to_string()
            };
            l.insert("url".into(), base.into());
            if let Some(sha) = l
                .get("checksums")
                .and_then(|c| c.as_array())
                .and_then(|c| c.first())
                .and_then(|c| c.as_str())
                .map(str::to_string)
            {
                l.insert("sha1".into(), sha.into());
            }
        }
        libs.push(lib);
    }
    obj.insert("libraries".into(), libs.into());
    obj.remove("arguments");
    let profile: VersionJson = serde_json::from_value(vi).map_err(|source| Error::Parse {
        what: format!("Forge {full} versionInfo"),
        source,
    })?;
    let mut embedded = HashMap::new();
    embedded.insert(rel, universal);
    Ok(ForgeInstaller {
        profile,
        embedded,
        processors: None,
        legacy_args,
    })
}

/// A legacy profile on Mojang's version `base`: a library Mojang's JSON already lists by the same name stays Mojang's
/// (its download with sha1), Forge's own and newer ones replace or join them.
pub fn adapt_legacy(child: &mut VersionJson, base: &VersionJson) {
    child
        .libraries
        .retain(|l| !base.libraries.iter().any(|b| b.name == l.name));
}

pub(crate) fn read_entry(
    z: &mut zip::ZipArchive<fs::File>,
    name: &str,
    max: u64,
    jar: &Path,
) -> Result<Vec<u8>> {
    let bad = |m: String| Error::BadData(format!("{}: {m}", jar.display()));
    let f = z
        .by_name(name)
        .map_err(|e| bad(format!("no {name} ({e})")))?;
    if f.size() > max {
        return Err(bad(format!("{name} is {} bytes", f.size())));
    }
    let mut out = Vec::with_capacity(f.size() as usize);
    f.take(max + 1)
        .read_to_end(&mut out)
        .map_err(|e| bad(format!("{name}: {e}")))?;
    if out.len() as u64 > max {
        return Err(bad(format!("{name} is over {max} bytes")));
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
