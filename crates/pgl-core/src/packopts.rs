//! The player's resource packs and shader pack in a game's own settings: which resource packs are on and in what order
//! (`options.txt`), and which one shader pack its shader loader uses (Iris, Oculus or OptiFine). Used by the Mody
//! screen's switches and order buttons and by a pack the player adds from Modrinth (switched on at once); never by a
//! modpack's install, which keeps its author's settings as the pack ships them.
//!
//! Every write is a read-modify-write of the game's own file that changes only the lines it is about: every other line
//! stays byte for byte (line endings, order, unknown keys, comments), a key the file has twice gets the value on every
//! line (the game reads the last), a missing file is made with only those lines. A file that cannot be read (other
//! than missing) or whose list does not parse is never written: the player's file is not replaced by a guess.
//!
//! The formats, read from Mojang's client jars (the options class's strings, and the resource pack screen's code for
//! the order):
//! - before 1.6 (and before snapshot 13w24a): texture packs, no resource packs at all ([`Era::TexturePacks`]);
//! - 1.6.x (13w24a to before 13w36a): one resource pack, its file name in `skin:` (`Default` for none)
//!   ([`Era::Single`]);
//! - 1.7 to 1.12.2 (13w36a to before 17w43a): `resourcePacks:["a.zip","b.zip"]`, a JSON list of file names, lowest
//!   priority first (the screen shows it reversed, `Lists.reverse`, and saves it back reversed,
//!   `Collections.reverse`); 1.8 added `incompatibleResourcePacks` ([`Era::List`]);
//! - 1.13 on (17w43a on): the same list with `vanilla` and the other built-in packs by id and each file as
//!   `file/<name>`; a compatible pack that `incompatibleResourcePacks` names is only taken off that list on the next
//!   start, not selected (`packact` module docs), so a pack switched on here is taken off it ([`Era::Prefixed`]).
//!
//! Shader loaders (their config files read from their jars, as `packact` did for Iris): Iris `config/iris.properties`
//! and Oculus (Iris for Forge) `config/oculus.properties`, both with `enableShaders` and `shaderPack` (a file in
//! `shaderpacks/`); OptiFine `optionsshaders.txt` with `shaderPack` (`OFF` for none; not checked against an OptiFine
//! jar, which comes from no official source here).

use crate::error::{Error, Result};
use crate::fsutil::write_atomic;
use std::path::{Path, PathBuf};

/// How a game version keeps its resource packs in `options.txt` (module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Era {
    /// Before 1.6: texture packs; nothing here is written.
    TexturePacks,
    /// 1.6.x: one resource pack in `skin:`.
    Single,
    /// 1.7 to 1.12.2: `resourcePacks` file names, lowest priority first.
    List,
    /// 1.13 on: `resourcePacks` with built-in ids and `file/<name>`.
    Prefixed,
}

/// The era of game version `minecraft` (a release, pre-release, release candidate or snapshot id). Alpha, Beta,
/// Classic and Infdev ids are texture packs; an id with no numbers it knows counts as the newest format.
pub fn era(minecraft: &str) -> Era {
    let id = minecraft.trim();
    if id.starts_with(['a', 'b', 'c', 'r']) || id.starts_with("inf-") {
        return Era::TexturePacks;
    }
    // Weekly snapshots: YYwWWx.
    if let Some((yy, rest)) = id.split_once('w')
        && let (Ok(yy), Some(ww)) = (
            yy.parse::<u32>(),
            rest.get(..2).and_then(|w| w.parse::<u32>().ok()),
        )
    {
        return match (yy, ww) {
            w if w < (13, 24) => Era::TexturePacks,
            w if w < (13, 36) => Era::Single,
            w if w < (17, 43) => Era::List,
            _ => Era::Prefixed,
        };
    }
    let core = id.split(['-', ' ', '_']).next().unwrap_or(id);
    let n: Vec<u32> = core.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    let v = |i: usize| n.get(i).copied().unwrap_or(0);
    match (v(0), v(1)) {
        (1, m) if m < 6 => Era::TexturePacks,
        (1, 6) => Era::Single,
        (1, m) if m < 13 => Era::List,
        _ => Era::Prefixed,
    }
}

/// The program that runs shader packs in a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShaderLoader {
    Iris,
    /// Iris for Forge (and old NeoForge): Iris's settings in its own file.
    Oculus,
    OptiFine,
}

impl ShaderLoader {
    /// Its settings file below the game folder.
    pub fn config(self) -> &'static str {
        match self {
            ShaderLoader::Iris => "config/iris.properties",
            ShaderLoader::Oculus => "config/oculus.properties",
            ShaderLoader::OptiFine => "optionsshaders.txt",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            ShaderLoader::Iris => "Iris",
            ShaderLoader::Oculus => "Oculus",
            ShaderLoader::OptiFine => "OptiFine",
        }
    }
}

/// Every shader settings file a pack's update must not write over once it is there (the player's choice lives
/// there), beside `options.txt` (`mrpack`).
pub const SHADER_CONFIGS: [&str; 3] = [
    "config/iris.properties",
    "config/oculus.properties",
    "optionsshaders.txt",
];

/// The game's options file in the game folder.
pub const OPTIONS: &str = "options.txt";

// ---- lines, byte for byte ----

/// One line with its ending (`\n`, `\r\n` or none on the last line).
fn lines(text: &[u8]) -> Vec<&[u8]> {
    text.split_inclusive(|b| *b == b'\n').collect()
}

/// A line without its ending.
fn content(line: &[u8]) -> &[u8] {
    let l = line.strip_suffix(b"\n").unwrap_or(line);
    l.strip_suffix(b"\r").unwrap_or(l)
}

/// The line ending the file uses (its first line's), `\n` for a file without one.
fn ending(text: &[u8]) -> &'static [u8] {
    match lines(text).first() {
        Some(l) if l.ends_with(b"\r\n") => b"\r\n",
        _ => b"\n",
    }
}

/// How a file's lines name their key.
#[derive(Clone, Copy)]
enum Style {
    /// `options.txt`: `key:value`, the key everything before the first `:`.
    Options,
    /// A Java properties file: `key=value` (or `key:value`, `key value`), spaces around, `#`/`!` comments.
    Properties,
}

fn key_of(line: &[u8], style: Style) -> Option<&[u8]> {
    let c = content(line);
    match style {
        Style::Options => c.iter().position(|b| *b == b':').map(|i| &c[..i]),
        Style::Properties => {
            let start = c.iter().position(|b| !b" \t\x0c".contains(b))?;
            let c = &c[start..];
            if c[0] == b'#' || c[0] == b'!' {
                return None;
            }
            let end = (c.iter())
                .position(|b| b"=: \t\x0c".contains(b))
                .unwrap_or(c.len());
            Some(&c[..end])
        }
    }
}

/// The value of a properties line (after the key and its separator).
fn properties_value(line: &[u8]) -> &[u8] {
    let c = content(line);
    let c = &c[c
        .iter()
        .position(|b| !b" \t\x0c".contains(b))
        .unwrap_or(c.len())..];
    let end = (c.iter())
        .position(|b| b"=: \t\x0c".contains(b))
        .unwrap_or(c.len());
    let mut rest = &c[end..];
    while let Some((b, r)) = rest.split_first()
        && b" \t\x0c".contains(b)
    {
        rest = r;
    }
    if let Some((b, r)) = rest.split_first()
        && (*b == b'=' || *b == b':')
    {
        rest = r;
    }
    while let Some((b, r)) = rest.split_first()
        && b" \t\x0c".contains(b)
    {
        rest = r;
    }
    rest
}

/// The last value of `key` (the one the game and Java's `Properties` keep).
fn get(text: &[u8], key: &str, style: Style) -> Option<String> {
    (lines(text).into_iter().rev())
        .find(|l| key_of(l, style) == Some(key.as_bytes()))
        .map(|l| match style {
            Style::Options => String::from_utf8_lossy(&content(l)[key.len() + 1..]).into_owned(),
            Style::Properties => {
                crate::packact::unescape(&String::from_utf8_lossy(properties_value(l)))
            }
        })
}

/// `text` with every line of each key in `pairs` set to its value (the line's ending kept); a key no line has is
/// appended in the file's line ending (after one for a last line that had none). Every other byte stays.
fn set(text: &[u8], pairs: &[(&str, &str)], style: Style) -> Vec<u8> {
    let sep = match style {
        Style::Options => ":",
        Style::Properties => "=",
    };
    let mut out = Vec::with_capacity(text.len() + 64);
    let mut seen = vec![false; pairs.len()];
    for line in lines(text) {
        let found =
            key_of(line, style).and_then(|k| pairs.iter().position(|(p, _)| p.as_bytes() == k));
        match found {
            Some(i) => {
                seen[i] = true;
                out.extend_from_slice(format!("{}{sep}{}", pairs[i].0, pairs[i].1).as_bytes());
                out.extend_from_slice(&line[content(line).len()..]);
            }
            None => out.extend_from_slice(line),
        }
    }
    let nl = ending(text);
    for (i, (k, v)) in pairs.iter().enumerate() {
        if seen[i] {
            continue;
        }
        if !out.is_empty() && !out.ends_with(b"\n") {
            out.extend_from_slice(nl);
        }
        out.extend_from_slice(format!("{k}{sep}{v}").as_bytes());
        out.extend_from_slice(nl);
    }
    out
}

// ---- resource packs ----

/// The list line of `options.txt` that does not parse: never written over.
fn unreadable(what: &str) -> Error {
    Error::BadData(format!(
        "options.txt: {what} is not a list the launcher can read; the file is left as it is"
    ))
}

fn list(text: &[u8], key: &str) -> Result<Option<Vec<String>>> {
    // A name in a legacy code page (an old game on Windows) would come back as U+FFFD and be written so, switching
    // that pack off in the game: such a list is left as it is, as one that does not parse.
    if (lines(text).into_iter().rev())
        .find(|l| key_of(l, Style::Options) == Some(key.as_bytes()))
        .is_some_and(|l| std::str::from_utf8(content(l)).is_err())
    {
        return Err(unreadable(key));
    }
    match get(text, key, Style::Options) {
        None => Ok(None),
        Some(v) => serde_json::from_str(v.trim())
            .map(Some)
            .map_err(|_| unreadable(key)),
    }
}

/// The resource pack files `options.txt` switches on, the highest priority first (the screen's top). Built-in packs
/// (`vanilla`, a mod's own) are not files and not listed.
pub fn resource_packs(text: &[u8], era: Era) -> Result<Vec<String>> {
    Ok(match era {
        Era::TexturePacks => Vec::new(),
        Era::Single => (get(text, "skin", Style::Options).into_iter())
            .filter(|s| !s.is_empty() && s != "Default")
            .collect(),
        Era::List => (list(text, "resourcePacks")?
            .unwrap_or_default()
            .into_iter()
            .rev())
        .collect(),
        Era::Prefixed => (list(text, "resourcePacks")?
            .unwrap_or_default()
            .into_iter()
            .rev())
        .filter_map(|p| p.strip_prefix("file/").map(str::to_string))
        .collect(),
    })
}

/// `options.txt` with exactly `files` switched on, the highest priority first: the files' entries are put in that
/// order into the places file entries hold now (a built-in pack keeps its place among them), a new one on top; a
/// file left out is taken off. `incompatibleResourcePacks` loses the files switched on (module docs). 1.6 keeps one
/// pack: the first. Before 1.6 there are no resource packs ([`Error::Unsupported`]).
pub fn with_resource_packs(text: &[u8], era: Era, files: &[String]) -> Result<Vec<u8>> {
    let entry = |f: &str| match era {
        Era::Prefixed => format!("file/{f}"),
        _ => f.to_string(),
    };
    let is_file = |e: &str| era != Era::Prefixed || e.starts_with("file/");
    match era {
        Era::TexturePacks => Err(Error::Unsupported(
            "this game version has texture packs, not resource packs".into(),
        )),
        Era::Single => {
            let skin = files.first().map_or("Default", String::as_str);
            Ok(set(text, &[("skin", skin)], Style::Options))
        }
        Era::List | Era::Prefixed => {
            let now = list(text, "resourcePacks")?;
            let incompatible = list(text, "incompatibleResourcePacks")?;
            let mut packs = now.unwrap_or_else(|| match era {
                Era::Prefixed => vec!["vanilla".to_string()],
                _ => Vec::new(),
            });
            // Lowest priority first, as the file keeps them.
            let mut wanted: Vec<String> = files.iter().rev().map(|f| entry(f)).collect();
            let mut out = Vec::with_capacity(packs.len() + wanted.len());
            let mut next = 0;
            for p in packs.drain(..) {
                if !is_file(&p) {
                    out.push(p);
                } else if wanted.contains(&p) && next < wanted.len() {
                    out.push(wanted[next].clone());
                    next += 1;
                }
            }
            out.extend(wanted.drain(next..));
            let mut pairs = vec![(
                "resourcePacks",
                serde_json::to_string(&out).unwrap_or_default(),
            )];
            if let Some(mut inc) = incompatible {
                let before = inc.len();
                inc.retain(|p| !out.contains(p) || !is_file(p));
                if inc.len() != before {
                    pairs.push((
                        "incompatibleResourcePacks",
                        serde_json::to_string(&inc).unwrap_or_default(),
                    ));
                }
            }
            let pairs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
            Ok(set(text, &pairs, Style::Options))
        }
    }
}

// ---- shaders ----

/// The shader pack `loader`'s settings `text` switch on (`None`: shaders off or none chosen).
pub fn shader(text: &[u8], loader: ShaderLoader) -> Option<String> {
    let pack = get(text, "shaderPack", Style::Properties).filter(|s| !s.is_empty());
    match loader {
        ShaderLoader::OptiFine => pack.filter(|p| p != "OFF" && p != "(internal)"),
        ShaderLoader::Iris | ShaderLoader::Oculus => {
            match get(text, "enableShaders", Style::Properties).as_deref() {
                Some(v) if v.trim() == "false" => None,
                _ => pack,
            }
        }
    }
}

/// `loader`'s settings with shader pack `pack` switched on, or shaders off (`None`; Iris and Oculus keep the pack's
/// name for the in-game switch, OptiFine's own word for none is `OFF`).
pub fn with_shader(text: &[u8], loader: ShaderLoader, pack: Option<&str>) -> Vec<u8> {
    match (loader, pack) {
        (ShaderLoader::OptiFine, p) => {
            let v = p.map_or_else(|| "OFF".to_string(), crate::packact::escape);
            set(text, &[("shaderPack", &v)], Style::Properties)
        }
        (_, Some(p)) => set(
            text,
            &[
                ("enableShaders", "true"),
                ("shaderPack", &crate::packact::escape(p)),
            ],
            Style::Properties,
        ),
        (_, None) => set(text, &[("enableShaders", "false")], Style::Properties),
    }
}

// ---- the game folder ----

/// A file's bytes: empty when it is missing, an error for any other failure (never treated as empty).
fn read(path: &Path) -> Result<Vec<u8>> {
    match std::fs::read(path) {
        Ok(b) => Ok(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(source) => Err(Error::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn write(path: &Path, old: &[u8], new: &[u8]) -> Result<()> {
    if old == new {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|source| Error::Io {
            path: dir.to_path_buf(),
            source,
        })?;
    }
    write_atomic(path, new, 0o644)
}

/// What a game folder has switched on: its resource pack files (highest first) and its shader pack.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Switched {
    pub resource_packs: Vec<String>,
    pub shader: Option<String>,
}

/// What `game_dir` switches on now (`loader`: the game's shader loader, none: no shader).
pub fn switched(game_dir: &Path, era: Era, loader: Option<ShaderLoader>) -> Result<Switched> {
    Ok(Switched {
        resource_packs: resource_packs(&read(&game_dir.join(OPTIONS))?, era)?,
        shader: match loader {
            Some(l) => shader(&read(&game_dir.join(l.config()))?, l),
            None => None,
        },
    })
}

/// Switches resource pack `file` on (on top of the others) or off.
pub fn set_resource_pack(game_dir: &Path, era: Era, file: &str, on: bool) -> Result<()> {
    let path = game_dir.join(OPTIONS);
    let old = read(&path)?;
    let mut files = resource_packs(&old, era)?;
    files.retain(|f| f != file);
    if on {
        files.insert(0, file.to_string());
    }
    write(&path, &old, &with_resource_packs(&old, era, &files)?)
}

/// Moves switched-on resource pack `file` one place up (higher priority) or down. `false`: it is not on, or at that
/// end already.
pub fn move_resource_pack(game_dir: &Path, era: Era, file: &str, up: bool) -> Result<bool> {
    let path = game_dir.join(OPTIONS);
    let old = read(&path)?;
    let mut files = resource_packs(&old, era)?;
    let Some(i) = files.iter().position(|f| f == file) else {
        return Ok(false);
    };
    let j = match up {
        true if i > 0 => i - 1,
        false if i + 1 < files.len() => i + 1,
        _ => return Ok(false),
    };
    files.swap(i, j);
    write(&path, &old, &with_resource_packs(&old, era, &files)?)?;
    Ok(true)
}

/// Switches shader pack `pack` on in `loader`'s settings (the one shader pack in use), or shaders off (`None`).
pub fn set_shader(game_dir: &Path, loader: ShaderLoader, pack: Option<&str>) -> Result<()> {
    let path = game_dir.join(loader.config());
    let old = read(&path)?;
    write(&path, &old, &with_shader(&old, loader, pack))
}

/// A pack file renamed by an update (`old` → `new`, the same project): a switched-on resource pack keeps its place
/// and a shader pack in use stays in use under its new name, so an update keeps the player's choice. `true` when it
/// wrote.
pub fn renamed(
    game_dir: &Path,
    era: Era,
    loaders: &[ShaderLoader],
    old: &str,
    new: &str,
) -> Result<bool> {
    let mut wrote = false;
    if era != Era::TexturePacks {
        let path = game_dir.join(OPTIONS);
        let text = read(&path)?;
        // A file the launcher cannot read is left alone: the rename is a courtesy, never a reason to fail.
        if let Ok(mut files) = resource_packs(&text, era)
            && let Some(i) = files.iter().position(|f| f == old)
        {
            files[i] = new.to_string();
            // The new name first takes the old one's entry where it stands, so the reorder keeps it there, also
            // where a built-in pack stands between it and the other files.
            let entry = |f: &str| match era {
                Era::Prefixed => format!("file/{f}"),
                _ => f.to_string(),
            };
            let in_place = match (era, list(&text, "resourcePacks")) {
                (Era::List | Era::Prefixed, Ok(Some(mut packs))) => {
                    for p in packs.iter_mut().filter(|p| **p == entry(old)) {
                        *p = entry(new);
                    }
                    let line = serde_json::to_string(&packs).unwrap_or_default();
                    set(&text, &[("resourcePacks", &line)], Style::Options)
                }
                _ => text.clone(),
            };
            write(&path, &text, &with_resource_packs(&in_place, era, &files)?)?;
            wrote = true;
        }
    }
    for l in loaders {
        let path = game_dir.join(l.config());
        let text = read(&path)?;
        if get(&text, "shaderPack", Style::Properties).as_deref() == Some(old) {
            let on = shader(&text, *l).is_some();
            let mut next = with_shader(&text, *l, Some(new));
            if !on {
                next = with_shader(&next, *l, None);
                if *l == ShaderLoader::OptiFine {
                    continue;
                }
            }
            write(&path, &text, &next)?;
            wrote = true;
        }
    }
    Ok(wrote)
}

/// The shader loader among the mod jars `jars` (enabled ones): Iris first, then Oculus, then OptiFine; `None` when
/// none of them is there. Told by the jar's own metadata (Fabric's `fabric.mod.json`, Forge's and NeoForge's
/// `mods.toml`), OptiFine by its `optifine/` classes.
pub fn shader_loader_in(jars: &[PathBuf]) -> Option<ShaderLoader> {
    let mut found: Vec<ShaderLoader> = Vec::new();
    for jar in jars {
        if let Some(l) = loader_of(jar) {
            found.push(l);
        }
    }
    [
        ShaderLoader::Iris,
        ShaderLoader::Oculus,
        ShaderLoader::OptiFine,
    ]
    .into_iter()
    .find(|l| found.contains(l))
}

/// [`shader_loader_in`] over the enabled jars of mods folder `mods` (none: no folder).
pub fn shader_loader_in_folder(mods: &Path) -> Option<ShaderLoader> {
    let jars: Vec<PathBuf> = (std::fs::read_dir(mods).ok()?.flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jar") && p.is_file())
        .collect();
    shader_loader_in(&jars)
}

fn loader_of(jar: &Path) -> Option<ShaderLoader> {
    if crate::pad::fabric_mod_id(jar).ok().flatten().as_deref() == Some("iris") {
        return Some(ShaderLoader::Iris);
    }
    let file = std::fs::File::open(jar).ok()?;
    let mut zip = zip::ZipArchive::new(file).ok()?;
    if zip.index_for_name("optifine/Config.class").is_some() {
        return Some(ShaderLoader::OptiFine);
    }
    for name in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
        let Ok(mut f) = zip.by_name(name) else {
            continue;
        };
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut std::io::Read::take(&mut f, 1 << 20), &mut text);
        let ids = crate::pad::neoforge_ids_in(&text);
        if ids.iter().any(|i| i == "oculus") {
            return Some(ShaderLoader::Oculus);
        }
        if ids.iter().any(|i| i == "iris") {
            return Some(ShaderLoader::Iris);
        }
    }
    None
}

#[cfg(test)]
mod tests;
