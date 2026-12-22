//! NeoForge (release 1.0): the loader with our pad jar on the released
//! modules 26.3 and 26.4, and without it on every other release NeoForge supports (1.20.2 on),
//! from NeoForge's own maven (`maven.neoforged.net`) only.
//!
//! What a NeoForge install is: the installer jar (hash-checked against the `.sha1` published beside it) carries
//! `install_profile.json` (libraries, `data` and `processors`), `version.json` (a launcher profile that inherits from the
//! Mojang version, as Fabric's does) and `data/client.lzma` (binary patches). Every library of both lists is a normal
//! hash-checked download. The one client processor (`PROCESS_MINECRAFT_JAR` of NeoForge's installertools) patches
//! Mojang's client jar into `net.neoforged:minecraft-client-patched`; FML finds it and NeoForge's universal jar under
//! `-DlibraryDirectory` itself, so neither is on the classpath ([`crate::mojang::resolve::ResolvedVersion::loader_files`]).
//!
//! The launcher runs the processor itself (with the game's own Java runtime), not the installer: the installer
//! would fetch libraries on its own, through NeoForge's mirror list, outside the launcher's host list and hash checks.
//! Everything that is not understood fails closed: a spec other than 1, an unknown `{TOKEN}`, a server-only
//! processor's tokens on the client, a profile for another Minecraft version.

use crate::{
    error::{Error, Result},
    fabric::LoaderRef,
    layout::{safe_join, safe_segment},
    mojang::{
        resolve::{LibraryFile, library_file, maven_path},
        version::{Library, VersionJson},
    },
    net::{Endpoints, JSON_MAX, get_bytes},
};
use serde::Deserialize;
use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

/// The main class of NeoForge 1.20.2–1.21.x profiles (26.x starts through `net.neoforged.fml.startup.Client`).
pub const BOOTSTRAP_MAIN: &str = "cpw.mods.bootstraplauncher.BootstrapLauncher";
/// NeoForge's maven repository under [`Endpoints::neoforge_maven`].
pub const REPO: &str = "releases";
/// The artifact of NeoForge itself.
const NEOFORGE: &str = "net.neoforged:neoforge";
/// The largest `install_profile.json` / `version.json` read out of an installer.
const PROFILE_MAX: u64 = 1 << 20;
/// The largest data file (`data/client.lzma`: 3.2 MB for 26.4) read out of an installer.
const DATA_MAX: u64 = 64 << 20;

/// NeoForge's whole version list (`maven.neoforged.net`'s listing of `net.neoforged:neoforge`, one call): every
/// Minecraft version's builds, in the order served. [`versions_for`] reads one Minecraft's out of it, [`available`]
/// whether a Minecraft has any NeoForge a new game may get.
pub async fn neoforge_listing(client: &reqwest::Client, ep: &Endpoints) -> Result<Vec<String>> {
    let url = format!(
        "{}/api/maven/versions/{REPO}/net/neoforged/neoforge",
        ep.neoforge_maven
    );
    #[derive(Deserialize)]
    struct Listing {
        versions: Vec<String>,
    }
    let body = get_bytes(client, &url, JSON_MAX).await?;
    let l: Listing = serde_json::from_slice(&body).map_err(|source| Error::Parse {
        what: "NeoForge versions".into(),
        source,
    })?;
    Ok(l.versions)
}

/// The NeoForge versions for one Minecraft version, newest first; `stable` is false for a `-beta` (or `-alpha`) one.
///
/// NeoForge numbers its builds by the Minecraft version ([`version_prefix`]): 1.21.1 is `21.1.N`, 1.21 `21.0.N`,
/// 26.4 `26.4.0.N`, 26.4.1 `26.4.1.N`. NeoForge exists from Minecraft 1.20.2 on (1.20.1's is the older
/// `net.neoforged:forge` artifact, not offered).
pub async fn neoforge_versions(
    client: &reqwest::Client,
    ep: &Endpoints,
    minecraft: &str,
) -> Result<Vec<LoaderRef>> {
    version_prefix(minecraft)?;
    let listing = neoforge_listing(client, ep).await?;
    versions_for(&listing, minecraft)
}

/// [`neoforge_versions`] out of a listing already read ([`neoforge_listing`]).
pub fn versions_for(listing: &[String], minecraft: &str) -> Result<Vec<LoaderRef>> {
    let prefix = version_prefix(minecraft)?;
    let parts = if minecraft.starts_with("1.") { 3 } else { 4 };
    let mut out: Vec<(Vec<u64>, LoaderRef)> = (listing.iter())
        .filter(|v| v.starts_with(&prefix))
        .filter_map(|v| {
            let key = parse_version(v).filter(|k| k.len() == parts)?;
            Some((
                key,
                LoaderRef {
                    stable: !v.contains('-'),
                    version: v.clone(),
                },
            ))
        })
        .collect();
    out.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(out.into_iter().map(|(_, r)| r).collect())
}

/// Whether NeoForge's listing has a NeoForge a new game of Minecraft `minecraft` gets ([`pick`]): a version NeoForge
/// is [`offered`] for, with a stable or beta build (never only alphas, as 26.1's snapshot builds).
pub fn available(listing: &[String], minecraft: &str) -> bool {
    versions_for(listing, minecraft).is_ok_and(|l| pick(&l).is_some())
}

/// The NeoForge a new game gets: the newest stable one, else (a Minecraft version NeoForge has only betas for, as
/// 26.4 or 1.21.9) the newest beta, shown as beta ([`is_beta`]). Never an alpha (26.1's snapshot
/// builds). `None` when NeoForge has nothing for the version.
pub fn pick(versions: &[LoaderRef]) -> Option<&LoaderRef> {
    (versions.iter())
        .find(|v| v.stable)
        .or_else(|| versions.iter().find(|v| is_beta(&v.version)))
}

/// Whether a NeoForge version is a beta (`26.4.0.21-beta`, `21.9.16-beta`): the UI says „beta” beside it.
/// Whether Mojang's client jar goes on the classpath of a game installed with `neoforge` (None: not NeoForge) whose
/// profile starts `main_class`: not for BootstrapLauncher (NeoForge 1.20.2–1.21.x), which loads Minecraft from the
/// patched jar in `libraries/` and would make Mojang's jar a second `minecraft` module (its `-DignoreList` names the
/// official launcher's file name, not the store's). The launcher and the rig both ask this.
pub fn client_on_classpath(neoforge: Option<&str>, main_class: &str) -> bool {
    !(neoforge.is_some() && main_class == BOOTSTRAP_MAIN)
}

pub fn is_beta(neo: &str) -> bool {
    neo.ends_with("-beta")
}

/// The NeoForge our pad jar for Minecraft `minecraft` is built against (its lock's `loader`): the version this launcher
/// release pins for that Minecraft (NeoForge 26.4 is beta only, so it is pinned per launcher release
/// and shown as beta). `None` where no NeoForge pad jar is embedded.
pub fn pinned(minecraft: &str) -> Option<&'static str> {
    crate::pad::neoforge_jar_for(minecraft).map(|j| j.loader())
}

/// The NeoForge version a new game of Minecraft `minecraft` gets for `want`: `latest` is the [`pinned`] one where this
/// release embeds a NeoForge pad jar (it must be in NeoForge's list), else [`pick`] of NeoForge's list; anything else
/// must be one of that list's versions for this Minecraft. Refused where NeoForge is not [`offered`].
pub async fn resolve_version(
    client: &reqwest::Client,
    ep: &Endpoints,
    minecraft: &str,
    want: &str,
) -> Result<String> {
    offered(minecraft)?;
    let list = neoforge_versions(client, ep, minecraft).await?;
    let found = if want == "latest" {
        match pinned(minecraft) {
            Some(pin) => Some(list.iter().find(|v| v.version == pin).ok_or_else(|| {
                Error::Config(format!(
                    "NeoForge {pin}, the version this launcher's mod for Minecraft {minecraft} is built for, is not \
                     in NeoForge's list"
                ))
            })?),
            None => pick(&list),
        }
    } else {
        list.iter().find(|v| v.version == want)
    };
    found.map(|v| v.version.clone()).ok_or_else(|| {
        Error::Config(format!(
            "NeoForge {want} is not a NeoForge version for Minecraft {minecraft}"
        ))
    })
}

/// Whether the launcher offers NeoForge for Minecraft `minecraft`: a release NeoForge numbers its builds by
/// ([`version_prefix`]: 1.20.2 and later). NeoForge on every version NeoForge itself supports;
/// our pad jar only where a released module embeds one (`crate::pad::neoforge_jar_for`). Whether NeoForge has a build
/// for it is NeoForge's listing's ([`available`]).
pub fn offered(minecraft: &str) -> Result<()> {
    version_prefix(minecraft).map(|_| ())
}

/// The prefix of NeoForge's versions for a Minecraft release: `1.20.2` → `20.2.`, `1.21` → `21.0.`, `1.21.1` →
/// `21.1.`, `26.4` → `26.4.0.`, `26.4.1` → `26.4.1.`. Anything else (a snapshot, a pre-release, 1.20.1 and older)
/// is not a NeoForge version scheme we read.
fn version_prefix(minecraft: &str) -> Result<String> {
    let parts: Vec<&str> = minecraft.split('.').collect();
    let numeric = parts.iter().all(|p| {
        !p.is_empty()
            && p.bytes().all(|b| b.is_ascii_digit())
            && (p.len() == 1 || !p.starts_with('0'))
    });
    let n: Vec<u32> = parts.iter().filter_map(|p| p.parse().ok()).collect();
    let prefix = match (numeric, n.as_slice()) {
        (true, [1, 20, p]) if *p >= 2 => Some(format!("20.{p}.")),
        (true, [1, m]) if *m >= 21 => Some(format!("{m}.0.")),
        (true, [1, m, p]) if *m >= 21 => Some(format!("{m}.{p}.")),
        (true, [m, _]) if *m >= 26 => Some(format!("{minecraft}.0.")),
        (true, [m, _, _]) if *m >= 26 => Some(format!("{minecraft}.")),
        _ => None,
    };
    prefix.ok_or_else(|| {
        Error::Unsupported(format!(
            "NeoForge is offered for Minecraft 1.20.2 and later releases only, not {minecraft}"
        ))
    })
}

/// `26.4.0.21-beta` → `[26, 4, 0, 21]`, `21.1.268` → `[21, 1, 268]`; a version that does not read is left out.
fn parse_version(v: &str) -> Option<Vec<u64>> {
    let main = v.split_once('-').map_or(v, |(m, _)| m);
    let n: Vec<u64> = main
        .split('.')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    (n.len() == 3 || n.len() == 4).then_some(n)
}

/// A NeoForge version as a path segment: digits, dots and one `-beta`-like suffix.
fn check_version(neo: &str) -> Result<()> {
    if safe_segment(neo).is_ok()
        && parse_version(neo).is_some()
        && neo
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
    {
        Ok(())
    } else {
        Err(Error::Config(format!("invalid NeoForge version: {neo:?}")))
    }
}

/// The installer jar of a NeoForge version: where it goes under `libraries/` and its URL (its hash is the published
/// one, `instance::published_hash`).
pub fn installer(ep: &Endpoints, neo: &str) -> Result<(String, String)> {
    check_version(neo)?;
    let rel = maven_path(&format!("{NEOFORGE}:{neo}:installer"))?;
    let url = format!("{}/{REPO}/{rel}", ep.neoforge_maven);
    Ok((rel, url))
}

#[derive(Debug, Clone, Deserialize)]
struct SideData {
    client: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Processor {
    #[serde(default)]
    sides: Option<Vec<String>>,
    jar: String,
    #[serde(default)]
    classpath: Vec<String>,
    args: Vec<String>,
    #[serde(default)]
    outputs: HashMap<String, String>,
}

impl Processor {
    fn on_client(&self) -> bool {
        self.sides
            .as_ref()
            .is_none_or(|s| s.iter().any(|s| s == "client"))
    }

    /// The value after `flag` in the processor's arguments.
    fn arg(&self, flag: &str) -> Option<&str> {
        let at = self.args.iter().position(|a| a == flag)?;
        self.args.get(at + 1).map(String::as_str)
    }

    /// `group:artifact` of the processor's jar.
    fn tool(&self) -> String {
        self.jar.split(':').take(2).collect::<Vec<_>>().join(":")
    }
}

/// The processor jars a client install may run (NeoForge's installertools, jarsplitter, binarypatcher and
/// AutoRenamingTool: 1.20.2–1.21.10 run all four, 1.21.11 and 26.x installertools alone). Any other fails closed.
const TOOLS: &[&str] = &[
    "net.neoforged.installertools:installertools",
    "net.neoforged.installertools:jarsplitter",
    "net.neoforged.installertools:binarypatcher",
    "net.neoforged:AutoRenamingTool",
];
/// The installertools tasks run as they are; [`MOJMAPS_TASK`] is the launcher's own ([`Installer::mojmaps`]).
const TASKS: &[&str] = &["MCP_DATA", "MERGE_MAPPING", "PROCESS_MINECRAFT_JAR"];

/// What differs between the loaders whose installers this engine runs (NeoForge, and Forge, which NeoForge forked
/// from: `crate::forge`): its name in messages, the processor jars and installertools tasks it may run, the tasks
/// left out (never run), and whether an output whose data key has a `<KEY>_SHA` beside it is checked against it even
/// where the processor does not declare that output (Forge 1.17–1.20.x's binarypatcher).
#[derive(Debug)]
pub(crate) struct Flavor {
    pub name: &'static str,
    pub tools: &'static [&'static str],
    /// The first of `tools` is the installertools jar: a step of it without `--task` fails closed.
    pub tasks: &'static [&'static str],
    pub skipped: &'static [&'static str],
    pub data_sha: bool,
}

/// NeoForge's engine as it always was.
pub(crate) static NEOFORGE_FLAVOR: Flavor = Flavor {
    name: "NeoForge",
    tools: TOOLS,
    tasks: TASKS,
    skipped: &[],
    data_sha: false,
};
/// installertools' task that downloads Mojang's client mappings by itself (1.20.2–1.21.11): never run. The launcher
/// downloads `client_mappings` of Mojang's version JSON against its sha1 to the task's output instead.
const MOJMAPS_TASK: &str = "DOWNLOAD_MOJMAPS";

#[derive(Debug, Clone, Deserialize)]
struct InstallProfile {
    spec: u32,
    version: String,
    minecraft: String,
    json: String,
    #[serde(default)]
    data: HashMap<String, SideData>,
    #[serde(default)]
    processors: Vec<Processor>,
    #[serde(default)]
    libraries: Vec<Library>,
}

/// What an installer holds, read and checked: the launcher profile to resolve on top of the Mojang version, the
/// libraries the processors and FML need beside the profile's, and the processors to run.
#[derive(Debug, Clone)]
pub struct Installer {
    pub(crate) flavor: &'static Flavor,
    /// The launcher profile (`version.json`): inherits from the Minecraft version.
    pub profile: VersionJson,
    /// The install profile's libraries (installertools, the universal jar, …): downloaded and hash-checked as any
    /// library; those not in [`Installer::profile`] are not on the classpath.
    pub libraries: Vec<LibraryFile>,
    data: HashMap<String, String>,
    processors: Vec<Processor>,
    /// The installer's data files the processors read (`/data/client.lzma`), by their name in the installer.
    blobs: HashMap<String, Vec<u8>>,
    /// Libraries the installer carries itself (`maven/<path>`, an empty URL in the profile: Forge's universal jar),
    /// by their path under `libraries/`, each checked against the profile's sha1 where it gives one. Written into
    /// `libraries/` by the install, never downloaded.
    pub embedded: HashMap<String, Vec<u8>>,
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

/// Reads a downloaded (hash-checked) installer jar for Minecraft `minecraft` and NeoForge `neo`: the profile must be
/// NeoForge `neo` for exactly that Minecraft version, built on it, with a spec this launcher knows.
pub fn read_installer(jar: &Path, minecraft: &str, neo: &str) -> Result<Installer> {
    read_with(
        jar,
        &NEOFORGE_FLAVOR,
        minecraft,
        &format!("neoforge-{neo}"),
        &format!("neoforge-{neo}"),
        &[1],
    )
}

/// [`read_installer`] for any [`Flavor`]: the install profile's `version` must be `want`, its launcher profile's id
/// `profile_id`, inheriting from `minecraft`, its spec one of `specs`.
pub(crate) fn read_with(
    jar: &Path,
    flavor: &'static Flavor,
    minecraft: &str,
    want: &str,
    profile_id: &str,
    specs: &[u32],
) -> Result<Installer> {
    let name = flavor.name;
    let f = fs::File::open(jar).map_err(|source| Error::Io {
        path: jar.to_path_buf(),
        source,
    })?;
    let mut z = zip::ZipArchive::new(f)
        .map_err(|e| Error::BadData(format!("{}: not a zip ({e})", jar.display())))?;
    let parse = |what: &str, e| Error::Parse {
        what: format!("{name} {want} {what}"),
        source: e,
    };
    let ip: InstallProfile = serde_json::from_slice(&read_entry(
        &mut z,
        "install_profile.json",
        PROFILE_MAX,
        jar,
    )?)
    .map_err(|e| parse("install_profile.json", e))?;
    let bad = |m: String| Error::BadData(format!("{name} {want}: {m}"));
    if !specs.contains(&ip.spec) {
        return Err(bad(format!(
            "install profile spec {} is not one of {specs:?}",
            ip.spec
        )));
    }
    if ip.minecraft != minecraft || ip.version != want {
        return Err(bad(format!(
            "the installer is {} for Minecraft {}, not {want} for {minecraft}",
            ip.version, ip.minecraft
        )));
    }
    let json = ip
        .json
        .strip_prefix('/')
        .ok_or_else(|| bad(format!("profile path {:?}", ip.json)))?;
    let profile: VersionJson = serde_json::from_slice(&read_entry(&mut z, json, PROFILE_MAX, jar)?)
        .map_err(|e| parse("version.json", e))?;
    if profile.id != profile_id || profile.inherits_from.as_deref() != Some(minecraft) {
        return Err(bad(format!(
            "the profile is {} on {:?}, not {profile_id} on {minecraft}",
            profile.id, profile.inherits_from
        )));
    }
    let mut libraries = Vec::new();
    let mut embedded = HashMap::new();
    // A library with an empty URL is one the installer carries (`maven/<path>`); a launcher-profile library with an
    // empty URL that the installer does not carry is a processor's output (checked by the install).
    for lib in ip.libraries.iter().chain(profile.libraries.iter()) {
        let Some(file) = library_file(lib)? else {
            continue;
        };
        safe_join(Path::new("libraries"), &file.rel_path)?;
        if file.url.is_empty() && !embedded.contains_key(&file.rel_path) {
            let entry = format!("maven/{}", file.rel_path);
            if z.by_name(&entry).is_ok() {
                let bytes = read_entry(&mut z, &entry, DATA_MAX, jar)?;
                if let Some(h) = &file.hash
                    && !crate::download::hash_matches(&bytes, h)
                {
                    return Err(bad(format!(
                        "{entry} in the installer is not the hash its profile gives"
                    )));
                }
                embedded.insert(file.rel_path.clone(), bytes);
            }
        }
    }
    for lib in &ip.libraries {
        let file = library_file(lib)?
            .ok_or_else(|| bad(format!("library {} has nothing to download", lib.name)))?;
        if file.url.is_empty() && !embedded.contains_key(&file.rel_path) {
            return Err(bad(format!(
                "library {} has no URL and is not in the installer",
                lib.name
            )));
        }
        libraries.push(file);
    }
    let data: HashMap<String, String> = ip.data.into_iter().map(|(k, v)| (k, v.client)).collect();
    let processors: Vec<Processor> = ip
        .processors
        .into_iter()
        .filter(|p| p.on_client())
        .collect();
    // The installer's own files a processor reads: every `/path` data value (only the client's are kept).
    let mut blobs = HashMap::new();
    for v in data.values() {
        if let Some(name) = v.strip_prefix('/') {
            blobs.insert(v.clone(), read_entry(&mut z, name, DATA_MAX, jar)?);
        }
    }
    Ok(Installer {
        flavor,
        profile,
        libraries,
        data,
        processors,
        blobs,
        embedded,
    })
}

/// Where a processor runs: the store's `libraries/`, the Mojang client jar, the installer jar, and a staging folder
/// of its own (the processors' `{ROOT}`: anything a client processor extracts there is not used; the installer's data
/// files are written there).
pub struct Paths<'a> {
    pub libraries: &'a Path,
    pub minecraft_jar: &'a Path,
    pub installer: &'a Path,
    pub staging: &'a Path,
    pub minecraft: &'a str,
}

/// One processor ready to run: `java -cp <classpath> <main> <args>` (the main class is read from the jar's manifest).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub classpath: Vec<PathBuf>,
    pub jar: PathBuf,
    pub args: Vec<String>,
    /// Files the step must leave, with the sha1 the profile gives (none in 26.x's profiles: their hash is taken
    /// after the run).
    pub outputs: Vec<(PathBuf, Option<String>)>,
}

/// The output files of every processor (`[maven]` data values no library provides) and the final place each moves
/// to under `libraries/` once all processors ran; the processors write them in the staging folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The flavor's name (`Forge`, `NeoForge`), for the lines [`execute`] prints.
    pub flavor: &'static str,
    pub steps: Vec<Step>,
    /// (staged file, its path under `libraries/`).
    pub produced: Vec<(PathBuf, String)>,
}

impl Installer {
    /// The files under `libraries/` the processors may make: every `[maven]` data value of the client that is no
    /// library of the install profile (what an install may leave without a URL until the processors ran; the install
    /// checks afterwards that each such library was made).
    pub fn outputs(&self) -> Vec<String> {
        let libs: Vec<&str> = self.libraries.iter().map(|l| l.rel_path.as_str()).collect();
        let mut out: Vec<String> = (self.data.values())
            .filter_map(|v| v.strip_prefix('[').and_then(|v| v.strip_suffix(']')))
            .filter_map(|c| maven_path(c).ok())
            .filter(|r| !libs.contains(&r.as_str()))
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Where Mojang's client mappings go under `libraries/` (the `{MOJMAPS}` output of installertools'
    /// `DOWNLOAD_MOJMAPS`, which is never run: the launcher downloads them, hash-checked, from Mojang's version JSON),
    /// or `None` for a NeoForge that does not ask for them (26.x). Fails closed on such a step for another Minecraft
    /// or side, or whose output is not an artifact.
    pub fn mojmaps(&self, minecraft: &str) -> Result<Option<String>> {
        let bad = |m: String| {
            Error::BadData(format!(
                "{} processor {MOJMAPS_TASK}: {m}",
                self.flavor.name
            ))
        };
        let mut found = None;
        for pr in self
            .processors
            .iter()
            .filter(|p| p.arg("--task") == Some(MOJMAPS_TASK))
        {
            if pr.arg("--version") != Some(minecraft) {
                return Err(bad(format!(
                    "{:?} is not for Minecraft {minecraft}",
                    pr.args
                )));
            }
            if !matches!(pr.arg("--side"), Some("{SIDE}" | "client")) {
                return Err(bad(format!("{:?} is not the client's", pr.args)));
            }
            let out = pr.arg("--output").unwrap_or_default();
            let coord = (out.strip_prefix('{').and_then(|o| o.strip_suffix('}')))
                .and_then(|k| self.data.get(k))
                .and_then(|v| v.strip_prefix('[').and_then(|v| v.strip_suffix(']')))
                .ok_or_else(|| bad(format!("output {out:?} is not an artifact")))?;
            let rel = maven_path(coord)?;
            safe_join(Path::new("libraries"), &rel)?;
            if found.as_ref().is_some_and(|f| *f != rel) {
                return Err(bad("two different outputs".into()));
            }
            found = Some(rel);
        }
        Ok(found)
    }

    /// The processors as commands, every token expanded; the installer's data files written into the staging folder.
    /// The `DOWNLOAD_MOJMAPS` step is left out: its output ([`Installer::mojmaps`]) is a library the install
    /// downloaded. A processor jar or installertools task this launcher does not know fails closed.
    pub fn plan(&self, p: &Paths) -> Result<Plan> {
        let flavor = self.flavor;
        let bad = |m: String| Error::BadData(format!("{} processor: {m}", flavor.name));
        let mojmaps = self.mojmaps(p.minecraft)?;
        let mut known: Vec<&str> = self.libraries.iter().map(|l| l.rel_path.as_str()).collect();
        known.extend(mojmaps.as_deref());
        let mut produced: Vec<(PathBuf, String)> = Vec::new();
        let artifact = |coord: &str, produced: &mut Vec<(PathBuf, String)>| -> Result<PathBuf> {
            let rel = maven_path(coord)?;
            if known.contains(&rel.as_str()) {
                return safe_join(p.libraries, &rel);
            }
            // Not a library: an output, written in the staging folder and moved into place after the run.
            let staged = safe_join(&p.staging.join("out"), &rel)?;
            if !produced.iter().any(|(_, r)| *r == rel) {
                produced.push((staged.clone(), rel));
            }
            Ok(staged)
        };
        // A data value: `[maven]` an artifact, `'literal'`, `/path` a file of the installer (written to staging).
        let value = |v: &str, produced: &mut Vec<(PathBuf, String)>| -> Result<String> {
            if let Some(c) = v.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
                return path_text(&artifact(c, produced)?);
            }
            if let Some(l) = v.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
                return Ok(l.to_string());
            }
            if let Some(blob) = self.blobs.get(v) {
                let name = v.trim_start_matches('/');
                let dest = safe_join(&p.staging.join("data"), name)?;
                if let Some(d) = dest.parent() {
                    fs::create_dir_all(d).map_err(|source| Error::Io {
                        path: d.to_path_buf(),
                        source,
                    })?;
                }
                fs::write(&dest, blob).map_err(|source| Error::Io {
                    path: dest.clone(),
                    source,
                })?;
                return path_text(&dest);
            }
            Err(bad(format!(
                "data value {v:?} is not a file, artifact or literal"
            )))
        };
        let mut steps = Vec::new();
        for pr in &self.processors {
            if !flavor.tools.contains(&pr.tool().as_str()) {
                return Err(bad(format!(
                    "{} is not a {} processor this launcher runs",
                    pr.jar, flavor.name
                )));
            }
            match pr.arg("--task") {
                Some(MOJMAPS_TASK) => continue,
                Some(t) if flavor.skipped.contains(&t) => continue,
                Some(t) if !flavor.tasks.contains(&t) => {
                    return Err(bad(format!(
                        "{} task {t} is not one this launcher runs",
                        pr.jar
                    )));
                }
                None if pr.tool() == flavor.tools[0] => {
                    return Err(bad(format!("{} without a task", pr.jar)));
                }
                _ => {}
            }
            // A produced file is the output of the first step that names it, an input of every later one.
            let first_new = produced.len();
            let lib = |c: &str| -> Result<PathBuf> {
                let rel = maven_path(c)?;
                if !known.contains(&rel.as_str()) {
                    return Err(bad(format!("{c} is not a library of the install profile")));
                }
                safe_join(p.libraries, &rel)
            };
            let jar = lib(&pr.jar)?;
            let mut classpath = vec![jar.clone()];
            for c in &pr.classpath {
                let path = lib(c)?;
                if !classpath.contains(&path) {
                    classpath.push(path);
                }
            }
            let expand = |a: &str, produced: &mut Vec<(PathBuf, String)>| -> Result<String> {
                if let Some(c) = a.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
                    return path_text(&artifact(c, produced)?);
                }
                let mut out = String::new();
                let mut rest = a;
                while let Some(start) = rest.find('{') {
                    out.push_str(&rest[..start]);
                    let after = &rest[start + 1..];
                    let end = after
                        .find('}')
                        .ok_or_else(|| bad(format!("argument {a:?}")))?;
                    let name = &after[..end];
                    let v = match name {
                        "SIDE" => "client".to_string(),
                        "MINECRAFT_JAR" => path_text(p.minecraft_jar)?,
                        "MINECRAFT_VERSION" => p.minecraft.to_string(),
                        "ROOT" => path_text(p.staging)?,
                        "INSTALLER" => path_text(p.installer)?,
                        "LIBRARY_DIR" => path_text(p.libraries)?,
                        _ => match self.data.get(name) {
                            Some(d) => value(&d.clone(), produced)?,
                            None => return Err(bad(format!("unknown token {{{name}}} in {a:?}"))),
                        },
                    };
                    out.push_str(&v);
                    rest = &after[end + 1..];
                }
                out.push_str(rest);
                Ok(out)
            };
            let args = pr
                .args
                .iter()
                .map(|a| expand(a, &mut produced))
                .collect::<Result<Vec<_>>>()?;
            let mut outputs = Vec::new();
            for (k, v) in &pr.outputs {
                let file = PathBuf::from(expand(k, &mut produced)?);
                let sha = expand(v, &mut produced)?;
                outputs.push((file, Some(sha.to_ascii_lowercase())));
            }
            for (staged, _) in &produced[first_new..] {
                if !outputs.iter().any(|(f, _)| f == staged)
                    && args.iter().any(|a| Path::new(a) == staged)
                {
                    outputs.push((staged.clone(), None));
                }
            }
            // Forge: an output the processor does not declare is still checked against the `<KEY>_SHA` the profile
            // gives for its data key (1.17–1.20.x's binarypatcher declares no `PATCHED` output, but has its sha).
            if flavor.data_sha {
                for (file, sha) in outputs.iter_mut().filter(|(_, s)| s.is_none()) {
                    for (k, v) in &self.data {
                        let Some(c) = v.strip_prefix('[').and_then(|v| v.strip_suffix(']')) else {
                            continue;
                        };
                        let Some(want) = self.data.get(&format!("{k}_SHA")) else {
                            continue;
                        };
                        let at = maven_path(c)?;
                        if produced.iter().any(|(st, r)| st == file && *r == at) {
                            *sha = Some(want.trim_matches('\'').to_ascii_lowercase());
                        }
                    }
                }
            }
            steps.push(Step {
                classpath,
                jar,
                args,
                outputs,
            });
        }
        Ok(Plan {
            flavor: flavor.name,
            steps,
            produced,
        })
    }
}

fn path_text(p: &Path) -> Result<String> {
    p.to_str()
        .map(str::to_string)
        .ok_or_else(|| Error::Config(format!("{}: not a UTF-8 path", p.display())))
}

/// The `Main-Class` of a jar's manifest.
pub fn main_class(jar: &Path) -> Result<String> {
    let f = fs::File::open(jar).map_err(|source| Error::Io {
        path: jar.to_path_buf(),
        source,
    })?;
    let mut z = zip::ZipArchive::new(f)
        .map_err(|e| Error::BadData(format!("{}: not a zip ({e})", jar.display())))?;
    let m = read_entry(&mut z, "META-INF/MANIFEST.MF", PROFILE_MAX, jar)?;
    String::from_utf8_lossy(&m)
        .lines()
        .find_map(|l| l.strip_prefix("Main-Class:").map(|c| c.trim().to_string()))
        .filter(|c| !c.is_empty())
        .ok_or_else(|| Error::BadData(format!("{}: no Main-Class", jar.display())))
}

/// Runs a [`Plan`] with `run` (a step and its main class → the step's exit, `Err` with its output's tail), checks
/// every output (there, and its sha1 where the profile gives one), and moves the produced files into `libraries/`.
/// Returns them as library files with the sha1 and size they have now (what `instance::verify` checks later).
///
/// Forge's profile hashes are of jars its processors wrote with classic zlib; the Java runtime deflates with the
/// system's libz, and on zlib-ng systems (Fedora 40 on, Bazzite, Nobara) the same entries deflate to other bytes (the
/// same names, CRC-32s and sizes). So an output whose sha1 is not the profile's is first rebuilt with the classic zlib
/// compiled into this program ([`restore`], [`crate::rezip`]): on such a system that gives the profile's bytes
/// exactly, and the strict sha1 check then holds as everywhere else. Where it still does not, the output is accepted
/// in one case only: a jar that differs in compression alone ([`recheck_content`]), a last resort for a deflater or
/// level the rebuild does not reproduce. The output is made here by a hash-checked tool from hash-checked inputs, so
/// its sha1 checks that the step ran as Forge's did; downloaded files are never treated so.
pub fn execute(
    plan: &Plan,
    libraries: &Path,
    run: impl Fn(&Step, &str) -> Result<()>,
) -> Result<Made> {
    let mut recompressed = Vec::new();
    for step in &plan.steps {
        let main = main_class(&step.jar)?;
        run_step(step, &main, &run)?;
        let off = restore(plan.flavor, step, &main)?;
        if !off.is_empty() {
            recheck_content(plan.flavor, step, &main, &off, &run)?;
            for &i in &off {
                let (f, sha) = &step.outputs[i];
                if let (Some((_, rel)), Some(sha)) =
                    (plan.produced.iter().find(|(st, _)| st == f), sha)
                {
                    recompressed.push((rel.clone(), sha.clone()));
                }
            }
        }
    }
    let mut out = Vec::new();
    for (staged, rel) in &plan.produced {
        let bytes = fs::read(staged).map_err(|source| Error::Io {
            path: staged.clone(),
            source,
        })?;
        let dest = safe_join(libraries, rel)?;
        if let Some(d) = dest.parent() {
            fs::create_dir_all(d).map_err(|source| Error::Io {
                path: d.to_path_buf(),
                source,
            })?;
        }
        crate::fsutil::write_atomic(&dest, &bytes, 0o644)?;
        out.push(LibraryFile {
            rel_path: rel.clone(),
            url: String::new(),
            hash: Some(crate::download::Hash::Sha1(sha1_hex(&bytes))),
            size: Some(bytes.len() as u64),
        });
    }
    Ok(Made {
        files: out,
        recompressed,
    })
}

/// What [`execute`] made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    /// The produced files, now in `libraries/`, with the sha1 and size they have.
    pub files: Vec<LibraryFile>,
    /// (path under `libraries/`, the profile's sha1) of each produced file accepted by the content check instead of
    /// that sha1: a profile library of that path with that sha1 takes the file's own (`instance::install`).
    pub recompressed: Vec<(String, String)>,
}

/// Clears a step's outputs, runs it and checks that it left every one.
fn run_step(step: &Step, main: &str, run: &impl Fn(&Step, &str) -> Result<()>) -> Result<()> {
    for (f, _) in &step.outputs {
        match fs::remove_file(f) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(Error::Io {
                    path: f.clone(),
                    source: e,
                });
            }
            _ => {}
        }
        if let Some(d) = f.parent() {
            fs::create_dir_all(d).map_err(|source| Error::Io {
                path: d.to_path_buf(),
                source,
            })?;
        }
    }
    run(step, main)?;
    for (f, _) in &step.outputs {
        if !f.is_file() {
            return Err(Error::BadData(format!(
                "processor {main} left no {}",
                f.display()
            )));
        }
    }
    Ok(())
}

/// The indexes of a step's outputs that are not the sha1 the profile gives.
fn mismatched(step: &Step) -> Result<Vec<usize>> {
    let mut off = Vec::new();
    for (i, (f, sha)) in step.outputs.iter().enumerate() {
        if let Some(sha) = sha
            && !crate::download::verify_file(f, &crate::download::Hash::Sha1(sha.clone()))?
        {
            off.push(i);
        }
    }
    Ok(off)
}

/// The deflate level of every entry of Forge's hashed processor outputs: `java.util.zip`'s default, classic zlib's 6.
const FORGE_LEVEL: u32 = 6;

/// [`mismatched`] after each mismatched output was rebuilt with classic zlib ([`crate::rezip::redeflate`]); a rebuild
/// replaces the file only when it gives the profile's sha1 exactly, and says so in one line. The indexes of the
/// outputs that still differ come back (none on a classic-zlib host, where nothing is rebuilt at all).
fn restore(flavor: &str, step: &Step, main: &str) -> Result<Vec<usize>> {
    let off = mismatched(step)?;
    let mut still = Vec::new();
    for i in off {
        let (f, sha) = &step.outputs[i];
        let sha = sha.as_deref().unwrap_or_default();
        let src = fs::read(f).map_err(|source| Error::Io {
            path: f.clone(),
            source,
        })?;
        let name = f.file_name().unwrap_or_default().to_string_lossy();
        match crate::rezip::redeflate(&src, FORGE_LEVEL) {
            Ok(rebuilt) if sha1_hex(&rebuilt) == sha => {
                crate::fsutil::write_atomic(f, &rebuilt, 0o644)?;
                eprintln!(
                    "{flavor}: processor output re-deflated with classic zlib, sha1 matches the profile ({main}: \
                     {name}, {sha})"
                );
            }
            _ => still.push(i),
        }
    }
    Ok(still)
}

fn sha_error(main: &str, f: &Path, sha: &str, why: &str) -> Error {
    Error::BadData(format!(
        "processor {main}: {} is not the sha1 {sha} the install profile gives{why}",
        f.display()
    ))
}

/// The outputs `off` of a step that are not the profile's sha1, even rebuilt with classic zlib ([`restore`]):
/// accepted only when each is a jar whose content ([`zip_content`]: every entry read in full, its CRC-32 checked) is
/// the same after the step runs a second time from the same inputs, and every output the profile's sha1 matched
/// still matches (after its own rebuild). Anything else (not a zip, a duplicate
/// or broken entry, any entry's name, order, CRC-32 or size different between the runs) fails the step as before.
fn recheck_content(
    flavor: &str,
    step: &Step,
    main: &str,
    off: &[usize],
    run: &impl Fn(&Step, &str) -> Result<()>,
) -> Result<()> {
    let mut first = Vec::new();
    for &i in off {
        let (f, sha) = &step.outputs[i];
        let sha = sha.as_deref().unwrap_or_default();
        first.push(
            zip_content(f)
                .map_err(|e| sha_error(main, f, sha, &format!(" and not a jar ({e})")))?,
        );
    }
    run_step(step, main, run)?;
    let again = restore(flavor, step, main)?;
    for (i, (f, sha)) in step.outputs.iter().enumerate() {
        let sha = sha.as_deref().unwrap_or_default();
        let Some(k) = off.iter().position(|&o| o == i) else {
            if again.contains(&i) {
                return Err(sha_error(main, f, sha, " (on the second run)"));
            }
            continue;
        };
        if !again.contains(&i) {
            continue;
        }
        let second = zip_content(f)
            .map_err(|e| sha_error(main, f, sha, &format!(" and not a jar ({e})")))?;
        if second != first[k] {
            return Err(sha_error(
                main,
                f,
                sha,
                ", and two runs of it made different content",
            ));
        }
        let name = f.file_name().unwrap_or_default().to_string_lossy();
        eprintln!(
            "{flavor}: processor output differs only in its compression (zlib-ng); content checked ({main}: {name}, \
             {} entries, sha1 {} instead of {sha})",
            second.len(),
            fs::read(f).map(|b| sha1_hex(&b)).unwrap_or_default()
        );
    }
    Ok(())
}

/// What a zip holds, whatever its compression: every entry's name, CRC-32 and size in the archive's order, each entry
/// read in full and its CRC-32 computed here against the one recorded. A file that is no zip, an encrypted or
/// unreadable entry, a CRC-32 that does not match or a name twice: an error.
pub(crate) fn zip_content(path: &Path) -> Result<Vec<(String, u32, u64)>> {
    let bad = |m: String| Error::BadData(format!("{}: {m}", path.display()));
    let f = fs::File::open(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(f))
        .map_err(|e| bad(format!("not a zip ({e})")))?;
    // The zip reader keeps one entry of a name given twice: the central directory's own count must be its count.
    let listed = central_count(path)?;
    if listed != z.len() as u64 {
        return Err(bad(format!(
            "its central directory lists {listed} entries, {} read (a name twice?)",
            z.len()
        )));
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(z.len());
    let mut buf = vec![0u8; 64 << 10];
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| bad(format!("entry {i}: {e}")))?;
        let name = e
            .name()
            .map_err(|err| bad(format!("entry {i}: {err}")))?
            .to_string();
        if !seen.insert(name.clone()) {
            return Err(bad(format!("{name} twice")));
        }
        let want = e.crc32();
        let mut crc = crc32fast::Hasher::new();
        let mut size = 0u64;
        loop {
            let n = e
                .read(&mut buf)
                .map_err(|err| bad(format!("{name}: {err}")))?;
            if n == 0 {
                break;
            }
            crc.update(&buf[..n]);
            size += n as u64;
        }
        let got = crc.finalize();
        if got != want || size != e.size() {
            return Err(bad(format!(
                "{name}: its content is not its CRC-32 or size"
            )));
        }
        out.push((name, got, size));
    }
    Ok(out)
}

/// The entry count a zip's end of central directory gives (the zip64 one where the classic field is full).
fn central_count(path: &Path) -> Result<u64> {
    use std::io::{Seek, SeekFrom};
    let bad = |m: &str| Error::BadData(format!("{}: {m}", path.display()));
    let io = |source| Error::Io {
        path: path.to_path_buf(),
        source,
    };
    let mut f = fs::File::open(path).map_err(io)?;
    let len = f.seek(SeekFrom::End(0)).map_err(io)?;
    let tail_len = len.min(22 + 0xFFFF + 20);
    f.seek(SeekFrom::Start(len - tail_len)).map_err(io)?;
    let mut tail = vec![0u8; tail_len as usize];
    f.read_exact(&mut tail).map_err(io)?;
    let at = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|&i| tail[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])
        .ok_or_else(|| bad("no end of central directory"))?;
    let u16_at = |i: usize| u16::from_le_bytes([tail[i], tail[i + 1]]);
    let count = u16_at(at + 10);
    if count != 0xFFFF {
        return Ok(count.into());
    }
    // Zip64: the locator just before the record names where the zip64 record is.
    let loc = at
        .checked_sub(20)
        .filter(|&l| tail[l..l + 4] == [0x50, 0x4b, 0x06, 0x07])
        .ok_or_else(|| bad("no zip64 locator"))?;
    let mut off = [0u8; 8];
    off.copy_from_slice(&tail[loc + 8..loc + 16]);
    f.seek(SeekFrom::Start(u64::from_le_bytes(off)))
        .map_err(io)?;
    let mut rec = [0u8; 40];
    f.read_exact(&mut rec).map_err(io)?;
    if rec[..4] != [0x50, 0x4b, 0x06, 0x06] {
        return Err(bad("no zip64 end of central directory"));
    }
    let mut n = [0u8; 8];
    n.copy_from_slice(&rec[32..40]);
    Ok(u64::from_le_bytes(n))
}

fn sha1_hex(b: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    hex::encode(Sha1::digest(b))
}

/// Runs one processor step with `java` (the game's own runtime), in the staging folder, with nothing of the
/// launcher's environment but `PATH`; its output goes to `log` (the error names the tail).
pub fn run_java(java: &Path, cwd: &Path, log: &Path, step: &Step, main: &str) -> Result<()> {
    let sep = if cfg!(windows) { ";" } else { ":" };
    let cp = step
        .classpath
        .iter()
        .map(|p| path_text(p))
        .collect::<Result<Vec<_>>>()?
        .join(sep);
    let out = fs::File::create(log).map_err(|source| Error::Io {
        path: log.to_path_buf(),
        source,
    })?;
    let err = out.try_clone().map_err(|source| Error::Io {
        path: log.to_path_buf(),
        source,
    })?;
    let mut c = std::process::Command::new(java);
    c.arg("-cp").arg(cp).arg(main).args(&step.args);
    c.current_dir(cwd).env_clear();
    for k in ["PATH", "SystemRoot", "TEMP", "TMP"] {
        if let Some(v) = std::env::var_os(k) {
            c.env(k, v);
        }
    }
    c.stdin(std::process::Stdio::null()).stdout(out).stderr(err);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let st = c.status().map_err(|source| Error::Io {
        path: java.to_path_buf(),
        source,
    })?;
    if st.success() {
        return Ok(());
    }
    let text = fs::read_to_string(log).unwrap_or_default();
    let tail: Vec<&str> = text.lines().rev().take(8).collect();
    Err(Error::BadData(format!(
        "processor {main} failed ({st}): {}",
        tail.into_iter().rev().collect::<Vec<_>>().join(" | ")
    )))
}

#[cfg(test)]
mod tests;
