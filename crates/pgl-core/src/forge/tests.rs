use super::*;
use crate::neoforge::Paths;
use serde_json::{Value, json};
use std::path::PathBuf;

macro_rules! fixture {
    ($f:literal) => {
        include_str!(concat!("../../tests/fixtures/forge-", $f))
    };
}

/// One era's recorded installer files (install_profile.json, version.json where the era has one).
struct Era {
    mc: &'static str,
    full: &'static str,
    profile: &'static str,
    version: Option<&'static str>,
}

const ERAS: &[Era] = &[
    Era {
        mc: "1.6.4",
        full: "1.6.4-9.11.1.1345",
        profile: fixture!("1.6.4-9.11.1.1345-install_profile.json"),
        version: None,
    },
    Era {
        mc: "1.7.10",
        full: "1.7.10-10.13.4.1614-1.7.10",
        profile: fixture!("1.7.10-10.13.4.1614-1.7.10-install_profile.json"),
        version: None,
    },
    Era {
        mc: "1.12.2",
        full: "1.12.2-14.23.5.2859",
        profile: fixture!("1.12.2-14.23.5.2859-install_profile.json"),
        version: Some(fixture!("1.12.2-14.23.5.2859-version.json")),
    },
    Era {
        mc: "1.16.5",
        full: "1.16.5-36.2.34",
        profile: fixture!("1.16.5-36.2.34-install_profile.json"),
        version: Some(fixture!("1.16.5-36.2.34-version.json")),
    },
    Era {
        mc: "1.20.1",
        full: "1.20.1-47.4.28",
        profile: fixture!("1.20.1-47.4.28-install_profile.json"),
        version: Some(fixture!("1.20.1-47.4.28-version.json")),
    },
    Era {
        mc: "1.21.1",
        full: "1.21.1-52.1.20",
        profile: fixture!("1.21.1-52.1.20-install_profile.json"),
        version: Some(fixture!("1.21.1-52.1.20-version.json")),
    },
    Era {
        mc: "26.4",
        full: "26.4-67.0.4",
        profile: fixture!("26.4-67.0.4-install_profile.json"),
        version: Some(fixture!("26.4-67.0.4-version.json")),
    },
];

fn era(mc: &str) -> &'static Era {
    ERAS.iter().find(|e| e.mc == mc).unwrap()
}

/// A zip of `files` (name, bytes), stored, no times.
pub(crate) fn zip_of(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default());
        for (name, bytes) in files {
            z.start_file(name.as_str(), opts).unwrap();
            std::io::Write::write_all(&mut z, bytes).unwrap();
        }
        z.finish().unwrap();
    }
    buf.into_inner()
}

fn sha1_hex(b: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    hex::encode(Sha1::digest(b))
}

/// The bytes the test installer carries for a URL-less library: its own path, so each differs.
fn carried(rel: &str) -> Vec<u8> {
    format!("carried {rel}").into_bytes()
}

/// Sets every URL-less library of a modern profile to [`carried`]'s sha1 and size; returns the installer's `maven/`
/// entries for those the profile does not say a processor makes.
fn carry(v: &mut Value, outputs: &[String]) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for l in v["libraries"].as_array_mut().into_iter().flatten() {
        let a = &mut l["downloads"]["artifact"];
        if a["url"].as_str() != Some("") {
            continue;
        }
        let rel = a["path"].as_str().unwrap().to_string();
        if outputs.contains(&rel) {
            continue;
        }
        let body = carried(&rel);
        a["sha1"] = json!(sha1_hex(&body));
        a["size"] = json!(body.len());
        out.push((format!("maven/{rel}"), body));
    }
    out
}

/// The era's installer as a jar in `dir`: its profiles, a fake patch file, its carried libraries (the real profile's
/// hashes swapped for the fakes'), the legacy universal jar.
fn installer_of(dir: &Path, e: &Era) -> PathBuf {
    let mut profile: Value = serde_json::from_str(e.profile).unwrap();
    let mut files = Vec::new();
    // Processor outputs that a profile lists without a URL (the patched client jar).
    let outputs: Vec<String> = (profile["data"].as_object().into_iter().flatten())
        .filter_map(|(_, v)| v["client"].as_str())
        .filter_map(|v| v.strip_prefix('[').and_then(|v| v.strip_suffix(']')))
        .map(|c| maven_path(c).unwrap())
        .collect();
    if let Some(install) = profile.get("install") {
        let fp = install["filePath"].as_str().unwrap().to_string();
        files.push((fp, b"forge universal".to_vec()));
    } else {
        files.extend(carry(&mut profile, &outputs));
    }
    if let Some(v) = e.version {
        let mut version: Value = serde_json::from_str(v).unwrap();
        files.extend(carry(&mut version, &outputs));
        files.push(("version.json".into(), version.to_string().into_bytes()));
    }
    files.push((
        "install_profile.json".into(),
        profile.to_string().into_bytes(),
    ));
    files.push(("data/client.lzma".into(), b"binary patches".to_vec()));
    files.sort();
    files.dedup_by(|a, b| a.0 == b.0);
    let p = dir.join(format!("forge-{}-installer.jar", e.full));
    fs::write(&p, zip_of(&files)).unwrap();
    p
}

fn ep() -> Endpoints {
    Endpoints {
        libraries: "https://libraries.example".into(),
        forge_maven: "https://forge.example".into(),
        ..Endpoints::default()
    }
}

const LISTING: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<metadata><groupId>net.minecraftforge</groupId><artifactId>forge</artifactId><versioning>
<latest>26.2-65.1.8</latest><versions>
<version>1.7.10-10.13.3.1401-1710ls</version>
<version>1.7.10-10.13.4.1558-1.7.10</version>
<version>1.7.10-10.13.4.1614-1.7.10</version>
<version>1.7.10-10.13.1.1216-new</version>
<version>1.12.2-14.23.5.2859</version>
<version>1.12.2-14.23.5.2860</version>
<version>1.12.2-14.23.4.2720-4627</version>
<version>1.20.1-47.4.28</version>
<version>1.20.1-47.4.29</version>
<version>1.20.1-47.10.1</version>
<version>26.4-67.0.4</version>
<version>1.5.2-7.8.1.738</version>
</versions></versioning></metadata>"#;

#[test]
fn the_listing_is_read_per_minecraft_version_newest_build_first() {
    let l = parse_metadata(LISTING);
    assert_eq!(l.len(), 12);
    let v = |mc| {
        versions_for(&l, mc)
            .into_iter()
            .map(|r| r.version)
            .collect::<Vec<_>>()
    };
    // Numbers, not text: 47.10.1 is newer than 47.4.29.
    assert_eq!(
        v("1.20.1"),
        ["1.20.1-47.10.1", "1.20.1-47.4.29", "1.20.1-47.4.28"]
    );
    assert_eq!(
        v("1.7.10"),
        [
            "1.7.10-10.13.4.1614-1.7.10",
            "1.7.10-10.13.4.1558-1.7.10",
            "1.7.10-10.13.3.1401-1710ls",
            "1.7.10-10.13.1.1216-new"
        ]
    );
    assert!(v("1.20").is_empty(), "1.20.1's builds are not 1.20's");
    assert_eq!(
        build_of("1.7.10-10.13.4.1614-1.7.10", "1.7.10"),
        Some("10.13.4.1614")
    );
    assert_eq!(build_of("1.20.1-47.4.28", "1.20"), None);
    // A build number (CurseForge's `forge-47.4.28`, the promotions) or the maven version itself.
    assert_eq!(
        find(&l, "1.20.1", "47.4.28").as_deref(),
        Some("1.20.1-47.4.28")
    );
    assert_eq!(
        find(&l, "1.7.10", "10.13.4.1614").as_deref(),
        Some("1.7.10-10.13.4.1614-1.7.10")
    );
    assert_eq!(
        find(&l, "1.12.2", "1.12.2-14.23.5.2860").as_deref(),
        Some("1.12.2-14.23.5.2860")
    );
    assert_eq!(find(&l, "1.20.1", "47.4.27"), None);
    assert_eq!(find(&l, "1.12.2", "1.20.1-47.4.28"), None);
    // Recommended, else latest, else the newest build.
    let promos: HashMap<String, String> = [
        ("1.20.1-recommended", "47.4.28"),
        ("1.20.1-latest", "47.4.29"),
        ("26.4-latest", "67.0.4"),
    ]
    .into_iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect();
    assert_eq!(
        pick(&l, &promos, "1.20.1").as_deref(),
        Some("1.20.1-47.4.28")
    );
    assert_eq!(pick(&l, &promos, "26.4").as_deref(), Some("26.4-67.0.4"));
    assert_eq!(
        pick(&l, &promos, "1.12.2").as_deref(),
        Some("1.12.2-14.23.5.2860")
    );
    assert_eq!(pick(&l, &promos, "1.19"), None);
    assert!(available(&l, "1.20.1") && !available(&l, "1.19"));
    // 1.5.2 is listed by Forge but not offered (a jar mod).
    assert!(!available(&l, "1.5.2"));
}

#[test]
fn forge_is_offered_from_1_6_1_releases_on_only() {
    for ok in [
        "1.6.1", "1.6.4", "1.7.10", "1.12.2", "1.20.1", "1.21.11", "26.4", "26.4.1",
    ] {
        assert!(offered(ok).is_ok(), "{ok}");
    }
    for no in [
        "1.5.2",
        "1.2.5",
        "b1.7.3",
        "1.21-pre1",
        "26.4-pre-1",
        "25w14a",
        "1.06.4",
        "1",
    ] {
        assert!(matches!(offered(no), Err(Error::Unsupported(_))), "{no}");
    }
}

#[test]
fn the_installer_is_named_by_a_checked_version() {
    let (rel, url) = installer(&ep(), "1.7.10-10.13.4.1614-1.7.10").unwrap();
    assert_eq!(
        rel,
        "net/minecraftforge/forge/1.7.10-10.13.4.1614-1.7.10/forge-1.7.10-10.13.4.1614-1.7.10-installer.jar"
    );
    assert_eq!(url, format!("https://forge.example/{rel}"));
    for bad in ["../x", "1.20.1-47.4.28/..", "a b", "1.20.1:47", ""] {
        assert!(installer(&ep(), bad).is_err(), "{bad}");
    }
}

/// Our pad never goes into a Forge game, whatever else its config names (a stray Fabric loader on the pad's version).
#[test]
fn a_forge_game_never_fits_our_pad() {
    let dir = tempfile::tempdir().unwrap();
    let layout = crate::Layout::new(dir.path());
    let fabric = crate::InstanceConfig {
        fabric_loader: Some("0.99.0".into()),
        ..crate::InstanceConfig::new("f", crate::pad::MINECRAFT)
    };
    assert!(
        crate::pad::fits_instance(&layout, &fabric),
        "the control: Fabric on the pad's version fits"
    );
    let forge = crate::InstanceConfig {
        forge: Some(format!("{}-1.0.0", crate::pad::MINECRAFT)),
        ..fabric
    };
    assert!(!crate::pad::fits_instance(&layout, &forge));
}

#[test]
fn only_forges_own_bootstraps_start_without_mojangs_jar() {
    assert!(!client_on_classpath(
        Some("1.20.1-47.4.28"),
        "cpw.mods.bootstraplauncher.BootstrapLauncher"
    ));
    assert!(!client_on_classpath(
        Some("26.4-67.0.4"),
        "net.minecraftforge.bootstrap.ForgeBootstrap"
    ));
    assert!(client_on_classpath(
        Some("1.16.5-36.2.34"),
        "cpw.mods.modlauncher.Launcher"
    ));
    assert!(client_on_classpath(
        Some("1.12.2-14.23.5.2859"),
        "net.minecraft.launchwrapper.Launch"
    ));
    assert!(client_on_classpath(
        None,
        "net.minecraftforge.bootstrap.ForgeBootstrap"
    ));
}

/// Every era's real installer profile reads to the launcher profile Forge's launcher would use: inheriting from its
/// Minecraft, Forge's own entry point, and Forge's jar carried by the installer (never downloaded).
#[test]
fn reads_each_eras_real_installer() {
    let dir = tempfile::tempdir().unwrap();
    let mains = [
        ("1.6.4", "net.minecraft.launchwrapper.Launch"),
        ("1.7.10", "net.minecraft.launchwrapper.Launch"),
        ("1.12.2", "net.minecraft.launchwrapper.Launch"),
        ("1.16.5", "cpw.mods.modlauncher.Launcher"),
        ("1.20.1", "cpw.mods.bootstraplauncher.BootstrapLauncher"),
        ("1.21.1", "net.minecraftforge.bootstrap.ForgeBootstrap"),
        ("26.4", "net.minecraftforge.bootstrap.ForgeBootstrap"),
    ];
    for (mc, main) in mains {
        let e = era(mc);
        let jar = installer_of(dir.path(), e);
        let got = read_installer(&jar, mc, e.full, &ep()).unwrap_or_else(|x| panic!("{mc}: {x}"));
        assert_eq!(got.profile.inherits_from.as_deref(), Some(mc), "{mc}");
        assert_eq!(
            got.profile.id,
            format!("{mc}-forge-{}", &e.full[mc.len() + 1..])
        );
        assert_eq!(got.profile.main_class.as_deref(), Some(main), "{mc}");
        let legacy = matches!(mc, "1.6.4" | "1.7.10");
        assert_eq!(got.processors.is_none(), legacy, "{mc}");
        // Every launchwrapper era starts through FML's tweaker: its `minecraftArguments` replace Mojang's, the late
        // 1.12.2 installers' (a spec 0 profile, its version.json still in the old format) too: without them the
        // game stopped at once with "ClassNotFoundException: net.minecraft.client.Minecraft".
        let tweaked = main == "net.minecraft.launchwrapper.Launch";
        assert_eq!(got.legacy_args.is_some(), tweaked, "{mc}");
        if tweaked {
            assert!(
                (got.legacy_args.as_deref().unwrap()).contains("--tweakClass"),
                "{mc}"
            );
        }
        if legacy {
            // Forge's jar from the installer, by its own sha1; nothing without a host or with natives.
            let (rel, bytes) = got.embedded.iter().next().unwrap();
            assert_eq!(bytes, b"forge universal");
            assert_eq!(got.embedded.len(), 1);
            for l in &got.profile.libraries {
                assert!(l.natives.is_none(), "{mc} {}", l.name);
                let f = crate::mojang::resolve::library_file(l).unwrap().unwrap();
                if f.rel_path == *rel {
                    assert_eq!(f.url, "");
                    assert_eq!(
                        f.hash,
                        Some(crate::download::Hash::Sha1(sha1_hex(b"forge universal")))
                    );
                } else {
                    assert!(
                        f.url.starts_with("https://forge.example/")
                            || f.url.starts_with("https://libraries.example/"),
                        "{mc} {}",
                        f.url
                    );
                }
            }
        } else {
            // 1.12.2 and 1.16.5 carry Forge's own jars without a URL; later installers list them on the maven.
            assert_eq!(
                !got.embedded.is_empty(),
                matches!(mc, "1.12.2" | "1.16.5"),
                "{mc}"
            );
        }
    }
    // 1.7.10's scala libraries take the profile's own checksum (two have no .sha1 on the maven).
    let e = era("1.7.10");
    let got = read_installer(&installer_of(dir.path(), e), "1.7.10", e.full, &ep()).unwrap();
    let xml = got
        .profile
        .libraries
        .iter()
        .find(|l| l.name == "org.scala-lang:scala-xml_2.11:1.0.2")
        .unwrap();
    assert_eq!(
        xml.sha1.as_deref(),
        Some("7a80ec00aec122fba7cd4e0d4cdd87ff7e4cb6d0")
    );
}

#[test]
fn an_installer_for_anything_else_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    // Another Forge, another Minecraft, a jar mod.
    let e = era("1.20.1");
    let jar = installer_of(dir.path(), e);
    assert!(read_installer(&jar, "1.20.1", "1.20.1-47.4.29", &ep()).is_err());
    assert!(read_installer(&jar, "1.20", "1.20-47.4.28", &ep()).is_err());
    let e = era("1.7.10");
    let jar = installer_of(dir.path(), e);
    assert!(read_installer(&jar, "1.7.10", "1.7.10-10.13.4.1558-1.7.10", &ep()).is_err());
    assert!(matches!(
        read_installer(&jar, "1.5.2", "1.5.2-7.8.1.738", &ep()),
        Err(Error::Unsupported(_))
    ));
    // A carried library unlike the hash its profile gives fails the read.
    let e = era("1.16.5");
    let mut profile: Value = serde_json::from_str(e.profile).unwrap();
    let carried_files = carry(&mut profile, &[]);
    let (name, _) = carried_files[0].clone();
    let mut files = carried_files;
    files[0].1 = b"tampered".to_vec();
    files.push((
        "install_profile.json".into(),
        profile.to_string().into_bytes(),
    ));
    let mut version: Value = serde_json::from_str(e.version.unwrap()).unwrap();
    files.extend(carry(&mut version, &[]));
    files.push(("version.json".into(), version.to_string().into_bytes()));
    files.push(("data/client.lzma".into(), b"p".to_vec()));
    files.sort();
    files.dedup_by(|a, b| a.0 == b.0);
    let p = dir.path().join("tampered.jar");
    fs::write(&p, zip_of(&files)).unwrap();
    let got = read_installer(&p, "1.16.5", e.full, &ep());
    assert!(
        matches!(&got, Err(Error::BadData(m)) if m.contains("not the hash")),
        "{name}: {got:?}"
    );
}

/// The processor eras planned: Forge's tools only, `DOWNLOAD_MOJMAPS` and `CREATE_PARENTS` never run, Mojang's mappings
/// where Forge asks for them (1.20.1, 1.21.1; not 1.16.5's MCP nor unobfuscated 26.4), every output checked against
/// the profile's `*_SHA` where it gives one, also where the processor does not declare it (1.20.1's binarypatcher).
#[test]
fn plans_each_processor_era() {
    let dir = tempfile::tempdir().unwrap();
    for (mc, steps, mojmaps) in [
        ("1.16.5", 4, false),
        ("1.20.1", 5, true),
        ("1.21.1", 2, true),
        ("26.4", 1, false),
    ] {
        let e = era(mc);
        let jar = installer_of(dir.path(), e);
        let got = read_installer(&jar, mc, e.full, &ep()).unwrap();
        let inst = got.processors.unwrap();
        assert_eq!(inst.mojmaps(mc).unwrap().is_some(), mojmaps, "{mc}");
        let libs = dir.path().join("libraries");
        let staging = dir.path().join(format!("staging-{mc}"));
        let plan = inst
            .plan(&Paths {
                libraries: &libs,
                minecraft_jar: &dir.path().join("client.jar"),
                installer: &jar,
                staging: &staging,
                minecraft: mc,
            })
            .unwrap_or_else(|x| panic!("{mc}: {x}"));
        assert_eq!(plan.steps.len(), steps, "{mc}");
        let text: Vec<String> = plan.steps.iter().map(|s| s.args.join(" ")).collect();
        assert!(text.iter().all(|t| !t.contains("DOWNLOAD_MOJMAPS")), "{mc}");
        // The patched client jar is the last step's output, checked against PATCHED_SHA.
        let last = plan.steps.last().unwrap();
        let data: Value = serde_json::from_str::<Value>(e.profile).unwrap()["data"].clone();
        let want = data["PATCHED_SHA"]["client"]
            .as_str()
            .unwrap()
            .trim_matches('\'');
        assert!(
            last.outputs
                .iter()
                .any(|(f, s)| f.to_string_lossy().contains("-client.jar")
                    && s.as_deref() == Some(want)),
            "{mc}: {:?}",
            last.outputs
        );
        // What the install may leave without a URL until the processors ran: the patched jar among them.
        assert!(
            inst.outputs()
                .iter()
                .any(|r| r.ends_with(&format!("forge-{}-client.jar", e.full))),
            "{mc}"
        );
    }
}

/// A processor jar Forge's flavour does not know (NeoForge's) fails closed.
#[test]
fn a_processor_it_does_not_know_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let e = era("26.4");
    let swapped = Era {
        profile: Box::leak(
            e.profile
                .replace(
                    "net.minecraftforge:binarypatcher:1.3.4",
                    "net.neoforged.installertools:binarypatcher:1.3.4",
                )
                .into_boxed_str(),
        ),
        ..*e
    };
    let jar = installer_of(dir.path(), &swapped);
    let inst = read_installer(&jar, "26.4", e.full, &ep())
        .unwrap()
        .processors
        .unwrap();
    let libs = dir.path().join("libraries");
    let got = inst.plan(&Paths {
        libraries: &libs,
        minecraft_jar: &dir.path().join("client.jar"),
        installer: &jar,
        staging: &dir.path().join("staging"),
        minecraft: "26.4",
    });
    assert!(matches!(got, Err(Error::BadData(m)) if m.contains("Forge processor")));
}

/// Forge 26.4's real installer moved onto the mock's 26.3: the installer against Forge's `.sha512` (never the weaker
/// sidecars it also has), its libraries hash-checked, the binary patch run by the launcher with the game's Java, the
/// patched client jar on the classpath against the sha1 `version.json` gives it (a different patch fails the install),
/// Mojang's jar off the classpath, and a change of loader is another install. Unix only: the game's Java is a shell
/// script standing in for it.
#[cfg(unix)]
#[tokio::test]
async fn a_forge_game_installs_with_its_processor_run() {
    use crate::{
        Ctx,
        instance::{InstanceConfig, Verify, create, install, installed, verify},
        net::ClientOpts,
        testing::{Faults, get, lib_body, serve},
    };
    use wiremock::MockServer;
    let server = MockServer::start().await;
    const JAVA: &[u8] = b"#!/bin/sh\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = --output ]; then mkdir -p \"$(dirname \"$2\")\"; cat \"$PWD/../patch-out\" > \"$2\"; fi\n  shift\ndone\n";
    serve(
        &server,
        Faults {
            java: Some(JAVA),
            ..Faults::default()
        },
    )
    .await;
    let uri = server.uri();
    let full = "26.3-67.0.4";
    let to263 = |s: &str| s.replace("26.4", "26.3");
    let tool = zip_of(&[(
        "META-INF/MANIFEST.MF".into(),
        b"Manifest-Version: 1.0\nMain-Class: net.minecraftforge.binarypatcher.ConsoleTool\n"
            .to_vec(),
    )]);
    let patched_sha = sha1_hex(b"patched");
    let mut served = std::collections::HashSet::new();
    let mut rehost = |v: &mut Value| {
        let mut out = Vec::new();
        for l in v["libraries"].as_array_mut().unwrap() {
            let a = &mut l["downloads"]["artifact"];
            let rel = a["path"].as_str().unwrap().to_string();
            if a["url"].as_str() == Some("") {
                // The patched client jar: what the fake patch writes.
                a["sha1"] = json!(patched_sha);
                continue;
            }
            let body = if rel.contains("binarypatcher") {
                tool.clone()
            } else {
                lib_body(&rel)
            };
            a["url"] = json!(format!("{uri}/fm/{rel}"));
            a["sha1"] = json!(sha1_hex(&body));
            a["size"] = json!(body.len());
            if served.insert(rel.clone()) {
                out.push((rel, body));
            }
        }
        out
    };
    let mut profile: Value = serde_json::from_str(&to263(era("26.4").profile)).unwrap();
    profile["data"]["PATCHED_SHA"]["client"] = json!(format!("'{patched_sha}'"));
    let mut version: Value = serde_json::from_str(&to263(era("26.4").version.unwrap())).unwrap();
    let mut bodies = rehost(&mut profile);
    bodies.extend(rehost(&mut version));
    for (rel, body) in bodies {
        get(&server, &format!("/fm/{rel}"), body).await;
    }
    let jar = zip_of(&[
        (
            "install_profile.json".into(),
            profile.to_string().into_bytes(),
        ),
        ("version.json".into(), version.to_string().into_bytes()),
        ("data/client.lzma".into(), b"binary patches".to_vec()),
    ]);
    let rel = format!("net/minecraftforge/forge/{full}/forge-{full}-installer.jar");
    let sha512 = {
        use sha2::{Digest, Sha512};
        hex::encode(Sha512::digest(&jar))
    };
    get(&server, &format!("/{rel}.sha512"), sha512.into_bytes()).await;
    // A wrong .sha1 beside it: never read when the .sha512 is there.
    get(&server, &format!("/{rel}.sha1"), b"0".repeat(40)).await;
    get(&server, &format!("/{rel}"), jar).await;

    let dir = tempfile::tempdir().unwrap();
    let ctx = Ctx::new(
        crate::Layout::new(dir.path()),
        Endpoints::all(&uri),
        ClientOpts { allow_http: true },
    )
    .unwrap();
    let layout = &ctx.layout;
    let installer_dir = layout
        .libraries()
        .join(format!("net/minecraftforge/forge/{full}"));
    fs::create_dir_all(&installer_dir).unwrap();
    let out = installer_dir.join("patch-out");
    // First a patch unlike the profile's sha1: refused, no record.
    fs::write(&out, b"patcheX").unwrap();
    let cfg = InstanceConfig {
        forge: Some(full.into()),
        ..InstanceConfig::new("forge", "26.3")
    };
    create(layout, &cfg).unwrap();
    let bad = install(&ctx, "forge", |_| {}).await;
    assert!(
        matches!(&bad, Err(Error::BadData(m)) if m.contains("Forge")),
        "{bad:?}"
    );
    assert!(installed(layout, "forge").unwrap().is_none());
    fs::write(&out, b"patched").unwrap();
    let got = install(&ctx, "forge", |_| {}).await.unwrap();
    assert_eq!(got.forge.as_deref(), Some(full));
    assert_eq!(got.version.id, "26.3-forge-67.0.4");
    assert_eq!(
        got.version.main_class,
        "net.minecraftforge.bootstrap.ForgeBootstrap"
    );
    assert!(!client_on_classpath(
        got.forge.as_deref(),
        &got.version.main_class
    ));
    let patched = format!("net/minecraftforge/forge/{full}/forge-{full}-client.jar");
    let lib = got
        .version
        .libraries
        .iter()
        .find(|l| l.rel_path == patched)
        .expect("the patched jar is on the classpath");
    assert_eq!(
        lib.hash,
        Some(crate::download::Hash::Sha1(patched_sha.clone()))
    );
    assert_eq!(
        fs::read(layout.libraries().join(&patched)).unwrap(),
        b"patched"
    );
    let back = installed(layout, "forge").unwrap().expect("installed");
    assert!(verify(layout, &back, Verify::Full).unwrap().is_empty());
    // Our pad jar never goes into a Forge game.
    let mods = layout.instance("forge").unwrap().join(".minecraft/mods");
    let jars: Vec<_> = fs::read_dir(&mods)
        .map(|d| d.map(|e| e.unwrap().file_name()).collect())
        .unwrap_or_default();
    assert!(jars.is_empty(), "{jars:?}");
    // The launcher's own launch plan (the rig expands arguments by itself): Forge's entry point, the patched jar on
    // the classpath, Mojang's jar off it, every placeholder of Forge's profile filled in.
    let session = crate::auth::Session::for_tests(
        "Steve",
        "uuid-1",
        "token",
        std::time::SystemTime::now() + std::time::Duration::from_secs(3600),
    );
    let host = crate::host::HostInfo {
        gaming_mode: false,
        gamemoderun: None,
        mangohud: None,
        gamescope: None,
        is_steam_deck: false,
        total_ram_mb: 16_384,
    };
    let plan = crate::launch::plan(layout, &back, &cfg, &session, &host).unwrap();
    let args: Vec<String> = (plan.args.iter())
        .filter_map(|a| match a {
            crate::launch::Arg::Plain(p) => Some(p.clone()),
            crate::launch::Arg::Secret(_) => None,
        })
        .collect();
    assert!(
        args.iter()
            .any(|a| a == "net.minecraftforge.bootstrap.ForgeBootstrap"),
        "{args:?}"
    );
    let cp = (args.iter().position(|a| a == "-cp" || a == "-classpath"))
        .map(|i| args[i + 1].clone())
        .expect("a classpath");
    assert!(cp.contains(&patched), "{cp}");
    assert!(!cp.contains("versions/26.3/26.3.jar"), "{cp}");
    assert!(!args.iter().any(|a| a.contains("${")), "{args:?}");
    // The same game on NeoForge or Fabric is another install; two loaders at once are refused.
    let fabric = InstanceConfig {
        forge: None,
        fabric_loader: Some("0.20.1".into()),
        ..cfg.clone()
    };
    crate::instance::save(layout, &fabric).unwrap();
    assert!(installed(layout, "forge").unwrap().is_none());
    let both = InstanceConfig {
        forge: Some(full.into()),
        ..fabric
    };
    assert!(matches!(both.validate(), Err(Error::Config(_))));
}
