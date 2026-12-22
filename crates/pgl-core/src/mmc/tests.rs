use super::*;
use crate::mojang::resolve::resolve;
use crate::mojang::rules::Env;

const B173: &[u8] = include_bytes!("../../tests/fixtures/b1.7.3.json");
const PACK: &[u8] = include_bytes!("../../tests/fixtures/bta-8_0_1-mmc-pack.json");
const MC: &[u8] = include_bytes!("../../tests/fixtures/bta-8_0_1-net.minecraft.json");
const LWJGL3: &[u8] = include_bytes!("../../tests/fixtures/bta-8_0_1-org.lwjgl.json");
const JARMOD: &[u8] = include_bytes!("../../tests/fixtures/bta-8_0_1-custom.jarmod.bta.json");
const CFG: &str = "InstanceType=OneSix\niconKey=v8_0_1\nname=Better than Adventure! (Managed)\n";

fn jar(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, b) in entries {
        w.start_file(*n, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(b).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// BTA's MultiMC zip as the owner downloaded it, with a tiny jar mod for its 25 MB one.
fn bta_zip(at: &Path, jarmod: &[u8], extra: &[(&str, &[u8])]) {
    bta_zip_with(at, MC, jarmod, extra)
}

/// [`bta_zip`] with `mc` for its Minecraft patch.
fn bta_zip_with(at: &Path, mc: &[u8], jarmod: &[u8], extra: &[(&str, &[u8])]) {
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("mmc-pack.json", PACK),
        ("instance.cfg", CFG.as_bytes()),
        ("v8_0_1.png", b"\x89PNG"),
        ("patches/net.minecraft.json", mc),
        ("patches/org.lwjgl.json", LWJGL3),
        ("patches/custom.jarmod.bta.json", JARMOD),
        ("jarmods/bta.jar", jarmod),
    ];
    entries.extend_from_slice(extra);
    fs::write(at, jar(&entries)).unwrap();
}

fn base() -> VersionJson {
    serde_json::from_slice(B173).unwrap()
}

#[test]
fn bta_zip_is_detected_with_its_own_name_and_icon() {
    let d = tempfile::tempdir().unwrap();
    let z = d.path().join("bta.v8.0.1.mmc.zip");
    bta_zip(
        &z,
        &jar(&[("net/minecraft/client/Minecraft.class", b"bta")]),
        &[],
    );
    let src = Source::Zip {
        path: &z,
        prefix: "",
    };
    let c = detect(&src, CFG).unwrap().unwrap();
    assert_eq!(c.title, "Better than Adventure! 8_0_1");
    assert_eq!(c.icon.as_deref(), Some("v8_0_1.png"));
    assert_eq!(c.jarmods, 1);
    assert_eq!(c.refused, None);
}

#[test]
fn bta_builds_on_mojangs_beta_with_its_own_libraries_and_java() {
    let d = tempfile::tempdir().unwrap();
    let z = d.path().join("bta.zip");
    bta_zip(
        &z,
        &jar(&[("net/minecraft/client/Minecraft.class", b"bta")]),
        &[],
    );
    let staged = d.path().join("game/mmc");
    let fp = stage(
        &Source::Zip {
            path: &z,
            prefix: "",
        },
        CFG,
        &staged,
    )
    .unwrap();
    assert_eq!(
        recorded(&d.path().join("game")).as_deref(),
        Some(fp.as_str())
    );
    assert!(staged.join("icon.png").is_file() && staged.join("jarmods/bta.jar").is_file());

    let b = build(&staged, &fp, base()).unwrap();
    assert_eq!(b.jarmods, vec![staged.join("jarmods/bta.jar")]);
    let v = &b.version;
    assert_eq!(
        v.main_class.as_deref(),
        Some("net.minecraft.client.Minecraft")
    );
    let j = v.java_version.clone().unwrap();
    assert_eq!(
        (j.component.as_str(), j.major_version),
        ("java-runtime-gamma", 17)
    );
    assert_eq!(v.id, "b1.7.3");
    let r = resolve(v, None, &Env::linux(HashMap::new())).unwrap();
    assert!(r.legacy);
    // The patch replaced Mojang's component: no launchwrapper, no LWJGL 2, LWJGL 3 natives from the classpath.
    let has = |s: &str| r.libraries.iter().any(|l| l.rel_path.contains(s));
    assert!(!has("launchwrapper") && !has("2.9."), "{:#?}", r.libraries);
    assert!(has("lwjgl-glfw/3.3.3"));
    assert!(!has("windows") && !has("macos") && !has("arm32"));
    if !crate::arm64::ACTIVE {
        // x86_64: the patch's `linux` natives.
        assert!(
            has("lwjgl-natives-linux/3.3.3"),
            "{:#?}",
            r.libraries.iter().map(|l| &l.rel_path).collect::<Vec<_>>()
        );
        assert!(!has("arm64"));
    }
    assert!(r.natives.is_empty());
    // aarch64 (natively there, simulated here): the patch's `linux-arm64` natives from LWJGL's build server, each
    // against the patch's sha1, and none of the x86_64 ones.
    let a = crate::arm64::resolve_as_arm64(v, None).unwrap();
    let natives: Vec<_> = (a.libraries.iter())
        .filter(|l| l.rel_path.contains("-natives-"))
        .collect();
    assert_eq!(natives.len(), 8, "{natives:#?}");
    for n in natives {
        assert!(
            n.rel_path.contains("-natives-linux-arm64/3.3.3-lwjgl.1/"),
            "{}",
            n.rel_path
        );
        assert!(
            n.url
                .starts_with("https://build.lwjgl.org/release/3.3.3/bin/"),
            "{}",
            n.url
        );
        assert!(matches!(n.hash, Some(crate::download::Hash::Sha1(_))));
        assert!(host_ok(&n.url));
    }
    assert!(
        a.libraries
            .iter()
            .any(|l| l.rel_path.contains("lwjgl-glfw/3.3.3/"))
    );
    // JitPack's and Maven Central's: the maven's checksum file at install; LWJGL's: the patch's sha1.
    let lib = |s: &str| r.libraries.iter().find(|l| l.rel_path.contains(s)).unwrap();
    let legacy = lib("legacy-lwjgl3");
    assert_eq!(
        legacy.url,
        "https://jitpack.io/com/github/Better-than-Adventure/legacy-lwjgl3/1.0.6/legacy-lwjgl3-1.0.6.jar"
    );
    assert!(legacy.hash.is_none());
    assert!(lib("lwjgl-glfw/3.3.3/lwjgl-glfw-3.3.3.jar").hash.is_some());
    for l in &r.libraries {
        assert!(host_ok(&l.url), "{}", l.url);
    }
    assert!(
        r.game_args
            .windows(2)
            .any(|w| w == ["--session", "${auth_session}"])
    );
    assert!(!r.game_args.iter().any(|a| a.contains("access_token")));
    // Mojang's client jar and pre-1.6 assets stay.
    assert_eq!(r.client.rel_path, "b1.7.3/b1.7.3.jar");
    assert_eq!(r.asset_index.id, "pre-1.6");
}

#[test]
fn a_changed_staged_file_or_another_beta_jar_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let z = d.path().join("bta.zip");
    bta_zip(&z, &jar(&[("a", b"a")]), &[]);
    let staged = d.path().join("mmc");
    let fp = stage(
        &Source::Zip {
            path: &z,
            prefix: "",
        },
        CFG,
        &staged,
    )
    .unwrap();
    fs::write(staged.join("jarmods/bta.jar"), jar(&[("b", b"b")])).unwrap();
    assert!(build(&staged, &fp, base()).is_err());

    // The patch's Minecraft jar must be Mojang's by sha1.
    let mc = String::from_utf8(MC.to_vec())
        .unwrap()
        .replace("43db9b498cb67058d2e12d394e6507722e71bb45", &"0".repeat(40));
    let z = d.path().join("other.zip");
    fs::write(
        &z,
        jar(&[
            ("mmc-pack.json", PACK),
            ("patches/net.minecraft.json", mc.as_bytes()),
            ("patches/org.lwjgl.json", LWJGL3),
            ("patches/custom.jarmod.bta.json", JARMOD),
            ("jarmods/bta.jar", &jar(&[("a", b"a")])),
        ]),
    )
    .unwrap();
    let staged = d.path().join("mmc2");
    let fp = stage(
        &Source::Zip {
            path: &z,
            prefix: "",
        },
        "",
        &staged,
    )
    .unwrap();
    let e = build(&staged, &fp, base()).unwrap_err();
    assert!(e.to_string().contains("not Mojang's"), "{e}");
}

#[test]
fn other_hosts_local_libraries_tokens_and_missing_patches_refuse() {
    let d = tempfile::tempdir().unwrap();
    let cases: [(&str, &str); 5] = [
        ("https://jitpack.io/", "https://evil.example/"),
        ("https://jitpack.io/", "http://jitpack.io/"),
        (
            "\"url\": \"https://repo.maven.apache.org/maven2/\"\n    },\n    {\n      \"name\": \"com.formdev",
            "\"url\": \"https://repo.maven.apache.org/maven2/\", \"MMC-hint\": \"local\"\n    },\n    {\n      \"name\": \"com.formdev",
        ),
        ("--uuid ${auth_uuid}", "--token ${auth_access_token}"),
        (
            "\"compatibleJavaMajors\": [\n    17",
            "\"compatibleJavaMajors\": [\n    11",
        ),
    ];
    for (from, to) in cases {
        let mc = String::from_utf8(MC.to_vec()).unwrap();
        assert!(mc.contains(from), "{from}");
        let mc = mc.replace(from, to);
        let z = d.path().join("x.zip");
        bta_zip(&z, &jar(&[("a", b"a")]), &[]);
        let mut entries = vec![
            ("mmc-pack.json", PACK),
            ("patches/net.minecraft.json", mc.as_bytes()),
            ("patches/org.lwjgl.json", LWJGL3),
            ("patches/custom.jarmod.bta.json", JARMOD),
        ];
        let j = jar(&[("a", b"a")]);
        entries.push(("jarmods/bta.jar", &j));
        fs::write(&z, jar(&entries)).unwrap();
        let src = Source::Zip {
            path: &z,
            prefix: "",
        };
        let c = detect(&src, "").unwrap().unwrap();
        assert!(matches!(c.refused, Some(Refused::Other(_))), "{to}: {c:?}");
        assert!(stage(&src, "", &d.path().join("s")).is_err(), "{to}");
    }
    // A component without a patch would come from MultiMC's meta server.
    let z = d.path().join("y.zip");
    fs::write(
        &z,
        jar(&[
            ("mmc-pack.json", PACK),
            ("patches/net.minecraft.json", MC),
            ("jarmods/bta.jar", &jar(&[("a", b"a")])),
        ]),
    )
    .unwrap();
    let c = detect(
        &Source::Zip {
            path: &z,
            prefix: "",
        },
        "",
    )
    .unwrap()
    .unwrap();
    assert!(
        matches!(&c.refused, Some(Refused::Other(m)) if m.contains("custom.jarmod.bta")),
        "{c:?}"
    );
}

#[test]
fn btas_updater_is_recognised_by_its_jar() {
    let d = tempfile::tempdir().unwrap();
    let z = d.path().join("bta.updater.v3.0.mmc.zip");
    bta_zip(
        &z,
        &jar(&[
            ("b100/installer/Main.class", b"x"),
            ("META-INF/MANIFEST.MF", b"m"),
        ]),
        &[],
    );
    let c = detect(
        &Source::Zip {
            path: &z,
            prefix: "",
        },
        CFG,
    )
    .unwrap()
    .unwrap();
    assert_eq!(c.refused, Some(Refused::Updater));
}

#[test]
fn jar_mods_merge_over_the_client_jar_later_wins_without_signatures() {
    let d = tempfile::tempdir().unwrap();
    let vanilla = d.path().join("client.jar");
    fs::write(
        &vanilla,
        jar(&[
            ("META-INF/MANIFEST.MF", b"mojang"),
            ("META-INF/MOJANG_C.SF", b"sig"),
            ("A.class", b"vanilla-a"),
            ("C.class", b"vanilla-c"),
        ]),
    )
    .unwrap();
    let m1 = d.path().join("m1.jar");
    let m2 = d.path().join("m2.jar");
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    w.add_directory("assets/block/", zip::write::SimpleFileOptions::default())
        .unwrap();
    for (n, b) in [("A.class", b"m1-a"), ("B.class", b"m1-b")] {
        w.start_file(n, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(b).unwrap();
    }
    fs::write(&m1, w.finish().unwrap().into_inner()).unwrap();
    fs::write(
        &m2,
        jar(&[
            ("B.class", b"m2-b"),
            ("META-INF/MANIFEST.MF", b"mod"),
            ("META-INF/X.RSA", b"sig"),
        ]),
    )
    .unwrap();
    let out = d.path().join("out/merged.jar");
    merge_jar(&vanilla, &[m1.clone(), m2.clone()], &out).unwrap();
    let mut z = zip::ZipArchive::new(fs::File::open(&out).unwrap()).unwrap();
    let mut read = |n: &str| -> Option<String> {
        let mut s = String::new();
        z.by_name(n).ok()?.read_to_string(&mut s).ok()?;
        Some(s)
    };
    assert_eq!(read("A.class").as_deref(), Some("m1-a"));
    assert_eq!(read("B.class").as_deref(), Some("m2-b"));
    assert_eq!(read("C.class").as_deref(), Some("vanilla-c"));
    assert_eq!(read("META-INF/MANIFEST.MF").as_deref(), Some("mod"));
    assert_eq!(read("META-INF/MOJANG_C.SF"), None);
    assert_eq!(read("META-INF/X.RSA"), None);
    // A jar mod's folder entries stay (BTA lists its texture folders as resources).
    assert!(z.by_name("assets/block/").is_ok_and(|f| f.is_dir()));
    // The same inputs make the same bytes.
    let first = fs::read(&out).unwrap();
    merge_jar(&vanilla, &[m1, m2], &out).unwrap();
    assert_eq!(first, fs::read(&out).unwrap());
}

#[test]
fn a_hostile_jar_mods_names_are_dropped_part_by_part() {
    let d = tempfile::tempdir().unwrap();
    let vanilla = d.path().join("client.jar");
    fs::write(&vanilla, jar(&[("A.class", b"vanilla-a")])).unwrap();
    let m = d.path().join("m.jar");
    fs::write(
        &m,
        jar(&[
            ("a..b.class", b"kept"),
            ("x/../A.class", b"evil"),
            ("/abs.class", b"evil"),
            ("C:/drive.class", b"evil"),
            ("back\\slash.class", b"evil"),
            ("./dot.class", b"evil"),
            ("aux.class", b"kept"),
        ]),
    )
    .unwrap();
    let out = d.path().join("merged.jar");
    merge_jar(&vanilla, &[m], &out).unwrap();
    let mut z = zip::ZipArchive::new(fs::File::open(&out).unwrap()).unwrap();
    let mut names: Vec<String> = (0..z.len())
        .map(|i| z.by_index_raw(i).unwrap().name().unwrap().to_string())
        .collect();
    names.sort();
    // `..` inside a name is a name, and a Windows device name is fine inside a jar (never a file on disk).
    assert_eq!(names, ["A.class", "a..b.class", "aux.class"]);
}

/// The line Import shows before the import (`Custom::changes`): exactly when a patch takes a library from JitPack or
/// starts a main class that is none of Mojang's. Information only: every such instance stays importable.
#[test]
fn changes_are_jitpack_libraries_and_a_main_class_not_mojangs() {
    let d = tempfile::tempdir().unwrap();
    let jarmod = jar(&[("net/minecraft/client/Minecraft.class", b"bta")]);
    let detect_with = |mc: &[u8]| {
        let z = d.path().join("i.zip");
        bta_zip_with(&z, mc, &jarmod, &[]);
        let c = detect(
            &Source::Zip {
                path: &z,
                prefix: "",
            },
            CFG,
        )
        .unwrap()
        .unwrap();
        assert_eq!(c.refused, None, "{c:?}");
        c.changes
    };
    let mc = std::str::from_utf8(MC).unwrap();
    let with_main = |main: &str| {
        let mut v: serde_json::Value = serde_json::from_str(mc).unwrap();
        v["mainClass"] = main.into();
        v.to_string()
    };
    // BTA as published: its libraries from JitPack, no main class of its own.
    assert_eq!(
        detect_with(MC),
        Changes {
            jitpack: true,
            main_class: false
        }
    );
    // The same libraries from Maven Central: nothing to say.
    let central = mc.replace(
        "https://jitpack.io/",
        "https://repo.maven.apache.org/maven2/",
    );
    assert!(!central.contains("jitpack"));
    assert_eq!(detect_with(central.as_bytes()), Changes::default());
    assert!(!Changes::default().any());
    // A main class of the author's own, without JitPack.
    let central_main = {
        let mut v: serde_json::Value = serde_json::from_str(&central).unwrap();
        v["mainClass"] = "com.example.Start".into();
        v.to_string()
    };
    let c = detect_with(central_main.as_bytes());
    assert_eq!(
        c,
        Changes {
            jitpack: false,
            main_class: true
        }
    );
    assert!(c.any());
    // Mojang's own main classes are not a change.
    for m in MOJANG_MAINS {
        let v = {
            let mut v: serde_json::Value = serde_json::from_str(&central).unwrap();
            v["mainClass"] = m.into();
            v.to_string()
        };
        assert_eq!(detect_with(v.as_bytes()), Changes::default(), "{m}");
    }
    // Both at once.
    assert_eq!(
        detect_with(with_main("com.example.Start").as_bytes()),
        Changes {
            jitpack: true,
            main_class: true
        }
    );
    // A host that only looks like JitPack is refused by the host rule, not taken for it.
    let lookalike = mc.replace("https://jitpack.io/", "https://jitpack.io.example.com/");
    let z = d.path().join("l.zip");
    bta_zip_with(&z, lookalike.as_bytes(), &jarmod, &[]);
    let c = detect(
        &Source::Zip {
            path: &z,
            prefix: "",
        },
        CFG,
    )
    .unwrap()
    .unwrap();
    assert!(c.refused.is_some() && !c.changes.jitpack, "{c:?}");
}

/// A MultiMC zip with one patch or jar mod whose name Windows cannot hold (or that is no plain name) is refused
/// whole, the refusal naming that entry made safe to show.
#[test]
fn an_unsafe_entry_name_in_an_instance_zip_is_named() {
    let d = tempfile::tempdir().unwrap();
    let jarmod = jar(&[("net/minecraft/client/Minecraft.class", b"bta")]);
    for (entry, shown) in [
        ("jarmods/nul.jar", "jarmods/nul.jar"),
        ("patches/a:b.json", "patches/a:b.json"),
        ("jarmods/x\u{7}?.jar", "jarmods/x?.jar"),
        ("patches/-x.json", "patches/-x.json"),
    ] {
        let z = d.path().join("u.zip");
        bta_zip(&z, &jarmod, &[(entry, b"{}")]);
        let src = Source::Zip {
            path: &z,
            prefix: "",
        };
        let got = detect(&src, CFG);
        assert!(
            matches!(&got, Err(Error::UnsafeName { name, .. }) if name == shown),
            "{entry}: {got:?}"
        );
        let staged = stage(&src, CFG, &d.path().join("s"));
        assert!(
            matches!(&staged, Err(Error::UnsafeName { name, .. }) if name == shown),
            "{entry}"
        );
    }
}

/// A damaged entry (its bytes are not what its CRC-32 says) is refused by every reader of one: a MultiMC zip's, the
/// Forge and the NeoForge installers' (all read to the entry's end, where the zip reader compares the CRC).
#[test]
fn a_damaged_entry_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("i.zip");
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    w.start_file("mmc-pack.json", stored).unwrap();
    w.write_all(b"the recorded bytes").unwrap();
    let mut b = w.finish().unwrap().into_inner();
    let read = |b: &[u8]| {
        std::fs::write(&p, b).unwrap();
        let src = Source::Zip {
            path: &p,
            prefix: "",
        };
        let zip = || zip::ZipArchive::new(std::fs::File::open(&p).unwrap()).unwrap();
        [
            src.read("mmc-pack.json", 1 << 20).map(|_| ()),
            crate::forge::read_entry(&mut zip(), "mmc-pack.json", 1 << 20, &p).map(|_| ()),
            crate::neoforge::read_entry(&mut zip(), "mmc-pack.json", 1 << 20, &p).map(|_| ()),
        ]
    };
    assert!(read(&b).iter().all(|r| r.is_ok()));
    let i = b.windows(18).position(|w| w == b"the recorded bytes");
    b[i.unwrap()] = b'T';
    assert!(read(&b).iter().all(|r| r.is_err()));
}
