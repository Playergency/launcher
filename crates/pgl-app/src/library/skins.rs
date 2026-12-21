//! The real skins: the game's own default skins, read at run time from the instance's client jar
//! (`assets/minecraft/textures/entity/player/{wide,slim}/<name>.png`, checked in 26.3: Alex, Ari,
//! Efe, Kai, Makena, Noor, Steve, Sunny, Zuri), and PNG files of the player's. Nothing of the
//! jar is copied anywhere but the player's own choice.
//!
//! „Zastosuj” saves the choice in the launcher's data folder (`skin/skin.png` and `skin/skin.toml`);
//! with an account the shell then has the backend upload it (`Cmd::SkinUpload`). The profile's
//! active skin, as the backend last read it, is cached in `skin/profile.png` + `skin/profile.toml`
//! ([`save_profile`]) and listed first as „Twoja skórka”, worn: the server's word wins over the
//! local choice. The profile's owned capes are cached beside it (`capes.toml` + `capes/<id>.png`,
//! [`save_capes`]) for Skórka's cape list, Profil's figure and the preview. No network call is made here.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{
    CapeTexture, LangCell, Outcome, Skin, SkinFile, SkinModel, SkinService, SkinSource,
    SkinTexture, SkinsInfo, Text,
};
use crate::i18n::Lang;

/// Where the default skins are in the client jar.
pub const JAR_DIR: &str = "assets/minecraft/textures/entity/player/";
/// The largest skin PNG read (a 64×64 skin is a few KB).
const MAX_PNG: u64 = 1 << 20;
/// Files listed for „Wczytaj z pliku”, newest first.
const MAX_FILES: usize = 60;
/// The most entries of one folder looked at for skins.
const MAX_SCANNED: usize = 5000;

/// The installed client jar, if the game is installed (asked each time: an install may finish
/// while the launcher runs).
pub type JarPath = Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>;

pub struct GameSkins {
    jar: JarPath,
    /// `skin/` in the launcher's data folder.
    choice_dir: PathBuf,
    /// The folders „Wczytaj z pliku” lists.
    import_dirs: Vec<PathBuf>,
    lang: Arc<LangCell>,
}

impl GameSkins {
    pub fn new(
        jar: JarPath,
        data_dir: &Path,
        import_dirs: Vec<PathBuf>,
        lang: Arc<LangCell>,
    ) -> Self {
        Self {
            jar,
            choice_dir: data_dir.join("skin"),
            import_dirs,
            lang,
        }
    }

    fn say(&self, pl: String, en: String) -> String {
        match self.lang.get() {
            Lang::Pl => pl,
            Lang::En => en,
        }
    }

    /// The saved choice: its skin (from `skin.png`) and the id it came from.
    fn chosen(&self) -> Option<(String, Skin)> {
        let meta = std::fs::read_to_string(self.choice_dir.join("skin.toml")).ok()?;
        let meta: Choice = toml::from_str(&meta).ok()?;
        let mut bytes = Vec::new();
        std::fs::File::open(self.choice_dir.join("skin.png"))
            .ok()?
            .take(MAX_PNG + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > MAX_PNG {
            return None;
        }
        let texture = decode(&bytes).ok()?;
        let model = if meta.slim {
            SkinModel::Slim
        } else {
            SkinModel::Classic
        };
        Some((
            meta.id,
            Skin::new(
                CHOSEN.into(),
                Text::new(meta.name.clone(), meta.name),
                SkinSource::Chosen,
                model,
                texture,
                None,
            ),
        ))
    }
}

/// The id of the saved choice in the list.
pub const CHOSEN: &str = "chosen";
/// The id of the profile's skin („Twoja skórka”) in the list.
pub const PROFILE: &str = "profile";

/// What `skin/profile.toml` says about `skin/profile.png`: the profile's active skin.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProfileMeta {
    /// The account it belongs to.
    pub uuid: String,
    /// Where the picture came from (a changed URL is downloaded again).
    pub url: String,
    pub slim: bool,
    #[serde(default)]
    pub cape: Option<String>,
}

/// The folder of account `uuid`'s cached profile skin in `skin_dir` (`skin/`):
/// `skin/profiles/<uuid>/`. `None` for a uuid that could not be a folder name.
pub fn profile_dir(skin_dir: &Path, uuid: &str) -> Option<PathBuf> {
    pgl_core::accounts::valid_uuid(uuid).then(|| skin_dir.join("profiles").join(uuid))
}

/// Moves the cache of the launcher before several accounts (`skin/profile.*`, one account) to
/// that account's folder ([`profile_dir`] of the uuid its description names). Best effort: a
/// cache that cannot move is dropped (it is read again at the next sign-in).
pub fn migrate_profile(skin_dir: &Path) {
    let Some(meta) = profile_meta(skin_dir) else {
        clear_profile(skin_dir);
        return;
    };
    let Some(to) = profile_dir(skin_dir, &meta.uuid) else {
        clear_profile(skin_dir);
        return;
    };
    let moved = std::fs::create_dir_all(&to).is_ok()
        && ["profile.png", "profile.toml"].iter().all(|f| {
            let from = skin_dir.join(f);
            !from.exists() || std::fs::rename(&from, to.join(f)).is_ok()
        });
    if !moved {
        clear_profile(skin_dir);
    }
}

/// The face (8×8 ARGB, the hat layer over it) of the cached profile skin in `dir`.
pub fn profile_face(dir: &Path) -> Option<Vec<u32>> {
    Some(profile_skin(dir)?.face?.to_vec())
}

/// Remembers account's Xbox gamertag beside its cached skin (`dir` = `skin/profiles/<uuid>/`); best effort, a
/// display name only.
pub fn save_gamertag(dir: &Path, gamertag: &str) {
    let _ = std::fs::create_dir_all(dir);
    let _ = pgl_core::write_atomic(&dir.join("gamertag.txt"), gamertag.as_bytes(), 0o644);
}

/// Remembers which editions the sign-in saw (`dir` = `skin/profiles/<uuid>/`): words `java` and `bedrock`.
pub fn save_editions(dir: &Path, java: bool, bedrock: bool) {
    let mut words = Vec::new();
    if java {
        words.push("java");
    }
    if bedrock {
        words.push("bedrock");
    }
    let _ = std::fs::create_dir_all(dir);
    let _ = pgl_core::write_atomic(&dir.join("editions.txt"), words.join(" ").as_bytes(), 0o644);
}

/// The remembered editions in `dir` (Java, Bedrock); `None` when none were saved.
pub fn editions(dir: &Path) -> Option<(bool, bool)> {
    let text = std::fs::read_to_string(dir.join("editions.txt")).ok()?;
    let has = |w| text.split_whitespace().any(|x| x == w);
    Some((has("java"), has("bedrock")))
}

/// The remembered gamertag in `dir`, if it is still a plausible one line.
pub fn gamertag(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("gamertag.txt")).ok()?;
    let t = text.trim();
    (!t.is_empty() && t.chars().count() <= 32 && !t.chars().any(char::is_control))
        .then(|| t.to_string())
}

/// The cached profile skin's description in `dir` (`skin/profiles/<uuid>/`), if any.
pub fn profile_meta(dir: &Path) -> Option<ProfileMeta> {
    toml::from_str(&std::fs::read_to_string(dir.join("profile.toml")).ok()?).ok()
}

/// Caches the profile's skin in `dir`: the picture first (when given; else the one there is
/// kept), then its description. A failed write removes both, so the two never disagree.
pub fn save_profile(dir: &Path, meta: &ProfileMeta, png: Option<&[u8]>) -> Result<(), String> {
    let write = || -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        if let Some(png) = png {
            pgl_core::write_atomic(&dir.join("profile.png"), png, 0o644)
                .map_err(|e| e.to_string())?;
        }
        let text = toml::to_string(meta).map_err(|e| e.to_string())?;
        pgl_core::write_atomic(&dir.join("profile.toml"), text.as_bytes(), 0o644)
            .map_err(|e| e.to_string())
    };
    write().inspect_err(|_| clear_profile(dir))
}

/// Forgets the cached profile skin (a logout, or a profile with no active skin).
pub fn clear_profile(dir: &Path) {
    let _ = std::fs::remove_file(dir.join("profile.toml"));
    let _ = std::fs::remove_file(dir.join("profile.png"));
}

/// One owned cape as `capes.toml` describes it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CapeMeta {
    pub id: String,
    #[serde(default)]
    pub alias: String,
    /// Where its picture came from (a changed URL is downloaded again).
    pub url: String,
    #[serde(default)]
    pub active: bool,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct CapesFile {
    #[serde(default)]
    cape: Vec<CapeMeta>,
}

/// One owned cape as Skórka's list shows it: its picture when it is cached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedCape {
    pub id: String,
    /// Mojang's name for it (`Migrator`, …); may be empty.
    pub alias: String,
    pub active: bool,
    pub texture: Option<CapeTexture>,
}

/// The owned capes as last read, in `dir` (`skin/profiles/<uuid>/capes.toml`); `None` when they
/// were never read for this account.
pub fn capes_meta(dir: &Path) -> Option<Vec<CapeMeta>> {
    let text = std::fs::read_to_string(dir.join("capes.toml")).ok()?;
    let file: CapesFile = toml::from_str(&text).ok()?;
    Some(
        (file.cape.into_iter())
            .filter(|c| pgl_core::skin::valid_cape_id(&c.id))
            .take(pgl_core::skin::MAX_CAPES)
            .collect(),
    )
}

/// Where the picture of cape `id` is cached in `dir`; `None` for an id that could not be a file name.
pub fn cape_png(dir: &Path, id: &str) -> Option<PathBuf> {
    pgl_core::skin::valid_cape_id(id).then(|| dir.join("capes").join(format!("{id}.png")))
}

/// Caches the owned capes in `dir`: the new pictures (`pngs`, by id) first, then the list. A
/// picture of a cape no longer listed is removed.
pub fn save_capes(
    dir: &Path,
    capes: &[CapeMeta],
    pngs: &[(String, Vec<u8>)],
) -> Result<(), String> {
    std::fs::create_dir_all(dir.join("capes")).map_err(|e| e.to_string())?;
    for (id, png) in pngs {
        let path = cape_png(dir, id).ok_or_else(|| format!("bad cape id {id:?}"))?;
        pgl_core::write_atomic(&path, png, 0o644).map_err(|e| e.to_string())?;
    }
    let file = CapesFile {
        cape: capes.to_vec(),
    };
    let text = toml::to_string(&file).map_err(|e| e.to_string())?;
    pgl_core::write_atomic(&dir.join("capes.toml"), text.as_bytes(), 0o644)
        .map_err(|e| e.to_string())?;
    if let Ok(entries) = std::fs::read_dir(dir.join("capes")) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let listed =
                (name.strip_suffix(".png")).is_some_and(|id| capes.iter().any(|c| c.id == id));
            if !listed {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Ok(())
}

/// The owned capes cached in `dir`, each with its picture when that is there and decodes.
pub fn owned_capes(dir: &Path) -> Option<Vec<OwnedCape>> {
    let read = |id: &str| -> Option<CapeTexture> {
        let mut bytes = Vec::new();
        std::fs::File::open(cape_png(dir, id)?)
            .ok()?
            .take(MAX_PNG + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > MAX_PNG {
            return None;
        }
        decode_cape(&bytes).ok()
    };
    Some(
        (capes_meta(dir)?.into_iter())
            .map(|c| OwnedCape {
                texture: read(&c.id),
                id: c.id,
                alias: c.alias,
                active: c.active,
            })
            .collect(),
    )
}

/// A cape PNG: exactly 64×32 (never unfolded as an old skin is).
pub fn decode_cape(bytes: &[u8]) -> Result<CapeTexture, String> {
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(CapeTexture::WIDTH as u32);
    limits.max_image_height = Some(CapeTexture::HEIGHT as u32);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| e.to_string())?.to_rgba8();
    let (w, h) = img.dimensions();
    if (w as usize, h as usize) != (CapeTexture::WIDTH, CapeTexture::HEIGHT) {
        return Err(format!("{w}×{h}"));
    }
    let mut tex = CapeTexture::blank();
    for (x, y, p) in img.enumerate_pixels() {
        let [r, g, b, a] = p.0;
        tex.0[y as usize * CapeTexture::WIDTH + x as usize] = u32::from_be_bytes([a, r, g, b]);
    }
    Ok(tex)
}

/// A cape texture as a 64×32 PNG (the demo's and the tests' capes).
pub fn encode_cape(tex: &CapeTexture) -> Result<Vec<u8>, String> {
    let mut rgba = Vec::with_capacity(tex.0.len() * 4);
    for p in &tex.0 {
        let [a, r, g, b] = p.to_be_bytes();
        rgba.extend_from_slice(&[r, g, b, a]);
    }
    let img =
        image::RgbaImage::from_raw(CapeTexture::WIDTH as u32, CapeTexture::HEIGHT as u32, rgba)
            .ok_or("bad size")?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// A made-up cape for demos and tests, nothing of Mojang's: a `base` field with a `mark` stripe
/// across the outer side and a border in `mark`.
pub fn demo_cape(base: u32, mark: u32) -> CapeTexture {
    let mut tex = CapeTexture::blank();
    tex.fill(0, 0, 22, 17, 0xff00_0000 | base);
    let (x, y, w, h) = CapeTexture::OUTER;
    tex.fill(x, y, w, 1, 0xff00_0000 | mark);
    tex.fill(x, y + h - 1, w, 1, 0xff00_0000 | mark);
    tex.fill(x, y, 1, h, 0xff00_0000 | mark);
    tex.fill(x + w - 1, y, 1, h, 0xff00_0000 | mark);
    tex.fill(x + 2, y + 6, w - 4, 3, 0xff00_0000 | mark);
    tex
}

/// The cached profile skin as the list's „Twoja skórka”.
fn profile_skin(dir: &Path) -> Option<Skin> {
    let meta = profile_meta(dir)?;
    let mut bytes = Vec::new();
    std::fs::File::open(dir.join("profile.png"))
        .ok()?
        .take(MAX_PNG + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_PNG {
        return None;
    }
    Some(Skin::new(
        PROFILE.into(),
        Text::new("Twoja skórka", "Your skin"),
        SkinSource::Profile,
        if meta.slim {
            SkinModel::Slim
        } else {
            SkinModel::Classic
        },
        decode(&bytes).ok()?,
        None,
    ))
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Choice {
    /// What it was chosen from: `game:<name>` or `file:<path>`.
    id: String,
    name: String,
    slim: bool,
}

/// The game's default skins in `jar`: one per name, its own model first (Alex slim, the others
/// classic) with the other model's texture beside it.
pub fn default_skins(jar: &Path) -> Result<Vec<Skin>, String> {
    let f = std::fs::File::open(jar).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    let mut found: Vec<(String, bool)> = (z.file_names())
        .filter_map(|n| {
            let n = n.ok()?;
            let rest = n.strip_prefix(JAR_DIR)?;
            let (kind, file) = rest.split_once('/')?;
            let name = file.strip_suffix(".png")?;
            (!name.is_empty() && !name.contains('/') && (kind == "wide" || kind == "slim"))
                .then(|| (name.to_string(), kind == "slim"))
        })
        .collect();
    found.sort();
    let mut read = |name: &str, slim: bool| -> Option<SkinTexture> {
        let path = format!("{JAR_DIR}{}/{name}.png", if slim { "slim" } else { "wide" });
        let e = z.by_name(&path).ok()?;
        // The size the jar states is not trusted: at most one byte more than allowed is read.
        let mut b = Vec::new();
        e.take(MAX_PNG + 1).read_to_end(&mut b).ok()?;
        if b.len() as u64 > MAX_PNG {
            return None;
        }
        decode(&b).ok()
    };
    let mut names: Vec<String> = found.iter().map(|(n, _)| n.clone()).collect();
    names.dedup();
    let mut out = Vec::new();
    for name in names {
        let (wide, slim) = (read(&name, false), read(&name, true));
        let own_slim = name == "alex";
        let (model, texture, alt) = match (wide, slim) {
            (Some(w), Some(s)) if own_slim => (SkinModel::Slim, s, Some(w)),
            (Some(w), Some(s)) => (SkinModel::Classic, w, Some(s)),
            (Some(w), None) => (SkinModel::Classic, w, None),
            (None, Some(s)) => (SkinModel::Slim, s, None),
            (None, None) => continue,
        };
        let shown = title(&name);
        out.push(Skin::new(
            format!("game:{name}"),
            Text::new(shown.clone(), shown),
            SkinSource::Game,
            model,
            texture,
            alt,
        ));
    }
    // In the game's order (Steve and Alex first); anything else after them.
    out.sort_by_key(|s| {
        let name = s.id.strip_prefix("game:").unwrap_or_default();
        DEFAULT_SKINS
            .iter()
            .position(|d| *d == name)
            .unwrap_or(DEFAULT_SKINS.len())
    });
    Ok(out)
}

/// The game's default skins (since 1.19.3), in the order its skin screen lists them. Their
/// pictures are only ever read from the player's installed client jar, never shipped by us.
pub const DEFAULT_SKINS: [&str; 9] = [
    "steve", "alex", "ari", "efe", "kai", "makena", "noor", "sunny", "zuri",
];

/// Lists every one of [`DEFAULT_SKINS`] as [`SkinSource::Missing`] while no game is installed,
/// by name without a head, in its place in the order.
fn add_missing_defaults(skins: &mut Vec<Skin>) {
    for (at, name) in DEFAULT_SKINS.iter().enumerate() {
        let id = format!("game:{name}");
        if skins.iter().any(|s| s.id == id) {
            continue;
        }
        let shown = title(name);
        let mut skin = Skin::new(
            id,
            Text::new(shown.clone(), shown),
            SkinSource::Missing,
            if *name == "alex" {
                SkinModel::Slim
            } else {
                SkinModel::Classic
            },
            SkinTexture::blank(),
            None,
        );
        skin.face = None;
        skins.insert(at.min(skins.len()), skin);
    }
}

fn title(name: &str) -> String {
    let mut c = name.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// A skin PNG: 64×64, or the old 64×32 (unfolded to 64×64 as the game does).
pub fn decode(bytes: &[u8]) -> Result<SkinTexture, String> {
    // The header says the size: anything but a skin's is refused before it is decoded.
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(64);
    limits.max_image_height = Some(64);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| e.to_string())?.to_rgba8();
    let (w, h) = img.dimensions();
    if w != 64 || (h != 64 && h != 32) {
        return Err(format!("{w}×{h}"));
    }
    let mut tex = SkinTexture::blank();
    for (x, y, p) in img.enumerate_pixels() {
        let [r, g, b, a] = p.0;
        tex.0[y as usize * SkinTexture::SIZE + x as usize] = u32::from_be_bytes([a, r, g, b]);
    }
    if h == 32 {
        unfold_legacy(&mut tex);
    }
    Ok(tex)
}

/// The game's own conversion of a 64×32 skin: the left arm and leg are the right ones mirrored.
fn unfold_legacy(tex: &mut SkinTexture) {
    let copy =
        |t: &mut SkinTexture, x: usize, y: usize, dx: isize, dy: isize, w: usize, h: usize| {
            for j in 0..h {
                for i in 0..w {
                    let p = t.at(x + i, y + j);
                    let tx = (x as isize + dx) as usize + (w - 1 - i);
                    let ty = (y as isize + dy) as usize + j;
                    t.0[ty * SkinTexture::SIZE + tx] = p;
                }
            }
        };
    for (x, y, dx, dy, w, h) in [
        (4, 16, 16, 32, 4, 4),
        (8, 16, 16, 32, 4, 4),
        (0, 20, 24, 32, 4, 12),
        (4, 20, 16, 32, 4, 12),
        (8, 20, 8, 32, 4, 12),
        (12, 20, 16, 32, 4, 12),
        (44, 16, -8, 32, 4, 4),
        (48, 16, -8, 32, 4, 4),
        (40, 20, 0, 32, 4, 12),
        (44, 20, -8, 32, 4, 12),
        (48, 20, -16, 32, 4, 12),
        (52, 20, -8, 32, 4, 12),
    ] {
        copy(tex, x, y, dx, dy, w, h);
    }
}

/// Whether a skin is drawn for slim arms: the pixel column a classic arm has and a slim one
/// leaves out (x 54–55 of the right arm's front) is transparent.
pub fn looks_slim(tex: &SkinTexture) -> bool {
    (20..32).all(|y| tex.at(54, y) >> 24 == 0 && tex.at(55, y) >> 24 == 0)
}

/// A skin texture as a 64×64 PNG (what an upload sends).
pub fn encode(tex: &SkinTexture) -> Result<Vec<u8>, String> {
    let mut rgba = Vec::with_capacity(64 * 64 * 4);
    for p in &tex.0 {
        let [a, r, g, b] = p.to_be_bytes();
        rgba.extend_from_slice(&[r, g, b, a]);
    }
    let img = image::RgbaImage::from_raw(64, 64, rgba).ok_or("bad size")?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// A PNG's size from its header, without decoding it.
/// The face of the skin file at `path`; `None` when it is too big or does not decode.
fn file_face(path: &Path) -> Option<Arc<[u32]>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_PNG + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_PNG {
        return None;
    }
    Some(decode(&bytes).ok()?.face().into())
}

fn png_size(path: &Path) -> Option<(u32, u32)> {
    let mut head = [0u8; 24];
    std::fs::File::open(path).ok()?.read_exact(&mut head).ok()?;
    if &head[..8] != b"\x89PNG\r\n\x1a\n" || &head[12..16] != b"IHDR" {
        return None;
    }
    let n = |at: usize| u32::from_be_bytes(head[at..at + 4].try_into().unwrap_or_default());
    Some((n(16), n(20)))
}

/// The folders a player keeps downloads and pictures in (XDG user dirs, else the usual names),
/// then the launcher's own `skins/`.
pub fn import_dirs(home: Option<&Path>, data_dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if let Some(home) = home {
        let dirs = std::fs::read_to_string(home.join(".config/user-dirs.dirs")).unwrap_or_default();
        for key in ["XDG_DOWNLOAD_DIR", "XDG_PICTURES_DIR", "XDG_DESKTOP_DIR"] {
            let v = dirs
                .lines()
                .find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('='));
            if let Some(v) = v {
                let v = v.trim().trim_matches('"');
                let p = match v.strip_prefix("$HOME") {
                    Some(rest) => home.join(rest.trim_start_matches('/')),
                    None => PathBuf::from(v),
                };
                if p != home {
                    out.push(p);
                }
            }
        }
        for name in [
            "Pobrane",
            "Downloads",
            "Obrazy",
            "Pictures",
            "Pulpit",
            "Desktop",
        ] {
            out.push(home.join(name));
        }
    }
    out.push(data_dir.join("skins"));
    let mut seen = Vec::new();
    out.retain(|p| {
        let new = !seen.contains(p);
        seen.push(p.clone());
        new
    });
    out
}

impl SkinService for GameSkins {
    fn skins(&self) -> Result<SkinsInfo, String> {
        let jar = (self.jar)();
        let mut skins = match &jar {
            Some(jar) => default_skins(jar).map_err(|e| {
                self.say(
                    format!("Nie da się odczytać skórek z plików gry: {e}"),
                    format!("The skins cannot be read from the game files: {e}"),
                )
            })?,
            None => Vec::new(),
        };
        // Before the install the nine wait by name; an installed version shows what its files
        // have (before 1.19.3 only Steve and Alex: the other seven are not offered at all).
        if jar.is_none() {
            add_missing_defaults(&mut skins);
        }
        let mut current = None;
        if let Some((from, skin)) = self.chosen() {
            match skins.iter().position(|s| s.id == from) {
                // A default skin: it is that entry, worn with the model saved.
                Some(_) => current = Some(from),
                None => {
                    current = Some(CHOSEN.to_string());
                    skins.insert(0, skin);
                }
            }
        }
        let mut chosen_model = self.chosen().map(|(_, s)| s.model);
        // The profile's skin is what the game shows: it is the one worn.
        // The primary account's cached profile skin (`skin/profiles/<uuid>/`).
        let primary = (self.choice_dir.parent())
            .and_then(|data| pgl_core::Accounts::at(data).primary_uuid())
            .and_then(|uuid| profile_dir(&self.choice_dir, &uuid));
        if let Some(profile) = primary.as_deref().and_then(profile_skin) {
            current = Some(PROFILE.to_string());
            chosen_model = Some(profile.model);
            skins.insert(0, profile);
        }
        Ok(SkinsInfo {
            skins,
            current,
            game_installed: jar.is_some(),
            chosen_model,
        })
    }

    fn files(&self) -> Result<Vec<SkinFile>, String> {
        let mut out: Vec<(std::time::SystemTime, SkinFile)> = Vec::new();
        for dir in &self.import_dirs {
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };
            // A Downloads folder can hold thousands of files: only so many are looked at.
            for e in entries.flatten().take(MAX_SCANNED) {
                let path = e.path();
                let is_png = (path.extension().and_then(|x| x.to_str()))
                    .is_some_and(|x| x.eq_ignore_ascii_case("png"));
                if !is_png {
                    continue;
                }
                // Followed: a skin linked into the folder is listed too.
                let Ok(m) = std::fs::metadata(&path) else {
                    continue;
                };
                if !m.is_file() || m.len() > MAX_PNG {
                    continue;
                }
                // Only files the game would take as a skin.
                if !matches!(png_size(&path), Some((64, 64 | 32))) {
                    continue;
                }
                out.push((
                    m.modified().unwrap_or(std::time::UNIX_EPOCH),
                    SkinFile {
                        name: e.file_name().to_string_lossy().into_owned(),
                        folder: dir.display().to_string(),
                        path,
                        face: None,
                    },
                ));
            }
        }
        out.sort_by_key(|f| std::cmp::Reverse(f.0));
        out.truncate(MAX_FILES);
        // Only the files listed are read for their face (each at most `MAX_PNG`, checked above).
        Ok(out
            .into_iter()
            .map(|(_, f)| SkinFile {
                face: file_face(&f.path),
                ..f
            })
            .collect())
    }

    fn load_file(&self, path: &Path) -> Result<Skin, String> {
        let bad = |why: String| {
            self.say(
                format!("To nie jest plik skórki (PNG 64×64 lub 64×32): {why}"),
                format!("This is not a skin file (a 64×64 or 64×32 PNG): {why}"),
            )
        };
        let m = std::fs::metadata(path).map_err(|e| bad(e.to_string()))?;
        if m.len() > MAX_PNG {
            return Err(bad("> 1 MB".into()));
        }
        let bytes = std::fs::read(path).map_err(|e| bad(e.to_string()))?;
        let texture = decode(&bytes).map_err(bad)?;
        let name = (path.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let model = if looks_slim(&texture) {
            SkinModel::Slim
        } else {
            SkinModel::Classic
        };
        Ok(Skin::new(
            format!("file:{}", path.display()),
            Text::new(name.clone(), name),
            SkinSource::File,
            model,
            texture,
            None,
        ))
    }

    fn apply(&self, skin: &Skin, model: SkinModel) -> Outcome {
        let texture = skin.texture_for(model);
        let fail = |e: String| {
            Outcome::Failed(self.say(
                format!("Nie da się zapisać skórki: {e}"),
                format!("The skin cannot be saved: {e}"),
            ))
        };
        let png = match encode(texture) {
            Ok(p) => p,
            Err(e) => return fail(e),
        };
        // The saved choice keeps where it came from, so a default skin stays that entry.
        let id = match skin.source {
            // The profile's own skin applied again (another model): kept as a file's choice.
            SkinSource::Profile => CHOSEN.to_string(),
            SkinSource::Chosen => match self.chosen() {
                Some((id, _)) => id,
                None => skin.id.clone(),
            },
            _ => skin.id.clone(),
        };
        let meta = Choice {
            id,
            name: skin.name.pl.clone(),
            slim: model == SkinModel::Slim,
        };
        let meta = match toml::to_string(&meta) {
            Ok(m) => m,
            Err(e) => return fail(e.to_string()),
        };
        if let Err(e) = std::fs::create_dir_all(&self.choice_dir) {
            return fail(e.to_string());
        }
        // The picture, then the name that points at it; a failed second write puts the old
        // picture back, so the two never disagree.
        let png_path = self.choice_dir.join("skin.png");
        let old = std::fs::read(&png_path).ok();
        if let Err(e) = pgl_core::write_atomic(&png_path, &png, 0o644) {
            return fail(e.to_string());
        }
        match pgl_core::write_atomic(&self.choice_dir.join("skin.toml"), meta.as_bytes(), 0o644) {
            Ok(()) => Outcome::Done,
            Err(e) => {
                match old {
                    Some(old) => {
                        let _ = pgl_core::write_atomic(&png_path, &old, 0o644);
                    }
                    None => {
                        let _ = std::fs::remove_file(&png_path);
                    }
                }
                fail(e.to_string())
            }
        }
    }
}

/// A client jar with skin PNGs of the given names (both models), for tests and the showcase:
/// plain colours, nothing of the game's.
pub fn fixture_jar(path: &Path, names: &[&str]) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut z = zip::ZipWriter::new(std::fs::File::create(path)?);
    let opts = zip::write::SimpleFileOptions::default();
    for (i, name) in names.iter().enumerate() {
        for (kind, slim) in [("wide", false), ("slim", true)] {
            let mut tex = SkinTexture::blank();
            let c = 0xff00_0000 | (0x30 + 0x20 * i as u32) << 16 | 0x6080;
            tex.fill(0, 0, 64, 64, c);
            if slim {
                tex.fill(54, 20, 2, 12, 0);
            }
            z.start_file(format!("{JAR_DIR}{kind}/{name}.png"), opts)?;
            z.write_all(&encode(&tex).map_err(std::io::Error::other)?)?;
        }
    }
    z.start_file("net/minecraft/Main.class", opts)?;
    z.write_all(b"not a class")?;
    z.finish()?;
    Ok(())
}

/// A client jar for a demo: the game's default skin names, each with a made-up picture (a flat
/// body and a face of its own, some with a hat), nothing of the game's – so a demo's Skórka and
/// Home's button have heads to draw.
pub fn demo_jar(path: &Path) -> std::io::Result<()> {
    use std::io::Write as _;
    const HAIR: [u32; 9] = [
        0x3b_2a1d, 0xd9_8a2c, 0x1d_1d24, 0x7a_3b1c, 0xc9_c9c9, 0xe0_c060, 0x5a_2e14, 0x2a_1a40,
        0xa0_4a20,
    ];
    const BODY: [u32; 9] = [
        0x2f_8f9f, 0x4f_9f4f, 0xb0_4040, 0x6a_4fa0, 0x30_5080, 0xd0_8030, 0x40_7a60, 0x90_3060,
        0x60_6a78,
    ];
    let mut z = zip::ZipWriter::new(std::fs::File::create(path)?);
    let opts = zip::write::SimpleFileOptions::default();
    for (i, name) in DEFAULT_SKINS.iter().enumerate() {
        for (kind, slim) in [("wide", false), ("slim", true)] {
            let mut tex = SkinTexture::blank();
            tex.fill(0, 16, 64, 48, 0xff00_0000 | BODY[i]);
            for (j, argb) in crate::backend::demo::demo_face(HAIR[i])
                .into_iter()
                .enumerate()
            {
                tex.fill(8 + j % 8, 8 + j / 8, 1, 1, argb);
            }
            // Every other one wears a cap on the hat layer: its top row and a peak.
            if i % 2 == 1 {
                tex.fill(40, 8, 8, 2, 0xff00_0000 | BODY[i]);
                tex.fill(40, 10, 2, 1, 0xff00_0000 | BODY[i]);
            }
            if slim {
                tex.fill(54, 20, 2, 12, 0);
            }
            z.start_file(format!("{JAR_DIR}{kind}/{name}.png"), opts)?;
            z.write_all(&encode(&tex).map_err(std::io::Error::other)?)?;
        }
    }
    z.start_file("net/minecraft/Main.class", opts)?;
    z.write_all(b"not a class")?;
    z.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(dir: &Path, jar: Option<PathBuf>) -> GameSkins {
        let import = vec![dir.join("Pobrane")];
        GameSkins::new(
            Arc::new(move || jar.clone()),
            dir,
            import,
            Arc::new(LangCell::new(Lang::Pl)),
        )
    }

    #[test]
    fn default_skins_come_from_the_jar_with_their_names_and_both_models() {
        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("26.3.jar");
        fixture_jar(&jar, &["zuri", "alex", "steve", "noor"]).unwrap();
        let info = service(dir.path(), Some(jar)).skins().unwrap();
        assert!(info.game_installed);
        // What the jar has, in the game's order; a version without the other defaults (before
        // 1.19.3) does not offer them at all.
        let names: Vec<_> = info.skins.iter().map(|s| s.name.pl.as_str()).collect();
        assert_eq!(names, ["Steve", "Alex", "Noor", "Zuri"]);
        assert_eq!(info.skins[0].model, SkinModel::Classic);
        assert_eq!(info.skins[1].model, SkinModel::Slim);
        for s in &info.skins {
            assert!(s.alt.is_some() && s.source == SkinSource::Game, "{}", s.id);
            assert_eq!(s.face.as_deref(), Some(s.texture.face().as_slice()));
        }
        let old = dir.path().join("1.8.jar");
        fixture_jar(&old, &["steve", "alex"]).unwrap();
        let old = service(dir.path(), Some(old)).skins().unwrap();
        let ids: Vec<_> = old.skins.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            ids,
            ["game:steve", "game:alex"],
            "only Steve and Alex, nothing name-only"
        );
        // The other model's texture is the jar's other folder's.
        let steve = &info.skins[0];
        assert!(!looks_slim(steve.texture_for(SkinModel::Classic)));
        assert!(looks_slim(steve.texture_for(SkinModel::Slim)));
        assert_eq!(info.current, None);
        // Not installed: it says so, and the nine are listed by name, without heads.
        let none = service(dir.path(), None).skins().unwrap();
        assert!(!none.game_installed);
        assert_eq!(none.skins.len(), DEFAULT_SKINS.len());
        assert!(
            none.skins
                .iter()
                .all(|s| s.source == SkinSource::Missing && s.face.is_none())
        );
    }

    #[test]
    fn files_are_listed_only_when_they_are_skins_and_load_both_sizes() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join("Pobrane");
        std::fs::create_dir_all(&downloads).unwrap();
        let png = |w: u32, h: u32| {
            let img = image::RgbaImage::from_pixel(w, h, image::Rgba([200, 100, 50, 255]));
            let mut out = std::io::Cursor::new(Vec::new());
            img.write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        std::fs::write(downloads.join("moja.png"), png(64, 64)).unwrap();
        std::fs::write(downloads.join("stara.PNG"), png(64, 32)).unwrap();
        std::fs::write(downloads.join("zdjecie.png"), png(640, 480)).unwrap();
        std::fs::write(downloads.join("tekst.png"), "nie png").unwrap();
        std::fs::write(downloads.join("plik.txt"), "x").unwrap();
        let s = service(dir.path(), None);
        let mut names: Vec<_> = s.files().unwrap().into_iter().map(|f| f.name).collect();
        names.sort();
        assert_eq!(names, ["moja.png", "stara.PNG"]);
        let old = s.load_file(&downloads.join("stara.PNG")).unwrap();
        // The 64×32 skin unfolded: the left leg (20,52) is the right leg's (4,20) colour.
        assert_eq!(old.texture.at(20, 52), old.texture.at(4, 20));
        assert_ne!(old.texture.at(20, 52) >> 24, 0);
        assert!(s.load_file(&downloads.join("zdjecie.png")).is_err());
        assert!(s.load_file(&downloads.join("tekst.png")).is_err());
    }

    #[test]
    fn apply_saves_the_choice_and_the_list_shows_it_worn() {
        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("26.3.jar");
        fixture_jar(&jar, &["alex", "steve"]).unwrap();
        let s = service(dir.path(), Some(jar));
        let info = s.skins().unwrap();
        // A default skin with the other model: that entry is worn, with the model saved.
        assert_eq!(s.apply(&info.skins[0], SkinModel::Slim), Outcome::Done);
        let info = s.skins().unwrap();
        assert_eq!(info.current.as_deref(), Some("game:steve"));
        assert_eq!(info.chosen_model, Some(SkinModel::Slim));
        assert_eq!(info.skins.len(), 2);
        // A file: it is listed first as the chosen one.
        let file = dir.path().join("Pobrane");
        std::fs::create_dir_all(&file).unwrap();
        let mut tex = SkinTexture::blank();
        tex.fill(0, 0, 64, 64, 0xff112233);
        std::fs::write(file.join("rycerz.png"), encode(&tex).unwrap()).unwrap();
        let loaded = s.load_file(&file.join("rycerz.png")).unwrap();
        assert_eq!(s.apply(&loaded, SkinModel::Classic), Outcome::Done);
        let info = s.skins().unwrap();
        assert_eq!(info.current.as_deref(), Some(CHOSEN));
        assert_eq!(info.skins[0].name.pl, "rycerz");
        assert_eq!(info.skins[0].texture.at(10, 10), 0xff112233);
        // Applying the chosen entry again keeps where it came from.
        assert_eq!(s.apply(&info.skins[0], SkinModel::Classic), Outcome::Done);
        assert_eq!(s.skins().unwrap().skins.len(), 3);
    }

    #[test]
    fn the_profiles_skin_is_listed_first_and_worn_over_the_local_choice() {
        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("26.3.jar");
        fixture_jar(&jar, &["alex", "steve"]).unwrap();
        let s = service(dir.path(), Some(jar));
        let info = s.skins().unwrap();
        assert_eq!(s.apply(&info.skins[0], SkinModel::Classic), Outcome::Done);
        let mut tex = SkinTexture::blank();
        tex.fill(0, 0, 64, 64, 0xff445566);
        let meta = ProfileMeta {
            uuid: "u".into(),
            url: "http://textures.minecraft.net/texture/abc".into(),
            slim: true,
            cape: None,
        };
        // The primary account's cache (`skin/profiles/<uuid>/`).
        pgl_core::testing::save_account(&pgl_core::Layout::new(dir.path()), "Steve", "u", "fake");
        let skin_dir = profile_dir(&dir.path().join("skin"), "u").unwrap();
        save_profile(&skin_dir, &meta, Some(&encode(&tex).unwrap())).unwrap();
        assert_eq!(profile_meta(&skin_dir), Some(meta.clone()));
        let info = s.skins().unwrap();
        assert_eq!(info.current.as_deref(), Some(PROFILE));
        assert_eq!(info.skins[0].source, SkinSource::Profile);
        assert_eq!(info.skins[0].name.pl, "Twoja skórka");
        assert_eq!(info.skins[0].texture.at(3, 3), 0xff445566);
        assert_eq!(info.chosen_model, Some(SkinModel::Slim));
        // A new description without a picture keeps the picture there.
        let classic = ProfileMeta {
            slim: false,
            ..meta
        };
        save_profile(&skin_dir, &classic, None).unwrap();
        assert_eq!(s.skins().unwrap().chosen_model, Some(SkinModel::Classic));
        // Forgotten (a logout): the local choice is worn again.
        clear_profile(&skin_dir);
        let info = s.skins().unwrap();
        assert_eq!(info.current.as_deref(), Some("game:steve"));
        assert!(info.skins.iter().all(|s| s.source != SkinSource::Profile));
    }

    #[test]
    fn import_dirs_read_the_xdg_names() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        std::fs::create_dir_all(home.join(".config")).unwrap();
        std::fs::write(
            home.join(".config/user-dirs.dirs"),
            "XDG_DOWNLOAD_DIR=\"$HOME/Pobrane\"\nXDG_PICTURES_DIR=\"$HOME/Obrazy\"\nXDG_DESKTOP_DIR=\"$HOME\"\n",
        )
        .unwrap();
        let dirs = import_dirs(Some(home), &home.join("data"));
        assert_eq!(dirs[0], home.join("Pobrane"));
        assert_eq!(dirs[1], home.join("Obrazy"));
        assert!(!dirs.contains(&home.to_path_buf()), "never the whole home");
        assert_eq!(dirs.last(), Some(&home.join("data/skins")));
        assert_eq!(
            dirs.iter().filter(|d| **d == home.join("Pobrane")).count(),
            1
        );
    }

    #[test]
    fn capes_are_cached_by_id_and_a_dropped_cape_loses_its_picture() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        assert_eq!(owned_capes(d), None, "never read");
        let meta = |id: &str, active| CapeMeta {
            id: id.into(),
            alias: format!("Cape {id}"),
            url: format!("http://textures.minecraft.net/texture/{id}"),
            active,
        };
        let png = encode_cape(&demo_cape(0x203060, 0xe0c040)).unwrap();
        let list = [meta("a-1", false), meta("b-2", true)];
        save_capes(
            d,
            &list,
            &[("a-1".into(), png.clone()), ("b-2".into(), png.clone())],
        )
        .unwrap();
        assert_eq!(capes_meta(d).unwrap(), list);
        let owned = owned_capes(d).unwrap();
        assert_eq!(owned.len(), 2);
        assert!(owned[1].active && owned[0].texture.is_some());
        assert_eq!(owned[0].texture.as_ref().unwrap().outer().len(), 10 * 16);
        // The list shrinks: the picture of the cape gone goes with it; a listed cape without a picture is listed.
        save_capes(d, &[meta("b-2", false), meta("c-3", false)], &[]).unwrap();
        assert!(!d.join("capes/a-1.png").exists());
        let owned = owned_capes(d).unwrap();
        assert_eq!(
            owned.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["b-2", "c-3"]
        );
        assert!(owned[0].texture.is_some() && owned[1].texture.is_none());
        // An id that is no file name is never written.
        assert!(cape_png(d, "../x").is_none());
        assert!(save_capes(d, &[], &[("../x".into(), png)]).is_err());
        // A cape is 64×32 and is not unfolded like an old skin.
        let tex = demo_cape(0x112233, 0x445566);
        assert_eq!(decode_cape(&encode_cape(&tex).unwrap()).unwrap(), tex);
        assert!(decode_cape(&encode(&SkinTexture::blank()).unwrap()).is_err());
    }
}
