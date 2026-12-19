//! The mod check against real `fabric.mod.json` files (fixtures: the Deck's mods whose start
//! Fabric refused, and the Prism instance on 26.3, which runs).

use super::testjar::{fixture_jar, fixtures, write_set, zip_stored};
use super::*;

fn env() -> GameEnv {
    GameEnv {
        minecraft: Some("26.3".into()),
        fabricloader: Some("0.20.1".into()),
        java: Some(25),
    }
}

fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"))
}

/// The Prism set as its jars are: the two Entity Features mods with their raw, non-strict JSON.
fn prism_dir() -> tempfile::TempDir {
    let t = tmp();
    write_set("prism", t.path());
    for (jar, raw) in [
        (
            "entity_texture_features-7.2.7-26.3-fabric.jar",
            "entity_texture_features",
        ),
        (
            "entity_model_features-3.3.12-26.3-fabric.jar",
            "entity_model_features",
        ),
    ] {
        let body = fs::read(
            fixtures()
                .join("raw")
                .join(format!("{raw}.fabric.mod.json")),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert!(
            serde_json::from_slice::<Value>(&body).is_err(),
            "{raw} is strict JSON now"
        );
        fs::write(
            t.path().join(jar),
            zip_stored(&[("fabric.mod.json".into(), body)]),
        )
        .unwrap_or_else(|e| panic!("{e}"));
    }
    t
}

#[test]
fn the_prism_set_that_runs_has_no_finding() {
    let t = prism_dir();
    let mods = scan_dir(t.path());
    assert_eq!(
        mods.len(),
        19,
        "{:?}",
        mods.iter().map(|m| &m.file).collect::<Vec<_>>()
    );
    assert!(mods.iter().any(|m| m.meta.id == "entity_texture_features"));
    assert_eq!(check(&mods, &env()), Vec::<Finding>::new());
}

#[test]
fn the_decks_set_has_exactly_the_conflict_fabric_logged() {
    let t = tmp();
    write_set("deck", t.path());
    let mods = scan_dir(t.path());
    let found = check(&mods, &env());
    assert_eq!(found.len(), 1, "{found:#?}");
    let Finding::Breaks {
        by,
        other,
        predicate,
    } = &found[0]
    else {
        panic!("{found:?}")
    };
    assert_eq!(
        (by.id.as_str(), by.version.as_str()),
        ("sodium", "0.9.3+mc26.3")
    );
    assert_eq!(by.file.as_deref(), Some("sodium-fabric-0.9.3+mc26.3.jar"));
    assert_eq!(
        (other.id.as_str(), other.version.as_str()),
        ("iris", "1.11.7+mc26.3")
    );
    assert_eq!(other.file.as_deref(), Some("iris-fabric-1.11.7+mc26.3.jar"));
    assert_eq!(predicate, "<=1.12.0");
    // Iris disabled instead: clean (nothing else needs Iris).
    fs::rename(
        t.path().join("iris-fabric-1.11.7+mc26.3.jar"),
        t.path().join("iris-fabric-1.11.7+mc26.3.jar.disabled"),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(check(&scan_dir(t.path()), &env()), Vec::<Finding>::new());
    // Sodium 0.9.2 in 0.9.3's place (what the Prism runs with Iris 1.11.7): Iris is fine with it, but
    // More Culling 1.9.2 (of the same pack) breaks Sodium up to 0.9.3-beta.1. Stepping one mod back can need
    // another stepped back too: the solver's work, never a fixed rule.
    fs::rename(
        t.path().join("iris-fabric-1.11.7+mc26.3.jar.disabled"),
        t.path().join("iris-fabric-1.11.7+mc26.3.jar"),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    fs::remove_file(t.path().join("sodium-fabric-0.9.3+mc26.3.jar"))
        .unwrap_or_else(|e| panic!("{e}"));
    fs::write(
        t.path().join("sodium-fabric-0.9.2+mc26.3.jar"),
        fixture_jar("prism", "sodium-fabric-0.9.2+mc26.3"),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let found = check(&scan_dir(t.path()), &env());
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        matches!(&found[0], Finding::Breaks { by, other, predicate }
            if by.id == "moreculling" && other.version == "0.9.2+mc26.3" && predicate == "<=0.9.3-beta.1"),
        "{found:#?}"
    );
}

#[test]
fn nested_mods_provide_and_a_missing_or_old_dependency_is_named() {
    let t = tmp();
    write_set("deck", t.path());
    fs::remove_file(t.path().join("sodium-fabric-0.9.3+mc26.3.jar"))
        .unwrap_or_else(|e| panic!("{e}"));
    // Without Fabric API, Sodium is gone too: Iris needs Sodium, and nested Fabric API modules from Iris are
    // not enough for the mods that need `fabric-api` itself.
    fs::remove_file(t.path().join("fabric-api-0.166.2+26.3.jar")).unwrap_or_else(|e| panic!("{e}"));
    let found = check(&scan_dir(t.path()), &env());
    assert!(
        found.iter().any(|f| matches!(f, Finding::Needs { by, id, have: None, .. } if by.id == "iris" && id == "sodium")),
        "{found:#?}"
    );
    // Iris nests fabric-api-base: no mod that needs only that is reported.
    assert!(
        !found
            .iter()
            .any(|f| matches!(f, Finding::Needs { id, .. } if id == "fabric-api-base"))
    );
    // The game's versions: another Minecraft, an old loader.
    let mut old = env();
    old.minecraft = Some("26.4".into());
    old.fabricloader = Some("0.15.0".into());
    let set = tmp();
    write_set("deck", set.path());
    let found = check(&scan_dir(set.path()), &old);
    assert!(found.iter().any(
        |f| matches!(f, Finding::Game { by, part: GamePart::Minecraft, .. } if by.id == "sodium")
    ));
    assert!(found.iter().any(|f| matches!(
        f,
        Finding::Game {
            part: GamePart::Loader,
            ..
        }
    )));
    // A snapshot and unknown versions are not judged.
    old.minecraft = Some("26w14a".into());
    old.fabricloader = None;
    old.java = None;
    let found = check(&scan_dir(set.path()), &old);
    assert!(
        !found.iter().any(|f| matches!(f, Finding::Game { .. })),
        "{found:#?}"
    );
}

#[test]
fn jars_and_json_fabric_reads_and_we_do_not_choke_on() {
    // Raw new lines in strings and a BOM: read.
    let raw = fs::read(fixtures().join("raw/entity_texture_features.fabric.mod.json"))
        .unwrap_or_else(|e| panic!("{e}"));
    let mut bom = b"\xEF\xBB\xBF".to_vec();
    bom.extend_from_slice(&raw);
    assert_eq!(
        parse_json(&bom).map(|m| m.id),
        Some("entity_texture_features".into())
    );
    // No schema 1, no id, not JSON: no mod.
    assert!(parse_json(br#"{"id":"a","version":"1"}"#).is_none());
    assert!(parse_json(br#"{"schemaVersion":1,"version":"1"}"#).is_none());
    assert!(parse_json(b"nope").is_none());
    // A server-only mod neither counts nor provides.
    let t = tmp();
    let server = br#"{"schemaVersion":1,"id":"srv","version":"1.0","environment":"server","breaks":{"iris":"*"}}"#;
    fs::write(
        t.path().join("srv.jar"),
        zip_stored(&[("fabric.mod.json".into(), server.to_vec())]),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let dep = br#"{"schemaVersion":1,"id":"needs","version":"1.0","depends":{"srv":"*","weird":{"x":1},"bad":"<nope"}}"#;
    fs::write(
        t.path().join("needs.jar"),
        zip_stored(&[("fabric.mod.json".into(), dep.to_vec())]),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    // Hidden and disabled files are not loaded.
    fs::write(
        t.path().join(".hidden.jar"),
        zip_stored(&[("fabric.mod.json".into(), server.to_vec())]),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    fs::write(t.path().join("x.jar.disabled"), b"").unwrap_or_else(|e| panic!("{e}"));
    fs::write(t.path().join("broken.jar"), b"not a zip").unwrap_or_else(|e| panic!("{e}"));
    let mods = scan_dir(t.path());
    assert_eq!(
        mods.iter().map(|m| m.file.as_str()).collect::<Vec<_>>(),
        ["needs.jar", "srv.jar"]
    );
    let found = check(&mods, &env());
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(matches!(&found[0], Finding::Needs { id, have: None, .. } if id == "srv"));
    // Nested three deep is read; a fourth level is not followed.
    let leaf = |id: &str, jars: &[(String, Vec<u8>)]| {
        let mut e = vec![(
            "fabric.mod.json".to_string(),
            format!(
                r#"{{"schemaVersion":1,"id":"{id}","version":"1.0.0","jars":[{}]}}"#,
                jars.iter()
                    .map(|(p, _)| format!(r#"{{"file":"{p}"}}"#))
                    .collect::<Vec<_>>()
                    .join(",")
            )
            .into_bytes(),
        )];
        e.extend(jars.iter().cloned());
        zip_stored(&e)
    };
    let l4 = leaf("l4", &[]);
    let l3 = leaf("l3", &[("META-INF/jars/l4.jar".into(), l4)]);
    let l2 = leaf("l2", &[("META-INF/jars/l3.jar".into(), l3)]);
    let l1 = leaf("l1", &[("META-INF/jars/l2.jar".into(), l2)]);
    let top = leaf("top", &[("META-INF/jars/l1.jar".into(), l1)]);
    let d = tmp();
    fs::write(d.path().join("top.jar"), top).unwrap_or_else(|e| panic!("{e}"));
    let m = read_jar(&d.path().join("top.jar"))
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("no mod"));
    let mut ids = vec![m.id.clone()];
    let mut cur = &m;
    while let Some(n) = cur.nested.first() {
        ids.push(n.id.clone());
        cur = n;
    }
    assert_eq!(ids, ["top", "l1", "l2", "l3"]);
}

#[test]
fn the_reason_fabric_logged_is_read_from_the_decks_log() {
    let log = fs::read_to_string(fixtures().join("logs/incompatible.log"))
        .unwrap_or_else(|e| panic!("{e}"));
    let why = fabric_failure(&log).unwrap_or_else(|| panic!("no reason"));
    assert!(
        why.starts_with("Mod 'Sodium' (sodium) 0.9.3+mc26.3 is incompatible with version 1.12.0 or earlier of mod 'Iris'"),
        "{why}"
    );
    assert_eq!(why.lines().count(), 1);
    assert_eq!(
        fabric_failure("[main/INFO]: Loading Minecraft 26.3\n[Render thread/INFO]: Setting user"),
        None
    );
    assert_eq!(
        fabric_failure(
            "x\nnet.fabricmc.loader.impl.FormattedException: Mod resolution failed\n\tat a.b"
        ),
        Some("Mod resolution failed".into())
    );
}

/// Only this start's refusal, near the end of its part: an earlier start's refusal above a later start that
/// failed otherwise, a mod quoting the text while the game ran, a quote far from the end – none of them.
#[test]
fn only_this_starts_refusal_near_the_end_is_quoted() {
    let refused = fs::read_to_string(fixtures().join("logs/incompatible.log"))
        .unwrap_or_else(|e| panic!("{e}"));
    let later = "[main/INFO]: Loading Minecraft 26.3 with Fabric Loader 0.20.1\n\
                 [main/ERROR]: Unable to load native library\n";
    assert_eq!(fabric_failure(&format!("{refused}{later}")), None);
    let quoted = "[main/INFO]: Loading Minecraft 26.3 with Fabric Loader 0.20.1\n\
                  [main/INFO]: x: FormattedException: quoted by a mod\n";
    let up = format!("{quoted}[Render thread/INFO]: Reloading ResourceManager: vanilla\n");
    assert!(up.lines().any(crate::launch::window_up), "{up}");
    assert_eq!(fabric_failure(&up), None);
    let far = format!(
        "{quoted}{}",
        "[main/INFO]: line\n".repeat(FAILURE_TAIL_LINES + 1)
    );
    assert_eq!(fabric_failure(&far), None);
    // The refused start alone, and after an earlier start that ran.
    assert!(fabric_failure(&refused).is_some());
    let ran = "[main/INFO]: Loading Minecraft 26.3 with Fabric Loader 0.20.1\n\
               [Render thread/INFO]: Reloading ResourceManager: vanilla\n";
    assert_eq!(
        fabric_failure(&format!("{ran}{refused}")),
        fabric_failure(&refused)
    );
}

/// Java as Fabric's own `java` mod gives it: the feature version only. `"25"` holds on any Java 25 and `">=25.0.1"`
/// does not (Fabric reads `java.specification.version`, "25").
#[test]
fn java_is_judged_by_its_feature_version_as_fabric_does() {
    let with = |pred: &str| {
        let meta = meta_of_fixture(&serde_json::json!({"fabric.mod.json": {
            "schemaVersion": 1, "id": "m", "version": "1.0.0", "depends": {"java": pred}
        }}))
        .unwrap_or_else(|| panic!("no meta"));
        check(
            &[JarMod {
                file: "m.jar".into(),
                meta,
            }],
            &env(),
        )
    };
    assert_eq!(with("25"), vec![]);
    assert_eq!(with(">=21"), vec![]);
    assert_eq!(with(">=25.0.1").len(), 1);
}
