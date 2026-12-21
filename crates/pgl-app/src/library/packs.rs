//! The ready packs (Gotowe paczki): `assets/packs/packs.toml`, built into the launcher. Each is a
//! list of Modrinth projects for its Minecraft version and loader (26.4 with Fabric unless the
//! pack says otherwise); installing one makes an instance of its own (`instances`).

use serde::Deserialize;

use super::{ContentKind, Loader, Modpack, ModpackCatalog, PackItem, Text};

const FILE: &str = include_str!("../../assets/packs/packs.toml");

/// The Minecraft version the lists were chosen and checked for.
pub const PACKS_MINECRAFT: &str = "26.4.1";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PackFile {
    pack: Vec<PackEntry>,
    /// Packs no longer shipped (packs v2).
    #[serde(default)]
    retired: Vec<RetiredEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RetiredEntry {
    id: String,
    title: [String; 2],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PackEntry {
    id: String,
    title: [String; 2],
    description: [String; 2],
    /// The text card's one short line, Polish then English (else the description).
    #[serde(default)]
    line: Option<[String; 2]>,
    /// A few key items for the text card, Polish then English.
    #[serde(default)]
    chips: Option<[Vec<String>; 2]>,
    /// `options.txt` lines written once, when the pack's game is first activated.
    #[serde(default)]
    options: std::collections::BTreeMap<String, String>,
    /// The shader's own settings (Iris's `shaderpacks/<file>.txt`), written with the shader choice.
    #[serde(default)]
    shader_options: std::collections::BTreeMap<String, String>,
    /// Mods' own settings, per file below the game folder, per dotted key, the value as a JSON or TOML literal
    /// (`pgl_core::packact::Activation::settings`), written with every new pin set or choice.
    #[serde(default)]
    settings: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    /// Files of mods that left the pack, removed with the activation (`pgl_core::packact::Activation::remove`).
    #[serde(default)]
    remove: Vec<String>,
    /// The least Java heap the pack asks for on a 16 GB machine (`pgl_core::host::HostInfo::heap_for`).
    #[serde(default)]
    heap_floor_mb: Option<u32>,
    /// The pack's Minecraft version; [`PACKS_MINECRAFT`] when not given.
    #[serde(default)]
    minecraft: Option<String>,
    /// `fabric` (the default) or `vanilla`.
    #[serde(default)]
    loader: Option<String>,
    items: Vec<ItemEntry>,
    /// The tested set: Modrinth version id per project id, the dependencies included (`scripts/pack-bumps`).
    #[serde(default)]
    pins: std::collections::BTreeMap<String, String>,
    /// The projects whose pinned version is a beta (written by `scripts/pack-bumps` beside `pins`).
    #[serde(default)]
    betas: Vec<String>,
    /// The shader pack Iris uses (a project id of the pack's items; note 18).
    #[serde(default)]
    shader: Option<String>,
    /// The resource packs switched on, the highest priority (the screen's top) first.
    #[serde(default)]
    resourcepacks: Vec<String>,
    /// The pack's Modrinth modpack project, when it has one: its game wears that project's icon.
    #[serde(default)]
    modrinth: Option<String>,
    /// A VR pack (Vivecraft): the Library's VR section only, no pad mod, no split screen.
    #[serde(default)]
    vr: bool,
    /// Why the pack stays on its `minecraft` (not [`PACKS_MINECRAFT`]): set, its games never move ([`pinned`]).
    #[serde(default)]
    pinned: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemEntry {
    id: String,
    name: String,
    kind: ContentKind,
}

/// The packs no longer shipped, by id with their titles: a game installed from one becomes the
/// player's own, keeping its title (packs v2).
pub fn retired() -> Vec<(String, Text)> {
    let Ok(file) = toml::from_str::<PackFile>(FILE) else {
        return Vec::new();
    };
    (file.retired.into_iter())
        .map(|r| {
            let [pl, en] = r.title;
            (r.id, Text::new(pl, en))
        })
        .collect()
}

/// The built-in packs' (id, vr, pinned) read once: what the games of a pack are, without the whole catalogue.
fn flags() -> &'static [(String, bool, bool)] {
    static FLAGS: std::sync::OnceLock<Vec<(String, bool, bool)>> = std::sync::OnceLock::new();
    FLAGS.get_or_init(|| {
        toml::from_str::<PackFile>(FILE)
            .map(|f| {
                (f.pack.into_iter())
                    .map(|p| {
                        let pinned = p.pinned.is_some_and(|w| !w.trim().is_empty());
                        (p.id, p.vr, pinned)
                    })
                    .collect()
            })
            .unwrap_or_default()
    })
}

/// Whether ready pack `id` is a VR pack (`packs.toml` `vr`): its games are VR games (the Library's VR section, shown
/// only with „Wsparcie VR” on; no pad mod, no split screen).
pub fn is_vr(id: &str) -> bool {
    flags().iter().any(|(p, vr, _)| p == id && *vr)
}

/// Whether ready pack `id` is pinned to its Minecraft version (`packs.toml` `pinned`, the VR pack on 26.3 until
/// Vivecraft has a 26.4 build): its games never move to a newer version, whatever the pack's or the newest version
/// says (`LibraryState::pending_moves`, `ModrinthMods::move_pack`, `pgl mods pack-move-check`).
pub fn pinned(id: &str) -> bool {
    flags().iter().any(|(p, _, pin)| p == id && *pin)
}

/// Whether game `name` of the data folder is a VR game: made from a VR pack, or the player's own copy that follows one
/// (`pgl_core::packmove::Origin`). Read from its `instance.toml` and origin file.
pub fn is_vr_game(layout: &pgl_core::Layout, name: &str) -> bool {
    let pack = pgl_core::instance::load(layout, name)
        .ok()
        .and_then(|c| c.pack);
    let follows = || {
        (layout.instance(name).ok())
            .and_then(|d| pgl_core::packmove::Origin::load(&d))
            .map(|o| o.pack)
    };
    pack.or_else(follows).is_some_and(|p| is_vr(&p))
}

/// The least heap the ready pack `id` asks for (`packs.toml` `heap_floor_mb`), for the game's plan where the
/// player set no heap; `None` for a game of no pack or a pack without one. Read once.
pub fn heap_floor_mb(id: Option<&str>) -> Option<u32> {
    static FLOORS: std::sync::OnceLock<Vec<(String, u32)>> = std::sync::OnceLock::new();
    let floors = FLOORS.get_or_init(|| {
        toml::from_str::<PackFile>(FILE)
            .map(|f| {
                (f.pack.into_iter())
                    .filter_map(|p| Some((p.id, p.heap_floor_mb?)))
                    .collect()
            })
            .unwrap_or_default()
    });
    let id = id?;
    floors.iter().find(|(p, _)| p == id).map(|(_, mb)| *mb)
}

/// Whether the ready pack `id` is too heavy for a machine with `total_ram_mb` (MemTotal): a pack with a heap
/// floor (Najlepsza grafika) below 12 GB, where the floor does not count
/// (`pgl_core::host::HEAP_FLOOR_RAM_MB`). Its card then says „Zalecane 16 GB RAM” and its question suggests
/// Płynne shadery. An unknown RAM (0) says nothing.
pub fn short_of_ram(id: &str, total_ram_mb: u64) -> bool {
    heap_floor_mb(Some(id)).is_some()
        && total_ram_mb > 0
        && total_ram_mb < pgl_core::host::HEAP_FLOOR_RAM_MB
}

/// This machine's RAM (MemTotal, MB), read once for the cards.
pub fn host_ram_mb() -> u64 {
    static RAM: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *RAM.get_or_init(|| pgl_core::HostInfo::detect().total_ram_mb)
}

/// The packs of the built-in file.
pub fn ready() -> Result<Vec<Modpack>, String> {
    let file: PackFile = toml::from_str(FILE).map_err(|e| format!("packs.toml: {e}"))?;
    file.pack
        .into_iter()
        .map(|p| {
            let loader = match p.loader.as_deref() {
                None | Some("fabric") => Loader::Fabric,
                Some("vanilla") => Loader::Vanilla,
                Some(other) => return Err(format!("packs.toml: {}: loader {other:?}", p.id)),
            };
            let [tpl, ten] = p.title;
            let [dpl, den] = p.description;
            let [lpl, len] = p.line.unwrap_or_else(|| [dpl.clone(), den.clone()]);
            let [cpl, cen] = p.chips.unwrap_or_default();
            let items: Vec<PackItem> = (p.items.into_iter())
                .map(|i| PackItem {
                    shader_options: match i.kind {
                        ContentKind::Shader if p.shader.as_ref() == Some(&i.id) => {
                            p.shader_options.clone()
                        }
                        _ => Default::default(),
                    },
                    beta: p.betas.contains(&i.id),
                    active: match i.kind {
                        ContentKind::Shader => (p.shader.as_ref() == Some(&i.id)).then_some(0),
                        ContentKind::ResourcePack => (p.resourcepacks.iter())
                            .position(|r| *r == i.id)
                            .and_then(|n| u8::try_from(n).ok()),
                        ContentKind::Mod => None,
                    },
                    id: i.id,
                    name: i.name,
                    kind: i.kind,
                    pins: p.pins.clone(),
                    options: p.options.clone(),
                    settings: (p.settings.iter())
                        .flat_map(|(f, keys)| {
                            keys.iter().map(|(k, v)| (f.clone(), k.clone(), v.clone()))
                        })
                        .collect(),
                    remove: p.remove.clone(),
                })
                .collect();
            Ok(Modpack {
                minecraft: p.minecraft.unwrap_or_else(|| PACKS_MINECRAFT.into()),
                id: p.id,
                title: Text::new(tpl, ten),
                description: Text::new(dpl, den),
                line: Text::new(lpl, len),
                chips: (cpl.into_iter().zip(cen))
                    .map(|(pl, en)| Text::new(pl, en))
                    .collect(),
                loader,
                mods: items.len() as u32,
                items,
                modrinth: p.modrinth.filter(|m| !m.trim().is_empty()),
                vr: p.vr,
                pinned: p.pinned.filter(|w| !w.trim().is_empty()),
            })
        })
        .collect()
}

const MEDIA: &str = include_str!("../../assets/packs/media.toml");

/// One file of a pack's clip: served from [`media_base`] under `file` (a content-addressed name), checked
/// against `sha256` and `bytes` before use.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ClipFile {
    pub file: String,
    pub sha256: String,
    pub bytes: u64,
}

/// A recommended pack's cinematic clip (`scripts/pack-clips`): a still
/// (PNG, 1600×900), the card's loop (animated WebP, 640×360) and the large loop (1600×900), filmed on the pack's
/// `minecraft`. Data only: the screens' playback is a later step.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PackClip {
    pub pack: String,
    pub minecraft: String,
    pub seed: String,
    pub still: ClipFile,
    pub tile: ClipFile,
    pub hero: ClipFile,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MediaFile {
    base: String,
    #[serde(default)]
    clip: Vec<PackClip>,
}

fn media() -> Result<MediaFile, String> {
    toml::from_str(MEDIA).map_err(|e| format!("media.toml: {e}"))
}

/// Where the clips' files are served from (`media.toml` `base`, an HTTPS URL; a file's URL is `base/file`).
pub fn media_base() -> Option<String> {
    media().ok().map(|m| m.base)
}

/// The files a release ships beside the program: every clip's still and tile, the ones the cards
/// play (the hero has no view yet). `scripts/pack-media list` applies the same rule; the updater keeps exactly these
/// once the running version is healthy.
pub fn shipped_media() -> Vec<String> {
    shipped_media_files()
        .into_iter()
        .map(|(f, _, _)| f)
        .collect()
}

/// [`shipped_media`] with each file's sha256 (hex) and size, from `media.toml`.
pub fn shipped_media_files() -> Vec<(String, String, u64)> {
    let mut out: Vec<(String, String, u64)> = Vec::new();
    for c in media().map(|m| m.clip).unwrap_or_default() {
        for f in [c.still, c.tile] {
            if !out.iter().any(|(n, _, _)| *n == f.file) {
                out.push((f.file, f.sha256.to_ascii_lowercase(), f.bytes));
            }
        }
    }
    out
}

/// The clip of the ready pack `id`: the one rendered for the pack's current Minecraft version, else the pack's
/// newest (a clip is a presentation and stays shown after a version bump until it is reshot).
pub fn clip(id: &str) -> Option<PackClip> {
    let pack_mc = (ready().ok()?.into_iter()).find(|p| p.id == id)?.minecraft;
    let mut clips: Vec<PackClip> = (media().ok()?.clip.into_iter())
        .filter(|c| c.pack == id)
        .collect();
    if let Some(i) = clips.iter().position(|c| c.minecraft == pack_mc) {
        return Some(clips.swap_remove(i));
    }
    clips.into_iter().max_by_key(|c| version_key(&c.minecraft))
}

/// "26.3.1" as [26, 3, 1] for ordering (a part that is not a number counts as 0).
fn version_key(v: &str) -> Vec<u64> {
    v.split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

/// The built-in packs as the screens' catalogue.
pub struct ReadyPacks;

impl ModpackCatalog for ReadyPacks {
    fn packs(&self) -> Result<Vec<Modpack>, String> {
        ready()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FABRIC_API: &str = "P7dR8mSH";
    const VOICE_CHAT: &str = "9eGKb6K1";
    /// Mellow, Płynne shadery's shader pack (Modrinth project `mellow`).
    const MELLOW: &str = "BUxf36AP";

    /// The Fabric packs whose Minecraft version is not a released module (`pgl_core::modules::is_released`, the list
    /// itself, whatever the test scope), as (id, version).
    fn unreleased(packs: &[Modpack]) -> Vec<(String, String)> {
        (packs.iter())
            .filter(|p| {
                p.loader != Loader::Vanilla && !pgl_core::modules::is_released(&p.minecraft)
            })
            .map(|p| (p.id.clone(), p.minecraft.clone()))
            .collect()
    }

    /// Release 1.0 plan: a recommended pack moves to a Minecraft version only once our pad mod for
    /// it is released, so every shipped pack targets a released module (scripts/packs-ready checks the same online).
    #[test]
    fn every_recommended_pack_targets_a_released_module() {
        let packs = ready().unwrap();
        assert!(!packs.is_empty());
        assert_eq!(unreleased(&packs), Vec::<(String, String)>::new());
        // The other way: the same pack moved to a version whose module is not released (26.5, or 26.4's pre-release)
        // is caught.
        for v in ["26.5", "26.4-pre-1", "1.20.1"] {
            let mut moved = packs[0].clone();
            moved.minecraft = v.into();
            assert_eq!(unreleased(&[moved]), [(packs[0].id.clone(), v.to_string())]);
        }
    }

    #[test]
    fn a_release_ships_each_clips_still_and_tile_never_the_hero() {
        let shipped = shipped_media();
        let m = media().unwrap();
        assert_eq!(shipped.len(), 2 * m.clip.len());
        for c in &m.clip {
            assert!(shipped.contains(&c.still.file) && shipped.contains(&c.tile.file));
            assert!(!shipped.contains(&c.hero.file));
        }
        // The updater takes these names as plain files in the media folder.
        assert!(
            shipped
                .iter()
                .all(|f| pgl_update::manifest::safe_media_name(f))
        );
    }

    #[test]
    fn the_clips_are_well_formed_and_belong_to_ready_packs() {
        let m = media().unwrap();
        assert!(m.base.starts_with("https://"), "{}", m.base);
        let packs = ready().unwrap();
        for c in &m.clip {
            let p = packs.iter().find(|p| p.id == c.pack);
            assert!(p.is_some(), "a clip of no ready pack: {}", c.pack);
            for (kind, f, ext) in [
                ("still", &c.still, ".png"),
                ("tile", &c.tile, ".webm"),
                ("hero", &c.hero, ".webm"),
            ] {
                assert!(
                    f.file.starts_with(&format!("{}-{kind}-", c.pack)) && f.file.ends_with(ext),
                    "{f:?}"
                );
                assert!(
                    f.file.contains(&f.sha256[..12]),
                    "{f:?}: the name carries the hash"
                );
                assert!(
                    f.sha256.len() == 64 && f.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
                    "{f:?}"
                );
                assert!(f.bytes > 0, "{f:?}");
            }
            // The card's loop stays light (the aim: about 2 MB).
            assert!(
                c.tile.bytes <= 2_500_000,
                "{}: tile {} bytes",
                c.pack,
                c.tile.bytes
            );
            // Every ready pack with a clip gets one, whatever version it is on now.
            assert_eq!(clip(&c.pack).is_some(), p.is_some());
        }
    }

    #[test]
    fn versions_order_by_their_numbers() {
        assert!(version_key("26.10") > version_key("26.4"));
        assert!(version_key("26.3.1") > version_key("26.3"));
    }

    #[test]
    fn the_three_packs_read_with_modrinth_ids_and_no_duplicates() {
        let packs = ready().unwrap();
        let ids: Vec<&str> = packs.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["shadery", "shadery-plynne", "split", "vr"]);
        // Packs v2: the old three are retired, never shipped again.
        let retired: Vec<String> = retired().into_iter().map(|(id, _)| id).collect();
        assert_eq!(retired, ["wydajnosc", "deck", "vanilla-plus"]);
        assert!(retired.iter().all(|r| !ids.contains(&r.as_str())));
        let has = |pack: &str, id: &str| {
            (packs.iter().find(|p| p.id == pack).unwrap().items.iter()).any(|i| i.id == id)
        };
        // Lekka: no shaders and no Iris; Faithful 64x only in Najlepsza grafika; Distant Horizons in none (Voxy replaced it) and Voxy in none on 26.4 (no build for it: a later update).
        assert!(!has("split", pgl_core::modrinth::IRIS_PROJECT));
        let (voxy, faithful, dh) = ("fxxUqruK", "r4GILswZ", "uCdwusMi");
        assert!(has("shadery", faithful));
        assert!(!has("shadery-plynne", faithful) && !has("split", faithful));
        assert!(packs.iter().all(|p| !has(&p.id, voxy)));
        assert!(packs.iter().all(|p| !has(&p.id, dh)));
        // The map in every ready pack but the VR one (the pad's Select opens it; the VR pack has no pad mod), and no
        // pack with Xaero's Minimap without its World Map („minimapa bez niego nie ma sensu”; own packs: modrinth::paired).
        use pgl_core::modrinth::{XAERO_MINIMAP, XAERO_WORLD_MAP};
        for p in packs.iter().filter(|p| !p.vr) {
            assert!(has(&p.id, XAERO_WORLD_MAP), "{}: Xaero's World Map", p.id);
            assert!(
                !has(&p.id, XAERO_MINIMAP) || has(&p.id, XAERO_WORLD_MAP),
                "{}: minimap alone",
                p.id
            );
        }
        // Complementary Reimagined in no pack (Unbound in Najlepsza grafika, Mellow in Płynne shadery).
        for p in &packs {
            assert!(!has(&p.id, "HVnmMxH1"), "{}", p.id);
            assert!(p.chips.len() >= 2, "{}: the text card's chips", p.id);
            // Najlepsza grafika asks for 4 GB (the heaviest pack); the others take the default.
            let floor = if p.id == "shadery" { Some(4096) } else { None };
            assert_eq!(heap_floor_mb(Some(&p.id)), floor, "{}", p.id);
            // Below 12 GB (as reported) only Najlepsza grafika recommends 16 GB; from 12 GB none does.
            assert_eq!(short_of_ram(&p.id, 8_192), floor.is_some(), "{}", p.id);
            assert_eq!(short_of_ram(&p.id, 10_999), floor.is_some(), "{}", p.id);
            for ram in [0, 11_000, 11_700, 15_600, 32_768] {
                assert!(!short_of_ram(&p.id, ram), "{} at {ram}", p.id);
            }
            // One short line: it fits the card's one line at 1280×800 (about 30 characters of the caption).
            for lang in [crate::i18n::Lang::Pl, crate::i18n::Lang::En] {
                let line = p.line.get(lang);
                assert!(line.chars().count() <= 30, "{}: line {line:?}", p.id);
                let ram = crate::i18n::t(lang, crate::i18n::Str::LibRamCard);
                assert!(ram.chars().count() <= 30, "the RAM line {ram:?}");
                assert_ne!(line, p.description.get(lang), "{}: its own line", p.id);
            }
        }
        for p in &packs {
            assert!(!p.items.is_empty() && p.mods as usize == p.items.len());
            let mut seen = std::collections::HashSet::new();
            for i in &p.items {
                // Modrinth project ids: eight characters of base62.
                assert!(
                    i.id.len() == 8 && i.id.chars().all(|c| c.is_ascii_alphanumeric()),
                    "{}: {}",
                    p.id,
                    i.id
                );
                assert!(seen.insert(&i.id), "{} lists {} twice", p.id, i.id);
            }
            // Our pad mod and Simple Voice Chat (our server supports it) in every pack but the VR one, Fabric
            // API listed before the voice chat (it breaks fabric-api <0.160.5 without asking for it on Modrinth).
            if p.vr {
                continue;
            }
            assert!(
                p.loader == Loader::Fabric && pgl_core::pad::fits_minecraft(&p.minecraft),
                "{}: no pad mod there",
                p.id
            );
            let at = |id: &str| p.items.iter().position(|i| i.id == id);
            let (fapi, svc) = (at(FABRIC_API), at(VOICE_CHAT));
            assert!(
                fapi.is_some() && svc.is_some() && fapi < svc,
                "{}: Fabric API, then Simple Voice Chat",
                p.id
            );
            // A beta is marked only where it is pinned (`scripts/pack-bumps` writes both lines).
            for i in p.items.iter().filter(|i| i.beta) {
                assert!(i.pins.contains_key(&i.id), "{}: {}", p.id, i.name);
            }
            // What is switched on (note 18) is the pack's own, of its kind; one shader at most.
            let shaders = (p.items.iter())
                .filter(|i| i.kind == ContentKind::Shader && i.active.is_some())
                .count();
            assert!(shaders <= 1, "{}", p.id);
            assert!(
                p.items
                    .iter()
                    .all(|i| i.kind != ContentKind::Mod || i.active.is_none())
            );
            // A shader pack comes with Iris, listed before it.
            if let Some(at) = p.items.iter().position(|i| i.kind == ContentKind::Shader) {
                let iris = p
                    .items
                    .iter()
                    .position(|i| i.id == pgl_core::modrinth::IRIS_PROJECT);
                assert!(iris.is_some_and(|x| x < at), "{}", p.id);
            }
        }
    }

    /// Note 18 and packs v2: Najlepsza grafika switches on Complementary Unbound with Fresh Animations
    /// over Faithful 64x, Płynne shadery Mellow with its defaults plus three settings and 8/6 distances;
    /// Lekka nothing. Every key names an item of the pack (a typo would switch nothing
    /// on, silently).
    #[test]
    fn the_shader_and_resource_packs_switched_on_are_the_planned_ones() {
        let file: PackFile = toml::from_str(FILE).unwrap();
        for p in &file.pack {
            let kind_of = |id: &str| p.items.iter().find(|i| i.id == id).map(|i| i.kind);
            if let Some(s) = &p.shader {
                assert_eq!(kind_of(s), Some(ContentKind::Shader), "{}", p.id);
            }
            for r in &p.resourcepacks {
                assert_eq!(kind_of(r), Some(ContentKind::ResourcePack), "{}", p.id);
            }
        }
        let packs = ready().unwrap();
        let on = |pack: &str| -> Vec<(String, u8)> {
            let p = packs.iter().find(|p| p.id == pack).unwrap();
            (p.items.iter())
                .filter_map(|i| Some((i.name.clone(), i.active?)))
                .collect()
        };
        assert_eq!(
            on("shadery"),
            [
                ("Complementary Unbound".to_string(), 0),
                ("Fresh Animations".to_string(), 0),
                ("Faithful 64x".to_string(), 1)
            ]
        );
        assert_eq!(on("shadery-plynne"), [("Mellow".to_string(), 0)]);
        assert!(on("split").is_empty());
        let item = |pack: &str, id: &str| {
            let p = packs.iter().find(|p| p.id == pack).unwrap();
            p.items.iter().find(|i| i.id == id).unwrap().clone()
        };
        // Mellow's defaults plus exactly these four (its lib/settings.glsl names; Iris writes booleans as
        // `true`/`false`): no grass shadows, the Auto shadow filter, the „Visually Vibrant” colour scheme and Fancy
        // temporal anti-aliasing (against the shimmer of distant terrain and water).
        let mellow = item("shadery-plynne", MELLOW).shader_options;
        assert_eq!(
            mellow,
            [
                ("COLOR_SCHEME".to_string(), "4".to_string()),
                ("GRASS_SHADOWS".to_string(), "false".to_string()),
                ("SHADOW_FILTER".to_string(), "3".to_string()),
                ("TAA_MODE".to_string(), "3".to_string()),
            ]
            .into()
        );
        let best = item("shadery", "R6NEzAwj").shader_options;
        assert_eq!(best.len(), 4);
        // Full-resolution reflections (Unbound's `REFLECTION_RES`, default 0.5) against the water's shimmer.
        assert_eq!(best.get("REFLECTION_RES").map(String::as_str), Some("1.0"));
        assert_eq!(
            best.get("WORLD_SPACE_REFLECTIONS").map(String::as_str),
            Some("1")
        );
        assert_eq!(
            best.get("WORLD_SPACE_REF_MODE").map(String::as_str),
            Some("1")
        );
        assert_eq!(
            best.get("COLORED_LIGHTING").map(String::as_str),
            Some("256")
        );
        // Najlepsza grafika's mod settings (the TV PC's split crash) on every item; none elsewhere.
        let set = item("shadery", "YL57xq9U").settings;
        assert!(set.contains(&(
            "config/sodium-options.json".into(),
            "performance.use_no_error_g_l_context".into(),
            "false".into()
        )));
        assert!(
            set.iter()
                .all(|(f, _, _)| f != "config/DistantHorizons.toml")
        );
        assert!(item("split", "AANobbMI").settings.is_empty());
        // Distant Horizons' leftovers go with the activation: its settings and its per-world databases only.
        let remove = item("shadery", "YL57xq9U").remove;
        assert_eq!(
            remove,
            [
                "config/DistantHorizons.toml",
                "saves/*/dimensions/*/*/data/DistantHorizons.sqlite*"
            ]
        );
        assert!(item("shadery-plynne", MELLOW).remove.is_empty());
        let opts = item("shadery-plynne", MELLOW).options;
        assert_eq!(opts.get("renderDistance").map(String::as_str), Some("8"));
        assert_eq!(
            opts.get("simulationDistance").map(String::as_str),
            Some("6")
        );
        assert!(item("shadery", "R6NEzAwj").options.is_empty());
    }

    /// The VR pack: Vivecraft with Sodium on 26.3 and Fabric, pinned there with the reason,
    /// light (no pad mod, no shaders, no voice chat, no heap floor), a text card, and the only VR pack.
    #[test]
    fn the_vr_pack_is_vivecraft_on_26_3_pinned_and_light() {
        const VIVECRAFT: &str = "wGoQDPN5";
        let packs = ready().unwrap();
        let vr: Vec<&Modpack> = packs.iter().filter(|p| p.vr).collect();
        assert_eq!(vr.len(), 1);
        let p = vr[0];
        assert_eq!((p.id.as_str(), p.minecraft.as_str()), ("vr", "26.3"));
        assert_eq!(p.loader, Loader::Fabric);
        let why = p.pinned.as_deref().expect("pinned");
        assert!(why.contains("Vivecraft") && why.contains("26.4"), "{why}");
        let items: Vec<(&str, &str)> = (p.items.iter())
            .map(|i| (i.id.as_str(), i.name.as_str()))
            .collect();
        assert_eq!(items, [("AANobbMI", "Sodium"), (VIVECRAFT, "Vivecraft")]);
        assert!(
            p.items
                .iter()
                .all(|i| i.kind == ContentKind::Mod && i.active.is_none())
        );
        assert_eq!(
            p.items[0].pins.get(VIVECRAFT).map(String::as_str),
            Some("CnGJjhJv")
        );
        assert_eq!(heap_floor_mb(Some("vr")), None);
        assert!(clip("vr").is_none(), "a text card, no clip");
        // The helpers the games ask (by pack id, without the catalogue).
        assert!(is_vr("vr") && pinned("vr"));
        for other in ["shadery", "shadery-plynne", "split", "wydajnosc", "nie-ma"] {
            assert!(!is_vr(other) && !pinned(other), "{other}");
        }
        // Its game is a VR game; a copy that follows it too; another pack's is not.
        let dir = tempfile::tempdir().unwrap();
        let layout = pgl_core::Layout::new(dir.path());
        for (name, pack) in [
            ("vr", Some("vr")),
            ("shadery", Some("shadery")),
            ("own", None),
        ] {
            let mut cfg = pgl_core::InstanceConfig::new(name, "26.3");
            cfg.pack = pack.map(String::from);
            pgl_core::instance::create(&layout, &cfg).unwrap();
        }
        assert!(is_vr_game(&layout, "vr"));
        assert!(!is_vr_game(&layout, "shadery") && !is_vr_game(&layout, "own"));
        let origin = pgl_core::packmove::Origin {
            pack: "vr".into(),
            minecraft: "26.3".into(),
            pins: Default::default(),
        };
        origin.save(&layout.instance("own").unwrap()).unwrap();
        assert!(
            is_vr_game(&layout, "own"),
            "the player's copy of the VR pack"
        );
    }

    /// The ready packs' tested sets load together, checked offline from the stored fabric.mod.json of every
    /// pinned version (`assets/packs/fixtures`, written by `scripts/pack-bumps`): every item and dependency is
    /// pinned, every pinned mod has its fixture, and the mod check finds nothing on the packs' game (26.4) with Fabric 0.20.1 (the loader `scripts/pack-bumps` ran with: Fabric's newest stable one for
    /// 26.3 and for 26.4 which every new game gets) and Java 25.
    #[test]
    fn the_pinned_sets_load_together() {
        use pgl_core::modcheck::{self, GameEnv, JarMod};
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/packs/fixtures");
        let env = GameEnv {
            minecraft: Some(PACKS_MINECRAFT.into()),
            // The pad's build loader: Fabric's newest stable for 26.3 (B2).
            fabricloader: Some(pgl_core::pad::LOADER.into()),
            java: Some(25),
        };
        // Our pad mod goes into every pack's game: its own fabric.mod.json, the version the build puts in.
        let pad_json = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../mod/fabric-26.3/src/main/resources/fabric.mod.json"),
        )
        .unwrap()
        .replace("${version}", pgl_core::pad::VERSION)
        // The 26.x jars' `fabricloader` (mod/fabric-26.gradle `loaderRange`; 26.3's for Quilt).
        .replace("${loader}", ">=0.20.1")
        // The 26.4 jar is built from the same sources (mod/fabric-26.4/build.gradle) for the packs' game.
        .replace("${minecraft}", PACKS_MINECRAFT);
        let pad: serde_json::Value = serde_json::from_str(&pad_json).unwrap();
        let pad = JarMod {
            file: pgl_core::pad::FILE.to_string(),
            meta: modcheck::meta_of_fixture(&serde_json::json!({ "fabric.mod.json": pad }))
                .unwrap(),
        };
        assert_eq!(pad.meta.id, "playergency_pad");
        // Modrinth's `version_type` of every pinned version (api.modrinth.com/v2/versions).
        let types: std::collections::BTreeMap<String, String> = serde_json::from_slice(
            &std::fs::read(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("assets/packs/version_types.json"),
            )
            .unwrap(),
        )
        .unwrap();
        for p in ready().unwrap() {
            // Every pack on the newest version but a pinned one (the VR pack on 26.3), checked on its own version.
            assert_eq!(
                p.minecraft == PACKS_MINECRAFT,
                p.pinned.is_none(),
                "{}: a pack off the newest version says why",
                p.id
            );
            let env = GameEnv {
                minecraft: Some(p.minecraft.clone()),
                ..env.clone()
            };
            let pins = &p.items[0].pins;
            for i in &p.items {
                let Some(version) = pins.get(&i.id) else {
                    continue;
                };
                let t = types.get(version).map(String::as_str);
                assert!(
                    t.is_some(),
                    "{}: no version_type for {} {version}",
                    p.id,
                    i.name
                );
                assert_eq!(
                    i.beta,
                    t != Some("release"),
                    "{}: {} is {t:?}",
                    p.id,
                    i.name
                );
            }
            assert!(!pins.is_empty(), "{} has no pins", p.id);
            for i in &p.items {
                assert!(
                    pins.contains_key(&i.id),
                    "{}: {} is not pinned",
                    p.id,
                    i.name
                );
                assert_eq!(&i.pins, pins);
            }
            // Our pad mod goes into every pack's game but a VR pack's.
            let mut mods = if p.vr { vec![] } else { vec![pad.clone()] };
            for (project, version) in pins {
                let path = dir.join(format!("{version}.json"));
                let Ok(text) = std::fs::read(&path) else {
                    // Shader packs have no fabric.mod.json; every mod must.
                    let kind = p.items.iter().find(|i| &i.id == project).map(|i| i.kind);
                    assert!(
                        matches!(kind, Some(ContentKind::Shader | ContentKind::ResourcePack)),
                        "{}: no fixture for {project} {version}",
                        p.id
                    );
                    continue;
                };
                let v: serde_json::Value = serde_json::from_slice(&text).unwrap();
                let meta = modcheck::meta_of_fixture(&v).unwrap();
                mods.push(JarMod {
                    file: format!("{version}.jar"),
                    meta,
                });
            }
            assert_eq!(modcheck::check(&mods, &env), vec![], "{}", p.id);
            if p.items
                .iter()
                .any(|i| i.id == pgl_core::modrinth::IRIS_PROJECT)
            {
                // Iris 1.12.4 takes Sodium 0.9.4 on 26.4 (pack-bumps: no step back).
                assert_eq!(
                    pins.get("AANobbMI").map(String::as_str),
                    Some("Q5eO2uNw"),
                    "{}",
                    p.id
                );
            }
        }
    }
}
