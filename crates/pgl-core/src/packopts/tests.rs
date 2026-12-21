//! The read-modify-write of the game's settings: only the lines it is about change, every other byte stays.

use super::*;

fn s(v: &[u8]) -> &str {
    std::str::from_utf8(v).unwrap()
}

fn files(v: &[&str]) -> Vec<String> {
    v.iter().map(|f| f.to_string()).collect()
}

#[test]
fn eras_follow_the_jars_from_texture_packs_to_file_prefixes() {
    for (id, want) in [
        ("b1.7.3", Era::TexturePacks),
        ("a1.2.6", Era::TexturePacks),
        ("rd-132211", Era::TexturePacks),
        ("1.5.2", Era::TexturePacks),
        ("13w23b", Era::TexturePacks),
        ("13w24a", Era::Single),
        ("1.6.1", Era::Single),
        ("1.6.4", Era::Single),
        ("13w36a", Era::List),
        ("1.7.10", Era::List),
        ("1.7.10-pre4", Era::List),
        ("1.8.9", Era::List),
        ("1.12.2", Era::List),
        ("17w43a", Era::Prefixed),
        ("1.13", Era::Prefixed),
        ("1.13-pre1", Era::Prefixed),
        ("1.20.1", Era::Prefixed),
        ("26.3", Era::Prefixed),
        ("26.1-snapshot-1", Era::Prefixed),
    ] {
        assert_eq!(era(id), want, "{id}");
    }
}

/// Every other line byte for byte: CRLF endings, a last line without one, unknown keys, odd spacing, keys that
/// only start like ours.
#[test]
fn a_resource_pack_switched_on_changes_only_its_lines() {
    let text = b"version:4189\r\nresourcePacksX:keep\r\nresourcePacks:[\"vanilla\",\"fabric\",\"file/Old.zip\"]\r\n\
                 incompatibleResourcePacks:[\"file/New.zip\",\"file/Other.zip\"]\r\nkey_key.jump:key.keyboard.space\r\n\
                 weird line without colon\r\nlang:pl_pl";
    let mut on = resource_packs(text, Era::Prefixed).unwrap();
    assert_eq!(on, files(&["Old.zip"]));
    on.insert(0, "New.zip".into());
    let out = with_resource_packs(text, Era::Prefixed, &on).unwrap();
    assert_eq!(
        s(&out),
        "version:4189\r\nresourcePacksX:keep\r\nresourcePacks:[\"vanilla\",\"fabric\",\"file/Old.zip\",\"file/New.zip\"]\r\n\
         incompatibleResourcePacks:[\"file/Other.zip\"]\r\nkey_key.jump:key.keyboard.space\r\n\
         weird line without colon\r\nlang:pl_pl"
    );
    assert_eq!(
        resource_packs(&out, Era::Prefixed).unwrap(),
        files(&["New.zip", "Old.zip"])
    );
}

#[test]
fn a_missing_list_line_is_appended_in_the_files_own_line_ending() {
    let out = with_resource_packs(b"a:1\r\nb:2", Era::Prefixed, &files(&["P.zip"])).unwrap();
    assert_eq!(
        s(&out),
        "a:1\r\nb:2\r\nresourcePacks:[\"vanilla\",\"file/P.zip\"]\r\n"
    );
    // No file at all: only the line.
    let out = with_resource_packs(b"", Era::List, &files(&["P.zip"])).unwrap();
    assert_eq!(s(&out), "resourcePacks:[\"P.zip\"]\n");
}

/// The game reads the last of two lines with one key: both get the value.
#[test]
fn a_key_written_twice_gets_the_value_on_every_line() {
    let text = b"resourcePacks:[]\nfov:0.0\nresourcePacks:[\"file/A.zip\"]\n";
    assert_eq!(
        resource_packs(text, Era::Prefixed).unwrap(),
        files(&["A.zip"])
    );
    let out = with_resource_packs(text, Era::Prefixed, &files(&["B.zip"])).unwrap();
    assert_eq!(
        s(&out),
        "resourcePacks:[\"file/B.zip\"]\nfov:0.0\nresourcePacks:[\"file/B.zip\"]\n"
    );
}

#[test]
fn a_list_that_does_not_parse_is_never_written_over() {
    let text = b"resourcePacks:[\"vanilla\",broken\n";
    assert!(resource_packs(text, Era::Prefixed).is_err());
    assert!(with_resource_packs(text, Era::Prefixed, &[]).is_err());
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(OPTIONS), text).unwrap();
    assert!(set_resource_pack(dir.path(), Era::Prefixed, "A.zip", true).is_err());
    assert_eq!(std::fs::read(dir.path().join(OPTIONS)).unwrap(), text);
}

/// Built-in packs keep their places among the files; the order buttons move only files.
#[test]
fn moving_a_pack_keeps_the_built_in_packs_where_they_are() {
    let dir = tempfile::tempdir().unwrap();
    let opts = dir.path().join(OPTIONS);
    std::fs::write(
        &opts,
        "resourcePacks:[\"vanilla\",\"file/A.zip\",\"programmer_art\",\"file/B.zip\"]\n",
    )
    .unwrap();
    // B is on top; A up swaps them.
    assert!(move_resource_pack(dir.path(), Era::Prefixed, "A.zip", true).unwrap());
    assert_eq!(
        std::fs::read_to_string(&opts).unwrap(),
        "resourcePacks:[\"vanilla\",\"file/B.zip\",\"programmer_art\",\"file/A.zip\"]\n"
    );
    // At the top already: nothing to do, nothing written.
    assert!(!move_resource_pack(dir.path(), Era::Prefixed, "A.zip", true).unwrap());
    assert!(!move_resource_pack(dir.path(), Era::Prefixed, "C.zip", false).unwrap());
    set_resource_pack(dir.path(), Era::Prefixed, "B.zip", false).unwrap();
    assert_eq!(
        std::fs::read_to_string(&opts).unwrap(),
        "resourcePacks:[\"vanilla\",\"programmer_art\",\"file/A.zip\"]\n"
    );
}

#[test]
fn old_eras_write_their_own_format() {
    // 1.7–1.12: plain file names, lowest first, no vanilla.
    let out = with_resource_packs(
        b"resourcePacks:[\"A.zip\"]\n",
        Era::List,
        &files(&["B.zip", "A.zip"]),
    )
    .unwrap();
    assert_eq!(s(&out), "resourcePacks:[\"A.zip\",\"B.zip\"]\n");
    assert_eq!(
        resource_packs(&out, Era::List).unwrap(),
        files(&["B.zip", "A.zip"])
    );
    // 1.8–1.12: the incompatible list loses a pack switched on.
    let out = with_resource_packs(
        b"resourcePacks:[]\nincompatibleResourcePacks:[\"B.zip\"]\n",
        Era::List,
        &files(&["B.zip"]),
    )
    .unwrap();
    assert_eq!(
        s(&out),
        "resourcePacks:[\"B.zip\"]\nincompatibleResourcePacks:[]\n"
    );
    // 1.6: one pack in `skin:`, `Default` for none.
    let out = with_resource_packs(
        b"skin:Default\nfov:0.0\n",
        Era::Single,
        &files(&["B.zip", "A.zip"]),
    )
    .unwrap();
    assert_eq!(s(&out), "skin:B.zip\nfov:0.0\n");
    assert_eq!(
        resource_packs(&out, Era::Single).unwrap(),
        files(&["B.zip"])
    );
    let out = with_resource_packs(&out, Era::Single, &[]).unwrap();
    assert_eq!(s(&out), "skin:Default\nfov:0.0\n");
    assert!(resource_packs(&out, Era::Single).unwrap().is_empty());
    // Before 1.6: texture packs, refused.
    assert!(with_resource_packs(b"", Era::TexturePacks, &files(&["A.zip"])).is_err());
}

/// Iris's and Oculus's file: the two keys only; comments, other keys and their order stay; the name is written as
/// `Properties` reads it.
#[test]
fn a_shader_is_switched_in_iris_oculus_and_optifine_settings() {
    let iris = b"#This file stores configuration options for Iris\r\n#Sat Dec 13 10:00:00 CET 2026\r\n\
                 colorSpace=SRGB\r\nenableShaders=false\r\nshaderPack=Old.zip\r\nmaxShadowRenderDistance=32\r\n";
    assert_eq!(shader(iris, ShaderLoader::Iris), None);
    let out = with_shader(
        iris,
        ShaderLoader::Iris,
        Some("Complementary Reimagined r5.5.zip"),
    );
    assert_eq!(
        s(&out),
        "#This file stores configuration options for Iris\r\n#Sat Dec 13 10:00:00 CET 2026\r\n\
         colorSpace=SRGB\r\nenableShaders=true\r\nshaderPack=Complementary\\ Reimagined\\ r5.5.zip\r\n\
         maxShadowRenderDistance=32\r\n"
    );
    assert_eq!(
        shader(&out, ShaderLoader::Oculus).as_deref(),
        Some("Complementary Reimagined r5.5.zip")
    );
    let off = with_shader(&out, ShaderLoader::Iris, None);
    assert_eq!(shader(&off, ShaderLoader::Iris), None);
    assert!(s(&off).contains("enableShaders=false\r\nshaderPack=Complementary"));
    // A properties line with spaces around its separator is read as Java reads it.
    assert_eq!(
        shader(
            b"enableShaders = true\nshaderPack : BSL.zip\n",
            ShaderLoader::Iris
        )
        .as_deref(),
        Some("BSL.zip")
    );
    // OptiFine: `OFF` is none.
    let of = with_shader(
        b"shaderPack=OFF\nantialiasingLevel=0\n",
        ShaderLoader::OptiFine,
        Some("BSL.zip"),
    );
    assert_eq!(s(&of), "shaderPack=BSL.zip\nantialiasingLevel=0\n");
    assert_eq!(
        shader(&of, ShaderLoader::OptiFine).as_deref(),
        Some("BSL.zip")
    );
    let of = with_shader(&of, ShaderLoader::OptiFine, None);
    assert_eq!(shader(&of, ShaderLoader::OptiFine), None);
    // A new file: only the keys.
    assert_eq!(
        s(&with_shader(b"", ShaderLoader::Iris, Some("A.zip"))),
        "enableShaders=true\nshaderPack=A.zip\n"
    );
}

/// An update renames a pack's file: the choice follows it, in its place.
#[test]
fn an_update_keeps_a_renamed_pack_on_in_its_place() {
    let dir = tempfile::tempdir().unwrap();
    let g = dir.path();
    std::fs::write(
        g.join(OPTIONS),
        "lang:pl_pl\nresourcePacks:[\"vanilla\",\"file/Fresh-1.0.zip\",\"file/Low.zip\"]\n",
    )
    .unwrap();
    std::fs::create_dir_all(g.join("config")).unwrap();
    std::fs::write(
        g.join("config/iris.properties"),
        "enableShaders=true\nshaderPack=BSL-8.zip\n",
    )
    .unwrap();
    let loaders = [ShaderLoader::Iris];
    assert!(renamed(g, Era::Prefixed, &loaders, "Fresh-1.0.zip", "Fresh-1.1.zip").unwrap());
    assert_eq!(
        std::fs::read_to_string(g.join(OPTIONS)).unwrap(),
        "lang:pl_pl\nresourcePacks:[\"vanilla\",\"file/Fresh-1.1.zip\",\"file/Low.zip\"]\n"
    );
    assert!(renamed(g, Era::Prefixed, &loaders, "BSL-8.zip", "BSL-9.zip").unwrap());
    let st = switched(g, Era::Prefixed, Some(ShaderLoader::Iris)).unwrap();
    assert_eq!(st.shader.as_deref(), Some("BSL-9.zip"));
    assert_eq!(st.resource_packs, files(&["Low.zip", "Fresh-1.1.zip"]));
    // A pack that is not on: nothing written.
    assert!(!renamed(g, Era::Prefixed, &loaders, "Other.zip", "Other2.zip").unwrap());
}

/// A pack renamed below a built-in pack stays below it (review-1.0 N2: it moved among the files).
#[test]
fn a_renamed_pack_keeps_its_place_beside_built_in_packs() {
    let dir = tempfile::tempdir().unwrap();
    let g = dir.path();
    let list = "[\"file/Old-1.zip\",\"vanilla\",\"file/Top.zip\"]";
    std::fs::write(g.join(OPTIONS), format!("resourcePacks:{list}\n")).unwrap();
    assert!(renamed(g, Era::Prefixed, &[], "Old-1.zip", "Old-2.zip").unwrap());
    assert_eq!(
        std::fs::read_to_string(g.join(OPTIONS)).unwrap(),
        "resourcePacks:[\"file/Old-2.zip\",\"vanilla\",\"file/Top.zip\"]\n"
    );
    // 1.7-1.12 lists without the prefix (no built-in entries there): the same place.
    std::fs::write(g.join(OPTIONS), "resourcePacks:[\"A.zip\",\"B.zip\"]\n").unwrap();
    assert!(renamed(g, Era::List, &[], "A.zip", "A2.zip").unwrap());
    assert_eq!(
        std::fs::read_to_string(g.join(OPTIONS)).unwrap(),
        "resourcePacks:[\"A2.zip\",\"B.zip\"]\n"
    );
}

/// A list with a name that is not UTF-8 (a legacy code page) is never rewritten: decoded it would come back with
/// U+FFFD in that name and switch that pack off in the game (review-1.0 N1). A rename leaves it alone.
#[test]
fn a_list_that_is_not_utf8_is_never_written_over() {
    let text = b"resourcePacks:[\"vanilla\",\"file/\xbfwiat.zip\",\"file/A.zip\"]\n";
    assert!(resource_packs(text, Era::Prefixed).is_err());
    assert!(with_resource_packs(text, Era::Prefixed, &files(&["A.zip"])).is_err());
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(OPTIONS), text).unwrap();
    assert!(set_resource_pack(dir.path(), Era::Prefixed, "B.zip", true).is_err());
    assert!(!renamed(dir.path(), Era::Prefixed, &[], "A.zip", "A2.zip").unwrap());
    assert_eq!(std::fs::read(dir.path().join(OPTIONS)).unwrap(), text);
    // Elsewhere in the file it does not matter: only the list's own line counts.
    let text = b"lastServer:\xbf\nresourcePacks:[\"vanilla\",\"file/A.zip\"]\n";
    assert_eq!(
        resource_packs(text, Era::Prefixed).unwrap(),
        files(&["A.zip"])
    );
}

#[test]
fn an_unreadable_file_is_an_error_not_an_empty_one() {
    let dir = tempfile::tempdir().unwrap();
    // A folder where the file should be: not "missing", so nothing is written.
    std::fs::create_dir_all(dir.path().join(OPTIONS)).unwrap();
    assert!(set_resource_pack(dir.path(), Era::Prefixed, "A.zip", true).is_err());
    // Missing: made with only the line.
    let other = tempfile::tempdir().unwrap();
    set_resource_pack(other.path(), Era::Prefixed, "A.zip", true).unwrap();
    assert_eq!(
        std::fs::read_to_string(other.path().join(OPTIONS)).unwrap(),
        "resourcePacks:[\"vanilla\",\"file/A.zip\"]\n"
    );
    set_shader(other.path(), ShaderLoader::Oculus, Some("S.zip")).unwrap();
    assert_eq!(
        std::fs::read_to_string(other.path().join("config/oculus.properties")).unwrap(),
        "enableShaders=true\nshaderPack=S.zip\n"
    );
}

fn jar(dir: &Path, name: &str, entries: &[(&str, &str)]) -> PathBuf {
    let path = dir.join(name);
    let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (n, body) in entries {
        z.start_file(*n, zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut z, body.as_bytes()).unwrap();
    }
    z.finish().unwrap();
    path
}

#[test]
fn the_shader_loader_is_told_by_the_jars_own_metadata() {
    let d = tempfile::tempdir().unwrap();
    let iris = jar(
        d.path(),
        "iris.jar",
        &[("fabric.mod.json", r#"{"id":"iris","version":"1"}"#)],
    );
    let oculus = jar(
        d.path(),
        "oculus.jar",
        &[(
            "META-INF/mods.toml",
            "modLoader=\"javafml\"\n[[mods]]\nmodId=\"oculus\"\n",
        )],
    );
    let optifine = jar(
        d.path(),
        "OptiFine_1.20.1.jar",
        &[("optifine/Config.class", "x")],
    );
    let sodium = jar(
        d.path(),
        "sodium.jar",
        &[("fabric.mod.json", r#"{"id":"sodium"}"#)],
    );
    assert_eq!(shader_loader_in(std::slice::from_ref(&sodium)), None);
    assert_eq!(
        shader_loader_in(&[sodium.clone(), optifine.clone()]),
        Some(ShaderLoader::OptiFine)
    );
    assert_eq!(
        shader_loader_in(&[optifine.clone(), oculus.clone()]),
        Some(ShaderLoader::Oculus)
    );
    assert_eq!(
        shader_loader_in(&[oculus, iris, optifine]),
        Some(ShaderLoader::Iris)
    );
}
