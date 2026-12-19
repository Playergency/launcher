//! Jars for tests, built from the stored `fabric.mod.json` fixtures (only the JSON of real mods is kept in the
//! repository, never their jars). A fixture is `{"fabric.mod.json": {…}, "nested": {"META-INF/jars/x.jar": {…}}}`,
//! written by the extraction from the Deck's and the Prism jars.

use serde_json::Value;

/// A zip of stored (uncompressed) entries.
pub fn zip_stored(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut z = Vec::new();
    let mut cd = Vec::new();
    let le16 = |z: &mut Vec<u8>, v: u16| z.extend_from_slice(&v.to_le_bytes());
    let le32 = |z: &mut Vec<u8>, v: u32| z.extend_from_slice(&v.to_le_bytes());
    for (name, body) in entries {
        let at = z.len() as u32;
        let crc = crc32fast::hash(body);
        z.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
        le16(&mut z, 20);
        le16(&mut z, 0);
        le16(&mut z, 0);
        le32(&mut z, 0);
        le32(&mut z, crc);
        le32(&mut z, body.len() as u32);
        le32(&mut z, body.len() as u32);
        le16(&mut z, name.len() as u16);
        le16(&mut z, 0);
        z.extend_from_slice(name.as_bytes());
        z.extend_from_slice(body);
        cd.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
        le16(&mut cd, 20);
        le16(&mut cd, 20);
        le16(&mut cd, 0);
        le16(&mut cd, 0);
        le32(&mut cd, 0);
        le32(&mut cd, crc);
        le32(&mut cd, body.len() as u32);
        le32(&mut cd, body.len() as u32);
        le16(&mut cd, name.len() as u16);
        le16(&mut cd, 0);
        le16(&mut cd, 0);
        le16(&mut cd, 0);
        le16(&mut cd, 0);
        le32(&mut cd, 0);
        le32(&mut cd, at);
        cd.extend_from_slice(name.as_bytes());
    }
    let cd_at = z.len() as u32;
    z.extend_from_slice(&cd);
    z.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
    le16(&mut z, 0);
    le16(&mut z, 0);
    le16(&mut z, entries.len() as u16);
    le16(&mut z, entries.len() as u16);
    le32(&mut z, cd.len() as u32);
    le32(&mut z, cd_at);
    le16(&mut z, 0);
    z
}

/// The jar of one fixture's value (nested jars inside, recursively).
pub fn jar_of(v: &Value) -> Vec<u8> {
    let mut entries = vec![(
        "fabric.mod.json".to_string(),
        serde_json::to_vec(&v["fabric.mod.json"]).unwrap_or_default(),
    )];
    if let Some(Value::Object(nested)) = v.get("nested") {
        for (path, inner) in nested {
            entries.push((path.clone(), jar_of(inner)));
        }
    }
    zip_stored(&entries)
}

/// The fixtures folder of the mod check.
pub fn fixtures() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/modcheck/fixtures")
}

/// The jar of the fixture `<set>/<name>.json`.
pub fn fixture_jar(set: &str, name: &str) -> Vec<u8> {
    let path = fixtures().join(set).join(format!("{name}.json"));
    let text = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let v: Value =
        serde_json::from_slice(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    jar_of(&v)
}

/// Writes every fixture of `set` as `<name>.jar` into `dir`; returns the file names.
pub fn write_set(set: &str, dir: &std::path::Path) -> Vec<String> {
    std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("{e}"));
    let mut names = Vec::new();
    let rd = std::fs::read_dir(fixtures().join(set)).unwrap_or_else(|e| panic!("{e}"));
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        let Some(stem) = n.strip_suffix(".json") else {
            continue;
        };
        let file = format!("{stem}.jar");
        std::fs::write(dir.join(&file), fixture_jar(set, stem)).unwrap_or_else(|e| panic!("{e}"));
        names.push(file);
    }
    names.sort();
    names
}
