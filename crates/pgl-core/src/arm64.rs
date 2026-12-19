//! Linux ARM64 (aarch64): the second sources Mojang does not cover (decisions).
//!
//! Mojang's runtime index has no `linux-arm64` Java and the version JSONs name x86_64 natives only
//! (26.3: `natives-linux`, LWJGL 3.4.3). On an aarch64 build the launcher therefore
//! * installs Eclipse Temurin (JRE, Adoptium) instead of Mojang's runtime,
//! * swaps every LWJGL 3 `natives-linux` jar for the official `natives-linux-arm64` jar of the same version
//!   from Maven Central (a MultiMC/Prism patch's `<module>-natives-linux` artifacts likewise; such a patch's own
//!   `linux-arm64` natives, BTA's, are taken as it lists them: `crate::mojang::rules`), and
//! * gives old versions (LWJGL 2: vanilla, Legacy Fabric, Babric) Legacy Fabric's LWJGL 2.9.4 build with aarch64
//!   natives.
//!
//! Every file this module names is pinned here (sha256 / sha1 and size, read from the vendors' APIs by `scripts/arm64-lock.py` and
//! reviewed by a human); the APIs are never asked at run time. On any other CPU nothing in this module acts.

use crate::download::Hash;
use crate::mojang::resolve::{LibraryFile, NativeJar};

/// True on the CPU this build runs on: Linux aarch64.
pub const ACTIVE: bool = cfg!(all(target_os = "linux", target_arch = "aarch64"));

/// Mojang's arch name for rule matching (`os.arch`): only `x86` appears in real rules, so the exact word matters
/// little; it is kept honest.
pub const MOJANG_ARCH: &str = if ACTIVE { "arm64" } else { "x86_64" };

/// A pinned Temurin JRE tarball.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Temurin {
    pub feature: u32,
    pub release: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
}

/// Temurin JRE, linux aarch64, latest GA of each feature release.
const TEMURIN: &[Temurin] = &[
    Temurin {
        feature: 8,
        release: "jdk8u514-b01",
        url: "https://github.com/adoptium/temurin8-binaries/releases/download/jdk8u514-b01/OpenJDK8U-jre_aarch64_linux_hotspot_8u514b01.tar.gz",
        sha256: "5669548cd06075421e2c1f8c9e9430f4f5c25179f1a72ed3bb25358f8070ad74",
        size: 40863337,
    },
    Temurin {
        feature: 17,
        release: "jdk-17.0.21.1+2",
        url: "https://github.com/adoptium/temurin17-binaries/releases/download/jdk-17.0.21.1%2B2/OpenJDK17U-jre_aarch64_linux_hotspot_17.0.21.1_2.tar.gz",
        sha256: "ed968eb2cde06ba38c3d957956cab7faced9181aaeebed4904f89e2e6efa8d11",
        size: 46121315,
    },
    Temurin {
        feature: 21,
        release: "jdk-21.0.13.1+2",
        url: "https://github.com/adoptium/temurin21-binaries/releases/download/jdk-21.0.13.1%2B2/OpenJDK21U-jre_aarch64_linux_hotspot_21.0.13.1_2.tar.gz",
        sha256: "52bc58323d9266538a6361a3cf8365fc1186dd9510d7f33f623681c4aabb7e72",
        size: 51283573,
    },
    Temurin {
        feature: 25,
        release: "jdk-25.0.5.1+2",
        url: "https://github.com/adoptium/temurin25-binaries/releases/download/jdk-25.0.5.1%2B2/OpenJDK25U-jre_aarch64_linux_hotspot_25.0.5.1_2.tar.gz",
        sha256: "c6161dcfb365024fbfbcda265343d562d6f821c78dd8e7aeaeaf294893f6ff8b",
        size: 60526698,
    },
];

/// The Temurin build that serves Mojang's `majorVersion`: the same feature release, or the next LTS up
/// (Mojang's Java 16 runtime, `java-runtime-alpha`, becomes 17).
pub fn temurin_for(major: u32) -> Option<&'static Temurin> {
    TEMURIN.iter().find(|t| t.feature >= major.max(8))
}

impl Temurin {
    /// A 40-hex id for the runtime folder (the layout names a runtime by a sha1-shaped id): the start of the
    /// tarball's sha256, so a new pinned build is a new folder.
    pub fn folder_id(&self) -> String {
        self.sha256[..40].to_string()
    }
}

const MAVEN_CENTRAL: &str = "https://repo1.maven.org/maven2";

/// LWJGL 3 `natives-linux-arm64` jars (Maven Central): module, version, sha1 of the jar, size. Every LWJGL 3 Mojang's
/// version JSONs name on Linux (`scripts/arm64-lock.py`): 3.2.3 for 1.13-1.18.2 (in place of 3.1.6/3.2.1/3.2.2, which
/// have no arm64 build: [`LWJGL323_CLASSES`]), 3.3.1 (1.19-1.20.1), 3.3.2 (1.20.2-1.20.4), 3.3.3 (1.20.5-1.21.11),
/// 3.4.1 (26.1-26.2), 3.4.3 (26.3, and 26.4's `3.4.3-mojang`).
const LWJGL3: &[(&str, &str, &str, u64)] = &[
    (
        "lwjgl",
        "3.2.3",
        "368463bfc8ba25fa68a89a16ee535f0a229e86bc",
        51148,
    ),
    (
        "lwjgl-glfw",
        "3.2.3",
        "05149002edd12c9a7f62fb053d0ca8ea05a45f83",
        141559,
    ),
    (
        "lwjgl-jemalloc",
        "3.2.3",
        "bbc0a4672f5589e868ce3883da5a0c0b86e5b6ee",
        148807,
    ),
    (
        "lwjgl-openal",
        "3.2.3",
        "bc72c90b6feaa303ca838b138e1b9f679a66139c",
        554810,
    ),
    (
        "lwjgl-opengl",
        "3.2.3",
        "aceb5d9ca264beed6d41c87e001632491dae165f",
        58109,
    ),
    (
        "lwjgl-stb",
        "3.2.3",
        "ed533966d44fa24df4ab92c34e18b18e2b1afb7f",
        181213,
    ),
    (
        "lwjgl-tinyfd",
        "3.2.3",
        "bfc7be38fdc64f502b667fe2177db2ca8fd628cd",
        34992,
    ),
    (
        "lwjgl",
        "3.3.1",
        "b597401014acb7196c76d97e15a6288f54f1f692",
        86308,
    ),
    (
        "lwjgl-glfw",
        "3.3.1",
        "513eb39b866d0fe131a18d5c517087805433b029",
        112350,
    ),
    (
        "lwjgl-jemalloc",
        "3.3.1",
        "c6606e57db075ad218a2e78d2416c159a53b6a0c",
        157996,
    ),
    (
        "lwjgl-openal",
        "3.3.1",
        "cf4e303257e82981b8b2e31bba3d7f8f7b8f42b2",
        470743,
    ),
    (
        "lwjgl-opengl",
        "3.3.1",
        "1c528fb258a6e63e8fceb4482d8db0f3af10a634",
        57908,
    ),
    (
        "lwjgl-stb",
        "3.3.1",
        "8e8348a1813aad7f30aaf75ea197151ebb7beba9",
        205491,
    ),
    (
        "lwjgl-tinyfd",
        "3.3.1",
        "964f628b7a82fd909def086c0dd9a4b84bb259ae",
        42654,
    ),
    (
        "lwjgl",
        "3.3.2",
        "8bd89332c90a90e6bc4aa997a25c05b7db02c90a",
        90795,
    ),
    (
        "lwjgl-glfw",
        "3.3.2",
        "bc49e64bae0f7ff103a312ee8074a34c4eb034c7",
        120168,
    ),
    (
        "lwjgl-jemalloc",
        "3.3.2",
        "5249f18a9ae20ea86c5816bc3107a888ce7a17d2",
        206402,
    ),
    (
        "lwjgl-openal",
        "3.3.2",
        "22408980cc579709feaf9acb807992d3ebcf693f",
        590865,
    ),
    (
        "lwjgl-opengl",
        "3.3.2",
        "bb9eb56da6d1d549d6a767218e675e36bc568eb9",
        58627,
    ),
    (
        "lwjgl-stb",
        "3.3.2",
        "11a380c37b0f03cb46db235e064528f84d736ff7",
        207419,
    ),
    (
        "lwjgl-tinyfd",
        "3.3.2",
        "93f8c5bc1984963cd79109891fb5a9d1e580373e",
        43381,
    ),
    (
        "lwjgl",
        "3.3.3",
        "f35d8b6ffe1ac1e3a5eb1d4e33de80f044ad5fd8",
        91294,
    ),
    (
        "lwjgl-freetype",
        "3.3.3",
        "498965aac06c4a0d42df1fbef6bacd05bde7f974",
        1093516,
    ),
    (
        "lwjgl-glfw",
        "3.3.3",
        "492a0f11f85b85899a6568f07511160c1b87cd38",
        122159,
    ),
    (
        "lwjgl-jemalloc",
        "3.3.3",
        "eff8b86798191192fe2cba2dc2776109f30c239d",
        209315,
    ),
    (
        "lwjgl-openal",
        "3.3.3",
        "ad8f302118a65bb8d615f8a2a680db58fb8f835e",
        592963,
    ),
    (
        "lwjgl-opengl",
        "3.3.3",
        "2096f6b94b2d68745d858fbfe53aacf5f0c8074c",
        58625,
    ),
    (
        "lwjgl-stb",
        "3.3.3",
        "ddc177afc2be1ee8d93684b11363b80589a13fe1",
        207418,
    ),
    (
        "lwjgl-tinyfd",
        "3.3.3",
        "2823a8c955c758d0954d282888075019ef99cec7",
        43864,
    ),
    (
        "lwjgl",
        "3.4.1",
        "46883f3b622d8b4d7f27b627ca3360cda3db0e0e",
        120615,
    ),
    (
        "lwjgl-glfw",
        "3.4.1",
        "e5e87034c47118960746077dba46280e8de864b3",
        141530,
    ),
    (
        "lwjgl-jemalloc",
        "3.4.1",
        "7891964dfb723209c6d02b0401432348fb707cc0",
        238730,
    ),
    (
        "lwjgl-openal",
        "3.4.1",
        "3729b70cdd42df5571b075e051fa2fc8586dc538",
        839895,
    ),
    (
        "lwjgl-opengl",
        "3.4.1",
        "61a4103e56bbaeb74ad3f19ec14299fd6891c4b0",
        79752,
    ),
    (
        "lwjgl-shaderc",
        "3.4.1",
        "bc5c99b2eb7e2109c6db21cfced15a6851f8111b",
        3397476,
    ),
    (
        "lwjgl-spvc",
        "3.4.1",
        "e2eaa8f516d43fe11b8253e6243b3d8e1315c9c8",
        1139919,
    ),
    (
        "lwjgl-stb",
        "3.4.1",
        "3bc107f901f931fea07cb0d80b1d74a34b806a2b",
        259116,
    ),
    (
        "lwjgl-tinyfd",
        "3.4.1",
        "20771d2b4e01f5295156912ab62e170508aef618",
        45433,
    ),
    (
        "lwjgl-vma",
        "3.4.1",
        "de40d43c5947c4a4f91376af8f2c00e5396cc109",
        59715,
    ),
    (
        "lwjgl",
        "3.4.3",
        "101c753b129dbdeed565798d259b2b9544ef3878",
        126343,
    ),
    (
        "lwjgl-freetype",
        "3.4.3",
        "6babd5ddf9b4850e91a952d494cfd22b895ce200",
        1300898,
    ),
    (
        "lwjgl-jemalloc",
        "3.4.3",
        "b558d38d8eaa32831bb66835aae163428fe69646",
        235928,
    ),
    (
        "lwjgl-openal",
        "3.4.3",
        "f2083556a7d8a02e4abeb2b933642250ef06c61d",
        866036,
    ),
    (
        "lwjgl-opengl",
        "3.4.3",
        "84f229d793388be57ae5555b0cfee09b5990fa20",
        80850,
    ),
    (
        "lwjgl-sdl",
        "3.4.3",
        "577e41b6d0006f3d3f841c14abe19736e695a760",
        1460461,
    ),
    (
        "lwjgl-shaderc",
        "3.4.3",
        "f17eb9b12086809a31e61734dabc1dea80f6b7b2",
        3540777,
    ),
    (
        "lwjgl-spvc",
        "3.4.3",
        "85d2636eb1368a3864fb10faec02a4269020b31e",
        1166740,
    ),
    (
        "lwjgl-stb",
        "3.4.3",
        "74f1cd22ccf4fd7432b982372b8a34c93cd9aacf",
        258996,
    ),
    (
        "lwjgl-vma",
        "3.4.3",
        "0a9e20e7d8ae4d0106cd23ae58a1b72ca151c49f",
        60863,
    ),
];

/// LWJGL 3.2.3 class jars (Maven Central): module, version, sha1, size. On ARM64 they replace a version's 3.1/3.2 class
/// jars, so the Java side matches the 3.2.3 natives (an LWJGL's classes and natives come from one build).
const LWJGL323_CLASSES: &[(&str, &str, &str, u64)] = &[
    (
        "lwjgl",
        "3.2.3",
        "17a59ba0fe8d474ec9dbe0d5db40d2cfe59c4c08",
        552997,
    ),
    (
        "lwjgl-glfw",
        "3.2.3",
        "5e520d5c290c8b012545a8d34fa5db5ab051ea53",
        107999,
    ),
    (
        "lwjgl-jemalloc",
        "3.2.3",
        "b6fd0932171ba3f2eaa4547beddca3a3e645342d",
        34130,
    ),
    (
        "lwjgl-openal",
        "3.2.3",
        "106742e805803ab9eab8e343f0fb31a3d263903c",
        79432,
    ),
    (
        "lwjgl-opengl",
        "3.2.3",
        "bdd534a323d0c8f54969b95e424b6ac8984f7d6e",
        936589,
    ),
    (
        "lwjgl-stb",
        "3.2.3",
        "40eccaa4fa86fc815f2e17946a392fb5fdcc286a",
        104049,
    ),
    (
        "lwjgl-tinyfd",
        "3.2.3",
        "d5edf89c7b6ca1ea20865a6ba0a09bfc5efb29c1",
        6392,
    ),
];

/// Legacy Fabric's maven (`maven.legacyfabric.net` answers 302 to this host; the pinned URLs name it directly).
const LEGACY_FABRIC: &str = "https://repo.legacyfabric.net";
const LF_VERSION: &str = "2.9.4+legacyfabric.18";

/// LWJGL 2.9.4+legacyfabric.18: `(artifact, file suffix, sha1, size)`. Its natives jar
/// carries `liblwjgl-linux-aarch64.so` and `libopenal-aarch64.so`; its class files are the 2.9.4 line, which every
/// Alpha-to-1.12.2 version reached the title screen on.
const LWJGL2: &[(&str, &str, &str, u64)] = &[
    (
        "lwjgl",
        "",
        "79f6fff1b28e0299326dc310b994a5e93779b38e",
        1081488,
    ),
    (
        "lwjgl_util",
        "",
        "867f59f4e94163e420fac1336799cf137ea8e9c0",
        180575,
    ),
    (
        "lwjgl-platform",
        "-natives-linux",
        "6ed724df87dac7e24441d4f4d5a3ae4d2f4d3835",
        4354380,
    ),
];

fn lwjgl2_file(artifact: &str) -> Option<LibraryFile> {
    let (_, suffix, sha1, size) = LWJGL2.iter().find(|(a, ..)| *a == artifact)?;
    let rel =
        format!("org/lwjgl/lwjgl/{artifact}/{LF_VERSION}/{artifact}-{LF_VERSION}{suffix}.jar");
    Some(LibraryFile {
        url: format!("{LEGACY_FABRIC}/legacyfabric/{rel}"),
        rel_path: rel,
        hash: Some(Hash::Sha1((*sha1).to_string())),
        size: Some(*size),
    })
}

/// Hosts the pinned files come from (and GitHub's release redirect). Allowed only on ARM64 builds, so an x86_64
/// launcher's host list is exactly what it was.
pub fn extra_hosts() -> &'static [&'static str] {
    if ACTIVE {
        &[
            "https://github.com",
            "https://release-assets.githubusercontent.com",
            MAVEN_CENTRAL,
            LEGACY_FABRIC,
        ]
    } else {
        &[]
    }
}

/// On ARM64, replaces each `org.lwjgl` `…-natives-linux.jar` by the pinned arm64 jar of the same version; a
/// natives jar with no arm64 build (Tracy's profiler) is dropped. Other libraries stay as they are.
pub(crate) fn patch_libraries(libs: &mut Vec<LibraryFile>) {
    patch_libraries_for(ACTIVE, libs);
}

pub(crate) fn patch_libraries_for(arm64: bool, libs: &mut Vec<LibraryFile>) {
    if !arm64 {
        return;
    }
    // Modules whose arm64 natives the version itself lists (a MultiMC/Prism patch's `linux-arm64` ones).
    let own_arm64: Vec<String> = (libs.iter())
        .filter_map(|l| {
            let mut parts = l.rel_path.split('/');
            let (Some("org"), Some("lwjgl"), Some(a)) = (parts.next(), parts.next(), parts.next())
            else {
                return None;
            };
            a.strip_suffix("-natives-linux-arm64").map(str::to_string)
        })
        .collect();
    libs.retain_mut(|f| {
        let (module, version) = if let Some(stem) = f.rel_path.strip_suffix("-natives-linux.jar") {
            // org/lwjgl/<module>/<version>/<module>-<version>
            let mut parts = stem.split('/');
            let (Some("org"), Some("lwjgl"), Some(module), Some(version)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                // Another vendor's x86_64 natives (Tracy's profiler): useless here.
                return false;
            };
            (module, version)
        } else if let Some((module, version)) = mmc_natives_linux(&f.rel_path) {
            // A MultiMC/Prism patch names the natives as their own artifact (BTA's LWJGL 3.3.3). When the same patch
            // lists the arm64 ones under `linux-arm64` (crate::mojang::rules), those serve and this one leaves.
            if own_arm64.iter().any(|m| m == module) {
                return false;
            }
            (module, version)
        } else {
            return true;
        };
        // 26.4 names Mojang's own LWJGL build, `3.4.3-mojang`, which has no linux-arm64 natives (macOS and Windows
        // arm64 only). Its natives-linux .so files are byte-identical to Maven Central's 3.4.3 ones (every module
        // 26.4 names, compared), so the arm64 jar of the plain version serves it. Freetype's
        // `3.4.3-mojang-2.15.0` is a different FreeType build: not mapped (dropped as before, as on 26.3).
        let upstream = version.strip_suffix("-mojang").unwrap_or(version);
        let Some((_, upstream, sha1, size)) = LWJGL3
            .iter()
            .find(|(m, v, _, _)| *m == module && *v == upstream)
        else {
            // No arm64 jar pinned for this one: keeping the x86_64 jar would only fail later on a wrong ELF.
            return false;
        };
        let rel =
            format!("org/lwjgl/{module}/{upstream}/{module}-{upstream}-natives-linux-arm64.jar");
        f.url = format!("{MAVEN_CENTRAL}/{rel}");
        f.rel_path = rel;
        f.hash = Some(Hash::Sha1((*sha1).to_string()));
        f.size = Some(*size);
        true
    });
}

/// `org/lwjgl/<module>-natives-linux/<version>/<module>-natives-linux-<version>.jar` (MultiMC's coordinate
/// `org.lwjgl:<module>-natives-linux:<version>`): the module and version.
fn mmc_natives_linux(rel: &str) -> Option<(&str, &str)> {
    let mut parts = rel.split('/');
    let (Some("org"), Some("lwjgl"), Some(artifact), Some(version), Some(file), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return None;
    };
    let module = artifact.strip_suffix("-natives-linux")?;
    (file == format!("{artifact}-{version}.jar")).then_some((module, version))
}

/// Old versions (LWJGL 2): the version's `lwjgl`, `lwjgl_util` and `lwjgl-platform` natives are replaced by Legacy
/// Fabric's 2.9.4 build. Versions on LWJGL 3.1/3.2 (1.13-1.18.2) get 3.2.3's class jars and arm64 natives jars from
/// Maven Central instead. Natives with no arm64 build (JInput, the narrator's text2speech: decision, no narrator, and
/// the replaced LWJGL 3 natives) are dropped. A no-op off ARM64.
pub(crate) fn patch_old(libs: &mut Vec<LibraryFile>, natives: &mut Vec<NativeJar>) {
    patch_old_for(ACTIVE, libs, natives);
}

/// A Maven Central LWJGL 3 jar from a pinned table: `classifier` is `""` for the class jar.
fn lwjgl3_file(
    module: &str,
    version: &str,
    classifier: &str,
    sha1: &str,
    size: u64,
) -> LibraryFile {
    let rel = format!("org/lwjgl/{module}/{version}/{module}-{version}{classifier}.jar");
    LibraryFile {
        url: format!("{MAVEN_CENTRAL}/{rel}"),
        rel_path: rel,
        hash: Some(Hash::Sha1(sha1.to_string())),
        size: Some(size),
    }
}

/// `org/lwjgl/<module>/<3.1.x|3.2.x>/<module>-<version>.jar`: an old LWJGL 3 class jar (Minecraft 1.13-1.18.2) and its
/// module.
fn old_lwjgl3_class_jar(rel: &str) -> Option<&str> {
    let mut parts = rel.split('/');
    let (Some("org"), Some("lwjgl"), Some(module), Some(version), Some(file), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return None;
    };
    let old = version.starts_with("3.1.") || version.starts_with("3.2.");
    (old && file == format!("{module}-{version}.jar")).then_some(module)
}

pub(crate) fn patch_old_for(
    arm64: bool,
    libs: &mut Vec<LibraryFile>,
    natives: &mut Vec<NativeJar>,
) {
    if !arm64 {
        return;
    }
    let mut added = Vec::new();
    for f in libs.iter_mut() {
        for artifact in ["lwjgl", "lwjgl_util"] {
            let old = format!("org/lwjgl/lwjgl/{artifact}/");
            if f.rel_path.starts_with(&old)
                && f.rel_path.ends_with(".jar")
                && let Some(new) = lwjgl2_file(artifact)
            {
                *f = new;
            }
        }
        // 1.13-1.18.2: LWJGL 3.1.6/3.2.x has no arm64 build. The module becomes 3.2.3 (classes and arm64 natives,
        // both on the classpath, where LWJGL 3 finds `linux/arm64/...`); its x86_64 natives leave below.
        if let Some(module) = old_lwjgl3_class_jar(&f.rel_path).map(str::to_string)
            && let Some((_, v, sha1, size)) = LWJGL323_CLASSES
                .iter()
                .find(|(m, ..)| *m == module.as_str())
            && let Some((_, nv, nsha1, nsize)) = LWJGL3
                .iter()
                .find(|(m, v, ..)| *m == module && *v == "3.2.3")
        {
            *f = lwjgl3_file(&module, v, "", sha1, *size);
            added.push(lwjgl3_file(
                &module,
                nv,
                "-natives-linux-arm64",
                nsha1,
                *nsize,
            ));
        }
    }
    for a in added {
        if !libs.iter().any(|l| l.rel_path == a.rel_path) {
            libs.push(a);
        }
    }
    let mut seen = std::collections::HashSet::new();
    libs.retain(|l| seen.insert(l.rel_path.clone()));
    natives.retain_mut(|n| {
        if n.file
            .rel_path
            .starts_with("org/lwjgl/lwjgl/lwjgl-platform/")
        {
            if let Some(new) = lwjgl2_file("lwjgl-platform") {
                n.file = new;
            }
            return true;
        }
        false
    });
}

/// Tests: what an aarch64 build resolves for `base` (+ `child`). On aarch64 the resolve itself; elsewhere the same
/// resolve for an arm64 machine with this module's patches applied as an aarch64 build applies them.
#[cfg(test)]
pub(crate) fn resolve_as_arm64(
    base: &crate::mojang::version::VersionJson,
    child: Option<&crate::mojang::version::VersionJson>,
) -> crate::error::Result<crate::mojang::resolve::ResolvedVersion> {
    let env = crate::mojang::rules::Env {
        os: "linux",
        arch: "arm64",
        features: Default::default(),
    };
    let mut r = crate::mojang::resolve::resolve(base, child, &env)?;
    if !ACTIVE {
        patch_libraries_for(true, &mut r.libraries);
        patch_old_for(true, &mut r.libraries, &mut r.natives);
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib(rel: &str) -> LibraryFile {
        LibraryFile {
            rel_path: rel.into(),
            url: format!("https://libraries.minecraft.net/{rel}"),
            hash: Some(Hash::Sha1("00".repeat(20))),
            size: Some(1),
        }
    }

    #[test]
    fn x86_64_is_untouched() {
        let mut libs = vec![lib("org/lwjgl/lwjgl/3.4.3/lwjgl-3.4.3-natives-linux.jar")];
        let before = libs.clone();
        patch_libraries_for(false, &mut libs);
        assert_eq!(libs, before);
    }

    #[test]
    fn arm64_swaps_lwjgl_natives_and_drops_unpinned_ones() {
        let mut libs = vec![
            lib("org/lwjgl/lwjgl/3.4.3/lwjgl-3.4.3-natives-linux.jar"),
            lib("org/lwjgl/lwjgl/3.4.3/lwjgl-3.4.3.jar"),
            lib("org/lwjgl/lwjgl-stb/3.4.3/lwjgl-stb-3.4.3-natives-linux.jar"),
            lib("com/mojang/jtracy/1.14.38/jtracy-1.14.38-natives-linux.jar"),
            lib("org/lwjgl/lwjgl/3.2.2/lwjgl-3.2.2-natives-linux.jar"),
        ];
        patch_libraries_for(true, &mut libs);
        let paths: Vec<_> = libs.iter().map(|l| l.rel_path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "org/lwjgl/lwjgl/3.4.3/lwjgl-3.4.3-natives-linux-arm64.jar",
                "org/lwjgl/lwjgl/3.4.3/lwjgl-3.4.3.jar",
                "org/lwjgl/lwjgl-stb/3.4.3/lwjgl-stb-3.4.3-natives-linux-arm64.jar",
            ]
        );
        assert!(
            libs[0]
                .url
                .starts_with("https://repo1.maven.org/maven2/org/lwjgl/lwjgl/3.4.3/")
        );
        assert_eq!(libs[0].size, Some(126343));
    }

    #[test]
    fn arm64_handles_multimc_natives_coordinates() {
        // BTA's LWJGL patch: x86_64 natives as `<module>-natives-linux` artifacts, arm64 ones beside them. A module
        // whose arm64 natives the patch lists keeps those; one without gets the pinned Maven Central jar.
        let mut libs = vec![
            lib("org/lwjgl/lwjgl-natives-linux/3.3.3/lwjgl-natives-linux-3.3.3.jar"),
            lib("org/lwjgl/lwjgl-glfw-natives-linux/3.3.3/lwjgl-glfw-natives-linux-3.3.3.jar"),
            lib(
                "org/lwjgl/lwjgl-natives-linux-arm64/3.3.3-lwjgl.1/lwjgl-natives-linux-arm64-3.3.3-lwjgl.1.jar",
            ),
            lib("org/lwjgl/lwjgl-glfw/3.3.3/lwjgl-glfw-3.3.3.jar"),
            lib("org/lwjgl/lwjgl-stb-natives-linux/3.1.0/lwjgl-stb-natives-linux-3.1.0.jar"),
        ];
        let before = libs.clone();
        patch_libraries_for(false, &mut libs);
        assert_eq!(libs, before);
        patch_libraries_for(true, &mut libs);
        let paths: Vec<_> = libs.iter().map(|l| l.rel_path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "org/lwjgl/lwjgl-glfw/3.3.3/lwjgl-glfw-3.3.3-natives-linux-arm64.jar",
                "org/lwjgl/lwjgl-natives-linux-arm64/3.3.3-lwjgl.1/lwjgl-natives-linux-arm64-3.3.3-lwjgl.1.jar",
                "org/lwjgl/lwjgl-glfw/3.3.3/lwjgl-glfw-3.3.3.jar",
            ]
        );
        assert_eq!(libs[0].size, Some(122159));
    }

    #[test]
    fn arm64_serves_mojangs_own_lwjgl_build_from_the_upstream_jar() {
        // 26.4's natives (LWJGL 3.4.3-mojang; Freetype on its own FreeType 2.15.0 build).
        let mut libs = vec![
            lib("org/lwjgl/lwjgl/3.4.3-mojang/lwjgl-3.4.3-mojang-natives-linux.jar"),
            lib("org/lwjgl/lwjgl/3.4.3-mojang/lwjgl-3.4.3-mojang.jar"),
            lib("org/lwjgl/lwjgl-sdl/3.4.3-mojang/lwjgl-sdl-3.4.3-mojang-natives-linux.jar"),
            lib(
                "org/lwjgl/lwjgl-freetype/3.4.3-mojang-2.15.0/lwjgl-freetype-3.4.3-mojang-2.15.0-natives-linux.jar",
            ),
            lib("com/mojang/jtracy/1.14.42/jtracy-1.14.42-natives-linux.jar"),
        ];
        patch_libraries_for(true, &mut libs);
        let paths: Vec<_> = libs.iter().map(|l| l.rel_path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "org/lwjgl/lwjgl/3.4.3/lwjgl-3.4.3-natives-linux-arm64.jar",
                "org/lwjgl/lwjgl/3.4.3-mojang/lwjgl-3.4.3-mojang.jar",
                "org/lwjgl/lwjgl-sdl/3.4.3/lwjgl-sdl-3.4.3-natives-linux-arm64.jar",
            ]
        );
        assert_eq!(
            libs[0].url,
            "https://repo1.maven.org/maven2/org/lwjgl/lwjgl/3.4.3/lwjgl-3.4.3-natives-linux-arm64.jar"
        );
        assert_eq!(libs[0].size, Some(126343));
        // The class jar stays Mojang's.
        assert!(libs[1].url.starts_with("https://libraries.minecraft.net/"));
    }

    #[test]
    fn old_versions_get_legacy_fabrics_lwjgl2() {
        let native = |rel: &str| NativeJar {
            file: lib(rel),
            exclude: vec!["META-INF/".into()],
        };
        let mut libs = vec![
            lib("org/lwjgl/lwjgl/lwjgl/2.9.0/lwjgl-2.9.0.jar"),
            lib("org/lwjgl/lwjgl/lwjgl_util/2.9.0/lwjgl_util-2.9.0.jar"),
            lib("net/java/jinput/jinput/2.0.5/jinput-2.0.5.jar"),
        ];
        let mut natives = vec![
            native("org/lwjgl/lwjgl/lwjgl-platform/2.9.0/lwjgl-platform-2.9.0-natives-linux.jar"),
            native("net/java/jinput/jinput-platform/2.0.5/jinput-platform-2.0.5-natives-linux.jar"),
        ];
        let (l0, n0) = (libs.clone(), natives.clone());
        patch_old_for(false, &mut libs, &mut natives);
        assert_eq!((&libs, &natives), (&l0, &n0));
        patch_old_for(true, &mut libs, &mut natives);
        assert!(
            libs[0]
                .rel_path
                .ends_with("lwjgl-2.9.4+legacyfabric.18.jar")
        );
        assert!(
            libs[1]
                .rel_path
                .contains("lwjgl_util-2.9.4+legacyfabric.18")
        );
        assert_eq!(libs[2].rel_path, l0[2].rel_path);
        assert_eq!(natives.len(), 1);
        assert!(natives[0].file.rel_path.ends_with("-natives-linux.jar"));
        assert!(
            natives[0]
                .file
                .url
                .starts_with("https://repo.legacyfabric.net/")
        );
        assert_eq!(natives[0].exclude, vec!["META-INF/".to_string()]);
    }

    /// Every LWJGL 3 natives jar an aarch64 build installs for `version`'s JSON, and the class jars beside them.
    fn arm64_lwjgl(json: &[u8]) -> (Vec<String>, Vec<String>, usize) {
        let v: crate::mojang::version::VersionJson = serde_json::from_slice(json).unwrap();
        let r = resolve_as_arm64(&v, None).unwrap();
        let lw: Vec<_> = (r.libraries.iter())
            .filter(|l| l.rel_path.starts_with("org/lwjgl/"))
            .collect();
        for l in &lw {
            // Pinned, from Maven Central (natives) or Mojang / Maven Central (classes).
            assert!(matches!(l.hash, Some(Hash::Sha1(_))), "{}", l.rel_path);
            assert!(
                !l.rel_path.ends_with("-natives-linux.jar"),
                "{}",
                l.rel_path
            );
        }
        let natives = (lw.iter())
            .filter(|l| l.rel_path.ends_with("-natives-linux-arm64.jar"))
            .map(|l| l.rel_path.clone())
            .collect();
        let classes = (lw.iter())
            .filter(|l| !l.rel_path.contains("-natives-"))
            .map(|l| l.rel_path.clone())
            .collect();
        (natives, classes, r.natives.len())
    }

    #[test]
    fn minecraft_1_16_5_gets_lwjgl_323_classes_and_arm64_natives() {
        let (natives, classes, extracted) =
            arm64_lwjgl(include_bytes!("../tests/fixtures/1.16.5.json"));
        assert_eq!(extracted, 0, "no x86_64 natives to unpack");
        assert_eq!(natives.len(), 7, "{natives:#?}");
        assert_eq!(classes.len(), 7, "{classes:#?}");
        for n in natives.iter().chain(&classes) {
            assert!(n.contains("/3.2.3/"), "{n}");
        }
        // The x86_64 build is untouched.
        let v: crate::mojang::version::VersionJson =
            serde_json::from_slice(include_bytes!("../tests/fixtures/1.16.5.json")).unwrap();
        let mut r = crate::mojang::resolve::resolve(
            &v,
            None,
            &crate::mojang::rules::Env {
                os: "linux",
                arch: "x86_64",
                features: Default::default(),
            },
        )
        .unwrap();
        if !ACTIVE {
            assert!(r.natives.iter().any(|n| n.file.rel_path.contains("3.2.2")));
            assert!(r.libraries.iter().all(|l| !l.rel_path.contains("3.2.3")));
        }
        let before = (r.libraries.clone(), r.natives.clone());
        patch_old_for(false, &mut r.libraries, &mut r.natives);
        assert_eq!((r.libraries, r.natives), before);
    }

    #[test]
    fn minecraft_1_20_1_gets_lwjgl_331_arm64_natives() {
        let (natives, classes, extracted) =
            arm64_lwjgl(include_bytes!("../tests/fixtures/1.20.1.json"));
        assert_eq!(extracted, 0);
        assert_eq!(natives.len(), 7, "{natives:#?}");
        assert!(
            natives.iter().all(|n| n.contains("/3.3.1/")),
            "{natives:#?}"
        );
        // Mojang's own class jars stay.
        assert!(
            classes.iter().all(|c| c.contains("/3.3.1/")),
            "{classes:#?}"
        );
    }

    #[test]
    fn every_pinned_lwjgl3_natives_jar_has_its_line_and_old_lines_have_classes() {
        for v in ["3.2.3", "3.3.1", "3.3.2", "3.3.3", "3.4.1", "3.4.3"] {
            assert!(
                LWJGL3.iter().any(|(m, w, ..)| *m == "lwjgl" && *w == v),
                "{v}"
            );
        }
        for (m, v, ..) in LWJGL323_CLASSES {
            assert_eq!(*v, "3.2.3");
            assert!(
                LWJGL3.iter().any(|(n, w, ..)| n == m && *w == "3.2.3"),
                "{m}"
            );
        }
    }

    #[test]
    fn temurin_follows_mojangs_major_version() {
        assert_eq!(temurin_for(8).map(|t| t.feature), Some(8));
        assert_eq!(temurin_for(16).map(|t| t.feature), Some(17));
        assert_eq!(temurin_for(21).map(|t| t.feature), Some(21));
        assert_eq!(temurin_for(25).map(|t| t.feature), Some(25));
        assert!(temurin_for(26).is_none());
        assert!(temurin_for(25).is_some_and(|t| t.folder_id().len() == 40));
    }
}
