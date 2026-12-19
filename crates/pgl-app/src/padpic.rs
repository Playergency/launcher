//! „Sterowanie padem”: the pad mod's controls picture shown in the launcher, so the
//! layout can be seen before playing. The pictures and words are the mod's (`assets/pad/`, written by
//! `mod/build.sh art` from `mod/layout.md`; never edited by hand): a PNG per view × layout × glyph family with no
//! words in it, and `pad.json` with the words, the how-to lines and every label's box in PNG pixels. The launcher
//! sets the labels in its own font, wrapped by the mod's rule ([`wrap`]: a group in parentheses never broken).
//!
//! Sizes are in PNG pixels and rem only: one rem is [`PX_PER_REM`] PNG pixels, the labels are one rem high
//! (`theme::CAPTION`), so a label wraps the same way in every window.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock, Mutex};

use gpui::RenderImage;
use serde::Deserialize;

use crate::i18n::Lang;
use crate::input::PadInfo;

/// PNG pixels per rem: the picture is drawn `width / PX_PER_REM` rem wide.
pub const PX_PER_REM: f32 = 24.0;
/// A label's line height in em (its letters are one rem, `theme::CAPTION`'s size): two lines take 52.8 of the
/// 56 PNG pixels between two slots.
pub const LABEL_LINE: f32 = 1.1;

/// A text in both languages.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Words {
    pub pl: String,
    pub en: String,
}

impl Words {
    pub fn get(&self, lang: Lang) -> &str {
        match lang {
            Lang::Pl => &self.pl,
            Lang::En => &self.en,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Left,
    Right,
}

/// One control's words and where they go, in PNG pixels.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Label {
    pub control: String,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub align: Align,
    pub text: Words,
    /// D-pad left with Simple Voice Chat in the game (note 11): "pick block (hold: talk)".
    #[serde(default)]
    pub with_voice_chat: Option<Words>,
}

impl Label {
    /// Its words, the voice-chat variant where the game has Simple Voice Chat.
    pub fn words(&self, lang: Lang, voice_chat: bool) -> &str {
        match (&self.with_voice_chat, voice_chat) {
            (Some(w), true) => w.get(lang),
            _ => self.text.get(lang),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Picture {
    pub layout: String,
    /// PNG file per glyph family (`deck`, `xbox`, `playstation`).
    pub files: BTreeMap<String, String>,
    pub labels: Vec<Label>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct View {
    pub id: String,
    pub name: Words,
    pub howto: Words,
    pub pictures: Vec<Picture>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LayoutInfo {
    pub id: String,
    pub name: Words,
}

/// `pad.json` as the mod writes it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PadJson {
    pub width: u32,
    pub height: u32,
    /// The most lines a label may take.
    pub lines: usize,
    pub title: Words,
    /// "Układ: %s".
    pub layout_line: Words,
    pub families: Vec<String>,
    pub layouts: Vec<LayoutInfo>,
    pub views: Vec<View>,
}

impl PadJson {
    /// The picture of view `view` (an index into `views`, clamped) in layout `layout`.
    pub fn picture(&self, view: usize, layout: &str) -> Option<&Picture> {
        let v = self
            .views
            .get(view.min(self.views.len().saturating_sub(1)))?;
        v.pictures.iter().find(|p| p.layout == layout)
    }

    /// "Układ: domyślny".
    pub fn layout_line(&self, layout: &str, lang: Lang) -> String {
        let name =
            (self.layouts.iter().find(|l| l.id == layout)).map_or(layout, |l| l.name.get(lang));
        self.layout_line.get(lang).replacen("%s", name, 1)
    }
}

/// The mod's default layout: the one the game uses until the mod's layout switcher (its plan's Task 12).
pub const LAYOUT: &str = "default";

/// The four views, in the tabs' order.
pub const VIEWS: usize = 4;

const JSON: &str = include_str!("../assets/pad/pad.json");

static PAD: LazyLock<Option<PadJson>> = LazyLock::new(|| serde_json::from_str(JSON).ok());

/// The mod's `pad.json` (`None` only if it does not read, which the tests rule out).
pub fn pad() -> Option<&'static PadJson> {
    PAD.as_ref()
}

macro_rules! pictures {
    ($($name:literal),* $(,)?) => {
        [$(($name, include_bytes!(concat!("../assets/pad/", $name)).as_slice())),*]
    };
}

/// Every PNG `pad.json` names, embedded.
pub const PNGS: [(&str, &[u8]); 24] = pictures![
    "game-default-deck.png",
    "game-default-xbox.png",
    "game-default-playstation.png",
    "game-classic-deck.png",
    "game-classic-xbox.png",
    "game-classic-playstation.png",
    "menu-default-deck.png",
    "menu-default-xbox.png",
    "menu-default-playstation.png",
    "menu-classic-deck.png",
    "menu-classic-xbox.png",
    "menu-classic-playstation.png",
    "inventory-default-deck.png",
    "inventory-default-xbox.png",
    "inventory-default-playstation.png",
    "inventory-classic-deck.png",
    "inventory-classic-xbox.png",
    "inventory-classic-playstation.png",
    "keyboard-default-deck.png",
    "keyboard-default-xbox.png",
    "keyboard-default-playstation.png",
    "keyboard-classic-deck.png",
    "keyboard-classic-xbox.png",
    "keyboard-classic-playstation.png",
];

/// The PNG `file`, decoded once (GPUI scales it to the size it is drawn at); `None` for a name not embedded.
pub fn image(file: &str) -> Option<Arc<RenderImage>> {
    static MADE: LazyLock<Mutex<HashMap<&'static str, Arc<RenderImage>>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));
    let (name, bytes) = PNGS.iter().find(|(n, _)| *n == file)?;
    let mut made = MADE.lock().ok()?;
    if let Some(image) = made.get(name) {
        return Some(image.clone());
    }
    let rgba = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .ok()?
        .to_rgba8();
    let image = Arc::new(crate::ui::brand::enlarged(&rgba, 1)?);
    made.insert(name, image.clone());
    Some(image)
}

/// Whose button glyphs the picture shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Deck,
    Xbox,
    PlayStation,
}

impl Family {
    /// The key of `Picture::files`.
    pub fn key(self) -> &'static str {
        match self {
            Family::Deck => "deck",
            Family::Xbox => "xbox",
            Family::PlayStation => "playstation",
        }
    }
}

/// Sony's USB vendor id.
pub const SONY: u16 = 0x054c;
/// The Steam Deck's own controller.
pub const DECK_CONTROLLER: (u16, u16) = (0x28de, 0x1205);

/// The glyphs for the pads the launcher sees (`AppState::pads`, each with whether its input is used) on a host
/// that is (`steam_deck`) or is not a Steam Deck, by the mod's rule (`GlyphFamily.decide`): a Sony pad is
/// PlayStation, also one the launcher does not listen to (in Steam's gaming mode it hears Steam's virtual pad and
/// sees the real one behind it); the Deck's own controller, or Steam's virtual pad on a Deck, is the Deck;
/// anything else, and no pad, Xbox.
pub fn family(pads: &[(PadInfo, bool)], steam_deck: bool) -> Family {
    let ids = |p: &PadInfo| (p.vendor.unwrap_or(0), p.product.unwrap_or(0));
    if pads.iter().any(|(p, _)| p.vendor == Some(SONY)) {
        return Family::PlayStation;
    }
    if pads.iter().any(|(p, _)| ids(p) == DECK_CONTROLLER) {
        return Family::Deck;
    }
    if steam_deck
        && pads
            .iter()
            .any(|(p, used)| *used && ids(p) == crate::input::filter::STEAM_VIRTUAL)
    {
        return Family::Deck;
    }
    Family::Xbox
}

/// Opening minus closing parentheses in `s`.
pub fn depth(s: &str) -> i32 {
    s.chars()
        .map(|c| match c {
            '(' => 1,
            ')' => -1,
            _ => 0,
        })
        .sum()
}

/// `text` wrapped to `width` by `measure`, ported from the mod's `PadPicture.wrap`: lines break only between
/// words, and a group in parentheses stays on one line ("wybór / (z powtarzaniem)", never "wybór (z /
/// powtarzaniem)"). A group or word wider than a line is split at its own spaces as a last resort (the tests reject
/// every label that needs it).
pub fn wrap(text: &str, width: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
    let mut units: Vec<String> = Vec::new();
    let mut group: Option<String> = None;
    for w in text.split_whitespace() {
        match group.as_mut() {
            Some(g) => {
                g.push(' ');
                g.push_str(w);
            }
            None if w.starts_with('(') => group = Some(w.to_string()),
            None => units.push(w.to_string()),
        }
        if group.as_deref().is_some_and(|g| depth(g) <= 0) {
            units.extend(group.take());
        }
    }
    units.extend(group);
    let mut lines = Vec::new();
    let mut cur = String::new();
    for u in units {
        let next = if cur.is_empty() {
            u.clone()
        } else {
            format!("{cur} {u}")
        };
        if measure(&next) <= width {
            cur = next;
            continue;
        }
        if !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
        }
        if measure(&u) <= width || !u.contains(' ') {
            cur = u;
            continue;
        }
        for w in u.split(' ') {
            let n = if cur.is_empty() {
                w.to_string()
            } else {
                format!("{cur} {w}")
            };
            if !cur.is_empty() && measure(&n) > width {
                lines.push(std::mem::replace(&mut cur, w.to_string()));
            } else {
                cur = n;
            }
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// The embedded Regular face (the labels' weight, `theme::CAPTION`).
static FACE: LazyLock<Option<ttf_parser::Face<'static>>> =
    LazyLock::new(|| ttf_parser::Face::parse(crate::theme::FONTS[0], 0).ok());

/// The width of `s` in em of the embedded Regular face: the sum of its letters' advances (kerning only ever
/// narrows a line, so this never under-measures by much; the layout test checks the drawn lines). A letter the
/// font lacks counts as one em.
pub fn em_width(s: &str) -> f32 {
    let Some(face) = FACE.as_ref() else {
        return s.chars().count() as f32;
    };
    let em = f32::from(face.units_per_em());
    s.chars()
        .map(|c| {
            (face.glyph_index(c))
                .and_then(|g| face.glyph_hor_advance(g))
                .map_or(1.0, |a| f32::from(a) / em)
        })
        .sum()
}

/// Whether the embedded font has every letter of `s`.
pub fn has_glyphs(s: &str) -> bool {
    FACE.as_ref()
        .is_some_and(|f| s.chars().all(|c| c == ' ' || f.glyph_index(c).is_some()))
}

/// A label's lines as the launcher draws them: its words wrapped to its box (one rem letters).
pub fn label_lines(label: &Label, lang: Lang, voice_chat: bool) -> Vec<String> {
    wrap(
        label.words(lang, voice_chat),
        label.w as f32 / PX_PER_REM,
        em_width,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad_info(vendor: u16, product: u16) -> PadInfo {
        PadInfo {
            name: "pad".into(),
            vendor: Some(vendor),
            product: Some(product),
        }
    }

    #[test]
    fn the_mods_wrap_examples_hold() {
        // PadPictureTest's vectors, with the launcher's measure.
        let w = em_width("(z powtarzaniem)");
        assert_eq!(
            wrap("wybór (z powtarzaniem)", w, em_width),
            ["wybór", "(z powtarzaniem)"]
        );
        assert_eq!(wrap("a (b c)", 200.0, em_width), ["a (b c)"]);
        let w = em_width("ekwipunek /") + 0.1;
        assert_eq!(
            wrap("ekwipunek / crafting", w, em_width),
            ["ekwipunek /", "crafting"]
        );
        // A group never breaks while it fits a line, even where its words would fill the first.
        let lines = wrap(
            "wybór (z powtarzaniem)",
            em_width("(z powtarzaniem)"),
            em_width,
        );
        assert!(lines.iter().all(|l| depth(l) == 0), "{lines:?}");
        // Last resort: a group wider than a line is split at its spaces.
        assert_eq!(
            wrap("(aaaa bbbb)", 3.0, |s| s.len() as f32 / 2.0),
            ["(aaaa", "bbbb)"]
        );
    }

    #[test]
    fn pad_json_reads_and_names_every_picture_embedded_at_its_size() {
        let pad = pad().expect("pad.json reads");
        assert_eq!(pad.views.len(), VIEWS);
        assert_eq!(
            pad.families,
            [Family::Deck, Family::Xbox, Family::PlayStation].map(Family::key)
        );
        let mut named = 0;
        for view in &pad.views {
            assert!(
                view.pictures.iter().any(|p| p.layout == LAYOUT),
                "{}",
                view.id
            );
            for picture in &view.pictures {
                for family in &pad.families {
                    let file = &picture.files[family];
                    let (_, bytes) = PNGS.iter().find(|(n, _)| n == file).expect(file);
                    let img = image::load_from_memory(bytes).unwrap();
                    assert_eq!(
                        (img.width(), img.height()),
                        (pad.width, pad.height),
                        "{file}"
                    );
                    assert!(super::image(file).is_some(), "{file}");
                    named += 1;
                }
            }
        }
        assert_eq!(named, PNGS.len());
        assert_eq!(pad.layout_line(LAYOUT, Lang::Pl), "Układ: domyślny");
        assert_eq!(pad.layout_line(LAYOUT, Lang::En), "Layout: default");
    }

    /// Every label of every view and layout, in both languages and with and without Simple Voice Chat, wraps into
    /// at most `lines` lines that fit its box, no line breaks a parenthesis group, every letter is in the font, and
    /// two lines fit between two slots on the same side.
    #[test]
    fn every_label_fits_its_box_whole_groups_only() {
        let pad = pad().unwrap();
        for view in &pad.views {
            for picture in &view.pictures {
                for label in &picture.labels {
                    let at = format!("{} {} {}", view.id, picture.layout, label.control);
                    let width = label.w as f32 / PX_PER_REM;
                    for lang in [Lang::Pl, Lang::En] {
                        for voice in [false, true] {
                            let words = label.words(lang, voice);
                            assert!(has_glyphs(words), "{at}: {words}");
                            let lines = label_lines(label, lang, voice);
                            assert!(
                                !lines.is_empty() && lines.len() <= pad.lines,
                                "{at}: {lines:?}"
                            );
                            for l in &lines {
                                assert!(em_width(l) <= width, "{at}: {l} wider than {width}");
                                assert_eq!(depth(l), 0, "{at}: a group broken in {lines:?}");
                            }
                        }
                    }
                    assert!(label.x + label.w <= pad.width && label.y + label.h <= pad.height);
                }
                // Same-side neighbours are far enough apart for two lines each.
                for side in [Align::Left, Align::Right] {
                    let mut ys: Vec<u32> = (picture.labels.iter())
                        .filter(|l| l.align == side)
                        .map(|l| l.y)
                        .collect();
                    ys.sort_unstable();
                    for pair in ys.windows(2) {
                        let gap = (pair[1] - pair[0]) as f32 / PX_PER_REM;
                        assert!(gap >= pad.lines as f32 * LABEL_LINE, "{}: {ys:?}", view.id);
                    }
                }
            }
        }
        // The voice-chat variant is D-pad left's in game.
        let game = pad.picture(0, LAYOUT).unwrap();
        let left = game
            .labels
            .iter()
            .find(|l| l.with_voice_chat.is_some())
            .unwrap();
        assert_eq!(left.control, "D-pad left");
        assert_ne!(left.words(Lang::Pl, true), left.words(Lang::Pl, false));
    }

    #[test]
    fn glyphs_follow_the_pad() {
        let sony = (pad_info(SONY, 0x0ce6), true);
        let xbox = (pad_info(0x045e, 0x0b12), true);
        let deck = (pad_info(0x28de, 0x1205), false);
        let steam = (pad_info(0x28de, 0x11ff), true);
        let unused = |(p, _): (PadInfo, bool)| (p, false);
        for (pads, steam_deck, want) in [
            (vec![], false, Family::Xbox),
            (vec![], true, Family::Xbox),
            (vec![xbox.clone()], false, Family::Xbox),
            (vec![sony.clone()], false, Family::PlayStation),
            // Gaming mode: Steam's virtual pad is heard, the DualSense behind it only seen.
            (
                vec![steam.clone(), unused(sony.clone())],
                false,
                Family::PlayStation,
            ),
            (vec![steam.clone(), deck.clone()], true, Family::Deck),
            (vec![steam.clone()], true, Family::Deck),
            (vec![steam.clone()], false, Family::Xbox),
            (
                vec![steam.clone(), unused(xbox.clone())],
                false,
                Family::Xbox,
            ),
        ] {
            assert_eq!(
                family(&pads, steam_deck),
                want,
                "{pads:?} deck={steam_deck}"
            );
        }
    }
}
