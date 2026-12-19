use super::*;
use crate::modcheck::testjar::zip_stored;

fn refs(vs: &[(&str, bool)]) -> Vec<LoaderRef> {
    vs.iter()
        .map(|(v, s)| LoaderRef {
            version: v.to_string(),
            stable: *s,
        })
        .collect()
}

fn fabric(name: &str, pred: &str) -> Need {
    let raw = vec![pred.to_string()];
    Need {
        name: name.into(),
        version: "1.0".into(),
        file: format!("{name}.jar"),
        text: pred.into(),
        range: Range::Fabric(version::parse_any(&raw).unwrap()),
    }
}

#[test]
fn maven_versions_order_as_forge_reads_them() {
    use Ordering::*;
    assert_eq!(maven_cmp("47.4.28", "47.4.3"), Greater);
    assert_eq!(maven_cmp("47", "47.0.0"), Equal);
    assert_eq!(maven_cmp("26.4.0.21-beta", "26.4.0.21"), Less);
    assert_eq!(maven_cmp("26.4.0.21-beta", "26.4.0.20"), Greater);
    assert_eq!(maven_cmp("21.1.77", "21.1.100"), Less);
    assert_eq!(maven_cmp("1.0-rc1", "1.0-beta2"), Greater);
}

#[test]
fn maven_ranges_read_as_forge_reads_them() {
    let holds = |spec: &str, v: &str| {
        let ivs = parse_maven(spec).unwrap();
        ivs.is_empty() || ivs.iter().any(|i| i.holds(v))
    };
    assert!(holds("[47,)", "47"));
    assert!(holds("[47,)", "48"));
    assert!(!holds("[47,)", "46"));
    assert!(holds("[47.1.0,)", "47.4.28"));
    assert!(!holds("[47.1.0,)", "47.0.35"));
    assert!(holds("[1.0,2.0)", "1.9.9"));
    assert!(!holds("[1.0,2.0)", "2.0"));
    assert!(holds("(,1.0]", "1.0"));
    assert!(!holds("(,1.0)", "1.0"));
    assert!(holds("[1.0]", "1.0.0"));
    assert!(!holds("[1.0]", "1.0.1"));
    assert!(holds("[1,2),[3,)", "3.5"));
    assert!(!holds("[1,2),[3,)", "2.5"));
    assert!(holds("[21.1.0, 21.2)", "21.1.77"));
    // A bare version, `*` or nothing: any.
    assert_eq!(parse_maven("47.1.0"), Some(vec![]));
    assert_eq!(parse_maven("*"), Some(vec![]));
    assert_eq!(parse_maven(""), Some(vec![]));
    // Not understood: no constraint (None), never a refusal.
    assert_eq!(parse_maven("[1.0"), None);
    assert_eq!(parse_maven("[1,2,3]"), None);
    assert_eq!(parse_maven("[]"), None);
}

#[test]
fn fabric_predicates_judge_loader_versions() {
    let n = fabric("Sodium", ">=0.16.10");
    assert_eq!(n.holds("26.3", "0.16.10"), Some(true));
    assert_eq!(n.holds("26.3", "0.17.2"), Some(true));
    assert_eq!(n.holds("26.3", "0.16.9"), Some(false));
    let m = fabric("Old", "<0.17");
    assert_eq!(m.holds("26.3", "0.16.14"), Some(true));
    assert_eq!(m.holds("26.3", "0.17.0"), Some(false));
}

#[test]
fn forge_needs_read_from_mods_toml() {
    let t = r#"
modLoader="javafml"
loaderVersion="[47,)"
[[mods]]
modId="jei"
displayName="Just Enough Items"
[[dependencies.jei]]
modId="forge"
mandatory=true
versionRange="[47.1.3,)"
ordering="NONE"
side="BOTH"
[[dependencies.jei]]
modId="minecraft"
mandatory=true
versionRange="[1.20.1,1.21)"
"#;
    let n = toml_needs(t, "jei.jar", Loader::Forge);
    assert_eq!(n.len(), 2, "{n:?}");
    assert_eq!(n[0].name, "Just Enough Items");
    assert!(matches!(n[0].range, Range::ForgeMajor(_)));
    assert!(matches!(n[1].range, Range::Maven(_)));
    assert_eq!(n[1].text, "[47.1.3,)");
    let mc = "1.20.1";
    assert_eq!(n[0].holds(mc, "1.20.1-47.4.28"), Some(true));
    assert_eq!(n[0].holds(mc, "1.20.1-46.0.14"), Some(false));
    assert_eq!(n[1].holds(mc, "1.20.1-47.4.28"), Some(true));
    assert_eq!(n[1].holds(mc, "1.20.1-47.1.0"), Some(false));
    // An optional dependency, a server one, and another loader's language: none.
    let t = r#"
modLoader="kotlinforforge"
loaderVersion="[4,)"
[[dependencies.x]]
modId="forge"
mandatory=false
versionRange="[99,)"
[[dependencies.x]]
modId="forge"
type="required"
side="SERVER"
versionRange="[99,)"
"#;
    assert!(toml_needs(t, "x.jar", Loader::Forge).is_empty());
    assert!(toml_needs("not toml = = =", "x.jar", Loader::Forge).is_empty());
}

#[test]
fn neoforge_needs_judge_neoforge_not_its_fml_loader_version() {
    let t = r#"
modLoader="javafml"
loaderVersion="[4,)"
[[mods]]
modId="sodium"
[[dependencies.sodium]]
modId="neoforge"
type="required"
versionRange="[21.1.77,)"
"#;
    let n = toml_needs(t, "sodium.jar", Loader::NeoForge);
    assert_eq!(n.len(), 1, "the FML loaderVersion is not NeoForge's: {n:?}");
    assert_eq!(n[0].name, "sodium");
    assert_eq!(n[0].holds("1.21.1", "21.1.77"), Some(true));
    assert_eq!(n[0].holds("1.21.1", "21.1.76"), Some(false));
    assert_eq!(n[0].holds("1.21.1", "21.1.80-beta"), Some(true));
}

#[test]
fn quilt_needs_read_from_quilt_mod_json() {
    let j =
        br#"{"schema_version":1,"quilt_loader":{"id":"qsl","version":"1","metadata":{"name":"QSL"},
        "depends":[{"id":"quilt_loader","versions":">=0.29.0"},"minecraft"]}}"#;
    let n = quilt_need(j, "qsl.jar").unwrap();
    assert_eq!(n.name, "QSL");
    assert_eq!(n.holds("26.3", "0.30.2"), Some(true));
    assert_eq!(n.holds("26.3", "0.28.1"), Some(false));
    let opt = br#"{"quilt_loader":{"id":"x","depends":[{"id":"quilt_loader","versions":">=9","optional":true}]}}"#;
    assert!(quilt_need(opt, "x.jar").is_none());
}

#[test]
fn needs_come_from_the_jars_but_never_our_pad() {
    let dir = tempfile::tempdir().unwrap();
    let mods = dir.path();
    let json = |id: &str, pred: &str| {
        format!(
            r#"{{"schemaVersion":1,"id":"{id}","version":"1.0","name":"{id}","depends":{{"fabricloader":"{pred}"}}}}"#
        )
    };
    let jar = |name: &str, body: String| {
        std::fs::write(
            mods.join(name),
            zip_stored(&[("fabric.mod.json".to_string(), body.into_bytes())]),
        )
        .unwrap();
    };
    jar("a.jar", json("a", ">=0.17.0"));
    jar("b.jar.disabled", json("b", ">=9.0.0"));
    jar(
        &format!("{}26.3.jar", crate::pad::PREFIX),
        json("pad", ">=0.20.0"),
    );
    std::fs::write(mods.join("c.jar"), b"not a zip").unwrap();
    let n = needs(mods, Loader::Fabric);
    assert_eq!(n.len(), 1, "{n:?}");
    assert_eq!(n[0].file, "a.jar");
    assert!(needs(mods, Loader::Forge).is_empty());
    assert!(needs(&mods.join("missing"), Loader::Fabric).is_empty());
}

#[test]
fn the_newest_stable_version_that_fits_every_mod_is_picked() {
    let list = refs(&[
        ("0.18.0-beta.1", false),
        ("0.17.2", true),
        ("0.17.0", true),
        ("0.16.14", true),
        ("0.16.10", true),
        ("0.16.9", true),
    ]);
    let needs = [fabric("A", ">=0.16.10"), fabric("B", "<0.17")];
    let r = rows(&list, &needs, "26.3", &|_| None);
    assert_eq!(pick(&r, "0.16.9"), Pick::Change("0.16.14".into()));
    // Its own version fits: nothing to change.
    assert_eq!(pick(&r, "0.16.10"), Pick::Keep);
    // Only a beta fits: the beta.
    let needs = [fabric("A", ">=0.18.0-beta.1")];
    let r = rows(&list, &needs, "26.3", &|_| None);
    assert_eq!(pick(&r, "0.17.2"), Pick::Change("0.18.0-beta.1".into()));
}

#[test]
fn a_version_that_would_drop_our_pad_is_never_picked() {
    let list = refs(&[("0.21.0", true), ("0.20.1", true), ("0.19.2", true)]);
    let needs = [fabric("A", ">=0.19.0")];
    let pad = |v: &str| Some(v != "0.21.0");
    let r = rows(&list, &needs, "26.3", &pad);
    assert_eq!(pick(&r, "0.19.2"), Pick::Keep);
    let needs = [fabric("A", ">=0.21.0")];
    let r = rows(&list, &needs, "26.3", &pad);
    assert_eq!(
        pick(&r, "0.20.1"),
        Pick::Conflict {
            a: 0,
            b: None,
            pad: true
        }
    );
}

#[test]
fn a_conflict_names_the_two_mods_and_what_each_takes() {
    let list = refs(&[
        ("0.17.2", true),
        ("0.17.0", true),
        ("0.16.14", true),
        ("0.16.10", true),
    ]);
    let needs = [
        fabric("Free", "*"),
        fabric("X", ">=0.17"),
        fabric("Y", "<0.17"),
    ];
    let r = rows(&list, &needs, "26.3", &|_| None);
    assert_eq!(
        pick(&r, "0.16.10"),
        Pick::Conflict {
            a: 1,
            b: Some(2),
            pad: false
        }
    );
    assert_eq!(span(&r, 0), Span::Any);
    assert_eq!(span(&r, 1), Span::AtLeast("0.17.0".into()));
    assert_eq!(span(&r, 2), Span::AtMost("0.16.14".into()));
    // One mod that fits nothing of the list.
    let needs = [fabric("Z", ">=1.0")];
    let r = rows(&list, &needs, "26.3", &|_| None);
    assert_eq!(
        pick(&r, "0.17.2"),
        Pick::Conflict {
            a: 0,
            b: None,
            pad: false
        }
    );
    assert_eq!(span(&r, 0), Span::Nothing);
    let needs = [fabric("M", ">=0.16.14 <0.17.2")];
    let r = rows(&list, &needs, "26.3", &|_| None);
    assert_eq!(
        span(&r, 0),
        Span::Between("0.16.14".into(), "0.17.0".into())
    );
}

#[test]
fn forge_rows_judge_maven_ranges_on_forge_builds() {
    let listing: Vec<String> = ["1.20.1-47.4.28", "1.20.1-47.2.0", "1.20.1-46.0.14"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let list = crate::forge::versions_for(&listing, "1.20.1");
    let t = "modLoader=\"javafml\"\nloaderVersion=\"[47,)\"\n[[dependencies.m]]\nmodId=\"forge\"\nmandatory=true\nversionRange=\"[47,47.3)\"\n";
    let needs = toml_needs(t, "m.jar", Loader::Forge);
    let r = rows(&list, &needs, "1.20.1", &|_| None);
    assert_eq!(
        pick(&r, "1.20.1-47.4.28"),
        Pick::Change("1.20.1-47.2.0".into())
    );
}

#[test]
fn an_unknown_version_or_range_is_no_constraint() {
    // Forge's major of a version of another Minecraft cannot be told: no constraint.
    let n = &toml_needs(
        "modLoader=\"javafml\"\nloaderVersion=\"[47,)\"\n",
        "m.jar",
        Loader::Forge,
    )[0];
    assert_eq!(n.holds("1.20.1", "1.19.2-43.2.0"), None);
    let list = refs(&[("x.y", true)]);
    let r = rows(&list, &[], "26.3", &|_| None);
    assert_eq!(pick(&r, "x.y"), Pick::Keep);
    assert_eq!(pick(&[], "0.1"), Pick::Keep);
}
