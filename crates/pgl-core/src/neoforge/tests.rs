use super::*;
use crate::net::{ClientOpts, http_client};
use serde_json::{Value, json};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

const PROFILE: &str =
    include_str!("../../tests/fixtures/neoforge-26.4.0.21-beta-install_profile.json");
const VERSION: &str = include_str!("../../tests/fixtures/neoforge-26.4.0.21-beta-version.json");
const NEO: &str = "26.4.0.21-beta";
const PATCHED: &str = "net/neoforged/minecraft-client-patched/26.4.0.21-beta/minecraft-client-patched-26.4.0.21-beta.jar";
const TOOLS: &str =
    "net/neoforged/installertools/installertools/4.0.17/installertools-4.0.17-fatjar.jar";

fn client() -> reqwest::Client {
    http_client(
        ClientOpts { allow_http: true },
        crate::net::AllowedHosts::default(),
    )
    .unwrap()
}

/// A zip of `files` (name, bytes), stored, no times.
fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default());
        for (name, bytes) in files {
            z.start_file(*name, opts).unwrap();
            std::io::Write::write_all(&mut z, bytes).unwrap();
        }
        z.finish().unwrap();
    }
    buf.into_inner()
}

/// An installer jar holding `profile` and `version` (and a fake binary patch file).
fn installer_jar(dir: &Path, profile: &str, version: &str) -> PathBuf {
    let p = dir.join("installer.jar");
    fs::write(
        &p,
        zip_of(&[
            ("install_profile.json", profile.as_bytes()),
            ("version.json", version.as_bytes()),
            ("data/client.lzma", b"binary patches"),
        ]),
    )
    .unwrap();
    p
}

#[tokio::test]
async fn lists_neoforge_versions_of_one_minecraft_newest_first() {
    let server = MockServer::start().await;
    let body = json!({"isSnapshot": false, "versions": [
        "20.2.3-beta", "26.3.0.118", "26.3.0.119", "26.4.0.3-beta", "26.4.0.21-beta", "26.4.0.9-beta", "26.4.0.30-beta",
        "26.40.0.1", "26.4.1.2", "26.4.0.x-beta"
    ]});
    Mock::given(method("GET"))
        .and(path("/api/maven/versions/releases/net/neoforged/neoforge"))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(&server)
        .await;
    let ep = Endpoints::all(&server.uri());
    let l264 = neoforge_versions(&client(), &ep, "26.4").await.unwrap();
    let names: Vec<&str> = l264.iter().map(|r| r.version.as_str()).collect();
    // Numeric order (21 over 9 over 3), not the order served; 26.40.x, 26.4.1.x and an unreadable one are left out.
    assert_eq!(
        names,
        [
            "26.4.0.30-beta",
            "26.4.0.21-beta",
            "26.4.0.9-beta",
            "26.4.0.3-beta"
        ]
    );
    assert!(l264.iter().all(|r| !r.stable));
    // Only betas: the newest beta (26.4).
    assert_eq!(pick(&l264).unwrap().version, "26.4.0.30-beta");
    let l263 = neoforge_versions(&client(), &ep, "26.3").await.unwrap();
    assert_eq!(pick(&l263).unwrap().version, "26.3.0.119");
    assert!(l263.iter().all(|r| r.stable));
    let l2641 = neoforge_versions(&client(), &ep, "26.4.1").await.unwrap();
    assert_eq!(l2641.len(), 1);
    assert_eq!(pick(&[]), None);
    // What `pgl instance new --neoforge` asks for: latest, a listed version, not another Minecraft's.
    let r = |mc: &'static str, want: &'static str| {
        let ep = ep.clone();
        async move { resolve_version(&client(), &ep, mc, want).await }
    };
    // `latest` where a NeoForge pad jar is embedded: the NeoForge it is built against (its lock's loader), pinned per
    // launcher release, not NeoForge's newest beta.
    assert_eq!(pinned("26.4"), Some(NEO));
    assert_eq!(r("26.4", "latest").await.unwrap(), NEO);
    assert_eq!(r("26.4", "26.4.0.30-beta").await.unwrap(), "26.4.0.30-beta");
    // 26.4.1 has its own NeoForge pad jar, built on a 26.4.1 NeoForge: `latest` is that pin, so a listing without it
    // refuses `latest`; a listed version is still taken by name.
    assert!(pinned("26.4.1").is_some_and(|p| p.starts_with("26.4.1.")));
    assert!(matches!(r("26.4.1", "latest").await, Err(Error::Config(_))));
    assert_eq!(r("26.4.1", "26.4.1.2").await.unwrap(), "26.4.1.2");
    if pinned("26.3").is_none() {
        assert_eq!(r("26.3", "latest").await.unwrap(), "26.3.0.119");
    }
    assert_eq!(r("26.4", "26.4.0.9-beta").await.unwrap(), "26.4.0.9-beta");
    assert!(matches!(
        r("26.4", "26.3.0.119").await,
        Err(Error::Config(_))
    ));
    // 1.21.1 is a NeoForge version (21.1.N), only not in this listing.
    assert!(matches!(r("1.21.1", "latest").await, Err(Error::Config(_))));
    for bad in [
        "1.20.1",
        "1.20",
        "26.4-pre-1",
        "26.4-rc-1",
        "25.4",
        "24w14a",
        "",
    ] {
        assert!(
            matches!(
                neoforge_versions(&client(), &ep, bad).await,
                Err(Error::Unsupported(_))
            ),
            "{bad}"
        );
    }
}

#[test]
fn the_installer_is_named_by_a_checked_version() {
    let ep = Endpoints::all("https://maven.example");
    let (rel, url) = installer(&ep, NEO).unwrap();
    assert_eq!(
        rel,
        "net/neoforged/neoforge/26.4.0.21-beta/neoforge-26.4.0.21-beta-installer.jar"
    );
    assert_eq!(url, format!("https://maven.example/releases/{rel}"));
    for bad in [
        "",
        "../x",
        "26.4",
        "26.4.0.21.1",
        "26.4.0.21/../../x",
        "26.4.0.21-beta?x",
    ] {
        assert!(
            matches!(installer(&ep, bad), Err(Error::Config(_))),
            "{bad}"
        );
    }
}

/// The real 26.4.0.21-beta installer's profiles: read, the server-only processor left out, the one client processor
/// planned with every token expanded, the patched jar an output in the staging folder.
#[test]
fn reads_and_plans_the_real_26_4_installer() {
    let dir = tempfile::tempdir().unwrap();
    let jar = installer_jar(dir.path(), PROFILE, VERSION);
    let inst = read_installer(&jar, "26.4", NEO).unwrap();
    assert_eq!(inst.profile.id, "neoforge-26.4.0.21-beta");
    assert_eq!(
        inst.profile.main_class.as_deref(),
        Some("net.neoforged.fml.startup.Client")
    );
    assert_eq!(inst.libraries.len(), 29);
    assert!(inst.libraries.iter().any(|l| l.rel_path == TOOLS));
    assert!(inst.libraries.iter().all(|l| l.hash.is_some()));
    let libs = dir.path().join("libraries");
    let (mc, staging) = (dir.path().join("26.4.jar"), dir.path().join("staging"));
    let plan = inst
        .plan(&Paths {
            libraries: &libs,
            minecraft_jar: &mc,
            installer: &jar,
            staging: &staging,
            minecraft: "26.4",
        })
        .unwrap();
    assert_eq!(plan.steps.len(), 1, "the server's EXTRACT_FILES is not run");
    let step = &plan.steps[0];
    assert_eq!(step.jar, libs.join(TOOLS));
    assert_eq!(step.classpath, vec![libs.join(TOOLS)]);
    // Built as the plan builds them (`safe_join`: `\\` between the parts on Windows), so the strings agree there too.
    let staged = crate::layout::safe_join(&staging.join("out"), PATCHED).unwrap();
    let patch = crate::layout::safe_join(&staging.join("data"), "data/client.lzma").unwrap();
    let s = |p: &Path| p.to_str().unwrap().to_string();
    assert_eq!(
        step.args,
        vec![
            "--task".to_string(),
            "PROCESS_MINECRAFT_JAR".into(),
            "--no-mod-manifest".into(),
            "--input".into(),
            s(&mc),
            "--output".into(),
            s(&staged),
            "--extract-libraries-to".into(),
            format!("{}/libraries/", s(&staging)),
            "--apply-patches".into(),
            s(&patch),
        ]
    );
    assert_eq!(fs::read(&patch).unwrap(), b"binary patches");
    assert_eq!(step.outputs, vec![(staged.clone(), None)]);
    assert_eq!(plan.produced, vec![(staged, PATCHED.to_string())]);
}

#[test]
fn an_installer_for_anything_else_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let jar = installer_jar(dir.path(), PROFILE, VERSION);
    // Another Minecraft or NeoForge version than asked for.
    assert!(matches!(
        read_installer(&jar, "26.3", NEO),
        Err(Error::BadData(_))
    ));
    assert!(matches!(
        read_installer(&jar, "26.4", "26.4.0.20-beta"),
        Err(Error::BadData(_))
    ));
    // A profile spec this launcher does not know.
    let spec2 = PROFILE.replacen("\"spec\": 1", "\"spec\": 2", 1);
    assert_ne!(spec2, PROFILE);
    let jar = installer_jar(dir.path(), &spec2, VERSION);
    assert!(matches!(
        read_installer(&jar, "26.4", NEO),
        Err(Error::BadData(_))
    ));
    // A launcher profile that does not build on the version.
    let other = VERSION.replacen(
        "\"inheritsFrom\": \"26.4\"",
        "\"inheritsFrom\": \"26.3\"",
        1,
    );
    assert_ne!(other, VERSION);
    let jar = installer_jar(dir.path(), PROFILE, &other);
    assert!(matches!(
        read_installer(&jar, "26.4", NEO),
        Err(Error::BadData(_))
    ));
    // Not a zip.
    let p = dir.path().join("not.jar");
    fs::write(&p, b"html").unwrap();
    assert!(matches!(
        read_installer(&p, "26.4", NEO),
        Err(Error::BadData(_))
    ));
}

#[test]
fn a_token_or_processor_jar_it_does_not_know_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let libs = dir.path().join("libraries");
    let (mc, staging) = (dir.path().join("26.4.jar"), dir.path().join("staging"));
    let plan_of = |profile: &str| {
        let jar = installer_jar(dir.path(), profile, VERSION);
        read_installer(&jar, "26.4", NEO).unwrap().plan(&Paths {
            libraries: &libs,
            minecraft_jar: &mc,
            installer: &jar,
            staging: &staging,
            minecraft: "26.4",
        })
    };
    let token = PROFILE.replacen("\"{BINPATCH}\"", "\"{SECRET}\"", 1);
    assert_ne!(token, PROFILE);
    assert!(matches!(plan_of(&token), Err(Error::BadData(m)) if m.contains("{SECRET}")));
    // A processor jar that is not one of the profile's (hash-checked) libraries.
    let mut p: Value = serde_json::from_str(PROFILE).unwrap();
    for pr in p["processors"].as_array_mut().unwrap() {
        pr["jar"] = json!("com.example:evil:1");
    }
    assert!(matches!(plan_of(&p.to_string()), Err(Error::BadData(m)) if m.contains("evil")));
}

fn one_step_plan(dir: &Path, sha: Option<String>) -> Plan {
    let tools = dir.join("tools.jar");
    fs::write(
        &tools,
        zip_of(&[(
            "META-INF/MANIFEST.MF",
            b"Manifest-Version: 1.0\r\nMain-Class: net.neoforged.installertools.ConsoleTool\r\n",
        )]),
    )
    .unwrap();
    let staged = dir.join("staging/out").join(PATCHED);
    Plan {
        steps: vec![Step {
            classpath: vec![tools.clone()],
            jar: tools,
            args: vec!["--output".into(), staged.to_str().unwrap().into()],
            outputs: vec![(staged.clone(), sha)],
        }],
        flavor: "NeoForge",
        produced: vec![(staged, PATCHED.to_string())],
    }
}

#[test]
fn the_processors_output_moves_into_libraries_with_its_hash() {
    let dir = tempfile::tempdir().unwrap();
    let libs = dir.path().join("libraries");
    let plan = one_step_plan(dir.path(), None);
    let ran = std::sync::Mutex::new(Vec::new());
    let made = execute(&plan, &libs, |step, main| {
        ran.lock().unwrap().push(main.to_string());
        fs::write(&step.args[1], b"patched client").unwrap();
        Ok(())
    })
    .unwrap();
    assert!(made.recompressed.is_empty());
    let got = made.files;
    assert_eq!(
        ran.into_inner().unwrap(),
        ["net.neoforged.installertools.ConsoleTool"]
    );
    assert_eq!(fs::read(libs.join(PATCHED)).unwrap(), b"patched client");
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].rel_path, PATCHED);
    assert_eq!(got[0].size, Some(14));
    assert_eq!(
        got[0].hash,
        Some(crate::download::Hash::Sha1(sha1_hex(b"patched client")))
    );

    // A processor that leaves nothing, or a file that is not the hash the profile gives: the step fails, nothing moves.
    let dir = tempfile::tempdir().unwrap();
    let libs = dir.path().join("libraries");
    let plan = one_step_plan(dir.path(), None);
    assert!(matches!(
        execute(&plan, &libs, |_, _| Ok(())),
        Err(Error::BadData(m)) if m.contains("left no")
    ));
    let plan = one_step_plan(dir.path(), Some(sha1_hex(b"what the profile says")));
    assert!(matches!(
        execute(&plan, &libs, |step, _| {
            fs::write(&step.args[1], b"something else").unwrap();
            Ok(())
        }),
        Err(Error::BadData(m)) if m.contains("sha1")
    ));
    assert!(!libs.join(PATCHED).exists());
    // A failing processor stops the install.
    assert!(execute(&plan, &libs, |_, _| Err(Error::BadData("boom".into()))).is_err());
}

/// A jar of `files`, deflated at `level` (Forge's processors write with the JVM's deflater, level 6).
fn deflated_zip(files: &[(&str, &[u8])], level: i64) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .compression_level(Some(level))
            .last_modified_time(zip::DateTime::default());
        for (name, bytes) in files {
            z.start_file(*name, opts).unwrap();
            std::io::Write::write_all(&mut z, bytes).unwrap();
        }
        z.finish().unwrap();
    }
    buf.into_inner()
}

/// Class-like entries that compress differently at different levels.
fn jar_entries(changed: bool) -> Vec<(&'static str, Vec<u8>)> {
    let class: Vec<u8> = (0..40_000u32)
        .flat_map(|i| format!("net/minecraft/Thing{} ", i % 977 * (i % 13)).into_bytes())
        .collect();
    let mut other = b"Manifest-Version: 1.0\r\n".repeat(50);
    if changed {
        other[7] ^= 1;
    }
    vec![
        ("net/minecraft/Thing.class", class),
        ("META-INF/MANIFEST.MF", other),
    ]
}

fn jar(changed: bool, level: i64) -> Vec<u8> {
    let e = jar_entries(changed);
    let files: Vec<(&str, &[u8])> = e.iter().map(|(n, b)| (*n, b.as_slice())).collect();
    deflated_zip(&files, level)
}

#[test]
fn an_output_deflated_otherwise_is_rebuilt_to_the_profiles_exact_bytes() {
    // The profile's sha1 is of the jar deflated at level 6 by classic zlib; this host's deflater writes the same
    // entries otherwise (as zlib-ng does; here another level): rebuilt with classic zlib, the file is the profile's
    // byte for byte after one run, and nothing is left for the content check.
    let reference = jar(false, 6);
    for local in [jar(false, 1), jar(false, 9)] {
        assert_ne!(sha1_hex(&reference), sha1_hex(&local));
        let dir = tempfile::tempdir().unwrap();
        let libs = dir.path().join("libraries");
        let plan = one_step_plan(dir.path(), Some(sha1_hex(&reference)));
        let runs = std::sync::atomic::AtomicUsize::new(0);
        let made = execute(&plan, &libs, |step, _| {
            runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            fs::write(&step.args[1], &local).unwrap();
            Ok(())
        })
        .unwrap();
        assert_eq!(runs.into_inner(), 1);
        assert_eq!(fs::read(libs.join(PATCHED)).unwrap(), reference);
        assert!(made.recompressed.is_empty());
        assert_eq!(
            made.files[0].hash,
            Some(crate::download::Hash::Sha1(sha1_hex(&reference)))
        );
    }
}

#[test]
fn an_output_the_rebuild_cannot_match_is_accepted_after_a_second_run() {
    // The profile's sha1 is of a jar at level 9, which the rebuild (level 6, Forge's) does not reproduce: the step
    // runs twice, the content agrees, the output is accepted as it was written (the last resort).
    let reference = jar(false, 9);
    let local = jar(false, 1);
    assert_ne!(sha1_hex(&reference), sha1_hex(&local));
    assert_ne!(sha1_hex(&reference), sha1_hex(&jar(false, 6)));
    let dir = tempfile::tempdir().unwrap();
    let libs = dir.path().join("libraries");
    let plan = one_step_plan(dir.path(), Some(sha1_hex(&reference)));
    let runs = std::sync::atomic::AtomicUsize::new(0);
    let made = execute(&plan, &libs, |step, _| {
        runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        fs::write(&step.args[1], &local).unwrap();
        Ok(())
    })
    .unwrap();
    assert_eq!(runs.into_inner(), 2);
    assert_eq!(fs::read(libs.join(PATCHED)).unwrap(), local);
    // The profile library of that path with that sha1 may take the file's own (instance::install).
    assert_eq!(
        made.recompressed,
        [(PATCHED.to_string(), sha1_hex(&reference))]
    );
    assert_eq!(
        made.files[0].hash,
        Some(crate::download::Hash::Sha1(sha1_hex(&local)))
    );

    // The profile's own bytes: one run, nothing rechecked.
    let dir = tempfile::tempdir().unwrap();
    let libs = dir.path().join("libraries");
    let plan = one_step_plan(dir.path(), Some(sha1_hex(&reference)));
    let runs = std::sync::atomic::AtomicUsize::new(0);
    let made = execute(&plan, &libs, |step, _| {
        runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        fs::write(&step.args[1], &reference).unwrap();
        Ok(())
    })
    .unwrap();
    assert_eq!(runs.into_inner(), 1);
    assert!(made.recompressed.is_empty());
}

#[test]
fn a_rebuilt_output_is_rebuilt_again_when_its_step_runs_a_second_time() {
    // Two outputs of one step: the first rebuilds to its profile sha1, the second (level 9) only passes the content
    // check, so the step runs twice; the first output, written again by the second run, is rebuilt again.
    let dir = tempfile::tempdir().unwrap();
    let libs = dir.path().join("libraries");
    let mut plan = one_step_plan(dir.path(), Some(sha1_hex(&jar(false, 6))));
    let second = dir.path().join("staging/out/extra.jar");
    plan.steps[0]
        .outputs
        .push((second.clone(), Some(sha1_hex(&jar(false, 9)))));
    plan.produced.push((second.clone(), "extra.jar".into()));
    let runs = std::sync::atomic::AtomicUsize::new(0);
    let made = execute(&plan, &libs, |step, _| {
        runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        for (f, _) in &step.outputs {
            fs::write(f, jar(false, 1)).unwrap();
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(runs.into_inner(), 2);
    assert_eq!(fs::read(libs.join(PATCHED)).unwrap(), jar(false, 6));
    assert_eq!(fs::read(libs.join("extra.jar")).unwrap(), jar(false, 1));
    assert_eq!(
        made.recompressed,
        [("extra.jar".to_string(), sha1_hex(&jar(false, 9)))]
    );
}

#[test]
fn an_output_whose_content_changes_between_runs_or_is_no_jar_is_refused() {
    // Level 9: the classic-zlib rebuild (level 6) cannot reach it, so the content check decides.
    let reference = jar(false, 9);
    let sha = Some(sha1_hex(&reference));
    // The second run changes one entry's content: refused, nothing moves.
    let dir = tempfile::tempdir().unwrap();
    let libs = dir.path().join("libraries");
    let plan = one_step_plan(dir.path(), sha.clone());
    let runs = std::sync::atomic::AtomicUsize::new(0);
    let r = execute(&plan, &libs, |step, _| {
        let n = runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        fs::write(&step.args[1], jar(n > 0, 1)).unwrap();
        Ok(())
    });
    assert!(
        matches!(&r, Err(Error::BadData(m)) if m.contains("different content")),
        "{r:?}"
    );
    assert!(!libs.join(PATCHED).exists());
    // An entry whose stored bytes are not its CRC-32 (a broken jar): refused.
    let entries = jar_entries(false);
    let files: Vec<(&str, &[u8])> = entries.iter().map(|(n, b)| (*n, b.as_slice())).collect();
    let mut broken = zip_of(&files);
    let at = broken
        .windows(10)
        .position(|w| w == b"net/minecr".as_slice())
        .unwrap();
    // The first match is the local header's name; the stored data begins after it: flip a byte inside the data.
    let data = at + "net/minecraft/Thing.class".len() + 100;
    broken[data] ^= 0x20;
    let dir = tempfile::tempdir().unwrap();
    let libs = dir.path().join("libraries");
    let plan = one_step_plan(dir.path(), sha.clone());
    let r = execute(&plan, &libs, |step, _| {
        fs::write(&step.args[1], &broken).unwrap();
        Ok(())
    });
    assert!(
        matches!(&r, Err(Error::BadData(m)) if m.contains("not a jar")),
        "{r:?}"
    );
    // Not a zip at all: refused on the first run's check.
    let dir = tempfile::tempdir().unwrap();
    let libs = dir.path().join("libraries");
    let plan = one_step_plan(dir.path(), sha);
    let runs = std::sync::atomic::AtomicUsize::new(0);
    let r = execute(&plan, &libs, |step, _| {
        runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        fs::write(&step.args[1], b"not a jar").unwrap();
        Ok(())
    });
    assert!(
        matches!(&r, Err(Error::BadData(m)) if m.contains("sha1") && m.contains("not a jar")),
        "{r:?}"
    );
    assert_eq!(runs.into_inner(), 1);
}

#[test]
fn zip_content_ignores_compression_and_refuses_a_name_twice() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a.jar"), dir.path().join("b.jar"));
    fs::write(&a, jar(false, 9)).unwrap();
    fs::write(&b, jar(false, 1)).unwrap();
    let ca = zip_content(&a).unwrap();
    assert_eq!(ca, zip_content(&b).unwrap());
    assert_eq!(ca.len(), 2);
    fs::write(&b, jar(true, 9)).unwrap();
    assert_ne!(ca, zip_content(&b).unwrap());
    // Two entries of one name (a writer refuses it: the raw bytes are edited into it).
    let mut twice = zip_of(&[("a.txt", b"1"), ("b.txt", b"2")]);
    for i in 0..twice.len() - 4 {
        if &twice[i..i + 5] == b"b.txt" {
            twice[i] = b'a';
        }
    }
    fs::write(&b, twice).unwrap();
    let r = zip_content(&b);
    assert!(r.is_err(), "{r:?}");
    // Over 65535 entries the count is the zip64 record's.
    let names: Vec<String> = (0..65_600).map(|i| format!("e{i}")).collect();
    let files: Vec<(&str, &[u8])> = names
        .iter()
        .map(|n| (n.as_str(), b"x".as_slice()))
        .collect();
    fs::write(&b, zip_of(&files)).unwrap();
    assert_eq!(zip_content(&b).unwrap().len(), 65_600);
}

/// The whole install of a NeoForge game against a mock server (26.3's world of `testing::serve`, the real 26.4
/// profiles moved onto 26.3, every library served here): the installer is checked against its published sha1, its
/// libraries are downloaded and checked, the processor runs on the game's own Java (a shell script standing in for
/// it, unix only) and its output is recorded; the universal jar and installertools stay off the classpath.
#[cfg(unix)]
#[tokio::test]
async fn a_neoforge_game_installs_with_its_processor_run() {
    use crate::{
        Ctx,
        instance::{InstanceConfig, Verify, create, install, installed, verify},
        testing::{Faults, get, lib_body, serve, sha1_hex as hex1},
    };
    let server = MockServer::start().await;
    // The fake java: writes the file after `--output`, and records its arguments.
    const JAVA: &[u8] = b"#!/bin/sh\necho \"$@\" > \"$PWD/../java-args\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = --output ]; then mkdir -p \"$(dirname \"$2\")\"; printf patched > \"$2\"; fi\n  shift\ndone\n";
    serve(
        &server,
        Faults {
            java: Some(JAVA),
            ..Faults::default()
        },
    )
    .await;
    let uri = server.uri();
    let neo = "26.3.0.21-beta";
    let to263 = |s: &str| s.replace("26.4", "26.3");
    // Every library served here with the hash of the body served; installertools a jar with a main class.
    let tools = zip_of(&[(
        "META-INF/MANIFEST.MF",
        b"Manifest-Version: 1.0\nMain-Class: net.neoforged.installertools.ConsoleTool\n",
    )]);
    let mut served = std::collections::HashSet::new();
    let mut rehost = |v: &mut Value| {
        let mut out = Vec::new();
        for l in v["libraries"].as_array_mut().unwrap() {
            let a = &mut l["downloads"]["artifact"];
            let rel = a["path"].as_str().unwrap().to_string();
            let body = if rel.contains("installertools") {
                tools.clone()
            } else {
                lib_body(&rel)
            };
            a["url"] = json!(format!("{uri}/nf/{rel}"));
            a["sha1"] = json!(hex1(&body));
            a["size"] = json!(body.len());
            if served.insert(rel.clone()) {
                out.push((rel, body));
            }
        }
        out
    };
    let mut profile: Value = serde_json::from_str(&to263(PROFILE)).unwrap();
    let mut version: Value = serde_json::from_str(&to263(VERSION)).unwrap();
    let mut bodies = rehost(&mut profile);
    bodies.extend(rehost(&mut version));
    for (rel, body) in bodies {
        get(&server, &format!("/nf/{rel}"), body).await;
    }
    let jar = zip_of(&[
        ("install_profile.json", profile.to_string().as_bytes()),
        ("version.json", version.to_string().as_bytes()),
        ("data/client.lzma", b"binary patches"),
    ]);
    let rel = format!("net/neoforged/neoforge/{neo}/neoforge-{neo}-installer.jar");
    get(
        &server,
        &format!("/releases/{rel}.sha1"),
        hex1(&jar).into_bytes(),
    )
    .await;
    get(&server, &format!("/releases/{rel}"), jar).await;

    let dir = tempfile::tempdir().unwrap();
    let ctx = Ctx::new(
        crate::Layout::new(dir.path()),
        Endpoints::all(&uri),
        ClientOpts { allow_http: true },
    )
    .unwrap();
    let layout = &ctx.layout;
    let cfg = InstanceConfig {
        neoforge: Some(neo.into()),
        ..InstanceConfig::new("neo", "26.3")
    };
    create(layout, &cfg).unwrap();
    let got = install(&ctx, "neo", |_| {}).await.unwrap();
    assert_eq!(got.neoforge.as_deref(), Some(neo));
    assert_eq!(got.fabric_loader, None);
    assert_eq!(got.version.id, format!("neoforge-{neo}"));
    assert_eq!(got.version.main_class, "net.neoforged.fml.startup.Client");
    assert!(
        got.version
            .jvm_args
            .iter()
            .any(|a| a == "-DlibraryDirectory=${library_directory}")
    );
    assert!(
        got.version
            .game_args
            .iter()
            .any(|a| a == "--fml.neoForgeVersion")
    );
    let on_cp = |frag: &str| {
        got.version
            .libraries
            .iter()
            .any(|l| l.rel_path.contains(frag))
    };
    let off_cp = |frag: &str| {
        got.version
            .loader_files
            .iter()
            .any(|l| l.rel_path.contains(frag))
    };
    assert!(on_cp("fancymodloader/loader/") && !off_cp("fancymodloader/loader/"));
    for f in [
        "neoforge-26.3.0.21-beta-universal",
        "installertools",
        "minecraft-client-patched",
    ] {
        assert!(off_cp(f) && !on_cp(f), "{f}");
    }
    let patched =
        format!("net/neoforged/minecraft-client-patched/{neo}/minecraft-client-patched-{neo}.jar");
    assert_eq!(
        fs::read(layout.libraries().join(&patched)).unwrap(),
        b"patched"
    );
    // The processor got the Mojang client jar of the store and its patches from the installer.
    let args = fs::read_to_string(
        layout
            .libraries()
            .join(format!("net/neoforged/neoforge/{neo}/java-args")),
    )
    .unwrap();
    let client_jar = layout.versions().join("26.3/26.3.jar");
    assert!(
        args.contains(&format!("--input {}", client_jar.display())),
        "{args}"
    );
    assert!(
        args.contains("net.neoforged.installertools.ConsoleTool --task PROCESS_MINECRAFT_JAR"),
        "{args}"
    );
    // The staging folder is gone; the record is complete, and a full check of every file passes.
    let left: Vec<_> = fs::read_dir(
        layout
            .libraries()
            .join(format!("net/neoforged/neoforge/{neo}")),
    )
    .unwrap()
    .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
    .filter(|n| n.starts_with(".staging"))
    .collect();
    assert!(left.is_empty(), "{left:?}");
    let back = installed(layout, "neo").unwrap().expect("installed");
    assert!(verify(layout, &back, Verify::Full).unwrap().is_empty());
    // A changed patched jar is found by the full check.
    fs::write(layout.libraries().join(&patched), b"patcheX").unwrap();
    assert_eq!(
        verify(layout, &back, Verify::Full).unwrap(),
        vec![layout.libraries().join(&patched)]
    );
    // The same instance on Fabric would be another install.
    let fabric = InstanceConfig {
        neoforge: None,
        fabric_loader: Some("0.20.1".into()),
        ..cfg.clone()
    };
    crate::instance::save(layout, &fabric).unwrap();
    assert!(installed(layout, "neo").unwrap().is_none());
    // Both at once is refused.
    let both = InstanceConfig {
        neoforge: Some(neo.into()),
        ..fabric
    };
    assert!(matches!(both.validate(), Err(Error::Config(_))));
}

/// NeoForge is offered on every release NeoForge numbers its builds by (1.20.2 on, without our
/// mod outside 26.3, 26.4 and 26.4.1); anything else is refused before anything is fetched.
#[tokio::test]
async fn neoforge_where_neoforge_numbers_the_version() {
    for mc in [
        "1.20.2", "1.20.4", "1.21", "1.21.1", "1.21.11", "26.2", "26.3", "26.4", "26.4.1",
    ] {
        offered(mc).unwrap();
    }
    for mc in [
        "1.20.1",
        "1.20",
        "1.19.4",
        "1.21.01",
        "26.4-pre-1",
        "25w14craftmine",
        "24w14a",
        "2.0",
        "",
    ] {
        assert!(matches!(offered(mc), Err(Error::Unsupported(_))), "{mc}");
    }
    let server = MockServer::start().await; // nothing mounted: any request would fail with another error
    let dir = tempfile::tempdir().unwrap();
    let ctx = crate::Ctx::new(
        crate::Layout::new(dir.path()),
        Endpoints::all(&server.uri()),
        ClientOpts { allow_http: true },
    )
    .unwrap();
    let cfg = crate::instance::InstanceConfig {
        neoforge: Some("47.1.106".into()),
        ..crate::instance::InstanceConfig::new("neo", "1.20.1")
    };
    crate::instance::create(&ctx.layout, &cfg).unwrap();
    assert!(matches!(
        crate::instance::install(&ctx, "neo", |_| {}).await,
        Err(Error::Unsupported(_))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

/// One listing serves every Minecraft: 1.x's three-part numbers and 26.x's four-part ones, sorted by number, 21.1
/// never mixed with 21.10 or 21.11, alphas (26.1's snapshot builds) and the April joke never picked.
#[test]
fn the_listing_is_read_per_minecraft_version() {
    let listing: Vec<String> = [
        "0.25w14craftmine.5-beta",
        "20.2.3-beta",
        "20.2.93",
        "20.4.80-beta",
        "20.4.253",
        "20.4.9",
        "21.0.167",
        "21.1.9",
        "21.1.268",
        "21.1.1",
        "21.10.64",
        "21.11.48",
        "21.9.16-beta",
        "21.9.2-beta",
        "26.1.0.0-alpha.15+pre-3",
        "26.1.2.130",
        "26.3.0.119",
        "26.4.0.21-beta",
        "26.5.0.0-alpha.1+snapshot-1",
    ]
    .map(String::from)
    .to_vec();
    let newest = |mc: &str| {
        versions_for(&listing, mc)
            .ok()
            .and_then(|l| pick(&l).map(|v| v.version.clone()))
    };
    assert_eq!(newest("1.21.1").as_deref(), Some("21.1.268"));
    assert_eq!(
        versions_for(&listing, "1.21.1").unwrap().len(),
        3,
        "not 21.10 or 21.11"
    );
    assert_eq!(newest("1.21.10").as_deref(), Some("21.10.64"));
    assert_eq!(newest("1.21").as_deref(), Some("21.0.167"));
    assert_eq!(
        newest("1.20.4").as_deref(),
        Some("20.4.253"),
        "numeric, not 20.4.9"
    );
    assert_eq!(newest("1.20.2").as_deref(), Some("20.2.93"));
    // Only betas: the newest beta, shown as beta.
    assert_eq!(newest("1.21.9").as_deref(), Some("21.9.16-beta"));
    assert!(is_beta("21.9.16-beta") && !is_beta("21.1.268"));
    assert_eq!(newest("26.1.2").as_deref(), Some("26.1.2.130"));
    assert_eq!(newest("26.4").as_deref(), Some("26.4.0.21-beta"));
    // Alphas only (a snapshot's builds), nothing listed, or no NeoForge scheme: none.
    assert_eq!(newest("26.5"), None);
    assert_eq!(newest("1.21.5"), None);
    assert_eq!(newest("1.20.1"), None);
    assert!(available(&listing, "1.21.1") && available(&listing, "1.21.9"));
    assert!(
        !available(&listing, "26.5")
            && !available(&listing, "1.20.1")
            && !available(&listing, "26.1")
    );
}

const PROFILE_211: &str =
    include_str!("../../tests/fixtures/neoforge-21.1.268-install_profile.json");
const VERSION_211: &str = include_str!("../../tests/fixtures/neoforge-21.1.268-version.json");
const PROFILE_204: &str =
    include_str!("../../tests/fixtures/neoforge-20.4.253-install_profile.json");
const VERSION_204: &str = include_str!("../../tests/fixtures/neoforge-20.4.253-version.json");

/// NeoForge 1.20.2–1.21.10's installers (real profiles of 21.1.268 and 20.4.253) run six client processors: the
/// mappings (MCP_DATA), Mojang's mappings (DOWNLOAD_MOJMAPS: the launcher's own download, never run), their merge,
/// the jar split, the rename and the binary patch. Each produced file is the output of the step that first names it
/// and an input of the later ones (the run deletes a step's outputs before it starts).
#[test]
fn plans_the_old_six_processor_installers() {
    for (mc, neo, profile, version, mcp) in [
        (
            "1.21.1",
            "21.1.268",
            PROFILE_211,
            VERSION_211,
            "1.21.1-20240808.144430",
        ),
        (
            "1.20.4",
            "20.4.253",
            PROFILE_204,
            VERSION_204,
            "1.20.4-20240627.114801",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let jar = installer_jar(dir.path(), profile, version);
        let inst = read_installer(&jar, mc, neo).unwrap();
        assert_eq!(
            inst.profile.main_class.as_deref(),
            Some(BOOTSTRAP_MAIN),
            "{mc}"
        );
        let mojmaps = format!("net/minecraft/client/{mcp}/client-{mcp}-mappings.txt");
        assert_eq!(inst.mojmaps(mc).unwrap().as_deref(), Some(mojmaps.as_str()));
        assert!(
            matches!(inst.mojmaps("1.21.4"), Err(Error::BadData(_))),
            "another Minecraft"
        );
        let libs = dir.path().join("libraries");
        let (mcjar, staging) = (dir.path().join("mc.jar"), dir.path().join("staging"));
        let paths = Paths {
            libraries: &libs,
            minecraft_jar: &mcjar,
            installer: &jar,
            staging: &staging,
            minecraft: mc,
        };
        let plan = inst.plan(&paths).unwrap();
        let tasks: Vec<String> = (plan.steps.iter())
            .map(|s| {
                let at = s.args.iter().position(|a| a == "--task");
                at.map_or_else(
                    || s.jar.file_name().unwrap().to_string_lossy().into_owned(),
                    |i| s.args[i + 1].clone(),
                )
            })
            .collect();
        assert_eq!(tasks.len(), 5, "{tasks:?}");
        assert_eq!(&tasks[..2], ["MCP_DATA", "MERGE_MAPPING"], "{tasks:?}");
        assert!(tasks[2].starts_with("jarsplitter") && tasks[3].starts_with("AutoRenamingTool"));
        assert!(tasks[4].starts_with("binarypatcher"), "{tasks:?}");
        // Mojang's mappings are read from libraries/ (downloaded there by the install), never staged.
        assert!(
            plan.steps[1]
                .args
                .contains(&path_text(&crate::layout::safe_join(&libs, &mojmaps).unwrap()).unwrap())
        );
        let out = |rel: &str| staging.join("out").join(rel);
        let names = |i: usize| -> Vec<String> {
            (plan.steps[i].outputs.iter())
                .map(|(f, _)| f.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(names(0), [format!("neoform-{mcp}-mappings.txt")]);
        assert_eq!(names(1), [format!("neoform-{mcp}-mappings-merged.txt")]);
        let mut split = names(2);
        split.sort();
        assert_eq!(
            split,
            [
                format!("client-{mcp}-extra.jar"),
                format!("client-{mcp}-slim.jar")
            ]
        );
        assert_eq!(names(3), [format!("client-{mcp}-srg.jar")]);
        assert_eq!(names(4), [format!("neoforge-{neo}-client.jar")]);
        assert_eq!(plan.produced.len(), 6);
        let patched = format!("net/neoforged/neoforge/{neo}/neoforge-{neo}-client.jar");
        assert!(plan.produced.contains(&(out(&patched), patched.clone())));
        // A run deletes only each step's own outputs: an earlier step's file is still there for the next.
        for step in &plan.steps {
            fs::create_dir_all(step.jar.parent().unwrap()).unwrap();
            fs::write(
                &step.jar,
                zip_of(&[(
                    "META-INF/MANIFEST.MF",
                    b"Manifest-Version: 1.0\nMain-Class: tool.Main\n",
                )]),
            )
            .unwrap();
        }
        let ran = std::sync::Mutex::new(0);
        let got = execute(&plan, &libs, |step, _| {
            for a in &step.args {
                let p = Path::new(a);
                if p.starts_with(staging.join("out")) && !step.outputs.iter().any(|(f, _)| f == p) {
                    assert!(p.is_file(), "input {a} gone");
                }
            }
            for (f, _) in &step.outputs {
                fs::write(f, f.to_str().unwrap()).unwrap();
            }
            *ran.lock().unwrap() += 1;
            Ok(())
        })
        .unwrap()
        .files;
        assert_eq!(*ran.lock().unwrap(), 5);
        assert_eq!(got.len(), 6);
        assert!(libs.join(&patched).is_file());
    }
}

/// Mojang's client jar is left off the classpath only for NeoForge's BootstrapLauncher (1.20.2–1.21.x): 26.x's FML,
/// Fabric, Quilt and vanilla keep it (the launcher and the rig ask the same function).
#[test]
fn only_bootstrap_launcher_games_start_without_mojangs_jar() {
    assert!(!client_on_classpath(Some("21.1.268"), BOOTSTRAP_MAIN));
    assert!(client_on_classpath(
        Some("26.4.0.21"),
        "net.neoforged.fml.startup.Client"
    ));
    assert!(client_on_classpath(
        None,
        "net.fabricmc.loader.impl.launch.knot.KnotClient"
    ));
    assert!(
        client_on_classpath(None, BOOTSTRAP_MAIN),
        "not NeoForge: never left off"
    );
}

/// A processor jar or installertools task this launcher does not know fails closed (an old installer's too).
#[test]
fn an_unknown_task_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let libs = dir.path().join("libraries");
    let (mcjar, staging) = (dir.path().join("mc.jar"), dir.path().join("staging"));
    let bad = PROFILE_211.replacen("\"MERGE_MAPPING\"", "\"DOWNLOAD_ANYTHING\"", 1);
    assert_ne!(bad, PROFILE_211);
    let jar = installer_jar(dir.path(), &bad, VERSION_211);
    let got = read_installer(&jar, "1.21.1", "21.1.268")
        .unwrap()
        .plan(&Paths {
            libraries: &libs,
            minecraft_jar: &mcjar,
            installer: &jar,
            staging: &staging,
            minecraft: "1.21.1",
        });
    assert!(matches!(got, Err(Error::BadData(m)) if m.contains("DOWNLOAD_ANYTHING")));
}
