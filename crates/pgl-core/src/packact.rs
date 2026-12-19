//! A ready pack's shader pack and resource packs switched on: the launcher
//! writes Iris's choice and the game's resource pack list when the pack is installed and whenever its pins change
//! (a marker with the hash of the pin set and this choice), never at other times – a player who turns shaders off
//! in game keeps that until the pack's next version.
//!
//! Read from the programs themselves, not from memory:
//! - Iris 1.11.7+mc26.3 (javap of `net.irisshaders.iris.Iris`): `iris.properties` lies in Fabric's config folder
//!   (`IrisPlatformHelpers.getConfigDir` → `FabricLoader.getConfigDir`, the game folder's `config/`, not the
//!   process's working folder as for Simple Voice Chat); the keys are `enableShaders` (`true`/`false`) and
//!   `shaderPack` (the file name in `shaderpacks/`); a pack in use is logged as `Using shaderpack: <name>`.
//! - Minecraft 26.3 (javap of `net.minecraft.client.Options`, and the Prism `options.txt`):
//!   `resourcePacks:["vanilla","file/<name>",…]` is a JSON list, lowest priority first (the screen's top is the
//!   last); a name without `file/` is tried with it. `loadSelectedResourcePacks` drops a pack that is not compatible
//!   unless `incompatibleResourcePacks:[…]` names it, and – a quirk – a compatible pack that list names is only taken
//!   off the list on that start, not selected (play-check session H caught it: "Removed resource pack … from
//!   incompatibility list because it's now compatible", and Fresh Animations missing from "Reloading
//!   ResourceManager"). Our packs are pinned and tested on the pack's game, so compatible: they are taken off that
//!   list, never put on it.
//! - Our pad mod's built-in pack (`PadPack.PACK_ID`, id `playergency_pad_look`) is required: built-in entries of the
//!   list (no `file/`) stay where they are, between vanilla and ours. Since the pack is fixed on top and
//!   the mod moves it there at every load whatever this list says (`PackRepositoryMixin`), so its place here is moot. Until its id was the mod id `playergency_pad`, which Fabric API's resource loader folds into its hidden
//!   "Fabric Mods" entry; an old entry of that id is written as the new one in its place ([`PAD_PACK_OLD`]).

//!
//! Self-contained (std, serde_json, sha2): the test rig builds this very file into its play check
//! (`pgl_rig::mc`, `#[path]`), so the game is started with the launcher's own writer.

use std::io::Result;
use std::path::Path;

use sha2::{Digest, Sha256};

/// A temp file beside `path` renamed over it.
fn write_atomic(path: &Path, bytes: &[u8], mode: u32) -> Result<()> {
    // Not `crate::os`: this file is also compiled inside pgl-rig (`#[path]`).
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    let tmp = path.with_extension("pgl-tmp");
    std::fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(mode))?;
    #[cfg(windows)]
    let _ = mode;
    std::fs::rename(&tmp, path)
}

/// The marker beside the content record: the hash of the pin set and activation the folder's settings were last
/// written for.
pub const MARKER: &str = ".pgl-pack-activated";
/// The activation [`apply`] was last asked for (its key and what it switches on), beside the marker: what a split
/// player's own folder gets ([`apply_to_player`]). Written on every [`apply`], also when the marker already holds
/// the key, so a pack installed before this file existed has it after its next Play.
pub const RECORD: &str = ".pgl-pack-activation.json";
/// A split player's own folder (`<instance>/players/<uuid>`) keeps its own marker under this name.
pub const PLAYER_MARKER: &str = ".pgl-pack-activated";
/// Iris's settings, below the game folder (Fabric's config folder).
pub const IRIS_CONFIG: &str = "config/iris.properties";
/// The game's options, in the game folder.
pub const OPTIONS: &str = "options.txt";
/// Our pad mod's built-in resource pack in `resourcePacks` (the mod's `PadPack.PACK_ID`).
pub const PAD_PACK: &str = "playergency_pad_look";
/// Its id before (the mod id; module docs).
pub const PAD_PACK_OLD: &str = "playergency_pad";

/// What to switch on: the installed file names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Activation {
    /// The shader pack Iris uses (a file in `shaderpacks/`).
    pub shader: Option<String>,
    /// The resource packs (files in `resourcepacks/`), the highest priority first (the screen's top).
    pub resource_packs: Vec<String>,
    /// The shader's own settings (Płynne shadery's three Mellow settings, Najlepsza grafika's reflections), written into Iris's
    /// per-pack file `shaderpacks/<shader>.txt` with the shader choice. Iris keeps there only the options that
    /// differ from the pack's defaults, as `NAME=value` lines, and derives the profile shown from them.
    pub shader_options: Vec<(String, String)>,
    /// `options.txt` lines the pack sets (Płynne shadery's render and simulation distance): written only at the
    /// first activation (no marker yet, the pack's install), never again – a player's later change stays.
    pub options: Vec<(String, String)>,
    /// Mods' own settings the pack sets (Najlepsza grafika: Sodium's no-error context off, the TV PC's split crash): `(file, dotted key, value)`, the file below the
    /// game folder. Written with every new activation key, like the shader choice – a player's later change stays
    /// until the pack's next version. A `.json` file: the key is a path of objects, the value JSON (Sodium's
    /// `config/sodium-options.json`). A `.toml` file: the table is the key without its last part, the value a
    /// TOML literal; the line is replaced in place, comments and every other line kept (tables like
    /// `[client.advanced.graphics.quality]`). A missing file is made with only these keys; the mod fills in its other
    /// defaults on the next start.
    pub settings: Vec<(String, String, String)>,
    /// Files of mods that left the pack, removed with the activation (once per key) in the game folder and in each
    /// split player's folder: paths below the folder where a `*` part matches one name and a trailing `*` in the
    /// last part any ending (`saves/*/dimensions/*/*/data/DistantHorizons.sqlite*`). Only regular files are
    /// removed, never through a link, never a folder; a pattern with `..` or an absolute one does nothing. A ready
    /// pack is synced strictly, so such files in its folders were made by the mod the launcher installed there
    /// (Najlepsza grafika: Distant Horizons' settings and its per-world databases, after Voxy replaced it).
    pub remove: Vec<String>,
}

impl Activation {
    pub fn is_empty(&self) -> bool {
        self.shader.is_none()
            && self.resource_packs.is_empty()
            && self.options.is_empty()
            && self.settings.is_empty()
            && self.remove.is_empty()
    }
}

/// The marker's text for a pin set (its `project=version` pairs in any stable order) and an activation.
pub fn key(pins: &str, act: &Activation) -> String {
    let mut h = Sha256::new();
    h.update(pins.as_bytes());
    h.update(b"\n");
    h.update(act.shader.as_deref().unwrap_or("").as_bytes());
    for r in &act.resource_packs {
        h.update(b"\n");
        h.update(r.as_bytes());
    }
    for (k, v) in &act.shader_options {
        h.update(format!("\n{k}={v}").as_bytes());
    }
    // Only when there are any: a pack without settings keeps the key it had before they existed.
    for (f, k, v) in &act.settings {
        h.update(format!("\n{f}:{k}={v}").as_bytes());
    }
    for r in &act.remove {
        h.update(format!("\n-{r}").as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Writes `act` into `game_dir`'s settings unless `marker_dir`'s marker already says `key`; then the marker.
/// Only the two Iris keys, the shader's own file, the two list lines and the pack's mod settings are touched;
/// everything else in those files stays. `true` when it wrote.
pub fn apply(game_dir: &Path, marker_dir: &Path, key: &str, act: &Activation) -> Result<bool> {
    write_record(marker_dir, key, act)?;
    write_into(game_dir, &marker_dir.join(MARKER), key, act)
}

/// [`apply`] without the record: `act` into `game_dir` unless `marker` holds `key`.
fn write_into(game_dir: &Path, marker: &Path, key: &str, act: &Activation) -> Result<bool> {
    let marker = marker.to_path_buf();
    let before = std::fs::read_to_string(&marker).ok();
    if before.as_deref().is_some_and(|m| m.trim() == key) {
        return Ok(false);
    }
    if before.is_none() && !act.options.is_empty() {
        let path = game_dir.join(OPTIONS);
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let pairs: Vec<(&str, &str)> = (act.options.iter())
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        write_atomic(&path, set_options(&old, &pairs).as_bytes(), 0o644)?;
    }
    if let Some(shader) = &act.shader {
        let path = game_dir.join(IRIS_CONFIG);
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let text = set_properties(
            &old,
            &[("enableShaders", "true"), ("shaderPack", &escape(shader))],
        );
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        write_atomic(&path, text.as_bytes(), 0o644)?;
        if !act.shader_options.is_empty() {
            let dir = game_dir.join("shaderpacks");
            std::fs::create_dir_all(&dir)?;
            let path = dir.join(format!("{shader}.txt"));
            let old = std::fs::read_to_string(&path).unwrap_or_default();
            let pairs: Vec<(&str, &str)> = (act.shader_options.iter())
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            write_atomic(&path, set_properties(&old, &pairs).as_bytes(), 0o644)?;
        }
    }
    if !act.resource_packs.is_empty() {
        let path = game_dir.join(OPTIONS);
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        write_atomic(
            &path,
            set_resource_packs(&old, &act.resource_packs).as_bytes(),
            0o644,
        )?;
    }
    apply_settings(game_dir, &act.settings)?;
    for pattern in &act.remove {
        for file in matching_files(game_dir, pattern) {
            std::fs::remove_file(&file)?;
            eprintln!(
                "packact: removed {} (a mod that left the pack)",
                file.display()
            );
        }
    }
    write_atomic(&marker, format!("{key}\n").as_bytes(), 0o644)?;
    Ok(true)
}

/// The record's JSON: the key, the shader, the resource packs (highest first), the first-activation options and the
/// mods' settings ([`Activation::settings`]: a split player's `config/` is its own, so it gets them through
/// [`apply_to_player`] like the shader choice). The shader's own settings are left out: they live in `shaderpacks/`,
/// which every split player sees read-only from the instance (`split::SHARED_RO`). A record written before
/// `settings` existed reads as none; its key has none either, so the next Play's new key brings them.
fn record_json(key: &str, act: &Activation) -> String {
    let options: Vec<[&str; 2]> = (act.options.iter())
        .map(|(k, v)| [k.as_str(), v.as_str()])
        .collect();
    let settings: Vec<[&str; 3]> = (act.settings.iter())
        .map(|(f, k, v)| [f.as_str(), k.as_str(), v.as_str()])
        .collect();
    serde_json::json!({
        "format": 1,
        "key": key,
        "shader": act.shader,
        "resource_packs": act.resource_packs,
        "options": options,
        "settings": settings,
        "remove": act.remove,
    })
    .to_string()
}

fn write_record(marker_dir: &Path, key: &str, act: &Activation) -> Result<()> {
    let path = marker_dir.join(RECORD);
    let json = record_json(key, act);
    if std::fs::read_to_string(&path).is_ok_and(|old| old == json) {
        return Ok(());
    }
    write_atomic(&path, json.as_bytes(), 0o644)
}

/// The record in `marker_dir`, when there is a readable one: (key, activation).
pub fn read_record(marker_dir: &Path) -> Option<(String, Activation)> {
    let text = std::fs::read_to_string(marker_dir.join(RECORD)).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let key = v.get("key")?.as_str()?.to_string();
    let strings = |name: &str| -> Vec<String> {
        (v.get(name).and_then(|x| x.as_array()).into_iter().flatten())
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect()
    };
    let options = (v
        .get("options")
        .and_then(|x| x.as_array())
        .into_iter()
        .flatten())
    .filter_map(|pair| {
        let a = pair.as_array()?;
        Some((
            a.first()?.as_str()?.to_string(),
            a.get(1)?.as_str()?.to_string(),
        ))
    })
    .collect();
    let settings = (v
        .get("settings")
        .and_then(|x| x.as_array())
        .into_iter()
        .flatten())
    .filter_map(|t| {
        let a = t.as_array()?;
        Some((
            a.first()?.as_str()?.to_string(),
            a.get(1)?.as_str()?.to_string(),
            a.get(2)?.as_str()?.to_string(),
        ))
    })
    .collect();
    Some((
        key,
        Activation {
            shader: v.get("shader").and_then(|x| x.as_str()).map(str::to_string),
            resource_packs: strings("resource_packs"),
            shader_options: Vec::new(),
            options,
            settings,
            remove: strings("remove"),
        },
    ))
}

/// What the instance's own game folder has switched on now, for an instance with no record yet: Iris's shader
/// (when shaders are on) and the `file/` resource packs of `options.txt`. Keyed on those, so it is written once.
pub fn read_current(game_dir: &Path) -> Option<(String, Activation)> {
    let iris = std::fs::read_to_string(game_dir.join(IRIS_CONFIG)).unwrap_or_default();
    let prop = |name: &str| {
        iris.lines()
            .filter(|l| !l.trim_start().starts_with('#'))
            .find_map(|l| {
                let (k, v) = l.split_once('=')?;
                (k.trim() == name).then(|| unescape(v.trim()))
            })
    };
    let shader = match prop("enableShaders").as_deref() {
        Some("false") => None,
        _ => prop("shaderPack").filter(|s| !s.is_empty()),
    };
    let options = std::fs::read_to_string(game_dir.join(OPTIONS)).unwrap_or_default();
    let resource_packs: Vec<String> = (list_of(&options, "resourcePacks").into_iter().rev())
        .filter_map(|p| p.strip_prefix("file/").map(str::to_string))
        .collect();
    let act = Activation {
        shader,
        resource_packs,
        ..Activation::default()
    };
    (!act.is_empty()).then(|| (key("current", &act), act))
}

/// A split player's own folder gets the pack's choice (shader, resource packs, the pack's first options, the mods'
/// settings in its own `config/`) the way the instance's folder got it: once per key, with its own marker, so a
/// player who turns shaders off in game (or changes a mod's setting) keeps that until the pack changes. The choice is the instance's record ([`RECORD`]), else what the instance's
/// `.minecraft` has switched on ([`read_current`]). `true` when it wrote.
pub fn apply_to_player(instance_dir: &Path, player_dir: &Path) -> Result<bool> {
    let Some((key, act)) =
        read_record(instance_dir).or_else(|| read_current(&instance_dir.join(".minecraft")))
    else {
        return Ok(false);
    };
    write_into(player_dir, &player_dir.join(PLAYER_MARKER), &key, &act)
}

/// `Properties.load`'s reading of a value (the escapes [`escape`] writes).
pub(crate) fn unescape(v: &str) -> String {
    let mut units: Vec<u16> = Vec::new();
    let mut it = v.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            let mut buf = [0u16; 2];
            units.extend_from_slice(c.encode_utf16(&mut buf));
            continue;
        }
        match it.next() {
            Some('u') => {
                let hex: String = it.by_ref().take(4).collect();
                if let Ok(u) = u16::from_str_radix(&hex, 16) {
                    units.push(u);
                }
            }
            Some('t') => units.push(9),
            Some('n') => units.push(10),
            Some('r') => units.push(13),
            Some('f') => units.push(12),
            Some(c) => {
                let mut buf = [0u16; 2];
                units.extend_from_slice(c.encode_utf16(&mut buf));
            }
            None => {}
        }
    }
    String::from_utf16_lossy(&units)
}

/// Writes mods' settings ([`Activation::settings`]) into `game_dir`'s files: part of [`write_into`], so once per
/// activation key, for the instance's `.minecraft` ([`apply`]) and for each split player's own folder
/// ([`apply_to_player`], from the record).
/// The regular files below `root` that `pattern` names ([`Activation::remove`]); links are never followed.
fn matching_files(root: &Path, pattern: &str) -> Vec<std::path::PathBuf> {
    let parts: Vec<&str> = pattern.split('/').collect();
    if pattern.is_empty()
        || Path::new(pattern).is_absolute()
        || parts.iter().any(|p| p.is_empty() || *p == "..")
    {
        return Vec::new();
    }
    let fits = |part: &str, name: &str| match part.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => part == name,
    };
    let mut level = vec![root.to_path_buf()];
    for (i, part) in parts.iter().enumerate() {
        let last = i + 1 == parts.len();
        let mut next = Vec::new();
        for dir in &level {
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };
            for e in entries.flatten() {
                let name = e.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                let Ok(meta) = std::fs::symlink_metadata(e.path()) else {
                    continue;
                };
                let wanted = if last { meta.is_file() } else { meta.is_dir() };
                if wanted && fits(part, name) {
                    next.push(e.path());
                }
            }
        }
        level = next;
    }
    level.sort();
    level
}

fn apply_settings(game_dir: &Path, settings: &[(String, String, String)]) -> Result<()> {
    let mut files: Vec<&str> = settings.iter().map(|(f, _, _)| f.as_str()).collect();
    files.sort_unstable();
    files.dedup();
    for file in files {
        if file.contains("..") || Path::new(file).is_absolute() {
            continue;
        }
        let path = game_dir.join(file);
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let pairs: Vec<(&str, &str)> = (settings.iter())
            .filter(|(f, _, _)| f == file)
            .map(|(_, k, v)| (k.as_str(), v.as_str()))
            .collect();
        let text = if file.ends_with(".json") {
            set_json(&old, &pairs)
        } else if file.ends_with(".toml") {
            set_toml(&old, &pairs)
        } else {
            continue;
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        write_atomic(&path, text.as_bytes(), 0o644)?;
    }
    Ok(())
}

/// A JSON settings file with each dotted key set (objects made where missing); a value that is not JSON is
/// written as a string. An unreadable file starts again from an empty object (the mod would reset it anyway).
fn set_json(text: &str, pairs: &[(&str, &str)]) -> String {
    use serde_json::{Map, Value};
    let mut root: Value = serde_json::from_str(text).unwrap_or(Value::Object(Map::new()));
    if !root.is_object() {
        root = Value::Object(Map::new());
    }
    for (key, value) in pairs {
        let parsed: Value =
            serde_json::from_str(value).unwrap_or_else(|_| Value::String((*value).to_string()));
        let mut at = &mut root;
        let mut parts = key.split('.').peekable();
        while let Some(part) = parts.next() {
            let Some(obj) = at.as_object_mut() else {
                break;
            };
            if parts.peek().is_none() {
                obj.insert(part.to_string(), parsed.clone());
                break;
            }
            let next = obj
                .entry(part.to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            if !next.is_object() {
                *next = Value::Object(Map::new());
            }
            at = next;
        }
    }
    let mut s = serde_json::to_string_pretty(&root).unwrap_or_default();
    s.push('\n');
    s
}

/// A TOML settings file with each dotted key set: in the table `[all but the last part]` (its header line, any
/// indentation), the first `last = …` line replaced keeping its indentation, else added under the header; a missing
/// table is appended. Comments and every other line stay as they are.
fn set_toml(text: &str, pairs: &[(&str, &str)]) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    for (key, value) in pairs {
        let Some((table, name)) = key.rsplit_once('.') else {
            continue;
        };
        let header = format!("[{table}]");
        let start = lines.iter().position(|l| l.trim() == header);
        let Some(start) = start else {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(header);
            lines.push(format!("{name} = {value}"));
            continue;
        };
        let end = (lines.iter().skip(start + 1))
            .position(|l| l.trim_start().starts_with('['))
            .map_or(lines.len(), |n| start + 1 + n);
        let found = (start + 1..end).find(|&i| {
            let t = lines[i].trim_start();
            !t.starts_with('#') && t.split('=').next().is_some_and(|k| k.trim() == name)
        });
        match found {
            Some(i) => {
                let indent: String = lines[i].chars().take_while(|c| c.is_whitespace()).collect();
                lines[i] = format!("{indent}{name} = {value}");
            }
            None => {
                // The table's own indentation (its first line), else one tab more than its header.
                let first = lines.get(start + 1).filter(|_| start + 1 < end);
                let indent: String = match first.filter(|l| !l.trim().is_empty()) {
                    Some(l) => l.chars().take_while(|c| c.is_whitespace()).collect(),
                    None => {
                        let h: String = lines[start]
                            .chars()
                            .take_while(|c| c.is_whitespace())
                            .collect();
                        format!("{h}\t")
                    }
                };
                lines.insert(start + 1, format!("{indent}{name} = {value}"));
            }
        }
    }
    let mut s = lines.join("\n");
    s.push('\n');
    s
}

/// A value as `java.util.Properties.load` reads it (ISO-8859-1, review 9): `\`, space, `: = # !` escaped with a
/// backslash, tab and line breaks as `\t \n \r \f`, and everything outside printable ASCII as `\uXXXX` per UTF-16
/// unit (`Properties.store`'s own rules, every space escaped rather than only a leading one).
pub(crate) fn escape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for c in v.chars() {
        match c {
            '\\' | ' ' | ':' | '=' | '#' | '!' => {
                out.push('\\');
                out.push(c);
            }
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ => {
                let mut units = [0u16; 2];
                for u in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{u:04x}"));
                }
            }
        }
    }
    out
}

/// `text` with each `key=value` set: the first line of that key replaced (later ones dropped), else appended.
fn set_properties(text: &str, pairs: &[(&str, &str)]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut done = vec![false; pairs.len()];
    for line in text.lines() {
        let k = line.split(['=', ':']).next().unwrap_or("").trim();
        match pairs.iter().position(|(p, _)| *p == k) {
            Some(i) if !line.trim_start().starts_with('#') => {
                if !done[i] {
                    out.push(format!("{}={}", pairs[i].0, pairs[i].1));
                    done[i] = true;
                }
            }
            _ => out.push(line.to_string()),
        }
    }
    for (i, (k, v)) in pairs.iter().enumerate() {
        if !done[i] {
            out.push(format!("{k}={v}"));
        }
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// `options.txt` with each `key:value` set: the first line of that key replaced (later ones dropped), else appended.
fn set_options(text: &str, pairs: &[(&str, &str)]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut done = vec![false; pairs.len()];
    for line in text.lines() {
        let k = line.split(':').next().unwrap_or("");
        match pairs.iter().position(|(p, _)| *p == k) {
            Some(i) => {
                if !done[i] {
                    out.push(format!("{}:{}", pairs[i].0, pairs[i].1));
                    done[i] = true;
                }
            }
            None => out.push(line.to_string()),
        }
    }
    for (i, (k, v)) in pairs.iter().enumerate() {
        if !done[i] {
            out.push(format!("{k}:{v}"));
        }
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// The list of an `options.txt` line `name:[…]`; an unreadable one is empty.
fn list_of(text: &str, name: &str) -> Vec<String> {
    let prefix = format!("{name}:");
    (text.lines().find_map(|l| l.strip_prefix(&prefix)))
        .and_then(|v| serde_json::from_str(v).ok())
        .unwrap_or_default()
}

/// `options.txt` with `resourcePacks` as vanilla, the built-in entries already there (our pad mod's among them)
/// in their order, then `ours` lowest priority first; `incompatibleResourcePacks` keeps its other entries, never
/// ours (the game would not select a compatible pack it names, module docs). Every other line stays; missing lines
/// are appended.
fn set_resource_packs(text: &str, ours: &[String]) -> String {
    let files: Vec<String> = ours.iter().rev().map(|f| format!("file/{f}")).collect();
    let mut packs = vec!["vanilla".to_string()];
    for p in list_of(text, "resourcePacks") {
        let p = if p == PAD_PACK_OLD {
            PAD_PACK.to_string()
        } else {
            p
        };
        if p != "vanilla" && !p.starts_with("file/") && !ours.contains(&p) && !packs.contains(&p) {
            packs.push(p);
        }
    }
    packs.extend(files.iter().cloned());
    let mut incompatible = list_of(text, "incompatibleResourcePacks");
    incompatible.retain(|p| !files.contains(p));
    let lines = [
        (
            "resourcePacks",
            serde_json::to_string(&packs).unwrap_or_default(),
        ),
        (
            "incompatibleResourcePacks",
            serde_json::to_string(&incompatible).unwrap_or_default(),
        ),
    ];
    let mut out: Vec<String> = Vec::new();
    let mut done = [false; 2];
    for line in text.lines() {
        let k = line.split(':').next().unwrap_or("");
        match lines.iter().position(|(n, _)| *n == k) {
            Some(i) => {
                if !done[i] {
                    out.push(format!("{}:{}", lines[i].0, lines[i].1));
                    done[i] = true;
                }
            }
            None => out.push(line.to_string()),
        }
    }
    for (i, (n, v)) in lines.iter().enumerate() {
        if !done[i] {
            out.push(format!("{n}:{v}"));
        }
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act() -> Activation {
        Activation {
            shader: Some("ComplementaryReimagined_r5.5.zip".into()),
            resource_packs: vec!["FreshAnimations_v1.11.2.zip".into(), "Low.zip".into()],
            ..Activation::default()
        }
    }

    /// Packs v2: a shader's profile goes into Iris's per-pack file with every shader write; the pack's
    /// `options.txt` lines only at the first activation (a later pin change keeps the player's distance).
    #[test]
    fn shader_options_follow_the_shader_and_options_are_written_once() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join(".minecraft");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join(OPTIONS), "renderDistance:12\nlang:pl_pl\n").unwrap();
        let act = Activation {
            shader: Some("ComplementaryUnbound_r5.10.zip".into()),
            shader_options: vec![("SHADOW_QUALITY".into(), "0".into())],
            options: vec![
                ("renderDistance".into(), "8".into()),
                ("simulationDistance".into(), "6".into()),
            ],
            ..Activation::default()
        };
        assert!(apply(&game, dir.path(), &key("A=1,", &act), &act).unwrap());
        let txt = game.join("shaderpacks/ComplementaryUnbound_r5.10.zip.txt");
        assert_eq!(std::fs::read_to_string(&txt).unwrap(), "SHADOW_QUALITY=0\n");
        assert_eq!(
            std::fs::read_to_string(game.join(OPTIONS)).unwrap(),
            "renderDistance:8\nlang:pl_pl\nsimulationDistance:6\n"
        );
        // The player changes both; the pins move: the shader file again, the distance not.
        std::fs::write(game.join(OPTIONS), "renderDistance:5\n").unwrap();
        std::fs::write(&txt, "SHADOW_QUALITY=2\n").unwrap();
        assert!(apply(&game, dir.path(), &key("A=2,", &act), &act).unwrap());
        assert_eq!(std::fs::read_to_string(&txt).unwrap(), "SHADOW_QUALITY=0\n");
        assert_eq!(
            std::fs::read_to_string(game.join(OPTIONS)).unwrap(),
            "renderDistance:5\n"
        );
        // Another shader setting is another key.
        let mut other = act.clone();
        other.shader_options[0].1 = "1".into();
        assert_ne!(key("A=2,", &act), key("A=2,", &other));
    }

    /// Płynne shadery's switch from Complementary Unbound to Mellow: the new pin set is a new key, so an installed
    /// copy gets Mellow as Iris's pack (its file name has a space, escaped as `Properties` reads it) and Mellow's own
    /// settings file; the distances the player chose stay. Until the next key a player's own change stays.
    #[test]
    fn an_installed_copy_moves_to_a_new_shader_with_its_settings() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join(".minecraft");
        std::fs::create_dir_all(&game).unwrap();
        let options = vec![
            ("renderDistance".into(), "8".into()),
            ("simulationDistance".into(), "6".into()),
        ];
        let unbound = Activation {
            shader: Some("ComplementaryUnbound_r5.10.1.zip".into()),
            shader_options: vec![("SHADOW_QUALITY".into(), "0".into())],
            options: options.clone(),
            ..Activation::default()
        };
        assert!(
            apply(
                &game,
                dir.path(),
                &key("R6NEzAwj=6R8q1g3h,", &unbound),
                &unbound
            )
            .unwrap()
        );
        std::fs::write(game.join(OPTIONS), "renderDistance:12\n").unwrap();
        let mellow = Activation {
            shader: Some("Mellow v3.5.1.zip".into()),
            shader_options: vec![
                ("GRASS_SHADOWS".into(), "false".into()),
                ("SHADOW_FILTER".into(), "3".into()),
                ("COLOR_SCHEME".into(), "4".into()),
            ],
            options,
            ..Activation::default()
        };
        let k = key("BUxf36AP=PBhzx8fG,", &mellow);
        assert!(apply(&game, dir.path(), &k, &mellow).unwrap());
        let iris = std::fs::read_to_string(game.join(IRIS_CONFIG)).unwrap();
        assert!(iris.contains("shaderPack=Mellow\\ v3.5.1.zip\n"), "{iris}");
        assert!(iris.contains("enableShaders=true\n"), "{iris}");
        let txt = game.join("shaderpacks/Mellow v3.5.1.zip.txt");
        assert_eq!(
            std::fs::read_to_string(&txt).unwrap(),
            "GRASS_SHADOWS=false\nSHADOW_FILTER=3\nCOLOR_SCHEME=4\n"
        );
        assert_eq!(
            std::fs::read_to_string(game.join(OPTIONS)).unwrap(),
            "renderDistance:12\n"
        );
        assert_eq!(
            read_current(&game).unwrap().1.shader.as_deref(),
            Some("Mellow v3.5.1.zip")
        );
        // The player's own change stays while the key does.
        std::fs::write(&txt, "COLOR_SCHEME=1\n").unwrap();
        assert!(!apply(&game, dir.path(), &k, &mellow).unwrap());
        assert_eq!(std::fs::read_to_string(&txt).unwrap(), "COLOR_SCHEME=1\n");
    }

    #[cfg(unix)]
    /// Voxy replaced Distant Horizons: the files of a mod that left the pack go with the next activation,
    /// in the game folder and in a split player's folder (through the record); only the named files, never through a
    /// link, never a folder, and a pattern that climbs out does nothing.
    #[test]
    fn files_of_a_mod_that_left_the_pack_are_removed_once() {
        let dir = tempfile::tempdir().unwrap();
        let inst = dir.path();
        let game = inst.join(".minecraft");
        let player = inst.join("players/u2");
        let data = |root: &Path, world: &str, dim: &str| {
            let d = root.join(format!("saves/{world}/dimensions/minecraft/{dim}/data"));
            std::fs::create_dir_all(&d).unwrap();
            d
        };
        let mut gone = Vec::new();
        let mut kept = Vec::new();
        for root in [&game, &player] {
            std::fs::create_dir_all(root.join("config")).unwrap();
            gone.push(root.join("config/DistantHorizons.toml"));
            kept.push(root.join("config/voxy-config.json"));
            for (w, d) in [
                ("Nowy świat", "overworld"),
                ("Nowy świat", "the_nether"),
                ("New World", "the_end"),
            ] {
                let dd = data(root, w, d);
                for f in [
                    "DistantHorizons.sqlite",
                    "DistantHorizons.sqlite-wal",
                    "DistantHorizons.sqlite-shm",
                ] {
                    gone.push(dd.join(f));
                }
                kept.push(dd.join("raids.dat"));
            }
            kept.push(root.join("saves/Nowy świat/level.dat"));
        }
        for f in gone.iter().chain(&kept) {
            std::fs::write(f, b"x").unwrap();
        }
        // A link named like the file and a folder named like it stay, and so does what the link points at.
        let outside = inst.join("outside.sqlite");
        std::fs::write(&outside, b"keep").unwrap();
        let linked = data(&game, "Linked", "overworld");
        std::os::unix::fs::symlink(&outside, linked.join("DistantHorizons.sqlite")).unwrap();
        std::fs::create_dir_all(data(&game, "Dir", "overworld").join("DistantHorizons.sqlite"))
            .unwrap();
        let mut a = act();
        a.remove = vec![
            "config/DistantHorizons.toml".into(),
            "saves/*/dimensions/*/*/data/DistantHorizons.sqlite*".into(),
            "../outside.sqlite".into(),
            "/etc/hostname".into(),
        ];
        assert_ne!(key("p", &a), key("p", &act()));
        assert!(apply(&game, inst, &key("p", &a), &a).unwrap());
        assert!(apply_to_player(inst, &player).unwrap());
        for f in &gone {
            assert!(!f.exists(), "{}", f.display());
        }
        for f in &kept {
            assert!(f.exists(), "{}", f.display());
        }
        assert!(std::fs::symlink_metadata(linked.join("DistantHorizons.sqlite")).is_ok());
        assert_eq!(std::fs::read(&outside).unwrap(), b"keep");
        assert!(
            data(&game, "Dir", "overworld")
                .join("DistantHorizons.sqlite")
                .is_dir()
        );
        // Once per key: a new file of that name later is the mod's own business (none: it left the pack).
        std::fs::write(game.join("config/DistantHorizons.toml"), b"x").unwrap();
        assert!(!apply(&game, inst, &key("p", &a), &a).unwrap());
        assert!(game.join("config/DistantHorizons.toml").exists());
    }

    /// S6.7 finding 3: a split player's own folder (`players/<uuid>`) gets the pack's shader and
    /// resource packs from the instance's record, once per key and with its own marker (a player's "shaders off"
    /// stays), again when the pack changes; the shader's own settings stay in the shared `shaderpacks/`.
    #[test]
    fn a_split_players_folder_gets_the_packs_choice_once_per_key() {
        let dir = tempfile::tempdir().unwrap();
        let inst = dir.path();
        let game = inst.join(".minecraft");
        let player = inst.join("players/u2");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::create_dir_all(&player).unwrap();
        let mut a = act();
        a.shader_options = vec![("SHADOW_QUALITY".into(), "0".into())];
        a.options = vec![("renderDistance".into(), "8".into())];
        assert!(apply(&game, inst, &key("A=1,", &a), &a).unwrap());
        assert!(apply_to_player(inst, &player).unwrap());
        let iris = std::fs::read_to_string(player.join(IRIS_CONFIG)).unwrap();
        assert_eq!(
            iris,
            "enableShaders=true\nshaderPack=ComplementaryReimagined_r5.5.zip\n"
        );
        let options = std::fs::read_to_string(player.join(OPTIONS)).unwrap();
        assert!(options.contains("renderDistance:8"), "{options}");
        assert!(
            options.contains("\"file/Low.zip\",\"file/FreshAnimations_v1.11.2.zip\"]"),
            "{options}"
        );
        assert!(
            !player.join("shaderpacks").exists(),
            "shared, never written"
        );
        // The player turns shaders off: the same key writes nothing.
        std::fs::write(player.join(IRIS_CONFIG), "enableShaders=false\n").unwrap();
        assert!(!apply_to_player(inst, &player).unwrap());
        // The pack moves on: written again, and the record follows even when the instance's marker is current.
        assert!(apply(&game, inst, &key("A=2,", &a), &a).unwrap());
        assert!(apply_to_player(inst, &player).unwrap());
        assert!(
            std::fs::read_to_string(player.join(IRIS_CONFIG))
                .unwrap()
                .contains("enableShaders=true")
        );
        std::fs::remove_file(inst.join(RECORD)).unwrap();
        assert!(!apply(&game, inst, &key("A=2,", &a), &a).unwrap());
        assert!(
            inst.join(RECORD).exists(),
            "a current marker still writes the record"
        );
    }

    /// The pack's mod settings reach a split player's own `config/` through the record (one writer, the integration
    /// of instance-prep and best-graphics): written with the player's first key, a player's later change
    /// kept while the key stays, written again with a new key; a record from before `settings` gives none, and the
    /// next Play's key (now with settings) brings them.
    #[test]
    fn a_split_player_gets_the_packs_mod_settings_through_the_record() {
        let dir = tempfile::tempdir().unwrap();
        let inst = dir.path();
        let game = inst.join(".minecraft");
        let player = inst.join("players/u2");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::create_dir_all(&player).unwrap();
        let sodium = "config/sodium-options.json";
        let flag = |dir: &Path| -> serde_json::Value {
            let text = std::fs::read_to_string(dir.join(sodium)).unwrap();
            serde_json::from_str::<serde_json::Value>(&text).unwrap()["performance"]
                ["use_no_error_g_l_context"]
                .clone()
        };
        // An install from before settings: its record has none, so the player gets none.
        let old = act();
        assert!(apply(&game, inst, &key("A=1,", &old), &old).unwrap());
        assert!(read_record(inst).unwrap().1.settings.is_empty());
        assert!(apply_to_player(inst, &player).unwrap());
        assert!(!player.join(sodium).exists());
        // The next Play: the pack's settings change the key; the record carries them to the player.
        let mut a = act();
        a.settings = vec![(
            sodium.into(),
            "performance.use_no_error_g_l_context".into(),
            "false".into(),
        )];
        assert!(apply(&game, inst, &key("A=1,", &a), &a).unwrap());
        assert_eq!(read_record(inst).unwrap().1.settings, a.settings);
        assert_eq!(flag(&game), false);
        assert!(apply_to_player(inst, &player).unwrap());
        assert_eq!(flag(&player), false);
        // The player turns it back on: the same key keeps it.
        std::fs::write(
            player.join(sodium),
            r#"{"performance":{"use_no_error_g_l_context":true}}"#,
        )
        .unwrap();
        assert!(!apply(&game, inst, &key("A=1,", &a), &a).unwrap());
        assert!(!apply_to_player(inst, &player).unwrap());
        assert_eq!(flag(&player), true);
        // The pack moves on: written again.
        assert!(apply(&game, inst, &key("A=2,", &a), &a).unwrap());
        assert!(apply_to_player(inst, &player).unwrap());
        assert_eq!(flag(&player), false);
    }

    /// An instance activated before the record existed (the TV PC): the player's folder takes what
    /// the instance's `.minecraft` has switched on.
    #[test]
    fn without_a_record_the_player_takes_the_instances_current_choice() {
        let dir = tempfile::tempdir().unwrap();
        let inst = dir.path();
        let game = inst.join(".minecraft");
        let player = inst.join("players/u2");
        std::fs::create_dir_all(game.join("config")).unwrap();
        std::fs::create_dir_all(&player).unwrap();
        std::fs::write(
            game.join(IRIS_CONFIG),
            "enableShaders=true\nshaderPack=Complementary\\ Unbound_r5.10.zip\n",
        )
        .unwrap();
        std::fs::write(
            game.join(OPTIONS),
            "resourcePacks:[\"vanilla\",\"playergency_pad_look\",\"file/A.zip\",\"file/B.zip\"]\n",
        )
        .unwrap();
        assert!(apply_to_player(inst, &player).unwrap());
        let iris = std::fs::read_to_string(player.join(IRIS_CONFIG)).unwrap();
        assert!(
            iris.contains("shaderPack=Complementary\\ Unbound_r5.10.zip"),
            "{iris}"
        );
        let options = std::fs::read_to_string(player.join(OPTIONS)).unwrap();
        assert!(
            options.contains("\"file/A.zip\",\"file/B.zip\"]"),
            "{options}"
        );
        assert!(!apply_to_player(inst, &player).unwrap());
        // Nothing switched on in the instance: nothing to give.
        let empty = tempfile::tempdir().unwrap();
        assert!(!apply_to_player(empty.path(), &player).unwrap());
    }

    /// The Prism files as the starting point: only the two Iris keys and the two list lines
    /// change; vanilla first, the built-in ones (our pad's, its old id written as the new one) where they were, ours lowest priority first, ours in
    /// never in the incompatible list (taken off it); then the marker, and a second call with the same key writes nothing.
    #[test]
    fn a_packs_choice_is_written_once_per_key_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join(".minecraft");
        std::fs::create_dir_all(game.join("config")).unwrap();
        std::fs::write(
            game.join(IRIS_CONFIG),
            "#This file stores configuration options for Iris\nallowUnknownShaders=false\nenableShaders=false\nmaxShadowRenderDistance=32\nshaderPack=Old.zip\n",
        )
        .unwrap();
        std::fs::write(
            game.join(OPTIONS),
            "version:5023\nfov:0.5\nresourcePacks:[\"vanilla\",\"playergency_pad\",\"file/Faithful.zip\"]\nincompatibleResourcePacks:[\"file/Low.zip\",\"file/Old.zip\"]\nlang:pl_pl\n",
        )
        .unwrap();
        let k = key("A=a1,", &act());
        assert!(apply(&game, dir.path(), &k, &act()).unwrap());
        assert_eq!(
            std::fs::read_to_string(game.join(IRIS_CONFIG)).unwrap(),
            "#This file stores configuration options for Iris\nallowUnknownShaders=false\nenableShaders=true\nmaxShadowRenderDistance=32\nshaderPack=ComplementaryReimagined_r5.5.zip\n"
        );
        assert_eq!(
            std::fs::read_to_string(game.join(OPTIONS)).unwrap(),
            "version:5023\nfov:0.5\nresourcePacks:[\"vanilla\",\"playergency_pad_look\",\"file/Low.zip\",\"file/FreshAnimations_v1.11.2.zip\"]\nincompatibleResourcePacks:[\"file/Old.zip\"]\nlang:pl_pl\n"
        );
        // The player turns shaders off in game: the same key never writes again.
        std::fs::write(game.join(IRIS_CONFIG), "enableShaders=false\n").unwrap();
        assert!(!apply(&game, dir.path(), &k, &act()).unwrap());
        assert_eq!(
            std::fs::read_to_string(game.join(IRIS_CONFIG)).unwrap(),
            "enableShaders=false\n"
        );
        // A new pin set: written again.
        let k2 = key("A=a2,", &act());
        assert_ne!(k, k2);
        assert!(apply(&game, dir.path(), &k2, &act()).unwrap());
        assert!(
            std::fs::read_to_string(game.join(IRIS_CONFIG))
                .unwrap()
                .contains("enableShaders=true")
        );
    }

    /// A game folder with no settings yet (a new pack's game, the rig): both files made with only our lines.
    /// The pad pack under its new id stays once where it is, and an old entry beside it adds no second one.
    #[test]
    fn the_pad_pack_keeps_its_place_under_its_new_id() {
        let text =
            "resourcePacks:[\"vanilla\",\"playergency_pad_look\",\"playergency_pad\",\"fabric\"]\n";
        assert_eq!(
            set_resource_packs(text, &["Fresh.zip".into()]),
            "resourcePacks:[\"vanilla\",\"playergency_pad_look\",\"fabric\",\"file/Fresh.zip\"]\nincompatibleResourcePacks:[]\n"
        );
    }

    #[test]
    fn missing_files_are_made() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("g");
        std::fs::create_dir_all(&game).unwrap();
        assert!(apply(&game, dir.path(), "k", &act()).unwrap());
        assert_eq!(
            std::fs::read_to_string(game.join(IRIS_CONFIG)).unwrap(),
            "enableShaders=true\nshaderPack=ComplementaryReimagined_r5.5.zip\n"
        );
        let options = std::fs::read_to_string(game.join(OPTIONS)).unwrap();
        assert!(options.starts_with(
            "resourcePacks:[\"vanilla\",\"file/Low.zip\",\"file/FreshAnimations_v1.11.2.zip\"]\n"
        ));
        // Only a shader: options.txt is not touched.
        let only = Activation {
            shader: Some("MakeUp.zip".into()),
            resource_packs: Vec::new(),
            ..Activation::default()
        };
        let g2 = dir.path().join("g2");
        std::fs::create_dir_all(&g2).unwrap();
        assert!(apply(&g2, &g2, "k", &only).unwrap());
        assert!(!g2.join(OPTIONS).exists());
    }

    /// Review 9: `java.util.Properties.load` reads ISO-8859-1 with `\uXXXX` escapes and ends a key at an
    /// unescaped `=`, `:` or space: a file name with Polish letters, an emoji (two UTF-16 units) and those
    /// characters is written escaped, and reads back as the same name.
    #[test]
    fn a_shader_file_name_is_escaped_as_java_properties_reads_it() {
        let name = "Zażółć łódź: a=b #1 !😀\\x.zip";
        let dir = tempfile::tempdir().unwrap();
        let only = Activation {
            shader: Some(name.into()),
            resource_packs: Vec::new(),
            ..Activation::default()
        };
        assert!(apply(dir.path(), dir.path(), "k", &only).unwrap());
        let text = std::fs::read_to_string(dir.path().join(IRIS_CONFIG)).unwrap();
        let line = text.lines().find(|l| l.starts_with("shaderPack=")).unwrap();
        assert_eq!(
            line,
            "shaderPack=Za\\u017c\\u00f3\\u0142\\u0107\\ \\u0142\\u00f3d\\u017a\\:\\ a\\=b\\ \\#1\\ \\!\\ud83d\\ude00\\\\x.zip"
        );
        assert!(text.is_ascii());
        assert_eq!(unescape(line.strip_prefix("shaderPack=").unwrap()), name);
    }

    /// Mods' settings: a JSON key set in place with the rest kept, a TOML line replaced in its own table (not the
    /// same name in another), a missing key added under its header, a missing table and a missing file made; the
    /// settings are part of the key (a new one writes again), and none leave a pack's old key as it was.
    #[test]
    fn mod_settings_are_set_in_json_and_toml_files() {
        let dir = tempfile::tempdir().unwrap();
        let (game, marker) = (dir.path().join("game"), dir.path().join("rec"));
        std::fs::create_dir_all(game.join("config")).unwrap();
        std::fs::create_dir_all(&marker).unwrap();
        std::fs::write(
            game.join("config/sodium-options.json"),
            r#"{"quality":{"x":1},"performance":{"use_no_error_g_l_context":true,"chunk_builder_threads":0}}"#,
        )
        .unwrap();
        let toml = "[common.logging.warning]\n\t\t\t# If enabled\n\t\t\tshowLowMemoryWarningOnStartup = true\n\
                    \t\t\tshowGarbageCollectorWarning = true\n[client.advanced.graphics.quality]\n\
                    \t\t\tshowLowMemoryWarningOnStartup = true\n";
        std::fs::write(game.join("config/example-mod.toml"), toml).unwrap();
        let mut a = act();
        a.settings = vec![
            (
                "config/sodium-options.json".into(),
                "performance.use_no_error_g_l_context".into(),
                "false".into(),
            ),
            (
                "config/example-mod.toml".into(),
                "common.logging.warning.showLowMemoryWarningOnStartup".into(),
                "false".into(),
            ),
            (
                "config/example-mod.toml".into(),
                "common.logging.warning.showNewKey".into(),
                "false".into(),
            ),
            (
                "config/example-mod.toml".into(),
                "common.multiThreading.numberOfThreads".into(),
                "3".into(),
            ),
            ("config/new.json".into(), "a.b".into(), "\"c\"".into()),
            ("../escape.json".into(), "a".into(), "1".into()),
        ];
        assert_ne!(key("p", &a), key("p", &act()));
        assert!(apply(&game, &marker, &key("p", &a), &a).unwrap());
        let v: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(game.join("config/sodium-options.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(v["performance"]["use_no_error_g_l_context"], false);
        assert_eq!(v["performance"]["chunk_builder_threads"], 0);
        assert_eq!(v["quality"]["x"], 1);
        let t = std::fs::read_to_string(game.join("config/example-mod.toml")).unwrap();
        assert_eq!(
            t,
            "[common.logging.warning]\n\t\t\tshowNewKey = false\n\t\t\t# If enabled\n\
             \t\t\tshowLowMemoryWarningOnStartup = false\n\t\t\tshowGarbageCollectorWarning = true\n\
             [client.advanced.graphics.quality]\n\t\t\tshowLowMemoryWarningOnStartup = true\n\n\
             [common.multiThreading]\nnumberOfThreads = 3\n"
        );
        let n: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(game.join("config/new.json")).unwrap())
                .unwrap();
        assert_eq!(n["a"]["b"], "c");
        assert!(!dir.path().join("escape.json").exists());
    }
}
