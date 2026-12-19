//! Turning a version JSON (plus an optional Fabric profile) into files and arguments.

use crate::{
    download::Hash,
    error::{Error, Result},
    layout::{safe_join, safe_segment},
    mojang::{
        args,
        rules::{Env, allowed},
        version::{AssetIndexRef, JavaReq, Library, VersionJson},
    },
};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// One file to download. `rel_path` is relative to its store (`libraries/`, `versions/`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryFile {
    pub rel_path: String,
    pub url: String,
    pub hash: Option<Hash>,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedVersion {
    pub id: String,
    pub kind: String,
    pub main_class: String,
    /// The client jar; `rel_path` is `<base id>/<base id>.jar` under `versions/`.
    pub client: LibraryFile,
    pub libraries: Vec<LibraryFile>,
    pub asset_index: AssetIndexRef,
    pub java: JavaReq,
    /// Allowed JVM argument templates, not yet expanded.
    pub jvm_args: Vec<String>,
    /// Allowed game argument templates, not yet expanded.
    pub game_args: Vec<String>,
    /// Mojang's `default-user-jvm` flags without `-Xms*`/`-Xmx*` (our heap setting wins).
    pub default_user_jvm: Vec<String>,
    /// The old format (before 1.13): the game arguments came from `minecraftArguments` and the JVM arguments
    /// are Mojang's launcher defaults ([`LEGACY_JVM_ARGS`]). Such a game takes no quick play.
    #[serde(default)]
    pub legacy: bool,
    /// Natives jars (LWJGL 2, JInput, the old LWJGL 3 classifiers), stored under `libraries/` beside the
    /// others but never on the classpath: the install unpacks them into [`ResolvedVersion::natives_dir`].
    #[serde(default)]
    pub natives: Vec<NativeJar>,
    /// Where the natives are unpacked, under `versions/` (`<base id>/natives`); `None`: nothing to unpack (the
    /// game's LWJGL 3 loads its natives from the classpath).
    #[serde(default)]
    pub natives_dir: Option<String>,
    /// Mojang's log4j configuration, under `assets/` (`log_configs/<id>`), only for a version whose log4j is one
    /// of the vulnerable ones (before 2.17.1, CVE-2021-44228): its file turns the message lookups off. The JVM
    /// argument is in `jvm_args` with `${log_config_path}`.
    #[serde(default)]
    pub log_config: Option<LibraryFile>,
    /// The value of `${game_assets}` as a template: empty = `${assets_root}`; `${assets_root}/virtual/legacy`
    /// for a virtual index (1.6 to 1.7.2); `${game_directory}/resources` for a pre-1.6 index (the game reads its
    /// sounds from there). Set by the install, which reads the index.
    #[serde(default)]
    pub game_assets: String,
    /// A pre-1.6 index's tree under `assets/` (`virtual/pre-1.6`) that every start copies into the game
    /// folder's `resources/` ([`crate::assets::fill_resources`]).
    #[serde(default)]
    pub resources: Option<String>,
    /// Files under `libraries/` the loader needs but that are not on the classpath: NeoForge's universal jar and its
    /// patched client jar, which FML finds under `-DlibraryDirectory` itself (`crate::neoforge`). Checked as the
    /// libraries are (`instance::verify`); the patched jar has no URL (a repair reinstalls, which patches it again).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loader_files: Vec<LibraryFile>,
    /// The game's own jar on the classpath in place of [`ResolvedVersion::client`], under `versions/`: Mojang's client
    /// jar with an imported instance's jar mods merged over it (`crate::mmc`), built by the install (no URL; a repair
    /// reinstalls, which builds it again). Checked as the libraries are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_jar: Option<LibraryFile>,
}

/// One natives jar and what its unpacking leaves out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeJar {
    pub file: LibraryFile,
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// The JVM arguments Mojang's launcher gives a version of the old format (it has no `arguments.jvm`). The legacy
/// merge sort: Alpha's chunk sorter breaks the Java 7+ sort's contract and the game stops with "Comparison method
/// violates its general contract!" (a1.0.4 under the Fabric loader, the second test machine); Ornithe's vanilla JSONs
/// carry the same flag.
pub const LEGACY_JVM_ARGS: [&str; 6] = [
    "-Djava.library.path=${natives_directory}",
    "-Djava.util.Arrays.useLegacyMergeSort=true",
    "-Dminecraft.launcher.brand=${launcher_name}",
    "-Dminecraft.launcher.version=${launcher_version}",
    "-cp",
    "${classpath}",
];

/// The Java of a version JSON without `javaVersion`, as Mojang's launcher chooses it: Java 8.
pub fn legacy_java() -> JavaReq {
    JavaReq {
        component: "jre-legacy".into(),
        major_version: 8,
    }
}

/// Old version JSONs still name Mojang's former hosts; the same paths are served by the hosts the launcher
/// allows (`piston-data`, `piston-meta`; checked), and every file is checked by its hash anyway.
pub fn official_url(url: &str) -> String {
    for (old, new) in [
        (
            "https://launcher.mojang.com/",
            "https://piston-data.mojang.com/",
        ),
        (
            "https://launchermeta.mojang.com/",
            "https://piston-meta.mojang.com/",
        ),
    ] {
        if let Some(rest) = url.strip_prefix(old) {
            return format!("{new}{rest}");
        }
    }
    url.to_string()
}

/// Whether `version` (log4j's `2.8.1`, `2.0-beta9`) is before 2.17.1, the first without the lookup holes.
fn log4j_vulnerable(version: &str) -> bool {
    let nums: Vec<u32> = version
        .split(|c: char| !c.is_ascii_digit())
        .take(3)
        .map(|p| p.parse().unwrap_or(0))
        .collect();
    let v = |i: usize| nums.get(i).copied().unwrap_or(0);
    (v(0), v(1), v(2)) < (2, 17, 1)
}

/// `group:artifact:version[:classifier][@ext]` to its repository path.
pub fn maven_path(coord: &str) -> Result<String> {
    let bad = || Error::BadData(format!("invalid maven coordinate: {coord:?}"));
    let (main, ext) = match coord.split_once('@') {
        Some((m, e)) => (m, e),
        None => (coord, "jar"),
    };
    let parts: Vec<&str> = main.split(':').collect();
    if !(3..=4).contains(&parts.len()) || ext.is_empty() || parts.iter().any(|p| p.is_empty()) {
        return Err(bad());
    }
    let (group, artifact, version) = (parts[0], parts[1], parts[2]);
    let mut file = format!("{artifact}-{version}");
    if let Some(c) = parts.get(3) {
        file.push('-');
        file.push_str(c);
    }
    Ok(format!(
        "{}/{artifact}/{version}/{file}.{ext}",
        group.replace('.', "/")
    ))
}

pub fn resolve(
    base: &VersionJson,
    child: Option<&VersionJson>,
    env: &Env,
) -> Result<ResolvedVersion> {
    let legacy = base.arguments.is_none();
    if legacy && base.minecraft_arguments.is_none() {
        return Err(Error::Unsupported(format!(
            "version {} has neither arguments nor minecraftArguments",
            base.id
        )));
    }
    let missing = |what: &str| Error::BadData(format!("version {} has no {what}", base.id));

    // Client jar, stored as versions/<base id>/<base id>.jar.
    let dl = &base
        .downloads
        .as_ref()
        .ok_or_else(|| missing("downloads"))?
        .client;
    // The id becomes a folder, a file name and a classpath entry.
    let id = safe_segment(&base.id)?;
    let client_rel = format!("{id}/{id}.jar");
    safe_join(Path::new("versions"), &client_rel)?;
    let client = LibraryFile {
        rel_path: client_rel,
        url: official_url(&dl.url),
        hash: Some(Hash::Sha1(dl.sha1.to_ascii_lowercase())),
        size: Some(dl.size),
    };

    // Libraries: base first, then child; a child entry replaces a base entry with
    // the same group:artifact:classifier (natives of other classifiers stay).
    // An old JSON may list one file twice (b1.7.3's jinput-platform): the second is left out.
    let mut libs: Vec<(String, LibraryFile)> = Vec::new();
    let mut natives: Vec<NativeJar> = Vec::new();
    let mut child_natives = false;
    let mut log4j: Option<String> = None;
    for (i, v) in [Some(base), child].into_iter().flatten().enumerate() {
        for lib in &v.libraries {
            if !allowed(lib.rules.as_deref(), env) {
                continue;
            }
            if let Some(n) = native_jar(lib, env)?
                && !natives.iter().any(|x| x.file.rel_path == n.file.rel_path)
            {
                safe_join(Path::new("libraries"), &n.file.rel_path)?;
                child_natives |= i > 0;
                natives.push(n);
            }
            if lib.name.starts_with("org.apache.logging.log4j:log4j-core:") {
                log4j = lib.name.split(':').nth(2).map(str::to_string);
            }
            // A maven natives library (no `downloads`) is its natives jar only.
            if lib.natives.is_some() && lib.downloads.is_none() {
                continue;
            }
            let Some(file) = library_file(lib)? else {
                continue;
            };
            safe_join(Path::new("libraries"), &file.rel_path)?;
            if libs.iter().any(|(_, f)| f.rel_path == file.rel_path) {
                continue;
            }
            let key = dedup_key(&lib.name);
            if i > 0 {
                libs.retain(|(k, _)| *k != key);
            }
            libs.push((key, file));
        }
    }

    // Linux ARM64: LWJGL 3's natives come from Maven Central's arm64 jars (crate::arm64); a no-op elsewhere.
    let mut libraries: Vec<LibraryFile> = libs.into_iter().map(|(_, f)| f).collect();
    crate::arm64::patch_libraries(&mut libraries);
    crate::arm64::patch_old(&mut libraries, &mut natives);

    let (mut jvm_args, mut game_args, mut user_jvm) = match &base.arguments {
        Some(a) => (
            args::resolve(&a.jvm, env),
            args::resolve(&a.game, env),
            args::resolve(&a.default_user_jvm, env),
        ),
        None => (
            LEGACY_JVM_ARGS.iter().map(|a| (*a).to_string()).collect(),
            (base.minecraft_arguments.as_deref().unwrap_or_default())
                .split_whitespace()
                .map(str::to_string)
                .collect(),
            Vec::new(),
        ),
    };
    let log_config = match (
        base.logging.as_ref().and_then(|l| l.client.as_ref()),
        &log4j,
    ) {
        (Some(c), Some(v)) if log4j_vulnerable(v) => {
            let rel_path = format!("log_configs/{}", safe_segment(&c.file.id)?);
            jvm_args.insert(0, c.argument.replace("${path}", "${log_config_path}"));
            Some(LibraryFile {
                rel_path,
                url: official_url(&c.file.url),
                hash: Some(Hash::Sha1(c.file.sha1.to_ascii_lowercase())),
                size: Some(c.file.size),
            })
        }
        _ => None,
    };
    if let Some(c) = child.and_then(|c| c.arguments.as_ref()) {
        jvm_args.extend(args::resolve(&c.jvm, env));
        game_args.extend(args::resolve(&c.game, env));
        user_jvm.extend(args::resolve(&c.default_user_jvm, env));
    }
    user_jvm.retain(|a| !a.starts_with("-Xmx") && !a.starts_with("-Xms"));

    let main_class = child
        .and_then(|c| c.main_class.clone())
        .or_else(|| base.main_class.clone())
        .ok_or_else(|| missing("mainClass"))?;
    Ok(ResolvedVersion {
        id: child.map_or_else(|| base.id.clone(), |c| c.id.clone()),
        kind: base.kind.clone(),
        main_class,
        client,
        libraries,
        asset_index: child
            .and_then(|c| c.asset_index.clone())
            .or_else(|| base.asset_index.clone())
            .map(|mut a| {
                a.url = official_url(&a.url);
                a
            })
            .ok_or_else(|| missing("assetIndex"))?,
        java: child
            .and_then(|c| c.java_version.clone())
            .or_else(|| base.java_version.clone())
            .unwrap_or_else(legacy_java),
        jvm_args,
        game_args,
        default_user_jvm: user_jvm,
        legacy,
        // A loader's own natives (Legacy Fabric's, Babric's LWJGL) in a folder of their own: the vanilla game of the
        // same version keeps its folder (both unpacked at once would rebuild each other's).
        natives_dir: match child {
            _ if natives.is_empty() => None,
            Some(c) if child_natives => Some(format!("{id}/natives-{}", safe_segment(&c.id)?)),
            _ => Some(format!("{id}/natives")),
        },
        natives,
        log_config,
        game_assets: String::new(),
        resources: None,
        loader_files: Vec::new(),
        game_jar: None,
    })
}

/// The natives jar of `lib` for this OS (`natives.linux`, `${arch}` = 64), from `downloads.classifiers`.
fn native_jar(lib: &Library, env: &Env) -> Result<Option<NativeJar>> {
    let Some(classifier) = lib.natives.as_ref().and_then(|n| n.get(env.os)) else {
        return Ok(None);
    };
    let classifier = classifier.replace("${arch}", "64");
    let Some(a) = (lib.downloads.as_ref()).and_then(|d| d.classifiers.get(&classifier)) else {
        // A maven library without `downloads` (Legacy Fabric's LWJGL): the classifier's jar beside it, its hash the
        // checksum file the maven publishes (at install).
        if lib.downloads.is_none()
            && let Some(base) = &lib.url
        {
            let rel_path = maven_path(&format!("{}:{classifier}", lib.name))?;
            return Ok(Some(NativeJar {
                file: LibraryFile {
                    url: format!("{}/{rel_path}", base.trim_end_matches('/')),
                    rel_path,
                    hash: None,
                    size: None,
                },
                exclude: lib.extract.clone().unwrap_or_default().exclude,
            }));
        }
        // Mojang lists a classifier for an OS it has no file for (b1.7.3's osx-only nightly is ruled out first).
        return Ok(None);
    };
    Ok(Some(NativeJar {
        file: LibraryFile {
            rel_path: a.path.clone(),
            url: official_url(&a.url),
            hash: Some(Hash::Sha1(a.sha1.to_ascii_lowercase())),
            size: Some(a.size),
        },
        exclude: lib.extract.clone().unwrap_or_default().exclude,
    }))
}

/// `group:artifact:classifier-or-empty`, version and extension ignored.
fn dedup_key(name: &str) -> String {
    let main = name.split('@').next().unwrap_or(name);
    let mut p = main.split(':');
    let group = p.next().unwrap_or("");
    let artifact = p.next().unwrap_or("");
    let classifier = p.nth(1).unwrap_or("");
    format!("{group}:{artifact}:{classifier}")
}

/// The file of one library, or `None` when it has nothing to download for us.
pub(crate) fn library_file(lib: &Library) -> Result<Option<LibraryFile>> {
    if let Some(d) = &lib.downloads {
        return Ok(d.artifact.as_ref().map(|a| LibraryFile {
            rel_path: a.path.clone(),
            url: official_url(&a.url),
            hash: Some(Hash::Sha1(a.sha1.to_ascii_lowercase())),
            size: Some(a.size),
        }));
    }
    let base_url = lib
        .url
        .as_deref()
        .ok_or_else(|| Error::BadData(format!("library {} has no download source", lib.name)))?;
    let rel_path = maven_path(&lib.name)?;
    Ok(Some(LibraryFile {
        url: format!("{}/{rel_path}", base_url.trim_end_matches('/')),
        rel_path,
        // Strongest published digest wins.
        hash: if let Some(h) = &lib.sha512 {
            Some(Hash::Sha512(h.to_ascii_lowercase()))
        } else if let Some(h) = &lib.sha256 {
            Some(Hash::Sha256(h.to_ascii_lowercase()))
        } else {
            lib.sha1
                .as_ref()
                .map(|h| Hash::Sha1(h.to_ascii_lowercase()))
        },
        size: lib.size,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::{Error, PathError};
    use std::collections::HashMap;

    const BASE: &[u8] = include_bytes!("../../tests/fixtures/26.3.json");
    const FABRIC: &[u8] = include_bytes!("../../tests/fixtures/fabric-26.3-0.20.1.json");

    fn env() -> Env {
        Env::linux(HashMap::new())
    }
    fn base() -> VersionJson {
        serde_json::from_slice(BASE).unwrap()
    }
    fn fabric() -> VersionJson {
        serde_json::from_slice(FABRIC).unwrap()
    }
    fn count(r: &ResolvedVersion, ga: &str) -> usize {
        r.libraries
            .iter()
            .filter(|l| l.rel_path.starts_with(&format!("{ga}/")))
            .count()
    }

    #[test]
    fn maven_path_basic_and_classifier() {
        assert_eq!(
            maven_path("org.ow2.asm:asm:9.10.1").unwrap(),
            "org/ow2/asm/asm/9.10.1/asm-9.10.1.jar"
        );
        assert_eq!(
            maven_path("org.lwjgl:lwjgl:3.4.3:natives-linux").unwrap(),
            "org/lwjgl/lwjgl/3.4.3/lwjgl-3.4.3-natives-linux.jar"
        );
        assert_eq!(maven_path("a.b:c:1@zip").unwrap(), "a/b/c/1/c-1.zip");
        for bad in ["", "a:b", "a:b:", "a:b:c:d:e", "a::c"] {
            assert!(matches!(maven_path(bad), Err(Error::BadData(_))), "{bad}");
        }
    }

    #[test]
    fn resolve_vanilla_fixture() {
        let r = resolve(&base(), None, &env()).unwrap();
        assert_eq!(r.id, "26.3");
        assert_eq!(r.kind, "release");
        assert_eq!(r.main_class, "net.minecraft.client.main.Main");
        assert_eq!(r.java.major_version, 25);
        assert_eq!(r.asset_index.id, "34");
        assert_eq!(r.client.rel_path, "26.3/26.3.jar");
        assert!(r.client.url.starts_with("https://"));
        assert_eq!(
            r.client.hash,
            Some(Hash::Sha1(
                "e877b6a07acd633fb3bb475002175cec036e7b87".into()
            ))
        );
        assert!(!r.libraries.is_empty());
        assert!(r.libraries.len() < 114);
        for l in &r.libraries {
            for other in ["natives-windows", "natives-macos"] {
                assert!(!l.rel_path.contains(other), "{}", l.rel_path);
            }
            assert!(l.hash.is_some() && l.size.is_some());
        }
        assert!(
            r.libraries
                .iter()
                .any(|l| l.rel_path.contains("natives-linux"))
        );
        assert!(r.jvm_args.contains(&"-cp".to_string()));
        assert!(r.game_args.contains(&"--username".to_string()));
    }

    #[test]
    fn default_user_jvm_drops_heap_flags() {
        let r = resolve(&base(), None, &env()).unwrap();
        assert!(
            r.default_user_jvm
                .contains(&"-XX:+UseCompactObjectHeaders".to_string())
        );
        assert!(r.default_user_jvm.contains(&"-XX:+UseZGC".to_string()));
        assert!(
            !r.default_user_jvm
                .iter()
                .any(|a| a.starts_with("-Xmx") || a.starts_with("-Xms"))
        );
    }

    #[test]
    fn resolve_fabric_overrides_main_class_and_dedups() {
        let r = resolve(&base(), Some(&fabric()), &env()).unwrap();
        assert_eq!(
            r.main_class,
            "net.fabricmc.loader.impl.launch.knot.KnotClient"
        );
        assert_eq!(r.id, "fabric-loader-0.20.1-26.3");
        assert_eq!(r.client.rel_path, "26.3/26.3.jar");
        assert_eq!(count(&r, "org/ow2/asm/asm"), 1);
        assert!(
            r.libraries
                .iter()
                .any(|l| l.rel_path.starts_with("net/fabricmc/fabric-loader/"))
        );
        let asm = r
            .libraries
            .iter()
            .find(|l| l.rel_path == "org/ow2/asm/asm/9.10.1/asm-9.10.1.jar")
            .unwrap();
        assert_eq!(
            asm.url,
            "https://maven.fabricmc.net/org/ow2/asm/asm/9.10.1/asm-9.10.1.jar"
        );
        assert_eq!(
            asm.hash,
            Some(Hash::Sha512(
                "8db6efa37d4d569bf2b95d90931b8064f87ed928d20bbf8d8e7fa6182e9a11d32e6a2cc034a3d173a38ee70ce2ea9f20f52f9d8730d9401d2bc6060674c18928".into()
            ))
        );
        // Carried over from the base.
        assert_eq!(r.java.major_version, 25);
        assert_eq!(r.asset_index.id, "34");
        assert_eq!(
            r.client.hash,
            Some(Hash::Sha1(
                "e877b6a07acd633fb3bb475002175cec036e7b87".into()
            ))
        );
        assert_eq!(
            r.client.url,
            resolve(&base(), None, &env()).unwrap().client.url
        );
        assert!(r.jvm_args.contains(&"-cp".to_string()));
        assert!(r.jvm_args.contains(&"-XX:-UseBASE64Intrinsics".to_string()));
    }

    #[test]
    fn child_replaces_base_library_with_other_version_but_keeps_natives() {
        let mut v: serde_json::Value = serde_json::from_slice(BASE).unwrap();
        v["libraries"].as_array_mut().unwrap().push(serde_json::json!({
            "name": "org.ow2.asm:asm:9.0",
            "downloads": {"artifact": {"path": "org/ow2/asm/asm/9.0/asm-9.0.jar", "sha1": "00", "size": 1, "url": "https://libraries.minecraft.net/x.jar"}}
        }));
        let b: VersionJson = serde_json::from_value(v).unwrap();
        let plain = resolve(&b, None, &env()).unwrap();
        assert_eq!(count(&plain, "org/ow2/asm/asm"), 1);
        let r = resolve(&b, Some(&fabric()), &env()).unwrap();
        assert_eq!(count(&r, "org/ow2/asm/asm"), 1);
        assert!(
            r.libraries
                .iter()
                .any(|l| l.rel_path.contains("asm-9.10.1.jar"))
        );
        assert!(
            !r.libraries
                .iter()
                .any(|l| l.rel_path.contains("asm-9.0.jar"))
        );
        // Natives of the base survive.
        assert!(
            r.libraries
                .iter()
                .any(|l| l.rel_path.contains("natives-linux"))
        );
    }

    #[test]
    fn rejects_library_path_traversal() {
        let mut v: serde_json::Value = serde_json::from_slice(BASE).unwrap();
        v["libraries"][0]["downloads"]["artifact"]["path"] = "../../evil.jar".into();
        let b: VersionJson = serde_json::from_value(v).unwrap();
        let err = resolve(&b, None, &env()).unwrap_err();
        assert!(matches!(err, Error::Path(PathError::ParentDir)), "{err:?}");
    }

    #[test]
    fn rejects_a_version_without_any_arguments() {
        let mut v: serde_json::Value = serde_json::from_slice(BASE).unwrap();
        v.as_object_mut().unwrap().remove("arguments");
        let b: VersionJson = serde_json::from_value(v).unwrap();
        match resolve(&b, None, &env()).unwrap_err() {
            Error::Unsupported(m) => {
                assert_eq!(
                    m,
                    "version 26.3 has neither arguments nor minecraftArguments"
                )
            }
            e => panic!("{e:?}"),
        }
    }

    #[test]
    fn rejects_maven_derived_traversal() {
        for name in ["a:b:..", "x:../..:1", "../x:b:1"] {
            let mut c = fabric();
            let lib: Library = serde_json::from_value(serde_json::json!({
                "name": name, "url": "https://maven.fabricmc.net/"
            }))
            .unwrap();
            c.libraries.push(lib);
            let err = resolve(&base(), Some(&c), &env()).unwrap_err();
            assert!(matches!(err, Error::Path(_)), "{name}: {err:?}");
        }
    }

    #[test]
    fn hash_preference_sha512_sha256_sha1() {
        let mk = |extra: serde_json::Value| {
            let mut j = serde_json::json!({"name": "a:b:1", "url": "https://m/"});
            j.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            library_file(&serde_json::from_value(j).unwrap())
                .unwrap()
                .unwrap()
                .hash
        };
        assert_eq!(
            mk(serde_json::json!({"sha1":"A","sha256":"B"})),
            Some(Hash::Sha256("b".into()))
        );
        assert_eq!(
            mk(serde_json::json!({"sha1":"A"})),
            Some(Hash::Sha1("a".into()))
        );
        assert_eq!(mk(serde_json::json!({})), None);
    }

    fn old(name: &str) -> ResolvedVersion {
        let bytes = match name {
            "b1.7.3" => &include_bytes!("../../tests/fixtures/b1.7.3.json")[..],
            "a1.2.6" => &include_bytes!("../../tests/fixtures/a1.2.6.json")[..],
            "1.7.10" => &include_bytes!("../../tests/fixtures/1.7.10.json")[..],
            _ => &include_bytes!("../../tests/fixtures/1.12.2.json")[..],
        };
        let v: VersionJson = serde_json::from_slice(bytes).unwrap();
        resolve(&v, None, &env()).unwrap()
    }

    /// The old format on Mojang's real JSONs: `minecraftArguments` split at spaces, the launcher's default JVM
    /// arguments, Java 8, the LWJGL 2 and JInput natives for Linux only (once each, never on the classpath), old
    /// hosts moved to the allowed ones.
    #[test]
    fn old_versions_resolve_from_mojangs_json() {
        for id in ["b1.7.3", "a1.2.6"] {
            let r = old(id);
            assert!(r.legacy, "{id}");
            assert_eq!(r.main_class, "net.minecraft.launchwrapper.Launch");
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
            assert_eq!(r.jvm_args, LEGACY_JVM_ARGS);
            assert_eq!(r.java, legacy_java());
            assert_eq!(r.asset_index.id, "pre-1.6");
            assert!(
                r.asset_index
                    .url
                    .starts_with("https://piston-meta.mojang.com/v1/packages/")
            );
            assert!(
                r.client
                    .url
                    .starts_with("https://piston-data.mojang.com/v1/objects/")
            );
            let natives: Vec<&str> = r.natives.iter().map(|n| n.file.rel_path.as_str()).collect();
            if crate::arm64::ACTIVE {
                // ARM64: the one Legacy Fabric LWJGL 2 natives jar replaces Mojang's x86_64 pair (crate::arm64).
                assert_eq!(
                    natives,
                    [
                        "org/lwjgl/lwjgl/lwjgl-platform/2.9.4+legacyfabric.18/lwjgl-platform-2.9.4+legacyfabric.18-natives-linux.jar"
                    ],
                    "{id}"
                );
            } else {
                assert_eq!(
                    natives,
                    [
                        "org/lwjgl/lwjgl/lwjgl-platform/2.9.0/lwjgl-platform-2.9.0-natives-linux.jar",
                        "net/java/jinput/jinput-platform/2.0.5/jinput-platform-2.0.5-natives-linux.jar"
                    ],
                    "{id}"
                );
            }
            assert!(r.natives.iter().all(|n| n.exclude == ["META-INF/"]));
            assert_eq!(
                r.natives_dir.as_deref(),
                Some(format!("{id}/natives").as_str())
            );
            // The osx-only nightly is ruled out; no natives jar on the classpath.
            assert!(
                r.libraries
                    .iter()
                    .all(|l| !l.rel_path.contains("nightly") && !l.rel_path.contains("natives"))
            );
            assert!(
                r.libraries
                    .iter()
                    .any(|l| l.rel_path.contains(if crate::arm64::ACTIVE {
                        "lwjgl-2.9.4+legacyfabric.18.jar"
                    } else {
                        "lwjgl-2.9.0.jar"
                    }))
            );
            assert_eq!(r.log_config, None, "{id} has no log4j");
        }
        let r = old("1.12.2");
        assert!(r.legacy);
        assert_eq!(r.main_class, "net.minecraft.client.main.Main");
        assert!(
            r.game_args
                .windows(2)
                .any(|w| w == ["--assetIndex", "${assets_index_name}"])
        );
        assert_eq!(r.java.major_version, 8);
        let natives: Vec<&str> = r.natives.iter().map(|n| n.file.rel_path.as_str()).collect();
        if crate::arm64::ACTIVE {
            assert_eq!(
                natives,
                [
                    "org/lwjgl/lwjgl/lwjgl-platform/2.9.4+legacyfabric.18/lwjgl-platform-2.9.4+legacyfabric.18-natives-linux.jar"
                ]
            );
        } else {
            assert_eq!(
                natives,
                [
                    "org/lwjgl/lwjgl/lwjgl-platform/2.9.4-nightly-20150209/lwjgl-platform-2.9.4-nightly-20150209-natives-linux.jar",
                    "net/java/jinput/jinput-platform/2.0.5/jinput-platform-2.0.5-natives-linux.jar",
                    "com/mojang/text2speech/1.10.3/text2speech-1.10.3-natives-linux.jar"
                ]
            );
        }
        // text2speech is listed twice (plain and with natives): one classpath entry.
        assert_eq!(
            r.libraries
                .iter()
                .filter(|l| l.rel_path.ends_with("text2speech-1.10.3.jar"))
                .count(),
            1
        );
        // log4j 2.8.1: Mojang's configuration without the lookups, its argument first.
        let log = r.log_config.as_ref().unwrap();
        assert_eq!(log.rel_path, "log_configs/client-1.12.xml");
        assert!(log.url.starts_with("https://piston-data.mojang.com/"));
        assert_eq!(
            r.jvm_args[0],
            "-Dlog4j.configurationFile=${log_config_path}"
        );
        let r = old("1.7.10");
        assert!(
            r.game_args
                .windows(2)
                .any(|w| w == ["--userProperties", "${user_properties}"])
        );
        assert_eq!(
            r.log_config.as_ref().unwrap().rel_path,
            "log_configs/client-1.7.xml"
        );
        // twitch-platform is disallowed on Linux, twitch-external-platform is windows only.
        assert!(
            r.natives
                .iter()
                .all(|n| !n.file.rel_path.contains("twitch"))
        );
    }

    /// A new version keeps its format: no natives to unpack, no log4j file, Java from its JSON.
    #[test]
    fn new_versions_are_not_legacy() {
        let r = resolve(&base(), Some(&fabric()), &env()).unwrap();
        assert!(!r.legacy);
        assert!(r.natives.is_empty() && r.natives_dir.is_none());
        assert_eq!(r.log_config, None);
        assert!(!r.jvm_args.iter().any(|a| a.contains("log4j")));
    }

    #[test]
    fn log4j_versions_and_hosts() {
        assert!(log4j_vulnerable("2.0-beta9"));
        assert!(log4j_vulnerable("2.8.1"));
        assert!(log4j_vulnerable("2.17.0"));
        assert!(!log4j_vulnerable("2.17.1"));
        assert!(!log4j_vulnerable("2.24.1"));
        assert_eq!(
            official_url("https://launcher.mojang.com/v1/objects/ab/client.jar"),
            "https://piston-data.mojang.com/v1/objects/ab/client.jar"
        );
        assert_eq!(
            official_url("https://launchermeta.mojang.com/v1/packages/ab/pre-1.6.json"),
            "https://piston-meta.mojang.com/v1/packages/ab/pre-1.6.json"
        );
        // Only the scheme and host at the start: nothing else is touched.
        assert_eq!(
            official_url("https://example.com/https://launcher.mojang.com/x"),
            "https://example.com/https://launcher.mojang.com/x"
        );
    }

    /// Old markers (written before these fields) still read.
    #[test]
    fn a_resolved_version_without_the_new_fields_reads() {
        let mut v = serde_json::to_value(resolve(&base(), None, &env()).unwrap()).unwrap();
        let o = v.as_object_mut().unwrap();
        for k in [
            "legacy",
            "natives",
            "natives_dir",
            "log_config",
            "game_assets",
            "resources",
        ] {
            o.remove(k);
        }
        let r: ResolvedVersion = serde_json::from_value(v).unwrap();
        assert!(!r.legacy && r.natives.is_empty() && r.game_assets.is_empty());
    }
}
