//! A MultiMC / Prism Launcher instance with its own patches and jar mods (Better than Adventure's MultiMC zip and
//! the like): what Import keeps of it and how the install builds its game from it.
//!
//! - What is kept: `mmc-pack.json`, `patches/*.json`, `jarmods/*.jar` and the icon, staged into the game's own
//!   [`DIR`] ([`stage`]) with a [`FINGERPRINT`] of every staged file. The install checks the files against it, so a
//!   changed file is a new import, never a silent other game.
//! - The version ([`build`]): Mojang's version JSON of the game's Minecraft with the patches applied in the order of
//!   `mmc-pack.json`, as MultiMC does: a `net.minecraft` patch replaces Mojang's component (its libraries, main class,
//!   arguments; Mojang's client jar only when the patch's `mainJar` is that jar by sha1), an `org.lwjgl` patch Mojang's
//!   LWJGL, any other component adds libraries, jar mods, traits, a main class. A component without a patch file is
//!   Mojang's (`net.minecraft`, LWJGL) or refused: MultiMC's own meta server is never asked.
//! - Libraries only from [`HOSTS`] (the hosts a patch names today: Mojang's, LWJGL's build server, Maven Central and
//!   JitPack), each against the sha1 its patch gives, else the checksum file the maven publishes next to it (as
//!   Fabric's libraries); a library from another host, one kept in the instance itself (`MMC-hint: local`), a tweaker
//!   (launchwrapper) or an argument naming the access token refuses the import ([`check`]).
//! - Jar mods ([`merge_jar`]): the jar mods' entries over Mojang's client jar, the later jar mod winning, signature
//!   files and the client jar's `META-INF/` left out (MultiMC's rule). The merged jar is kept under `versions/mmc/`
//!   by its inputs' hash, so a change of any input builds a new one.
//! - BTA's updater instance writes into Prism's own folders and cannot run here: recognised by its jar
//!   ([`UPDATER_MARK`]) and refused with a pointer to BTA's MultiMC instance zip.

use crate::{
    error::{Error, Result},
    layout::safe_segment,
    mojang::{
        resolve::maven_path,
        rules::Rule,
        version::{
            Artifact, AssetIndexRef, Extract, JavaReq, Library, LibraryDownloads, VersionJson,
        },
    },
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The game's own copy of the instance's files, in its instance folder.
pub const DIR: &str = "mmc";
/// The hash of every staged file ([`fingerprint`]), written by [`stage`].
pub const FINGERPRINT: &str = ".fingerprint";
/// What marks BTA's updater (a jar mod that installs BTA into Prism's own folders).
pub const UPDATER_MARK: &str = "b100/installer/";

/// The hosts an instance's own patches may name: Mojang's (`launcher.mojang.com` is served by
/// `piston-data`, `crate::mojang::resolve::official_url`), LWJGL's build server, Maven Central and JitPack.
pub const HOSTS: [&str; 7] = [
    "https://libraries.minecraft.net",
    "https://launcher.mojang.com",
    "https://piston-data.mojang.com",
    "https://piston-meta.mojang.com",
    "https://build.lwjgl.org",
    "https://repo.maven.apache.org",
    "https://jitpack.io",
];

/// The largest patch read (BTA's LWJGL patch is 45 kB).
const PATCH_MAX: u64 = 1 << 20;
/// The largest jar mod (BTA's is 25 MB).
const JARMOD_MAX: u64 = 256 << 20;
/// The largest icon read.
const ICON_MAX: u64 = 4 << 20;
/// At most so many patches or jar mods.
const FILES_MAX: usize = 64;

/// The MultiMC components that are Minecraft's own (Mojang's version JSON) and LWJGL's.
const MINECRAFT: &str = "net.minecraft";
const LWJGL: [&str; 2] = ["org.lwjgl", "org.lwjgl3"];
/// Loader components the plain Prism import handles (a custom instance with one of them is refused).
const LOADERS: [&str; 5] = [
    "net.fabricmc.fabric-loader",
    "org.quiltmc.quilt-loader",
    "net.minecraftforge",
    "net.neoforged",
    "com.mumfrey.liteloader",
];

/// Why an instance with patches cannot be imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// BTA's updater: it installs BTA into Prism's own folders ([`UPDATER_MARK`]).
    Updater,
    /// Anything else, in plain words (English; the UI adds its own lead).
    Other(String),
}

/// An instance with its own patches or jar mods, as Import shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Custom {
    /// The game's own name: the patched component's name and version (`Better than Adventure! 8_0_1`).
    pub title: String,
    /// The icon's file name (`<iconKey>.png` beside `mmc-pack.json`), when there is one.
    pub icon: Option<String>,
    /// How many jar mods it has.
    pub jarmods: usize,
    pub refused: Option<Refused>,
    /// What of the game the instance's own patches change, for one line of information before the import (never a
    /// refusal: the hosts and hashes above hold either way).
    pub changes: Changes,
    /// Where the instance is inside a zip (`""`, `x/`); empty for a folder.
    pub prefix: String,
}

/// What an instance's own patches change of the game ([`Custom::changes`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Changes {
    /// A library from JitPack, which builds any GitHub repository: code of the pack author's choice.
    pub jitpack: bool,
    /// A main class that is none of Mojang's own ([`MOJANG_MAINS`]): the game starts in the author's code.
    pub main_class: bool,
}

impl Changes {
    /// Whether the import says so before it is confirmed.
    pub fn any(&self) -> bool {
        self.jitpack || self.main_class
    }
}

/// The main classes Mojang's own version JSONs start (the game's own, LaunchWrapper's, the first pre-classic's).
pub const MOJANG_MAINS: [&str; 4] = [
    "net.minecraft.client.main.Main",
    "net.minecraft.client.Minecraft",
    "net.minecraft.launchwrapper.Launch",
    "com.mojang.rubydung.RubyDung",
];

/// The JitPack host among [`HOSTS`].
const JITPACK: &str = "jitpack.io";

/// What the patches change ([`Changes`]): every URL of every library (`url`, the artifact's, the classifiers'), and
/// every patch's main class.
fn changes_of(patches: &BTreeMap<String, Patch>) -> Changes {
    let jitpack_url = |u: &str| {
        reqwest::Url::parse(u)
            .ok()
            .and_then(|u| {
                u.host_str()
                    .map(|h| h.trim_end_matches('.').eq_ignore_ascii_case(JITPACK))
            })
            .unwrap_or(false)
    };
    let mut out = Changes::default();
    for p in patches.values() {
        let libs = (p.libraries.iter().flatten())
            .chain(p.add_libraries.iter())
            .chain(p.main_jar.iter());
        for l in libs {
            let d = l.downloads.as_ref();
            let urls = (l.url.iter())
                .chain(
                    d.and_then(|d| d.artifact.as_ref())
                        .and_then(|a| a.url.as_ref()),
                )
                .chain(
                    d.into_iter()
                        .flat_map(|d| d.classifiers.values())
                        .filter_map(|a| a.url.as_ref()),
                );
            if urls.into_iter().any(|u| jitpack_url(u)) {
                out.jitpack = true;
            }
        }
        if p.main_class
            .as_deref()
            .is_some_and(|m| !MOJANG_MAINS.contains(&m))
        {
            out.main_class = true;
        }
    }
    out
}

/// Where an instance's files are read from: its folder, or a zip with the instance under `prefix` (`""`, `x/`).
pub enum Source<'a> {
    Dir(&'a Path),
    Zip { path: &'a Path, prefix: &'a str },
}

impl Source<'_> {
    /// `rel` (`patches/x.json`), at most `max` bytes; `None` when it is not there.
    fn read(&self, rel: &str, max: u64) -> Result<Option<Vec<u8>>> {
        let big = || Error::BadData(format!("{rel} is larger than {max} bytes"));
        match self {
            Source::Dir(d) => {
                let p = d.join(rel);
                let Ok(m) = fs::symlink_metadata(&p) else {
                    return Ok(None);
                };
                if !m.is_file() {
                    return Ok(None);
                }
                if m.len() > max {
                    return Err(big());
                }
                fs::read(&p)
                    .map(Some)
                    .map_err(|source| Error::Io { path: p, source })
            }
            Source::Zip { path, prefix } => {
                let mut z = open_zip(path)?;
                let Ok(mut f) = z.by_name(&format!("{prefix}{rel}")) else {
                    return Ok(None);
                };
                if f.is_symlink() || f.is_dir() {
                    return Ok(None);
                }
                if f.size() > max {
                    return Err(big());
                }
                let mut out = Vec::with_capacity(f.size() as usize);
                (&mut f)
                    .take(max + 1)
                    .read_to_end(&mut out)
                    .map_err(|e| Error::BadData(format!("{rel}: {e}")))?;
                if out.len() as u64 > max {
                    return Err(big());
                }
                Ok(Some(out))
            }
        }
    }

    /// The plain files directly in `folder` (`patches`), sorted.
    fn list(&self, folder: &str) -> Result<Vec<String>> {
        let mut out = Vec::new();
        match self {
            Source::Dir(d) => {
                let Ok(rd) = fs::read_dir(d.join(folder)) else {
                    return Ok(out);
                };
                for e in rd.flatten() {
                    if e.file_type().is_ok_and(|t| t.is_file()) {
                        out.push(e.file_name().to_string_lossy().into_owned());
                    }
                }
            }
            Source::Zip { path, prefix } => {
                let mut z = open_zip(path)?;
                let lead = format!("{prefix}{folder}/");
                for i in 0..z.len() {
                    let f = z
                        .by_index_raw(i)
                        .map_err(|e| Error::BadData(e.to_string()))?;
                    let name = f.name().map_err(|e| Error::BadData(e.to_string()))?;
                    if let Some(rest) = name.strip_prefix(&lead)
                        && !rest.is_empty()
                        && !rest.contains('/')
                        && !f.is_dir()
                    {
                        out.push(rest.to_string());
                    }
                }
            }
        }
        // One unsafe name refuses the instance whole, naming it.
        for f in &out {
            let entry = format!("{folder}/{f}");
            crate::modrinth::mrpack::safe_path(&entry)?;
            safe_segment(f).map_err(|e| Error::unsafe_name(&entry, e.to_string()))?;
        }
        out.sort();
        if out.len() > FILES_MAX {
            return Err(Error::BadData(format!("{} files in {folder}/", out.len())));
        }
        Ok(out)
    }
}

fn open_zip(path: &Path) -> Result<zip::ZipArchive<fs::File>> {
    let f = fs::File::open(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    zip::ZipArchive::new(f).map_err(|e| Error::BadData(format!("{}: {e}", path.display())))
}

#[derive(Debug, Clone, Deserialize)]
struct Pack {
    #[serde(default)]
    components: Vec<Component>,
}

#[derive(Debug, Clone, Deserialize)]
struct Component {
    uid: String,
    version: Option<String>,
    #[serde(rename = "cachedName")]
    cached_name: Option<String>,
    #[serde(rename = "cachedVersion")]
    cached_version: Option<String>,
}

/// One MultiMC patch (`patches/<uid>.json`): the part of MultiMC's format we apply.
#[derive(Debug, Clone, Default, Deserialize)]
struct Patch {
    uid: Option<String>,
    name: Option<String>,
    version: Option<String>,
    #[serde(rename = "mainClass")]
    main_class: Option<String>,
    #[serde(rename = "minecraftArguments")]
    minecraft_arguments: Option<String>,
    #[serde(rename = "+traits", default)]
    add_traits: Vec<String>,
    libraries: Option<Vec<MmcLibrary>>,
    #[serde(rename = "+libraries", default)]
    add_libraries: Vec<MmcLibrary>,
    #[serde(rename = "mavenFiles", default)]
    maven_files: Vec<serde_json::Value>,
    #[serde(rename = "jarMods", default)]
    jar_mods: Vec<JarMod>,
    #[serde(rename = "mainJar")]
    main_jar: Option<MmcLibrary>,
    #[serde(rename = "assetIndex")]
    asset_index: Option<AssetIndexRef>,
    #[serde(rename = "compatibleJavaMajors", default)]
    java_majors: Vec<u32>,
    #[serde(rename = "compatibleJavaName")]
    java_name: Option<String>,
    #[serde(rename = "+tweakers", default)]
    tweakers: Vec<String>,
    #[serde(rename = "+jvmArgs", default)]
    jvm_args: Vec<String>,
    #[serde(rename = "+agents", default)]
    agents: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize)]
struct MmcArtifact {
    sha1: Option<String>,
    size: Option<u64>,
    url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct MmcDownloads {
    artifact: Option<MmcArtifact>,
    #[serde(default)]
    classifiers: HashMap<String, MmcArtifact>,
}

#[derive(Debug, Clone, Deserialize)]
struct MmcLibrary {
    name: String,
    url: Option<String>,
    downloads: Option<MmcDownloads>,
    rules: Option<Vec<Rule>>,
    natives: Option<HashMap<String, String>>,
    extract: Option<Extract>,
    #[serde(rename = "MMC-hint")]
    hint: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct JarMod {
    #[serde(rename = "MMC-filename")]
    file: Option<String>,
    #[serde(rename = "MMC-hint")]
    hint: Option<String>,
}

fn host_ok(url: &str) -> bool {
    let Ok(u) = reqwest::Url::parse(url) else {
        return false;
    };
    u.scheme() == "https"
        && u.port().is_none()
        && HOSTS.iter().any(|h| {
            reqwest::Url::parse(h)
                .ok()
                .and_then(|x| x.host_str().map(str::to_string))
                .is_some_and(|x| u.host_str() == Some(x.as_str()))
        })
}

fn bad(what: impl std::fmt::Display) -> Error {
    Error::Unsupported(what.to_string())
}

/// A MultiMC library as ours: its file under `libraries/` by its maven name, from its own URL or its maven base, the
/// patch's sha1 when it gives one (else the maven's checksum file, at install). Refused: another host, a local file.
fn library(l: &MmcLibrary) -> Result<Library> {
    let named = |what: &str| bad(format!("library {}: {what}", l.name));
    if l.hint.as_deref() == Some("local") {
        return Err(named("kept inside the instance (local), not downloadable"));
    }
    let artifact = |a: &MmcArtifact, coord: &str| -> Result<Artifact> {
        let url = a.url.clone().ok_or_else(|| named("no URL"))?;
        if !host_ok(&url) {
            return Err(named(&format!("{url} is not one of the allowed hosts")));
        }
        Ok(Artifact {
            path: maven_path(coord)?,
            sha1: a.sha1.clone().unwrap_or_default(),
            size: a.size.unwrap_or(0),
            url,
        })
    };
    let mut downloads = None;
    if let Some(d) = &l.downloads {
        let mut classifiers = HashMap::new();
        for (c, a) in &d.classifiers {
            classifiers.insert(c.clone(), artifact(a, &format!("{}:{c}", l.name))?);
        }
        let art = match &d.artifact {
            Some(a) => Some(artifact(a, &l.name)?),
            None => None,
        };
        downloads = Some(LibraryDownloads {
            artifact: art,
            classifiers,
        });
    }
    if let Some(u) = &l.url
        && !host_ok(u)
    {
        return Err(named(&format!("{u} is not one of the allowed hosts")));
    }
    if downloads.is_none() && l.url.is_none() {
        return Err(named("no download source"));
    }
    // A downloads entry without a sha1 is downloaded the maven way (the checksum file beside it).
    if let Some(d) = &mut downloads
        && let Some(a) = &d.artifact
        && a.sha1.is_empty()
    {
        let base = a.url.trim_end_matches(&a.path).to_string();
        if !a.url.ends_with(&a.path) || l.url.is_some() {
            return Err(named("a download without a sha1 outside a maven layout"));
        }
        return Ok(Library {
            name: l.name.clone(),
            downloads: None,
            url: Some(base),
            sha1: None,
            sha256: None,
            sha512: None,
            size: None,
            rules: l.rules.clone(),
            natives: l.natives.clone(),
            extract: l.extract.clone(),
        });
    }
    if let Some(d) = &downloads
        && d.classifiers.values().any(|a| a.sha1.is_empty())
    {
        return Err(named("a natives jar without a sha1"));
    }
    Ok(Library {
        name: l.name.clone(),
        downloads,
        url: l.url.clone(),
        sha1: None,
        sha256: None,
        sha512: None,
        size: None,
        rules: l.rules.clone(),
        natives: l.natives.clone(),
        extract: l.extract.clone(),
    })
}

fn parse_patch(bytes: &[u8], file: &str) -> Result<Patch> {
    serde_json::from_slice(bytes).map_err(|source| Error::Parse {
        what: format!("patches/{file}"),
        source,
    })
}

fn read_pack(src: &Source) -> Result<Pack> {
    let bytes = src
        .read("mmc-pack.json", PATCH_MAX)?
        .ok_or_else(|| bad("no mmc-pack.json"))?;
    serde_json::from_slice(&bytes).map_err(|source| Error::Parse {
        what: "mmc-pack.json".into(),
        source,
    })
}

/// The patches by uid (`patches/<uid>.json`).
fn read_patches(src: &Source) -> Result<BTreeMap<String, Patch>> {
    let mut out = BTreeMap::new();
    for f in src.list("patches")? {
        let Some(uid) = f.strip_suffix(".json") else {
            continue;
        };
        let bytes = src
            .read(&format!("patches/{f}"), PATCH_MAX)?
            .unwrap_or_default();
        out.insert(uid.to_string(), parse_patch(&bytes, &f)?);
    }
    Ok(out)
}

/// Whether the instance at `src` has patches or jar mods of its own: then it is this module's.
pub fn is_custom(src: &Source) -> Result<bool> {
    Ok(!src.list("patches")?.is_empty() || !src.list("jarmods")?.is_empty())
}

/// What Import shows of a custom instance (`None`: not one, [`is_custom`]). A refused one says why.
pub fn detect(src: &Source, cfg: &str) -> Result<Option<Custom>> {
    if !is_custom(src)? {
        return Ok(None);
    }
    let pack = read_pack(src)?;
    let patches = read_patches(src).unwrap_or_default();
    let icon = cfg_value(cfg, "iconKey")
        .and_then(|k| safe_segment(&format!("{k}.png")).ok().map(str::to_string))
        .filter(|n| src.read(n, ICON_MAX).ok().flatten().is_some());
    // The game's own name: the last component that is neither Minecraft nor LWJGL.
    let own = (pack.components.iter())
        .rev()
        .find(|c| c.uid != MINECRAFT && !LWJGL.contains(&c.uid.as_str()));
    let title = own
        .map(|c| {
            let p = patches.get(&c.uid);
            let name = (p.and_then(|p| p.name.clone()))
                .or_else(|| c.cached_name.clone())
                .unwrap_or_else(|| c.uid.clone());
            let ver = (p.and_then(|p| p.version.clone()))
                .or_else(|| c.version.clone())
                .or_else(|| c.cached_version.clone());
            match ver {
                Some(v) if !v.is_empty() => format!("{name} {v}"),
                _ => name,
            }
        })
        .or_else(|| cfg_value(cfg, "name"))
        .unwrap_or_else(|| "Minecraft".into());
    let jarmods = src.list("jarmods")?;
    let mut refused = None;
    for j in &jarmods {
        let Some(bytes) = src.read(&format!("jarmods/{j}"), JARMOD_MAX)? else {
            continue;
        };
        if let Ok(mut z) = zip::ZipArchive::new(std::io::Cursor::new(bytes))
            && (0..z.len()).any(|i| {
                z.by_index_raw(i)
                    .ok()
                    .and_then(|f| f.name().ok().map(|n| n.starts_with(UPDATER_MARK)))
                    .unwrap_or(false)
            })
        {
            refused = Some(Refused::Updater);
        }
    }
    if refused.is_none()
        && let Err(e) = check_with(&pack, &patches, &jarmods)
    {
        refused = Some(Refused::Other(match e {
            Error::Unsupported(m) => m,
            e => e.to_string(),
        }));
    }
    Ok(Some(Custom {
        title,
        icon,
        jarmods: jarmods.len(),
        refused,
        changes: changes_of(&patches),
        prefix: match src {
            Source::Zip { prefix, .. } => (*prefix).to_string(),
            Source::Dir(_) => String::new(),
        },
    }))
}

/// `key=value` of an `instance.cfg`.
pub fn cfg_value(text: &str, key: &str) -> Option<String> {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .find(|(k, _)| k.trim() == key)
        .map(|(_, v)| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// Whether the instance at `src` can be built: every rule of the module header ([`build`] applies the same).
pub fn check(src: &Source) -> Result<()> {
    let pack = read_pack(src)?;
    let patches = read_patches(src)?;
    check_with(&pack, &patches, &src.list("jarmods")?)
}

fn check_with(pack: &Pack, patches: &BTreeMap<String, Patch>, jarmods: &[String]) -> Result<()> {
    if !pack.components.iter().any(|c| c.uid == MINECRAFT) {
        return Err(bad("mmc-pack.json names no Minecraft"));
    }
    for c in &pack.components {
        if LOADERS.contains(&c.uid.as_str()) {
            return Err(bad(format!(
                "{} together with patches of its own is not supported",
                c.uid
            )));
        }
        if c.uid != MINECRAFT && !LWJGL.contains(&c.uid.as_str()) && !patches.contains_key(&c.uid) {
            return Err(bad(format!(
                "component {} has no patch file (it would come from MultiMC's own servers)",
                c.uid
            )));
        }
    }
    let mut named = HashSet::new();
    for (uid, p) in patches {
        if p.uid.as_deref().is_some_and(|u| u != uid) {
            return Err(bad(format!("patches/{uid}.json names another uid")));
        }
        if !p.tweakers.is_empty() {
            return Err(bad(format!(
                "patches/{uid}.json needs launchwrapper tweakers"
            )));
        }
        if !p.maven_files.is_empty() || !p.agents.is_empty() || !p.jvm_args.is_empty() {
            return Err(bad(format!(
                "patches/{uid}.json has maven files, Java agents or JVM arguments"
            )));
        }
        if (p.minecraft_arguments.iter()).any(|a| a.contains("${auth_access_token}")) {
            return Err(bad(format!(
                "patches/{uid}.json hands the game the access token"
            )));
        }
        for l in (p.libraries.iter().flatten()).chain(p.add_libraries.iter()) {
            library(l)?;
        }
        if let Some(m) = &p.main_jar
            && let Some(a) = m.downloads.as_ref().and_then(|d| d.artifact.as_ref())
            && a.sha1.as_deref().is_none_or(str::is_empty)
        {
            return Err(bad(format!("patches/{uid}.json: the main jar has no sha1")));
        }
        for j in &p.jar_mods {
            if j.hint.as_deref().is_some_and(|h| h != "local") {
                return Err(bad(format!(
                    "patches/{uid}.json: a jar mod not kept in the instance"
                )));
            }
            let f = j.file.as_deref().unwrap_or_default();
            safe_segment(f)
                .map_err(|e| Error::unsafe_name(&format!("jarmods/{f}"), e.to_string()))?;
            if !jarmods.iter().any(|x| x == f) {
                return Err(bad(format!("jarmods/{f} is missing")));
            }
            named.insert(f.to_string());
        }
        java_of(p)?;
    }
    if let Some(stray) = jarmods.iter().find(|j| !named.contains(*j)) {
        return Err(bad(format!("jarmods/{stray} is named by no patch")));
    }
    Ok(())
}

/// The Java a patch asks for: a Mojang runtime component by name, else by major version.
fn java_of(p: &Patch) -> Result<Option<JavaReq>> {
    let Some(&major) = p.java_majors.first() else {
        return Ok(None);
    };
    let by_major = match major {
        8 => "jre-legacy",
        16 => "java-runtime-alpha",
        17 => "java-runtime-gamma",
        21 => "java-runtime-delta",
        25 => "java-runtime-epsilon",
        m => return Err(bad(format!("Java {m} is not one of Mojang's runtimes"))),
    };
    let component = match p.java_name.as_deref() {
        Some(n @ ("java-runtime-beta" | "java-runtime-gamma")) if major == 17 => n,
        _ => by_major,
    };
    Ok(Some(JavaReq {
        component: component.into(),
        major_version: major,
    }))
}

/// Copies the instance's own files from `src` into `dest` (the game's [`DIR`], new or emptied) and writes their
/// [`FINGERPRINT`]; returns it. Only checked files: `mmc-pack.json`, `instance.cfg`, the patches, the jar mods and
/// the icon (as `icon.png`).
pub fn stage(src: &Source, cfg: &str, dest: &Path) -> Result<String> {
    check(src)?;
    let io = |p: &Path| {
        let p = p.to_path_buf();
        move |source| Error::Io { path: p, source }
    };
    if fs::symlink_metadata(dest).is_ok() {
        fs::remove_dir_all(dest).map_err(io(dest))?;
    }
    for d in [
        dest.to_path_buf(),
        dest.join("patches"),
        dest.join("jarmods"),
    ] {
        fs::create_dir_all(&d).map_err(io(&d))?;
    }
    let copy = |rel: &str, to: &str, max: u64| -> Result<()> {
        if let Some(b) = src.read(rel, max)? {
            let at = dest.join(to);
            fs::write(&at, b).map_err(io(&at))?;
        }
        Ok(())
    };
    copy("mmc-pack.json", "mmc-pack.json", PATCH_MAX)?;
    for f in src.list("patches")? {
        safe_segment(&f)?;
        copy(&format!("patches/{f}"), &format!("patches/{f}"), PATCH_MAX)?;
    }
    for f in src.list("jarmods")? {
        safe_segment(&f)?;
        copy(&format!("jarmods/{f}"), &format!("jarmods/{f}"), JARMOD_MAX)?;
    }
    if let Some(k) = cfg_value(cfg, "iconKey")
        && let Ok(n) = safe_segment(&format!("{k}.png"))
    {
        copy(n, "icon.png", ICON_MAX)?;
    }
    fs::write(dest.join("instance.cfg"), cfg).map_err(io(dest))?;
    let fp = fingerprint(dest)?;
    fs::write(dest.join(FINGERPRINT), &fp).map_err(io(dest))?;
    Ok(fp)
}

/// sha256 over the names and sha256s of `mmc-pack.json`, the patches and the jar mods in `dir` (what the game is
/// built from; the icon and `instance.cfg` are not).
pub fn fingerprint(dir: &Path) -> Result<String> {
    let mut files = vec!["mmc-pack.json".to_string()];
    let src = Source::Dir(dir);
    files.extend(
        src.list("patches")?
            .into_iter()
            .map(|f| format!("patches/{f}")),
    );
    files.extend(
        src.list("jarmods")?
            .into_iter()
            .map(|f| format!("jarmods/{f}")),
    );
    let mut h = Sha256::new();
    for f in files {
        let p = dir.join(&f);
        let bytes = fs::read(&p).map_err(|source| Error::Io { path: p, source })?;
        h.update(f.as_bytes());
        h.update([0]);
        h.update(Sha256::digest(&bytes));
    }
    Ok(hex::encode(h.finalize()))
}

/// The game's recorded fingerprint, when it is a custom instance (its [`DIR`] holds one).
pub fn recorded(instance_dir: &Path) -> Option<String> {
    let t = fs::read_to_string(instance_dir.join(DIR).join(FINGERPRINT)).ok()?;
    let t = t.trim();
    (t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit())).then(|| t.to_string())
}

/// What [`build`] makes: the version to resolve (Mojang's with the patches applied) and the jar mods to merge.
#[derive(Debug, Clone)]
pub struct Built {
    pub version: VersionJson,
    /// The jar mods in the order they apply (paths in the staged folder).
    pub jarmods: Vec<PathBuf>,
}

/// The game of the staged instance `dir` (checked against `fp`) on Mojang's version JSON `base`.
pub fn build(dir: &Path, fp: &str, mut base: VersionJson) -> Result<Built> {
    if fingerprint(dir)? != fp {
        return Err(Error::BadData(
            "the imported instance's files changed since the import: import it again".into(),
        ));
    }
    let src = Source::Dir(dir);
    let pack = read_pack(&src)?;
    let patches = read_patches(&src)?;
    check_with(&pack, &patches, &src.list("jarmods")?)?;
    let mut traits: Vec<String> = Vec::new();
    let mut jarmods = Vec::new();
    // Each component's libraries apart, as MultiMC keeps them: Mojang's split into LWJGL's and Minecraft's own.
    let is_lwjgl = |l: &Library| {
        l.name.starts_with("org.lwjgl")
            || l.name.starts_with("net.java.jinput:")
            || l.name.starts_with("net.java.jutils:")
    };
    let mut parts: Vec<(String, Vec<Library>)> = Vec::new();
    let (lw, mc): (Vec<Library>, Vec<Library>) = std::mem::take(&mut base.libraries)
        .into_iter()
        .partition(is_lwjgl);
    for c in &pack.components {
        let own = match c.uid.as_str() {
            MINECRAFT => mc.clone(),
            u if LWJGL.contains(&u) => lw.clone(),
            _ => Vec::new(),
        };
        parts.push((c.uid.clone(), own));
    }
    fn part<'a>(parts: &'a mut [(String, Vec<Library>)], uid: &str) -> &'a mut Vec<Library> {
        let i = parts.iter().position(|(u, _)| u == uid).unwrap_or(0);
        &mut parts[i].1
    }
    let mojang_sha1 = (base.downloads.as_ref())
        .map(|d| d.client.sha1.to_ascii_lowercase())
        .unwrap_or_default();
    for c in &pack.components {
        let p = patches.get(&c.uid);
        if c.uid == MINECRAFT {
            if c.version.as_deref().is_some_and(|v| v != base.id) {
                return Err(bad(format!(
                    "mmc-pack.json's Minecraft {:?} is not {}",
                    c.version, base.id
                )));
            }
            let Some(p) = p else { continue };
            if let Some(m) = &p.main_jar {
                let sha = (m.downloads.as_ref())
                    .and_then(|d| d.artifact.as_ref())
                    .and_then(|a| a.sha1.clone())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                if sha != mojang_sha1 {
                    return Err(bad(format!(
                        "the patch's Minecraft jar ({sha}) is not Mojang's {} ({mojang_sha1})",
                        base.id
                    )));
                }
            }
            // The patch is the whole component: Mojang's libraries, main class and arguments go.
            base.main_class = p.main_class.clone();
            if let Some(libs) = &p.libraries {
                *part(&mut parts, &c.uid) = libs.iter().map(library).collect::<Result<_>>()?;
            }
            if let Some(a) = &p.minecraft_arguments {
                base.minecraft_arguments = Some(a.clone());
                base.arguments = None;
            }
            if let Some(a) = &p.asset_index {
                base.asset_index = Some(a.clone());
            }
        } else if LWJGL.contains(&c.uid.as_str()) {
            let Some(p) = p else { continue };
            *part(&mut parts, &c.uid) = (p.libraries.iter().flatten())
                .map(library)
                .collect::<Result<_>>()?;
        } else if let Some(p) = p {
            if p.main_class.is_some() {
                base.main_class = p.main_class.clone();
            }
            if let Some(a) = &p.minecraft_arguments {
                base.minecraft_arguments = Some(a.clone());
                base.arguments = None;
            }
            for l in (p.libraries.iter().flatten()).chain(p.add_libraries.iter()) {
                part(&mut parts, &c.uid).push(library(l)?);
            }
            for j in &p.jar_mods {
                jarmods.push(
                    dir.join("jarmods")
                        .join(safe_segment(j.file.as_deref().unwrap_or_default())?),
                );
            }
        }
        if let Some(p) = p {
            traits.extend(p.add_traits.iter().cloned());
            if let Some(j) = java_of(p)? {
                base.java_version = Some(j);
            }
        }
    }
    base.libraries = parts.into_iter().flat_map(|(_, l)| l).collect();
    if base.main_class.is_none() {
        // MultiMC's legacy launch without the applet calls the game's own main.
        if traits.iter().any(|t| t == "legacyLaunch") && traits.iter().any(|t| t == "noapplet") {
            base.main_class = Some("net.minecraft.client.Minecraft".into());
        } else {
            return Err(bad(
                "the instance names no main class and wants MultiMC's applet launch",
            ));
        }
    }
    if base.arguments.is_none() && base.minecraft_arguments.is_none() {
        return Err(bad("the instance names no game arguments"));
    }
    Ok(Built {
        version: base,
        jarmods,
    })
}

/// Whether a jar entry is a signature file (left out of a merged jar: the jar it signed is no more).
fn signature(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    n.starts_with("META-INF/")
        && [".SF", ".RSA", ".DSA", ".EC"]
            .iter()
            .any(|e| n.ends_with(e))
}

/// Writes `out`: the entries of `mods` (the later one wins) over `vanilla`'s, signatures and the client jar's
/// `META-INF/` left out; entries copied as stored (deterministic for the same inputs). Folder entries are kept: a
/// game that lists a folder of its own jar as a resource (BTA's texture loader, `/assets/minecraft/textures/block/`)
/// finds none without them.
pub fn merge_jar(vanilla: &Path, mods: &[PathBuf], out: &Path) -> Result<()> {
    let io = |p: &Path| {
        let p = p.to_path_buf();
        move |source| Error::Io { path: p, source }
    };
    let parent = out
        .parent()
        .ok_or_else(|| Error::BadData(format!("{}: no folder", out.display())))?;
    fs::create_dir_all(parent).map_err(io(parent))?;
    let tmp = out.with_extension("jar.part");
    let file = fs::File::create(&tmp).map_err(io(&tmp))?;
    let mut w = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let mut seen: HashSet<String> = HashSet::new();
    let zerr = |e: zip::result::ZipError| Error::BadData(e.to_string());
    let sources: Vec<(&Path, bool)> = (mods.iter().rev().map(|m| (m.as_path(), false)))
        .chain(std::iter::once((vanilla, true)))
        .collect();
    for (path, is_vanilla) in sources {
        let mut z = open_zip(path)?;
        if z.len() > crate::modrinth::mrpack::ENTRIES_MAX * 4 {
            return Err(Error::BadData(format!(
                "{}: too many entries",
                path.display()
            )));
        }
        for i in 0..z.len() {
            let f = z.by_index_raw(i).map_err(zerr)?;
            let name = f.name().map_err(zerr)?.to_string();
            if signature(&name)
                || (is_vanilla && name.starts_with("META-INF/"))
                // A plain relative name, part by part (`a..b.class` is a name; `a/../b`, `/x`, `C:/x`, `a\b` are not).
                || !crate::modrinth::mrpack::plain_relative_entry(&name, true)
                || !seen.insert(name)
            {
                continue;
            }
            w.raw_copy_file(f).map_err(zerr)?;
        }
    }
    let mut inner = w.finish().map_err(zerr)?;
    inner.flush().map_err(io(&tmp))?;
    drop(inner);
    fs::rename(&tmp, out).map_err(io(out))?;
    Ok(())
}

#[cfg(test)]
mod tests;
