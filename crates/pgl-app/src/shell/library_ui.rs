//! The shell screens of the features to come (`crate::library`), drawn from the reducer's rows.
//!
//! One rule keeps the scroll right: the scrolled list has exactly one child per focus row (the
//! tabs, each entry with its buttons, a row of cards, the way back), so `keep_focus_in_view`
//! scrolls to the focused row by its index. What is not a focus row (the sample-data line, a
//! preview) stands outside the list; a loading, empty or failed message stands in the way
//! back's child, above „Wstecz”.

use gpui::{
    AnyElement, Context, Div, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, StyledImage as _, div,
    prelude::FluentBuilder as _, px, rems, rgb,
};

use super::Shell;
use crate::focus::FocusId;
use crate::i18n::{Lang, Str, t};
use crate::library::{self, GameMode, LibraryState, Loader, ModsTab, Page, SkinModel, ids as lid};
use crate::state::{Msg, ids};
use crate::theme::{self, TextStyleExt as _, Tone, space};
use crate::ui::brand;
use crate::ui::screens::{account, settings};
use crate::ui::widgets::{self, Notice, RowText};

/// The width of the list beside a preview, in rem.
const LIST_BESIDE_REM: f32 = 44.0;
/// The narrowest a list beside a preview gets before the preview gives way, in rem.
const LIST_BESIDE_MIN_REM: f32 = 34.0;
/// The narrowest an entry gets beside its buttons (rem); narrower, the buttons go under it.
const ROW_MAIN_MIN_REM: f32 = 24.0;
/// The same for a server or a world, whose entry holds its name and its ping or size.
const NAMED_ROW_MAIN_MIN_REM: f32 = 32.0;
/// The gap between a list and its preview (`space(8)`), in rem.
const BESIDE_GAP_REM: f32 = 2.0;
/// The smallest share of its width the split preview shrinks to beside the list; less room, and it goes under.
const PREVIEW_MIN_SHARE: f32 = 0.6;
/// The rows a list keeps (rem) with its preview under it; the body's net scrolls the rest.
pub(super) const STACKED_LIST_MIN_REM: f32 = 10.0;
/// A search hit's icon.
const ICON_REM: f32 = 3.0;
/// Our gamepad mod's name, the same in both languages.
const PAD_NAME: &str = "Playergency Pad";
use library::skin3d::PICTURE_REM as SKIN_PICTURE_REM;
/// The debug selector of the skin preview (the picture with its name).
pub const SKIN_PREVIEW: &str = "skin-preview";
/// The width of Skórka's preview panel, in rem: the picture and its lines (the longest, how to turn it, on one line
/// in both languages). Fixed, so the panel and the list beside it stand where they are whatever skin or cape is
/// named in it.
pub const SKIN_PREVIEW_REM: f32 = 24.0;
/// The debug selector of the preview's line that names the cape on the figure.
pub const SKIN_PREVIEW_CAPE: &str = "skin-preview-cape";
/// A slider card's least width (with the gap), in rem; its picture's height is Home's.
const SLIDE_REM: f32 = 16.0;
/// The margin a scrolling slider keeps on each side for its arrow, in rem.
const SLIDER_ARROW_REM: f32 = 2.0;
/// A text card's chip: one caption line and its outline, in rem.
const SLIDE_CHIP_REM: f32 = 1.6;
use crate::ui::screens::home::SLIDE_PICTURE_REM;
/// The debug selector of a packs slider.
pub const SLIDER: &str = "packs-slider";
/// How far the wheel scrolls (logical pixels; a line counts this much) for the strip to step one card.
const SLIDER_WHEEL_STEP_PX: f32 = 40.0;

/// The debug selector of slider card `i`'s „…” (audit item 10).
pub fn slide_menu(i: usize) -> String {
    format!("slide-menu-{i}")
}
/// The Library page's scrolled list.
pub const LIBRARY_LIST: &str = "library-list";
/// The width of the split-screen preview, in rem (16:9).
const SPLIT_PREVIEW_REM: f32 = 24.0;
/// A modpack page's picture and description beside its versions.
const PACK_PREVIEW_REM: f32 = 20.0;
/// „Zrzuty ekranu”'s big picture beside the list (16:9).
const SHOT_PREVIEW_REM: f32 = 28.0;
/// The modpack page's preview (tests find it).
pub const PACK_PREVIEW: &str = "pack-preview";
/// „Pobierz ręcznie”: the focused file's QR code beside the list (scanned from the sofa), its address under it.
const MANUAL_PREVIEW_REM: f32 = 16.0;
pub const MANUAL_PREVIEW: &str = "manual-preview";

/// The room of a button with `label`, empty: a row without that button keeps its other buttons in line with its
/// neighbours'. Drawn as the button is, unseen, and nothing in it acts.
fn empty_slot(label: &str) -> AnyElement {
    div()
        .flex_none()
        .opacity(0.0)
        .child(widgets::button(
            FocusId::new("empty-slot"),
            false,
            label.to_string(),
        ))
        .into_any_element()
}

fn caption(text: impl Into<SharedString>) -> Div {
    div()
        .text(theme::CAPTION)
        .text_color(rgb(theme::MUTED))
        .child(text.into())
}

pub(super) fn mode_name(mode: GameMode) -> Str {
    match mode {
        GameMode::Survival => Str::ModeSurvival,
        GameMode::Creative => Str::ModeCreative,
        GameMode::Adventure => Str::ModeAdventure,
        GameMode::Hardcore => Str::ModeHardcore,
        GameMode::Spectator => Str::ModeSpectator,
    }
}

/// A loader as Modrinth's data names it („neoforge”, „fabric”) the way the rest of the launcher writes it
/// („NeoForge”, „Fabric”; audit item 17); one the launcher does not know keeps its word, capitalised.
pub(super) fn loader_word(word: &str) -> String {
    match word.to_ascii_lowercase().as_str() {
        "fabric" => "Fabric".into(),
        "quilt" => "Quilt".into(),
        "neoforge" => "NeoForge".into(),
        "forge" => "Forge".into(),
        "liteloader" => "LiteLoader".into(),
        "minecraft" | "vanilla" => "Vanilla".into(),
        _ => {
            let mut chars = word.chars();
            chars
                .next()
                .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
        }
    }
}

/// Modrinth's loader words, as [`loader_word`] writes each, joined.
fn loader_words(words: &[String]) -> String {
    words
        .iter()
        .map(|w| loader_word(w))
        .collect::<Vec<_>>()
        .join(", ")
}

fn loader_name(loader: Loader) -> &'static str {
    match loader {
        Loader::Vanilla => "Vanilla",
        Loader::Fabric => "Fabric",
        Loader::Quilt => "Quilt",
        Loader::NeoForge => "NeoForge",
        Loader::LegacyFabric => "Legacy Fabric",
        Loader::Babric => "Babric",
        Loader::Forge => "Forge",
    }
}

/// A loader's name in its own colour (`theme::LOADER_*`, from its logo).
pub(super) fn loader_tone(loader: Loader) -> Tone {
    Tone::Meta(match loader {
        Loader::Vanilla => theme::LOADER_VANILLA,
        Loader::Fabric => theme::LOADER_FABRIC,
        Loader::Quilt => theme::LOADER_QUILT,
        Loader::NeoForge => theme::LOADER_NEOFORGE,
        Loader::LegacyFabric => theme::LOADER_LEGACY_FABRIC,
        Loader::Babric => theme::LOADER_BABRIC,
        Loader::Forge => theme::LOADER_FORGE,
    })
}

/// [`loader_name`] of a game: „NeoForge beta” where its NeoForge is a beta (26.4's pin, and any
/// beta a game of another version got from NeoForge's maven).
fn loader_label(inst: &library::Instance) -> String {
    match inst.loader {
        Loader::NeoForge if inst.neoforge_beta || library::neoforge_beta(&inst.minecraft) => {
            "NeoForge beta".to_string()
        }
        other => loader_name(other).to_string(),
    }
}

/// A world's size: `312 MB`, `1,4 GB` (`1.4 GB` in English).
pub(super) fn size(lang: Lang, mb: u32) -> String {
    if mb < 1000 {
        return format!("{mb}\u{a0}MB");
    }
    let gb = format!("{:.1}", f64::from(mb) / 1000.0);
    let gb = match lang {
        Lang::Pl => gb.replace('.', ","),
        Lang::En => gb,
    };
    format!("{gb}\u{a0}GB")
}

/// A published day (`2026-09-24`, as the sources give it) as the language writes it: `24.09.2026`, `24 Sep 2026`;
/// anything else as it came.
/// A file's time, `YYYY-MM-DD HH:MM`, with its date as [`date`] writes it (backups, screenshots); odd input unchanged.
pub(super) fn stamp(lang: Lang, made: &str) -> String {
    match made.split_once(' ') {
        Some((day, time)) => format!("{} {time}", date(lang, day)),
        None => date(lang, made),
    }
}

pub(super) fn date(lang: Lang, iso: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut parts = iso.splitn(3, '-');
    let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) else {
        return iso.to_string();
    };
    let month = m.parse::<usize>().ok().filter(|m| (1..=12).contains(m));
    let ok = y.len() == 4
        && m.len() == 2
        && d.len() == 2
        && (y.chars().chain(d.chars())).all(|c| c.is_ascii_digit())
        && month.is_some();
    match (ok, month, lang) {
        (true, Some(_), Lang::Pl) => format!("{d}.{m}.{y}"),
        (true, Some(m), Lang::En) => format!("{} {} {y}", d.trim_start_matches('0'), MONTHS[m - 1]),
        _ => iso.to_string(),
    }
}

/// Downloads, by size: under 1000 the exact number with its Polish plural (`1 pobranie`, `2 pobrania`, `5 pobrań`,
/// `22 pobrania`, `112 pobrań`), thousands `12,3 tys. pobrań`, millions `1,2 mln pobrań`; English `742 downloads`,
/// `12.3K downloads`, `1.2M downloads`. Never `0,0 mln`: a round-up to 1000 thousand is a million.
pub(super) fn downloads(lang: Lang, n: u64) -> String {
    // One decimal, rounded half up, in integer tenths of `unit`.
    let tenths = |unit: u64| (n * 10 + unit / 2) / unit;
    if n < 1000 {
        let word = match (n % 10, n % 100) {
            _ if n == 1 => "pobranie",
            (2..=4, d) if !(12..=14).contains(&d) => "pobrania",
            _ => "pobrań",
        };
        return match lang {
            Lang::Pl => format!("{n}\u{a0}{word}"),
            Lang::En if n == 1 => "1 download".to_string(),
            Lang::En => format!("{n} downloads"),
        };
    }
    // 999 950 and up rounds to a million, never „1000,0 tys.”.
    let (value, pl_unit, en_unit) = if n < 999_950 {
        (tenths(1000), "tys.", "K")
    } else {
        (tenths(1_000_000), "mln", "M")
    };
    let (whole, frac) = (value / 10, value % 10);
    match lang {
        Lang::Pl => format!("{whole},{frac}\u{a0}{pl_unit} pobrań"),
        Lang::En => format!("{whole}.{frac}{en_unit} downloads"),
    }
}

/// When a world was last played: `dziś`, `wczoraj`, `3 dni temu`, or never.
pub(super) fn played(lang: Lang, days: Option<u32>) -> String {
    match (lang, days) {
        (_, None) => t(lang, Str::LibNeverPlayed).to_string(),
        (Lang::Pl, Some(0)) => "dziś".into(),
        (Lang::Pl, Some(1)) => "wczoraj".into(),
        (Lang::Pl, Some(n)) => format!("{n}\u{a0}dni temu"),
        (Lang::En, Some(0)) => "today".into(),
        (Lang::En, Some(1)) => "yesterday".into(),
        (Lang::En, Some(n)) => format!("{n}\u{a0}days ago"),
    }
}

/// A question's text with its `{}` filled in order.
pub(super) fn fill(template: &str, parts: &[&str]) -> String {
    let mut out = String::new();
    let mut parts = parts.iter();
    let mut rest = template;
    while let Some(at) = rest.find("{}") {
        out.push_str(&rest[..at]);
        out.push_str(parts.next().copied().unwrap_or(""));
        rest = &rest[at + 2..];
    }
    out.push_str(rest);
    out
}

/// How far an install is, as Mody and the pack tiles say it.
pub(super) fn progress_text(lang: Lang, p: &library::ModProgress) -> String {
    if p.total == 0 {
        return t(lang, Str::LibPreparing).to_string();
    }
    let done = (p.done + 1).min(p.total).to_string();
    fill(t(lang, Str::LibInstalling), &[&done, &p.total.to_string()])
}

/// The heading, the text and the verb of „Tak” of a shell screen's question.
/// The label of a question's way out: „Anuluj”, or „Zamknij” where nothing can be done (a refused import: there is
/// nothing to cancel).
pub(super) fn cancel_label(c: &library::Confirm) -> Str {
    match c {
        library::Confirm::Import(info) if info.refused.is_some() => Str::Close,
        _ => Str::Cancel,
    }
}

pub(super) fn confirm_text(lang: Lang, c: &library::Confirm) -> (Notice, Str, String, Str) {
    use library::Confirm;
    match c {
        Confirm::RemoveMod(info) => {
            let mut text = fill(t(lang, Str::LibRemoveModText), &[&info.name]);
            if !info.needed_by.is_empty() {
                text.push_str(&format!(
                    "\n{} {}",
                    t(lang, Str::LibRemoveNeededBy),
                    info.needed_by.join(", ")
                ));
            }
            if !info.orphans.is_empty() {
                text.push_str(&format!(
                    "\n{} {}",
                    t(lang, Str::LibRemoveOrphans),
                    info.orphans.join(", ")
                ));
            }
            (
                Notice::Warning,
                Str::LibRemoveModTitle,
                text,
                Str::LibRemove,
            )
        }
        Confirm::Install(plan) => {
            let lines = |items: &[library::PlanLine]| -> String {
                (items.iter())
                    .map(|l| {
                        let dep = if l.dependency {
                            format!(" ({})", t(lang, Str::LibPlanDependency))
                        } else {
                            String::new()
                        };
                        format!("\n  • {} {}{dep}", l.name, l.version)
                    })
                    .collect()
            };
            let mut text = format!("„{}”", plan.name);
            if plan.blocked() {
                text.push_str(&format!("\n{}", t(lang, Str::LibPlanBlocked)));
                for p in &plan.problems {
                    text.push_str(&format!("\n  • {p}"));
                }
                return (Notice::Error, Str::LibPlanTitle, text, Str::VerbInstall);
            }
            text.push_str(&format!(
                "\n{}{}",
                t(lang, Str::LibPlanAdds),
                lines(&plan.items)
            ));
            if !plan.already.is_empty() {
                text.push_str(&format!(
                    "\n{} {}",
                    t(lang, Str::LibPlanAlready),
                    plan.already.join(", ")
                ));
            }
            if let Some(offer) = &plan.offer {
                text.push_str(&format!("\n{}{}", t(lang, Str::LibPlanIris), lines(offer)));
            }
            (Notice::Info, Str::LibPlanTitle, text, Str::VerbInstall)
        }
        Confirm::InstallModpack {
            project,
            title,
            version,
        } => {
            use crate::library::addgame::PackSource;
            let from = match crate::library::packsrc::split(project).0 {
                PackSource::Modrinth => "Modrinth",
                PackSource::CurseForge => "CurseForge",
                PackSource::AtLauncher => "ATLauncher",
            };
            (
                Notice::Info,
                Str::LibPackInstallTitle,
                fill(
                    t(lang, Str::LibPackInstallText),
                    &[title, &version.number, &version.minecraft.join(", "), from],
                ),
                Str::VerbInstall,
            )
        }
        Confirm::Import(info) => {
            let mc = (info.minecraft.as_deref())
                .unwrap_or_else(|| t(lang, Str::LibImportUnknownVersion));
            let what = if info.refused.is_some() {
                Str::LibImportRefusedText
            } else {
                Str::LibImportText
            };
            let text = fill(
                t(lang, what),
                &[info.what.get(lang), &info.name, mc, info.loader.get(lang)],
            );
            match &info.refused {
                Some(why) => (
                    Notice::Error,
                    Str::LibImportRefusedTitle,
                    format!("{text}\n{}", why.get(lang)),
                    Str::LibImport,
                ),
                None => {
                    let text = match &info.note {
                        Some(note) => format!("{text}\n{}", note.get(lang)),
                        None => text,
                    };
                    (Notice::Info, Str::LibImportTitle, text, Str::LibImport)
                }
            }
        }
        Confirm::UpdateModpack {
            name,
            version,
            moves: Some(moves),
            stay,
            ..
        } => {
            let (from, to) = &**moves;
            let number = pack_number(&version.number);
            let mut text = fill(
                t(lang, Str::LibUpdatePackMoveText),
                &[name.get(lang), &number, from, to, from, from],
            );
            if let Some(stay) = stay {
                text.push('\n');
                text.push_str(&fill(
                    t(lang, Str::LibUpdatePackStayText),
                    &[&pack_number(&stay.number), from],
                ));
            }
            (
                Notice::Warning,
                Str::LibUpdatePackMoveTitle,
                text,
                Str::LibUpdatePack,
            )
        }
        Confirm::UpdateModpack { name, version, .. } => (
            Notice::Info,
            Str::LibUpdatePackTitle,
            fill(
                t(lang, Str::LibUpdatePackText),
                &[name.get(lang), &version.number],
            ),
            Str::LibUpdatePack,
        ),
        Confirm::Export { name, .. } => (
            Notice::Info,
            Str::LibExportTitle,
            fill(t(lang, Str::LibExportText), &[name.get(lang)]),
            Str::LibExportVerb,
        ),
        Confirm::InstallPack(pack) => (
            Notice::Info,
            Str::LibPackTitle,
            pack_contents(lang, pack, library::packs::host_ram_mb()),
            Str::LibPackAdd,
        ),
        Confirm::RemoveInstance {
            name, ready: true, ..
        } => (
            Notice::Warning,
            Str::LibUninstallTitle,
            fill(t(lang, Str::LibUninstallText), &[name.get(lang)]),
            Str::LibUninstall,
        ),
        Confirm::NewPackWithWorld {
            name, minecraft, ..
        } => (
            Notice::Info,
            Str::LibKeptNewPackTitle,
            fill(
                t(lang, Str::LibKeptNewPackText),
                &[minecraft.as_str(), name.as_str(), minecraft.as_str()],
            ),
            Str::LibKeptNewPack,
        ),
        Confirm::Duplicate { name, .. } => (
            Notice::Info,
            Str::LibDuplicateTitle,
            fill(t(lang, Str::LibDuplicateText), &[name.get(lang)]),
            Str::LibDuplicate,
        ),
        Confirm::RemoveInstance { name, .. } => (
            Notice::Warning,
            Str::LibInstanceRemoveTitle,
            fill(t(lang, Str::LibInstanceRemoveText), &[name.get(lang)]),
            Str::LibRemove,
        ),
        Confirm::RemoveServer { name, .. } => (
            Notice::Warning,
            Str::LibRemoveServerTitle,
            fill(t(lang, Str::LibRemoveServerText), &[name]),
            Str::LibRemove,
        ),
        Confirm::LoaderPick { warn, .. } => (
            Notice::Warning,
            Str::LibLoaderPickTitle,
            warn.get(lang).to_string(),
            Str::LibLoaderChange,
        ),
        Confirm::DeleteShot { name } => (
            Notice::Warning,
            Str::LibDeleteShotTitle,
            fill(t(lang, Str::LibDeleteShotText), &[name]),
            Str::LibRemove,
        ),
        Confirm::DeleteBackup { name, .. } => (
            Notice::Warning,
            Str::LibDeleteBackupTitle,
            fill(t(lang, Str::LibDeleteBackupText), &[name]),
            Str::LibRemove,
        ),
        Confirm::DeleteWorld { name, .. } => (
            Notice::Warning,
            Str::LibDeleteWorldTitle,
            fill(t(lang, Str::LibDeleteWorldText), &[name]),
            Str::LibRemove,
        ),
        Confirm::OlderTarget { moving, .. } => (
            Notice::Warning,
            Str::LibOlderTitle,
            t(lang, Str::LibOlderText).to_string(),
            if *moving { Str::LibMove } else { Str::LibCopy },
        ),
        Confirm::WorldThere {
            world,
            game,
            moving,
            fit,
            from,
            to,
            ..
        } => {
            let mut text = fill(t(lang, Str::LibThereText), &[world, game.get(lang)]);
            // A move to a newer or unknown game still says what that means.
            match fit {
                library::TargetFit::Newer if *moving => text.push_str(&format!(
                    "\n{}",
                    fill(t(lang, Str::LibUpgradeText), &[to, world, from])
                )),
                library::TargetFit::Unknown => {
                    text.push_str(&format!("\n{}", t(lang, Str::LibOlderText)))
                }
                _ => {}
            }
            (
                Notice::Info,
                Str::LibThereTitle,
                text,
                if *moving {
                    Str::LibMoveBeside
                } else {
                    Str::LibCopyBeside
                },
            )
        }
        Confirm::UpgradeTarget {
            world, from, to, ..
        } => (
            Notice::Warning,
            Str::LibUpgradeTitle,
            fill(t(lang, Str::LibUpgradeText), &[to, world, from]),
            Str::LibMove,
        ),
    }
}

/// The test name of slider card `i`'s Graj or Zainstaluj (it must stay inside its card).
pub(super) fn slide_pill(i: usize) -> String {
    format!("slide-pill-{i}")
}

/// The test name of slider card `i`'s title (the pack's name).
pub(super) fn slide_title(i: usize) -> String {
    format!("slide-title-{i}")
}

/// The text card of slider card `i` (packs v2: its line and chips where no shot is).
pub(super) fn slide_text(i: usize) -> String {
    format!("slide-text-{i}")
}

/// A game version as a card's second line names it („Minecraft 26.3”); empty when unknown. The one
/// place that will say „Beta 1.7.3” for the old ids.
pub(super) fn version_line(minecraft: &str) -> String {
    match minecraft {
        "" => String::new(),
        v => format!("Minecraft\u{a0}{v}"),
    }
}

/// A game version with its „Najnowsza” as one text (a line, a screen reader's label): `Minecraft 26.4 · Najnowsza`.
pub(super) fn version_text(lang: Lang, v: &library::ShownVersion) -> String {
    match version_line(&v.minecraft) {
        line if line.is_empty() || !v.latest => line,
        line => format!("{line} · {}", t(lang, Str::LibLatest)),
    }
}

/// The „Najnowsza” mark beside a ready pack's version (our packs always follow the newest
/// Minecraft): a small outlined chip in the live colour, never cut.
pub(super) fn latest_chip(lang: Lang) -> Div {
    div()
        .debug_selector(|| LATEST_MARK.into())
        .flex_none()
        .px(space(2))
        .rounded(theme::radius())
        .border(theme::thin())
        .border_color(rgb(theme::LIVE))
        .text(theme::CAPTION)
        .text_color(rgb(theme::LIVE))
        .whitespace_nowrap()
        .child(t(lang, Str::LibLatest))
}

/// The debug selector of a „Najnowsza” mark.
pub const LATEST_MARK: &str = "latest-mark";

/// What installing a ready pack adds, as its confirmation says it: our mods first („Od
/// Playergency”: the pad mod where it runs, the split-screen mod's slot in preparation, as Mody's
/// „Od Playergency” row of a player's own game has them), then the pack's Modrinth projects on one
/// wrapped line, a beta marked („beta”). One line each, so a pack of twenty fits the dialog at the
/// Deck's size.
pub(super) fn pack_contents(lang: Lang, pack: &library::Modpack, ram_mb: u64) -> String {
    let mut text = fill(t(lang, Str::LibPackText), &[pack.title.get(lang)]);
    // Najlepsza grafika below 12 GB: 16 GB recommended, Płynne shadery suggested.
    if library::packs::short_of_ram(&pack.id, ram_mb) {
        text.push_str(&format!("\n{}", t(lang, Str::LibRamAsk)));
    }
    // A VR pack: no pad mod and no split screen (Vivecraft binds the VR controllers); it says what it needs instead.
    let ours =
        !pack.vr && pack.loader == Loader::Fabric && pgl_core::pad::fits_minecraft(&pack.minecraft);
    if pack.vr {
        text.push_str(&format!("\n{}", t(lang, Str::LibVrPackNote)));
    }
    if ours {
        text.push_str(&format!(
            "\n{}: Playergency Pad · {}",
            t(lang, Str::LibFromUs),
            t(lang, Str::LibSplit)
        ));
    }
    let names: Vec<String> = (pack.items.iter())
        .map(|i| {
            if i.beta {
                format!("{} (beta)", i.name)
            } else {
                i.name.clone()
            }
        })
        .collect();
    text.push_str(&format!(
        "\n{}: {}",
        t(lang, Str::LibFromModrinth),
        names.join(", ")
    ));
    text
}

fn mods_count(lang: Lang, n: u32) -> String {
    library::count(lang, n, ["mod", "mody", "modów"], ["mod", "mods"])
}

/// An instance's line: its version and loader, its mods and when it was last played.
pub(super) fn instance_line(
    lang: Lang,
    inst: &library::Instance,
    version: &library::ShownVersion,
    now: u64,
) -> String {
    if inst.retired_note {
        return t(lang, Str::LibRetiredPack).to_string();
    }
    if let Some(note) = &inst.moved_note {
        return note.get(lang).to_string();
    }
    if inst.minecraft.is_empty() {
        return t(lang, Str::LibNotMade).to_string();
    }
    format!(
        "{} · {}",
        version_text(lang, version),
        card_line(lang, inst, now)
    )
}

/// [`instance_line`] in parts: the version plain, „Najnowsza” in the OK green, then [`card_line_rich`]'s parts.
pub(super) fn instance_line_rich(
    lang: Lang,
    inst: &library::Instance,
    version: &library::ShownVersion,
    now: u64,
) -> widgets::Rich {
    if inst.retired_note || inst.moved_note.is_some() || inst.minecraft.is_empty() {
        return instance_line(lang, inst, version, now).into();
    }
    let mut out = widgets::Rich::new().then(version_line(&version.minecraft), Tone::Plain);
    if version.latest && !version.minecraft.is_empty() {
        out = out.then(t(lang, Str::LibLatest), Tone::Ok);
    }
    let rest = card_line_rich(lang, inst, now);
    let at = out.text.len() + if out.text.is_empty() { 0 } else { " · ".len() };
    out = out.then(&rest.text, Tone::Plain);
    out.tones
        .extend((rest.tones.into_iter()).map(|(r, tone)| (r.start + at..r.end + at, tone)));
    out
}

/// A Biblioteka card's line: the loader, the mods and when it was last played, one line; the card says its version
/// on the line under it (audit item 6: „Minecraft 26.3” was written twice and the line wrapped).
pub(super) fn card_line(lang: Lang, inst: &library::Instance, now: u64) -> String {
    card_line_rich(lang, inst, now).text
}

/// [`card_line`] in parts: the loader in its colour, the mod count in the count colour, the date plain.
pub(super) fn card_line_rich(lang: Lang, inst: &library::Instance, now: u64) -> widgets::Rich {
    if inst.retired_note || inst.moved_note.is_some() || inst.minecraft.is_empty() {
        return instance_line(lang, inst, &Default::default(), now).into();
    }
    let days = inst
        .last_played
        .map(|at| u32::try_from(now.saturating_sub(at) / 86_400).unwrap_or(u32::MAX));
    widgets::Rich::new()
        .then(loader_label(inst), loader_tone(inst.loader))
        .then(mods_count(lang, inst.mods), Tone::Meta(theme::META_COUNT))
        .then(played(lang, days), Tone::Plain)
}

/// A pack version's number as a label shows it: a long one (CurseForge's file names) cut with „…”.
pub fn pack_number(number: &str) -> String {
    const MAX: usize = 24;
    if number.chars().count() <= MAX {
        return number.to_string();
    }
    let cut: String = number.chars().take(MAX - 1).collect();
    format!("{}…", cut.trim_end())
}

/// Edytuj's „Aktualizuj paczkę” with what it leads to: the pack's version, and the Minecraft versions when the game
/// moves („Aktualizuj paczkę do 2.0 (Minecraft 26.3 → 26.4)”).
pub fn pack_update_label(lang: Lang, from: &str, update: &library::addgame::PackUpdate) -> String {
    let number = pack_number(&update.version.number);
    match &update.minecraft {
        Some(to) => fill(t(lang, Str::LibUpdatePackToMoving), &[&number, from, to]),
        None => fill(t(lang, Str::LibUpdatePackTo), &[&number]),
    }
}

/// The debug selector of a tile's „Aktualizacja” mark.
pub const PACK_UPDATE_MARK: &str = "lib-pack-update-mark";

/// The mark on a game whose pack has a newer version: in the attention colour, the one emphasis of its name's line.
pub(super) fn pack_update_chip(lang: Lang) -> Div {
    div()
        .debug_selector(|| PACK_UPDATE_MARK.into())
        .flex_none()
        .px(space(2))
        .rounded(theme::radius())
        .border(theme::thin())
        .border_color(rgb(theme::TEXT_WARN))
        .text(theme::CAPTION)
        .text_color(rgb(theme::TEXT_WARN))
        .whitespace_nowrap()
        .child(t(lang, Str::LibPackUpdateMark))
}

/// Now, in Unix seconds (an instance's last game is measured from it).
fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The debug selectors of Biblioteka's Polecamy, its games' list and a tile (`lib_tile`).
pub const LIB_RECOMMENDED: &str = "lib-recommended";
/// The Library's VR section heading (with „Wsparcie VR” on) and its „Potrzebny SteamVR” line.
pub const LIB_VR_SECTION: &str = "lib-vr-section";
pub const LIB_VR_NEEDS_RUNTIME: &str = "lib-vr-needs-runtime";
pub const LIB_GAMES: &str = "lib-games";
/// The heading of the player's games with „Stwórz własną paczkę” and „Dodaj grę” beside it.
pub const LIB_GAMES_HEAD: &str = "lib-games-head";
pub fn lib_tile(i: usize) -> String {
    format!("lib-tile-{i}")
}
/// The Library's tiles in a row.
pub const TILES_PER_ROW: usize = library::TILES_PER_ROW;
/// The window width, in rem, under which a tile's buttons take smaller letters (`Shell::tile_button_text`).
pub const TILE_WORDS_COMPACT_REM: f32 = 60.0;
/// The window width, in rem, under which Home's header drops the lettering for its tabs. With
/// the six tabs (Podzielony ekran, Profil added) the mark, the lettering, the bar
/// and the safe margins take about 92 rem: the Deck's 80 cut the bar off in the release build
/// (no demo badge), Deck shot. A TV at 1920 px (120 rem) keeps the lettering.
pub const HOME_TABS_BRAND_REM: f32 = 96.0;
/// The window width, in rem, under which the bar drops its LB/RB glyphs too.
pub const HOME_TABS_GLYPHS_REM: f32 = 68.0;
/// The room, in rem, under which the tabs not shown become dots (the shown one keeps its name).
pub const HOME_TABS_SHORT_REM: f32 = 48.0;
/// About how wide the header's badge is, in rem, with its gap: bold caption letters (0.62 rem
/// at most each) and its padding. Home's header leaves it this much room.
pub fn badge_rem(text: &str) -> f32 {
    text.chars().count() as f32 * 0.62 + 3.0
}
/// The debug selector of Home's tab bar.
pub const HOME_TABS: &str = "home-tabs";
/// The debug selectors of the bar's LB and RB glyphs.
pub const HOME_TABS_PREV: &str = "home-tabs-prev";
pub const HOME_TABS_NEXT: &str = "home-tabs-next";

impl Shell {
    pub(super) fn lib(&self) -> &LibraryState {
        &self.state.library
    }

    /// Home's tab bar: LB, Graj · Biblioteka · Serwery · Światy · Podzielony ekran · Profil, RB. The tab shown is lit with a bar
    /// under its label; the glyphs say which pad buttons switch them. It stands in the header
    /// after the brand.
    pub(super) fn home_tabs(&self, glyphs: bool, narrow: bool, cx: &mut Context<Self>) -> Div {
        use crate::state::HomeTab;
        let lang = self.state.lang;
        let shown = self.state.home_tab;
        let tabs = HomeTab::ALL.into_iter().map(|tab| {
            let id = ids::home_tab(tab.index());
            let focused = self.focused(id);
            // Lower than a button, to fit the header's line.
            // The narrowest windows: the shown tab by its name, every other one a dot (still
            // focused, clicked and named to a screen reader by its title).
            if narrow && tab != shown {
                let dot = div()
                    .w(rems(0.5))
                    .h(rems(0.5))
                    .rounded(rems(0.25))
                    .bg(rgb(if focused { theme::INK } else { theme::MUTED }));
                let el = widgets::control(id, focused, t(lang, tab.title()).into())
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .w(rems(1.75))
                    .h(rems(1.75))
                    .child(dot);
                return self.wired(el, id, cx);
            }
            // As wide as the label, not a button's least width: six tabs share the header.
            let mut el = widgets::button(id, focused, t(lang, tab.title()))
                .py(rems(0.125))
                .min_w(rems(0.))
                .px(space(if glyphs { 4 } else { 2 }));
            if !glyphs {
                // The narrowest windows: the smaller letters keep six tabs on one line.
                el = el.text(theme::CAPTION);
            }
            if tab == shown {
                el = el.child(
                    div()
                        .absolute()
                        .left(space(4))
                        .right(space(4))
                        .bottom(theme::thin())
                        .h(theme::focus_border())
                        .rounded(theme::thin())
                        .bg(rgb(theme::BRAND)),
                );
            } else if !focused {
                el = el.text_color(rgb(theme::MUTED));
            }
            self.wired(el, id, cx)
        });
        // At an end the glyph that leads nowhere is dimmed; in a narrow window both go.
        let dim =
            |on: bool, glyph: Div| glyphs.then(|| if on { glyph } else { glyph.opacity(0.4) });
        let style = self.state.glyph_style();
        div()
            .debug_selector(|| HOME_TABS.into())
            .flex_none()
            .flex()
            .items_center()
            .gap(space(if glyphs { 3 } else { 1 }))
            .children(dim(
                shown != HomeTab::Play,
                crate::ui::chrome::glyph(crate::input::NavInput::PrevTab, style)
                    .debug_selector(|| HOME_TABS_PREV.into()),
            ))
            .children(tabs)
            .children(dim(
                shown != HomeTab::Profile,
                crate::ui::chrome::glyph(crate::input::NavInput::NextTab, style)
                    .debug_selector(|| HOME_TABS_NEXT.into()),
            ))
    }

    /// Home's Biblioteka: Polecamy, the three ready packs, on top; under it „Twoje
    /// paczki”, every other installed game three to a row, in a list with a visible scrollbar, ending with „Nowa gra”
    /// and „Dodaj grę”. Each tile has Ustaw (its game becomes the one Graj starts) and Edytuj (its menu: Mody, Wersja
    /// gry, Duplikuj, Eksportuj, Usuń); a ready pack not installed has Zainstaluj alone. No Graj here: Graj plays.
    pub(super) fn home_library(&self, cx: &mut Context<Self>) -> Div {
        let lang = self.state.lang;
        let lib = self.lib();
        let n = lib.tiles().len();
        let rec = lib.recommended_count().min(n);
        let heading = |text: Str| {
            div()
                .flex_none()
                .text(theme::HEADING)
                .text_color(rgb(theme::INK))
                .child(t(lang, text))
        };
        let tile_row = |tiles: Vec<usize>, cx: &mut Context<Self>| {
            let empty = TILES_PER_ROW.saturating_sub(tiles.len());
            div()
                .w_full()
                .flex()
                .gap(space(3))
                .children(tiles.into_iter().map(|i| self.library_tile(i, cx)))
                .children((0..empty).map(|_| {
                    // An empty place as wide as a tile (the same padding and outline), so a short row's
                    // tiles line up with a full one's.
                    div()
                        .flex_1()
                        .min_w_0()
                        .p(space(3))
                        .border(theme::thin())
                        .border_color(gpui::transparent_black())
                        .into_any_element()
                }))
                .into_any_element()
        };
        // The whole page scrolls as one (on a TV at 1280x720 a Polecamy pinned under the top bar
        // left too little room): Polecamy, „Twoje paczki” and its rows are children of the one scrolled list.
        // „Wsparcie VR” on: the VR section's heading, with „Potrzebny SteamVR” under it where no runtime was found. It
        // goes on top of the section's first row, or under Polecamy's when the section has no tile (no focus row of
        // its own: the scroll follows the focus rows by index).
        let vr = lib.vr_count().min(n - rec);
        let mut vr_head = lib.vr_section().then(|| {
            div()
                .debug_selector(|| LIB_VR_SECTION.into())
                .w_full()
                .flex()
                .flex_col()
                .gap(space(1))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(space(2))
                        .child(crate::ui::brand::vr_icon(rems(1.5), theme::INK))
                        .child(heading(Str::LibVrSection)),
                )
                .children(lib.vr_needs_runtime().then(|| {
                    div()
                        .debug_selector(|| LIB_VR_NEEDS_RUNTIME.into())
                        .text(theme::BODY)
                        .text_color(rgb(theme::MUTED))
                        .child(t(lang, Str::LibVrNeedsRuntime))
                }))
        });
        let recommended = (rec > 0).then(|| {
            div()
                .debug_selector(|| LIB_RECOMMENDED.into())
                .flex_none()
                .w_full()
                .flex()
                .flex_col()
                .gap(space(2))
                .child(heading(Str::LibRecommended))
                .child(tile_row((0..rec).collect(), cx))
                .children(
                    (vr == 0)
                        .then(|| vr_head.take())
                        .flatten()
                        .map(|h| h.mt(space(3))),
                )
                .into_any_element()
        });
        // One child per focus row below the tab bar (the scroll follows the focused row by its index): Polecamy's
        // row, the VR section's rows (the first under its heading), then the heading of the player's games with Nowa
        // gra and Dodaj grę beside it (review 1.0 item 1: under the last game they were below the fold), then each
        // row of the player's games.
        let vr_tiles: Vec<usize> = (rec..rec + vr).collect();
        let vr_rows: Vec<AnyElement> = (vr_tiles.chunks(TILES_PER_ROW).enumerate())
            .map(|(k, c)| {
                let row = tile_row(c.to_vec(), cx);
                match (k, vr_head.take()) {
                    (0, Some(head)) => div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(space(2))
                        .child(head)
                        .child(row)
                        .into_any_element(),
                    _ => row,
                }
            })
            .collect();
        let others: Vec<usize> = (rec + vr..n).collect();
        let mut rows: Vec<AnyElement> = (others.chunks(TILES_PER_ROW))
            .map(|c| tile_row(c.to_vec(), cx))
            .collect();
        rows.insert(
            0,
            div()
                .debug_selector(|| LIB_GAMES_HEAD.into())
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(space(3))
                .child(heading(Str::LibYourGames).flex_1().min_w_0())
                .child(self.button(lid::NEW_GAME, Str::LibNewGameOpen, cx))
                .child(self.button(lid::ADD_GAME, Str::LibAddGame, cx))
                .into_any_element(),
        );
        let list = div()
            .id(LIB_GAMES)
            .debug_selector(|| LIB_GAMES.into())
            .size_full()
            .flex()
            .flex_col()
            .gap(space(3))
            // Room for the scrollbar beside the tiles.
            .pr(space(5))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(recommended)
            .children(vr_rows)
            .children(rows);
        div()
            .size_full()
            .relative()
            .child(list)
            .child(self.list_mark())
            .children(widgets::scrollbar(&self.scroll, &self.page_free))
    }

    /// Tile `i` of Biblioteka: the pack's or the game's name, its one line (a ready pack's own words, else what the
    /// game is: version, loader, mods, when it was played), the version and „w Graj” on the game Graj starts, then
    /// its buttons.
    fn library_tile(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.state.lang;
        let lib = self.lib();
        let tiles = lib.tiles();
        let game = lib.tile_game(i);
        let pack = match tiles.get(i) {
            Some(library::Tile::Pack(k)) => lib.packs.ready().and_then(|p| p.get(*k)),
            _ => None,
        };
        let (name, line, minecraft) = match (pack, game) {
            (Some(p), _) => (
                p.title.get(lang).to_string(),
                if let Some(note) = (lib.pack_instance(&p.id)).and_then(|g| g.moved_note.as_ref()) {
                    // Just moved to a newer Minecraft version: its first sentence here, the whole note on Światy.
                    let note = note.get(lang);
                    note.split_once(". ")
                        .map_or(note, |(first, _)| first)
                        .to_string()
                        .into()
                } else if library::packs::short_of_ram(&p.id, library::packs::host_ram_mb()) {
                    // The pack wants more memory than this device has: in amber.
                    widgets::Rich::new().push(t(lang, Str::LibRamCard), Tone::Warn)
                } else {
                    p.line.get(lang).into()
                },
                // Our pack is on the newest Minecraft: its game shows that version (the target while its move is
                // pending), marked „Najnowsza”, as the pack not installed does.
                game.map_or_else(
                    || library::ShownVersion {
                        minecraft: p.minecraft.clone(),
                        // A pinned pack (VR on 26.3) is not on the newest version.
                        latest: p.pinned.is_none(),
                        pending: false,
                    },
                    |g| lib.game_version(g),
                ),
            ),
            (None, Some(g)) => {
                let version = lib.game_version(g);
                (
                    g.name.get(lang).to_string(),
                    card_line_rich(lang, g, unix_now()),
                    version,
                )
            }
            (None, None) => (String::new(), Default::default(), Default::default()),
        };
        // An install going on says how far, in the version's place (only the pack being installed).
        let status = match tiles.get(i) {
            Some(library::Tile::Pack(k)) => match lib.pack_state(*k) {
                library::PackState::Installing(p) => Some(progress_text(lang, &p)),
                _ => None,
            },
            _ => None,
        };
        let current = game.is_some_and(|g| g.id == self.state.home_target);
        let set_label = if game.is_some() {
            Str::LibSet
        } else {
            Str::VerbInstall
        };
        // Halves of the tile; in a narrow window as wide as their words, in smaller letters with less padding, so
        // „Zainstaluj” stays in its button beside „Edytuj” (the two side by side, as the focus rows have them).
        let fit = |b: Stateful<Div>| match self.tile_button_text() {
            Some((text, pad)) => b.flex_auto().min_w_0().px(pad).text(text),
            None => b.flex_1().min_w_0(),
        };
        let buttons = div()
            .w_full()
            .flex()
            .gap(space(2))
            .child(fit(self.button(lid::tile_set(i), set_label, cx)))
            // Every tile: a ready pack not installed shows its list before the install.
            .child(fit(self.button(lid::tile_edit(i), Str::LibEdit, cx)));
        let narrow = self.narrow();
        let badge = current.then(|| {
            div()
                .flex_none()
                .px(space(2))
                .rounded(theme::radius())
                .border(theme::thin())
                .border_color(rgb(theme::BRAND))
                .text(theme::CAPTION)
                .text_color(rgb(theme::INK))
                .child(t(lang, Str::LibInPlay))
        });
        div()
            .debug_selector(move || lib_tile(i))
            .flex_1()
            .min_w_0()
            .p(space(3))
            .flex()
            .flex_col()
            .gap(space(1))
            .rounded(theme::radius())
            .border(theme::thin())
            .border_color(rgb(if current { theme::BRAND } else { theme::LINE }))
            .bg(rgb(theme::RAISE))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(space(2))
                    // A game of the player's own wears its icon before its name; a ready pack's
                    // game only the icon of its Modrinth modpack, when it has one (`packs.toml` `modrinth`).
                    .children(
                        game.filter(|g| {
                            (g.pack.is_none() && pack.is_none())
                                || matches!(g.icon, library::PackIcon::Custom(_))
                        })
                        .map(|g| logo_lead(&g.id, &g.icon, false)),
                    )
                    .child({
                        // In a narrow window a long name goes on to a second line before it is cut.
                        let title = div()
                            .flex_1()
                            .min_w_0()
                            .text(theme::LABEL)
                            .text_color(rgb(theme::INK));
                        let title = if narrow {
                            title.line_clamp(2).text_ellipsis()
                        } else {
                            title.truncate()
                        };
                        title.child(name)
                    })
                    // Its pack has a newer version (Edytuj → Aktualizuj paczkę).
                    .children(
                        game.filter(|g| lib.pack_update_of(&g.id).is_some())
                            .map(|_| pack_update_chip(lang)),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .h(rems(2.0 * theme::CAPTION.size * theme::CAPTION.line))
                    .text(theme::CAPTION)
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(widgets::rich_text(line, theme::MUTED, true)),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    // In a narrow window „Najnowsza” goes under the version rather than cut it to „Mi…”.
                    .when(narrow, |d| d.flex_wrap())
                    .items_center()
                    .gap(space(2))
                    .child(
                        caption(
                            (status.clone()).unwrap_or_else(|| version_line(&minecraft.minecraft)),
                        )
                        .min_w_0()
                        .truncate(),
                    )
                    .children((status.is_none() && minecraft.latest).then(|| latest_chip(lang)))
                    .child(div().flex_1())
                    .children(badge),
            )
            // Level with the row's other tiles' buttons when a name or a version took a second line.
            .child(if narrow { buttons.mt_auto() } else { buttons })
            .into_any_element()
    }

    /// The line over a Biblioteka page's list (what a page is for, how far a job is), where it has one.
    pub(super) fn page_note(&self, page: Page) -> Option<(Notice, String)> {
        let lang = self.state.lang;
        match page {
            // What „Zastosuj” does, only while there is a Zastosuj (a skin chosen; audit item 8). The same line on
            // both of Skórka's lists, so the switch under it never moves.
            Page::Skins if self.lib().previewed_skin().is_some() => {
                Some((Notice::Info, t(lang, Str::LibSkinUpload).to_string()))
            }
            Page::NewGame if self.lib().new_game.creating => {
                Some((Notice::Info, t(lang, Str::LibCreating).to_string()))
            }
            Page::NewGame => Some((Notice::Info, t(lang, Str::LibNewGameHelp).to_string())),
            // The icons on the versions say what each gets from us: the legend, as Nowa gra has it (audit item 20).
            Page::Versions => Some((Notice::Info, t(lang, Str::LibGameVersionHelp).to_string())),
            // „Dołącz” starts the game Graj starts, whichever game's heading the server is under: which one (or that
            // it takes no server at start). Minecraft itself says when the server's version differs.
            Page::Servers => self.lib().instance_of(&self.lib().target).map(|inst| {
                let name = inst.name.get(lang);
                if self.lib().target_joins() {
                    (Notice::Info, fill(t(lang, Str::LibJoinStarts), &[name]))
                } else {
                    (Notice::Info, fill(t(lang, Str::LibJoinInGame), &[name]))
                }
            }),
            // Why none fits (the two mods that disagree), else the newest that fits, else what a pick does.
            Page::LoaderVersions => {
                self.lib()
                    .loader_list
                    .ready()
                    .map(|l| match (&l.conflict, &l.best) {
                        (Some(c), _) => (Notice::Warning, c.get(lang).to_string()),
                        (None, Some(b)) => (
                            Notice::Info,
                            fill(t(lang, Str::LibLoaderBest), &[&l.loader, b]),
                        ),
                        (None, None) => (
                            Notice::Info,
                            fill(t(lang, Str::LibLoaderListHelp), &[&l.loader]),
                        ),
                    })
            }
            Page::SkinFiles => Some((Notice::Info, t(lang, Str::LibSkinFileHelp).to_string())),
            Page::ModFiles => Some((Notice::Info, t(lang, Str::LibModFilesHelp).to_string())),
            Page::Backups => Some((Notice::Info, t(lang, Str::LibBackupsHelp).to_string())),
            Page::Screenshots => Some((Notice::Info, t(lang, Str::LibShotsHelp).to_string())),
            // A new game from Modrinth or an import going on: how far it is.
            Page::AddGame | Page::Modpacks | Page::ModpackPage | Page::ManualFiles
                if self.lib().mods_busy.is_some() =>
            {
                (self.lib().mods_busy.as_ref()).map(|p| (Notice::Info, progress_text(lang, p)))
            }
            Page::AddGame => Some((Notice::Info, t(lang, Str::LibAddGameHelp).to_string())),
            Page::ManualFiles => Some((Notice::Info, t(lang, Str::LibManualIntro).to_string())),
            // An install or update going on: how far it is.
            Page::Mods if self.lib().mods_busy.is_some() => {
                (self.lib().mods_busy.as_ref()).map(|p| (Notice::Info, progress_text(lang, p)))
            }
            // The installed mods: what the last game loaded of them.
            Page::Mods
                if self.lib().mods_tab == ModsTab::Installed
                    && self.lib().mods_kind == library::ContentKind::Mod =>
            {
                let mods = self
                    .lib()
                    .mods
                    .ready()
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                let marks: Vec<_> = (mods.iter())
                    .filter(|m| m.enabled)
                    .filter_map(|m| m.loaded.as_ref())
                    .collect();
                let failed = marks
                    .iter()
                    .any(|m| **m != library::loaded::LoadMark::Loaded);
                library::loaded::summary(lang, &marks).map(|text| {
                    (
                        if failed {
                            Notice::Warning
                        } else {
                            Notice::Info
                        },
                        text,
                    )
                })
            }
            _ => None,
        }
    }

    /// The letters and the side padding of a Biblioteka tile's buttons in a window under [`TILE_WORDS_COMPACT_REM`]
    /// wide, where „Zainstaluj” at its usual size does not fit half of a tile a third of the body wide; `None`
    /// elsewhere (the button as everywhere).
    pub(super) fn tile_button_text(&self) -> Option<(theme::TextStyle, gpui::Rems)> {
        (self.viewport.width.as_f32() / self.rem() < TILE_WORDS_COMPACT_REM)
            .then(|| (theme::LABEL.scaled(0.8), space(1)))
    }

    /// A shell page's body: its note, then the list (with a preview beside it on the split-screen and skin
    /// pages).
    pub(super) fn library_page(&self, page: Page, cx: &mut Context<Self>) -> AnyElement {
        if super::pad_ui::draws(page) {
            return self.pad_page(cx);
        }
        if page == Page::Split
            && let Some(setup) = &self.state.split_setup
        {
            return self.split_setup_page(setup, cx);
        }
        let rows = self.library_rows(page, cx);
        // A preview stands beside the list while both fit the body; the list gives way first (down to
        // `LIST_BESIDE_MIN_REM`), then the split preview shrinks (to `PREVIEW_MIN_SHARE` of its size), and in a body
        // narrower still the preview goes under the list (usable at every size).
        let (width, preview_w, stacked) = self.beside_layout(page);
        let preview = match page {
            Page::Split => Some(self.split_preview(preview_w)),
            Page::Skins => self.skin_preview(cx),
            Page::ModpackPage => self.pack_preview(),
            Page::Screenshots => self.shot_preview(preview_w),
            Page::ManualFiles => self.manual_preview(),
            _ => None,
        };
        let width = if preview.is_some() {
            width
        } else {
            settings::ROWS_REM
        };
        // The page scrolls as one, Wstecz its last row (UI polish, items 1, 3, 5: a Wstecz pinned under the list and the
        // rows above it left two rows of Mody on a TV and one and a half at 960x540). The bar's Wstecz hint is a button
        // for the mouse and touch (a long list never hides the way back), and the focused row scrolls into view.
        let has_back =
            (self.state.focus.root().rows().iter()).any(|row| row.first() == Some(&ids::BACK));
        // The wheel near a search list's end asks for its next page (audit item 19).
        let searches = matches!(page, Page::Mods | Page::Modpacks);
        let list = settings::list("library", width, &self.scroll)
            .debug_selector(|| LIBRARY_LIST.into())
            .when(searches, |d| {
                d.on_scroll(cx.listener(|shell, _: &gpui::ScrollEvent, window, cx| {
                    let (shown, more) = (
                        shell.scroll.bounds().size.height.as_f32(),
                        shell.scroll.max_offset().y.as_f32(),
                    );
                    if more > 0.0 && -shell.scroll.offset().y.as_f32() >= more - shown / 2.0 {
                        // The page is the wheel's before the next page is served (the shell's own wheel listener,
                        // the root's, hears this event only after this one).
                        shell.page_free.set(true);
                        shell.dispatch(Msg::ListEnd, window, cx);
                    }
                }))
            })
            .children(rows)
            // Wstecz's row says what the list says above its button (`library_row`).
            .children((!has_back).then(|| self.list_message(page)).flatten());
        // Every list shows its scrollbar when it goes on (§9: never a list that hides that it goes on).
        let list = {
            div()
                .relative()
                .w(rems(width))
                .max_w_full()
                .max_h_full()
                .flex()
                .child(list.w_full().pr(space(5)))
                // Beside the list, not its first child: list child N stays focus row N for `scroll_to_item` and
                // `scroll_to_top_of_item` (inside, it shifted them by one).
                .child(self.list_mark())
                .children(widgets::scrollbar(&self.scroll, &self.page_free))
                .into_any_element()
        };
        let note = self.page_note(page);
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(space(3))
            .children(note.map(|(kind, text)| {
                div()
                    .debug_selector(|| "library-note".into())
                    .w(rems(settings::ROWS_REM))
                    .max_w_full()
                    .child(widgets::message(kind, text))
            }))
            .children((page == Page::SkinFiles).then(|| {
                let folders: Vec<String> = self.lib().import_dirs.clone();
                div()
                    .w(rems(settings::ROWS_REM))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .children(folders.into_iter().map(caption))
            }))
            .children(
                (page == Page::WorldTarget)
                    .then(|| self.lib().sending_server.as_ref())
                    .flatten()
                    .map(|s| {
                        div()
                            .debug_selector(|| "library-sending".into())
                            .w(rems(settings::ROWS_REM))
                            .max_w_full()
                            .flex()
                            .flex_col()
                            .gap(space(1))
                            .child(
                                div()
                                    .text(theme::BODY)
                                    .text_color(rgb(theme::INK))
                                    .child(format!("„{}” · {}", s.name, s.address)),
                            )
                            .child(self.send_help(Str::LibSendServerHelp))
                    }),
            )
            .children(
                (page == Page::WorldTarget && self.lib().sending_server.is_none())
                    .then(|| self.lib().sending.as_ref())
                    .flatten()
                    .map(|w| {
                        div()
                            .debug_selector(|| "library-sending".into())
                            .w(rems(settings::ROWS_REM))
                            .max_w_full()
                            .flex()
                            .flex_col()
                            .gap(space(1))
                            .child(
                                div()
                                    .text(theme::BODY)
                                    .text_color(rgb(theme::INK))
                                    .child(format!("„{}” · Minecraft {}", w.name, w.minecraft)),
                            )
                            .child(self.send_help(Str::LibSendHelp))
                    }),
            )
            .child(if stacked {
                // Under the list: the list keeps a few rows and scrolls, the preview stays whole below it.
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(space(4))
                    .child(
                        div()
                            .flex_shrink(1.0)
                            .min_h(rems(STACKED_LIST_MIN_REM))
                            .max_w_full()
                            .flex()
                            .child(list),
                    )
                    .children(preview.map(|p| p.flex_none()))
            } else {
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .items_start()
                    .gap(space(8))
                    .child(list)
                    .children(preview)
            })
            .into_any_element()
    }

    /// What Kopiuj and Przenieś do on the copy picker, its A drawn as the input in use names it (audit item 7).
    fn send_help(&self, what: Str) -> Div {
        crate::ui::chrome::glyph_text(
            t(self.state.lang, what),
            crate::input::NavInput::Accept,
            self.state.glyph_style(),
        )
        .text(theme::CAPTION)
        .text_color(rgb(theme::MUTED))
    }

    /// How a page with a preview is laid out in this window: the list's width, the split preview's width (rem), and
    /// whether the preview goes under the list (too narrow for both side by side).
    /// The body's size in rem (the window less the frame around it).
    pub(super) fn body_rem(&self) -> (f32, f32) {
        let rem = self.rem();
        (
            self.viewport.width.as_f32() / rem - 2.0 * theme::SAFE_X,
            self.viewport.height.as_f32() / rem - crate::ui::chrome::AROUND_BODY_REM,
        )
    }

    pub(super) fn beside_layout(&self, page: Page) -> (f32, f32, bool) {
        let body = self.body_rem().0;
        let preview = match page {
            Page::Split => SPLIT_PREVIEW_REM,
            Page::ModpackPage => PACK_PREVIEW_REM,
            Page::ManualFiles => MANUAL_PREVIEW_REM,
            Page::Skins => SKIN_PREVIEW_REM,
            Page::Screenshots => SHOT_PREVIEW_REM,
            _ => return (settings::ROWS_REM, 0.0, false),
        };
        let room = body - BESIDE_GAP_REM;
        if room >= LIST_BESIDE_REM + preview {
            return (LIST_BESIDE_REM, preview, false);
        }
        let list = (room - preview).max(LIST_BESIDE_MIN_REM);
        let left = room - list;
        // Only the split preview is drawn at any width; the others keep theirs.
        let scales = page == Page::Split;
        if left >= preview || (scales && left >= preview * PREVIEW_MIN_SHARE) {
            return (list, left.min(preview), false);
        }
        (LIST_BESIDE_REM, preview.min(body), true)
    }

    /// One element per focus row of the page, in the reducer's order.
    fn library_rows(&self, page: Page, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let rows = self.state.focus.root().rows().to_vec();
        // Inside Home the tab bar is the header's, not a row of the list.
        rows.into_iter()
            .filter(|row| {
                row.first()
                    .is_none_or(|id| id.name != ids::home_tab(0).name)
            })
            .map(|row| {
                let el = self.library_row(page, &row, cx);
                // A game's first world: its heading above it (Światy lists every game with its worlds under it, in
                // the same element, so list child N stays focus row N for the scroll).
                match row.first() {
                    Some(first)
                        if page == Page::Worlds
                            && first.name == "world"
                            && library::split_item(first.index as usize).1 == 0 =>
                    {
                        let g = library::split_item(first.index as usize).0;
                        self.game_block(page, g).child(el).into_any_element()
                    }
                    _ => el,
                }
            })
            .collect()
    }

    /// A game's block on Serwery or Światy: its name and line (version, loader, mods, last played) as the heading
    /// of what follows under it; space above every game but the first shown.
    fn game_block(&self, page: Page, g: usize) -> Div {
        let lang = self.state.lang;
        let lib = self.lib();
        let first = lib.overview(page).first() == Some(&g);
        let (name, line) = match lib.instance_list().get(g) {
            Some(inst) => (
                inst.name.get(lang).to_string(),
                instance_line_rich(lang, inst, &lib.game_version(inst), unix_now()),
            ),
            None => (String::new(), Default::default()),
        };
        // A pack's version move is said whole (it wraps); every other line stays one line.
        let wraps = (lib.instance_list().get(g)).is_some_and(|i| i.moved_note.is_some());
        div()
            .w_full()
            .when(!first, |d| d.mt(space(4)))
            .flex()
            .flex_col()
            .gap(space(2))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text(theme::LABEL)
                            .text_color(rgb(theme::INK))
                            .truncate()
                            .child(name),
                    )
                    .child(
                        widgets::rich_text(line, theme::MUTED, true)
                            .text(theme::CAPTION)
                            .when(!wraps, |c| c.truncate()),
                    ),
            )
    }

    fn library_row(&self, page: Page, row: &[FocusId], cx: &mut Context<Self>) -> AnyElement {
        let Some(&first) = row.first() else {
            return div().into_any_element();
        };
        if first == ids::BACK {
            return div()
                .w_full()
                .mt(space(2))
                .flex()
                .flex_col()
                .items_start()
                .gap(space(3))
                .children(self.list_message(page))
                .child(self.button(ids::BACK, Str::Back, cx))
                .into_any_element();
        }
        match (page, first.name) {
            (_, "lib-tab") => self.tabs(page, cx).into_any_element(),
            // „Importuj plik” and „Importuj folder” side by side.
            (Page::AddGame, "add-file") => div()
                .w_full()
                .flex()
                .gap(space(3))
                .children(
                    row.iter()
                        .map(|&id| self.library_item(page, id, cx).flex_1().min_w_0()),
                )
                .into_any_element(),
            // „Ikona”: the colour tiles side by side (focus rows of [`library::LOGO_PER_ROW`]).
            (Page::Logo, "logo") => div()
                .w_full()
                .flex()
                .gap(space(3))
                .children(
                    row.iter()
                        .map(|&id| self.library_item(page, id, cx).flex_1().min_w_0()),
                )
                .into_any_element(),
            (Page::AddGame, "found") if first.index == 0 => div()
                .w_full()
                .mt(space(2))
                .flex()
                .flex_col()
                .gap(space(2))
                .child(caption(t(self.state.lang, Str::LibFoundTitle)))
                .child(self.library_item(page, first, cx).w_full())
                .into_any_element(),
            (Page::ModpackPage, "pack-version") if first.index == 0 => div()
                .w_full()
                .flex()
                .flex_col()
                .gap(space(2))
                .child(
                    crate::ui::chrome::glyph_text(
                        t(self.state.lang, Str::LibPackVersions),
                        crate::input::NavInput::Accept,
                        self.state.glyph_style(),
                    )
                    .text(theme::CAPTION)
                    .text_color(rgb(theme::MUTED)),
                )
                .child(self.library_item(page, first, cx).w_full())
                .into_any_element(),
            // „Dodaj serwer” with „Dodaj z zachowanych” beside it is a game's heading row (its own arm below), not an
            // entry with an action.
            (_, _)
                if row.len() > 1
                    && !matches!(
                        first.name,
                        "skin-file" | "our-pad" | "server-add" | "launch-save"
                    ) =>
            {
                // Its buttons go under the entry in a window too narrow for both on one line.
                // A server's or a world's name and its ping or size share the entry: it keeps more room, and in a
                // narrow window (960x540) its buttons go under it rather than cutting the name (UI polish item 4).
                let least = if matches!(first.name, "server" | "world") {
                    NAMED_ROW_MAIN_MIN_REM
                } else {
                    ROW_MAIN_MIN_REM
                };
                let main = self
                    .library_item(page, first, cx)
                    .flex_1()
                    .min_w(rems(least.min(self.body_rem().0)));
                let actions = row[1..].iter().map(|&id| {
                    let label = match id.name {
                        "mod-update" => Str::LibUpdate,
                        "mod-restore" => Str::LibRestorePrevious,
                        "mod-up" => Str::LibPackUp,
                        "mod-down" => Str::LibPackDown,
                        "world-backup" => Str::LibBackupsRow,
                        "world-lan" => Str::LibOpenLan,
                        "world-send" | "server-send" => Str::LibSend,
                        "server-edit" | "world-edit" => Str::LibEdit,
                        "server-join" => Str::LibJoin,
                        "target-move" => Str::LibMove,
                        "inst-fav" => self
                            .lib()
                            .accept_label(page, id)
                            .unwrap_or(Str::LibFavourite),
                        "kept-forget" => Str::LibKeptForget,
                        "inst-dup" => Str::LibDuplicate,
                        _ => Str::LibRemove,
                    };
                    let el = self.button(id, label, cx);
                    // A server's management (review 1.0 item 3: fifteen loud buttons beside five servers): quieter
                    // than the row, at the body's size with a hairline while not focused, „Usuń” in the danger colour
                    // and set apart from the other two.
                    // „Dołącz” is the row's one emphasis (its primary action, what A on the server does): the same size
                    // as the management beside it, in the primary tint with full letters and the resting outline.
                    if matches!(
                        id.name,
                        "server-join" | "server-edit" | "server-send" | "server-remove"
                    ) {
                        let focused = self.focused(id);
                        let el = el
                            .text(theme::BODY)
                            .min_w(space(0))
                            .px(space(4))
                            .py(space(1));
                        let el = match (focused, id.name) {
                            (true, _) => el,
                            (false, "server-join") => {
                                el.bg(rgb(theme::PRIMARY)).text_color(rgb(theme::INK))
                            }
                            (false, _) => el
                                .border_color(rgb(theme::LINE))
                                .bg(rgb(theme::SURFACE))
                                .text_color(rgb(theme::MUTED)),
                        };
                        return match id.name {
                            "server-remove" => el
                                .ml(space(3))
                                .text_color(rgb(theme::TEXT_DANGER))
                                .into_any_element(),
                            _ => el.into_any_element(),
                        };
                    }
                    // Wyżej at the top and Niżej at the bottom have nothing to do: dimmed, still in their place.
                    let idle =
                        matches!(id.name, "mod-up" | "mod-down") && !self.lib().accepts(page, id);
                    match idle {
                        true => el.text_color(rgb(theme::DIMMED)).into_any_element(),
                        false => el.into_any_element(),
                    }
                });
                // Mody's rows keep their buttons in columns (UI polish item 13: a row with „Aktualizuj” was narrower than
                // its neighbours, the toggles and „Usuń” out of line): a row without one of the buttons another row
                // has keeps its room, empty.
                // Each button has its column, in one order (Aktualizuj, Przywróć, Wyżej, Niżej, Usuń): a missing one
                // leaves its room empty where another row has it.
                let actions: Vec<AnyElement> = if first.name == "mod" {
                    let all = self.state.focus.root().rows();
                    let mut actions: Vec<Option<AnyElement>> = actions.map(Some).collect();
                    let mut out = Vec::new();
                    for (name, label) in [
                        ("mod-update", Str::LibUpdate),
                        ("mod-restore", Str::LibRestorePrevious),
                        ("mod-up", Str::LibPackUp),
                        ("mod-down", Str::LibPackDown),
                    ] {
                        match row[1..].iter().position(|id| id.name == name) {
                            Some(at) => out.extend(actions[at].take()),
                            None if all.iter().any(|r| r.iter().any(|id| id.name == name)) => {
                                out.push(empty_slot(t(self.state.lang, label)));
                            }
                            None => {}
                        }
                    }
                    out.extend(actions.into_iter().flatten());
                    out
                } else {
                    actions.collect()
                };
                let line = div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(space(3))
                    .child(main)
                    // The buttons as one group: together beside the entry or together under it, and in a window
                    // narrower than the group, over lines of their own.
                    .child(
                        div()
                            .flex_none()
                            .max_w_full()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(space(3))
                            .children(actions),
                    );
                // Open to LAN on Windows: Windows asks its firewall question
                // once; the player hears it beforehand, under the first world that offers it.
                if cfg!(windows) && first.index == 0 && row.iter().any(|id| id.name == "world-lan")
                {
                    return div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(space(2))
                        .child(line)
                        .child(caption(t(self.state.lang, Str::LanWindowsFirewall)))
                        .into_any_element();
                }
                // The kept worlds (note 20) under their own caption.
                if first == lid::kept_world(0) {
                    return div()
                        .w_full()
                        .mt(space(2))
                        .flex()
                        .flex_col()
                        .gap(space(2))
                        .child(caption(t(self.state.lang, Str::LibKeptWorlds)))
                        .child(line)
                        .into_any_element();
                }
                line.into_any_element()
            }
            // „Opcje uruchamiania”: „Zapisz” and „Przywróć domyślne” (every field emptied).
            // „Kopie świata”: the world named, „Zrób kopię” under it.
            (Page::Backups, "backup-make") => {
                let name = (self.lib().backups_world.as_ref())
                    .map(|w| w.name.clone())
                    .unwrap_or_default();
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(space(2))
                    .child(caption(name))
                    .child(self.button(lid::BACKUP_MAKE, Str::LibBackupMake, cx))
                    .into_any_element()
            }
            (Page::LaunchOpts, "launch-save") => div()
                .w_full()
                .mt(space(2))
                .flex()
                .gap(space(4))
                .child(self.button(lid::LAUNCH_SAVE, Str::LibSave, cx))
                .child(self.button(lid::LAUNCH_RESET, Str::RestoreDefault, cx))
                .into_any_element(),
            (Page::Skins, "skin-file") => div()
                .w_full()
                .mt(space(2))
                .flex()
                .gap(space(4))
                .child(self.button(lid::SKIN_FILE, Str::LibLoadFile, cx))
                .children(
                    (row.contains(&lid::SKIN_APPLY))
                        .then(|| self.button(lid::SKIN_APPLY, Str::LibApply, cx)),
                )
                .children(
                    (row.contains(&lid::SKIN_RESET))
                        .then(|| self.button(lid::SKIN_RESET, Str::LibSkinReset, cx)),
                )
                .into_any_element(),
            // „Zastosuj” under the capes, where the skins have theirs.
            (Page::Skins, "cape-apply") => div()
                .w_full()
                .mt(space(2))
                .flex()
                .gap(space(4))
                .child(self.button(lid::CAPE_APPLY, Str::LibApply, cx))
                .into_any_element(),
            // The LAN games (alpha8) under their own caption.
            (Page::Servers, "lan-game") if library::split_item(first.index as usize).1 == 0 => {
                div()
                    .w_full()
                    .mt(space(2))
                    .flex()
                    .flex_col()
                    .gap(space(2))
                    .child(caption(t(self.state.lang, Str::LibLanGames)))
                    .child(self.library_item(page, first, cx).w_full())
                    .children(
                        cfg!(windows).then(|| caption(t(self.state.lang, Str::LanWindowsFirewall))),
                    )
                    .into_any_element()
            }
            // A game's heading, „Brak serwerów” when it has none, „Dodaj serwer” (and „Dodaj z zachowanych”).
            (Page::Servers, "server-add") => {
                let g = first.index as usize;
                let lib = self.lib();
                let empty = match lib.servers_of(g) {
                    Some(library::Load::Ready(list)) if list.is_empty() => {
                        Some(caption(t(self.state.lang, Str::LibGameNoServers)))
                    }
                    Some(library::Load::Failed(why)) => {
                        Some(widgets::message(Notice::Error, why.clone()))
                    }
                    None | Some(library::Load::Loading) => {
                        Some(caption(t(self.state.lang, Str::LibLoading)))
                    }
                    // Whether „Dołącz” is there is said once, above the list (it starts Graj's game).
                    Some(library::Load::Ready(_)) => None,
                };
                self.game_block(page, g)
                    .children(empty)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(space(3))
                            .children(row.iter().map(|&id| {
                                let label = if id.name == "servers-kept" {
                                    Str::LibKeptServers
                                } else {
                                    Str::LibAddServer
                                };
                                self.button(id, label, cx)
                            })),
                    )
                    .into_any_element()
            }
            (_, "server-add") => self
                .button(lid::SERVER_ADD, Str::LibAddServer, cx)
                .into_any_element(),
            (_, "servers-kept") => self
                .button(lid::SERVERS_KEPT, Str::LibKeptServers, cx)
                .into_any_element(),
            (_, "new-game") => self
                .button(lid::NEW_GAME, Str::LibNewGameOpen, cx)
                .into_any_element(),
            (_, "new-create") => div()
                .mt(space(2))
                .child(self.button(lid::NEW_CREATE, Str::LibCreate, cx))
                .into_any_element(),
            // „Od Playergency”: our mods first, then what Modrinth has (one focus row: the
            // split-screen slot is drawn, never focused).
            (Page::Mods, "our-pad") => {
                let lang = self.state.lang;
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(space(2))
                    .child(caption(t(lang, Str::LibFromUs)))
                    // The pad's row, and beside it the way to its controls picture (note 10).
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(space(3))
                            .child(self.library_item(page, first, cx).flex_1().min_w_0())
                            .child(
                                self.button(lid::PAD_CONTROLS, Str::PadControlsOpen, cx)
                                    .flex_none(),
                            ),
                    )
                    // A game of the player's own has the split row next (its own focus row),
                    // „Z Modrinth” under it; a ready pack's game ends „Od Playergency” here.
                    .children(
                        (!self
                            .lib()
                            .rows(page, ids::BACK)
                            .contains(&vec![lid::OUR_SPLIT]))
                        .then(|| {
                            div()
                                .mt(space(2))
                                .child(caption(t(lang, Str::LibFromModrinth)))
                        }),
                    )
                    .into_any_element()
            }
            (Page::Mods, "our-split") => {
                let lang = self.state.lang;
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(space(2))
                    // As wide as the pad's row above it, whose „Sterowanie” stands beside it (item 13).
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(space(3))
                            .child(self.library_item(page, first, cx).flex_1().min_w_0())
                            .children(
                                (self.lib().rows(page, ids::BACK).iter())
                                    .any(|r| r.first() == Some(&lid::OUR_PAD))
                                    .then(|| empty_slot(t(lang, Str::PadControlsOpen))),
                            ),
                    )
                    .child(
                        div()
                            .mt(space(2))
                            .child(caption(t(lang, Str::LibFromModrinth))),
                    )
                    .into_any_element()
            }
            // A ready pack's list is read-only: why, and the one way to change it.
            (Page::Mods, "mod-own-copy") => div()
                .w_full()
                .flex()
                .flex_col()
                .gap(space(2))
                .child(caption(t(self.state.lang, Str::LibReadyPackFixed)))
                .child(self.button(lid::OWN_COPY, Str::LibMakeOwn, cx))
                .into_any_element(),
            // A ready pack not installed yet: what the list is, and its install.
            (Page::Mods, "mod-preview-install") => div()
                .w_full()
                .flex()
                .flex_col()
                .gap(space(2))
                .child(caption(t(self.state.lang, Str::LibPreviewPack)))
                .child(self.button(lid::PREVIEW_INSTALL, Str::VerbInstall, cx))
                .into_any_element(),
            (_, "mod-update-all") => self
                .button(lid::UPDATE_ALL, Str::LibUpdateAll, cx)
                .into_any_element(),
            (_, "mod-restore-snapshot") => self
                .button(lid::RESTORE_SNAPSHOT, Str::LibRestoreSnapshot, cx)
                .into_any_element(),
            (_, "server-save") => div()
                .mt(space(2))
                .child(self.button(lid::SERVER_SAVE, Str::LibSave, cx))
                .into_any_element(),
            _ => self
                .library_item(page, first, cx)
                .w_full()
                .into_any_element(),
        }
    }

    /// The line above „Wstecz” while the list is not there: loading, failed or empty.
    fn list_message(&self, page: Page) -> Option<Div> {
        let lang = self.state.lang;
        let lib = self.lib();
        if lib.no_game_for(page) {
            return Some(caption(t(lang, Str::LibNoGame)));
        }
        // Serwery and Światy: each game says by itself while its list is on its way.
        let games_page = matches!(page, Page::Servers | Page::Worlds);
        if lib.loading(page) && (!games_page || lib.instances.ready().is_none()) {
            return Some(caption(t(lang, Str::LibLoading)));
        }
        if let Some(why) = lib.failure(page) {
            return Some(widgets::message(Notice::Error, why));
        }
        if page == Page::Mods && lib.mods_tab == ModsTab::Browse && lib.hits_more {
            return Some(caption(t(lang, Str::LibMoreLoading)));
        }
        let empty = match page {
            Page::Mods => match lib.mods_tab {
                ModsTab::Installed => {
                    lib.mods
                        .ready()
                        .is_some_and(Vec::is_empty)
                        .then_some(match lib.mods_kind {
                            library::ContentKind::Mod => Str::LibNoMods,
                            library::ContentKind::Shader => Str::LibNoShaders,
                            library::ContentKind::ResourcePack => Str::LibNoResourcePacks,
                        })
                }
                ModsTab::Browse => lib
                    .hits
                    .ready()
                    .is_some_and(Vec::is_empty)
                    .then_some(Str::LibNoHits),
            },
            // Every game has its own line under its heading.
            // A game before b1.8 keeps no server list: named under the last row with a line saying so.
            Page::Servers => {
                let old = lib.games_without_server_list();
                if old.is_empty() {
                    return None;
                }
                return Some(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .children(old.into_iter().map(|g| {
                            self.game_block(page, g)
                                .child(caption(t(lang, Str::LibNoServerList)))
                        })),
                );
            }
            // The games without worlds, each its heading and a line, under the last row.
            Page::Worlds => {
                let empty: Vec<usize> = (lib.overview(page).into_iter())
                    .filter(|&g| lib.game_count(page, g) == 0)
                    .collect();
                if empty.is_empty() {
                    return None;
                }
                return Some(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .children(empty.into_iter().map(|g| {
                            let line = match lib.worlds_of(g) {
                                Some(library::Load::Failed(why)) => {
                                    widgets::message(Notice::Error, why.clone())
                                }
                                Some(library::Load::Ready(_)) => {
                                    caption(t(lang, Str::LibGameNoWorlds))
                                }
                                _ => caption(t(lang, Str::LibLoading)),
                            };
                            self.game_block(page, g).child(line)
                        })),
                );
            }
            Page::WorldTarget => (lib.instances.ready().is_some() && lib.targets().is_empty())
                .then_some(if lib.sending_server.is_some() {
                    Str::LibNoServerTargets
                } else {
                    Str::LibNoWorldTargets
                }),
            Page::Instances => lib
                .instances
                .ready()
                .is_some_and(Vec::is_empty)
                .then_some(Str::LibNoInstances),
            // The capes: none on the account, or not read yet.
            Page::Skins if lib.skin_tab == library::SkinTab::Cape => match &lib.capes {
                Some(c) if c.is_empty() => Some(Str::CapeNoneOwned),
                Some(_) => None,
                None => Some(Str::CapeLoading),
            },
            Page::Skins => lib
                .skins
                .ready()
                .is_some_and(|s| !s.game_installed)
                .then_some(Str::LibSkinNoGame),
            Page::SkinFiles => lib
                .skin_files
                .ready()
                .is_some_and(Vec::is_empty)
                .then_some(Str::LibNoSkinFiles),
            Page::Screenshots => lib
                .shots
                .ready()
                .is_some_and(Vec::is_empty)
                .then_some(Str::LibNoShots),
            Page::Backups => lib
                .backups
                .ready()
                .is_some_and(Vec::is_empty)
                .then_some(Str::LibNoBackups),
            Page::ModFiles => lib
                .mod_files
                .ready()
                .is_some_and(Vec::is_empty)
                .then_some(Str::LibNoModFiles),
            Page::Modpacks => lib
                .pack_hits
                .ready()
                .is_some_and(Vec::is_empty)
                .then_some(Str::LibPackNoHits),
            // Only where the found instances are the way in (no file chooser there).
            Page::AddGame => (lib.gaming && lib.found.ready().is_some_and(Vec::is_empty))
                .then_some(Str::LibFoundNone),
            _ => None,
        };
        // The skin page's one explanation is what its half-empty page says: body text, not a grey caption (item 8).
        empty.map(|s| match s {
            Str::LibSkinNoGame => div()
                .text(theme::BODY)
                .text_color(rgb(theme::INK))
                .child(t(lang, s)),
            _ => caption(t(lang, s)),
        })
    }

    fn tabs(&self, page: Page, cx: &mut Context<Self>) -> Div {
        let labels = match page {
            Page::Versions => library::VersionKind::ALL
                .map(library::VersionKind::label)
                .to_vec(),
            // Skórka: the skins, or the account's capes.
            Page::Skins => vec![Str::LibSkins, Str::CapeTab],
            // A ready pack not installed has nothing to browse for yet.
            _ if self.lib().preview.is_some() => vec![Str::LibInstalled],
            _ => vec![Str::LibInstalled, Str::LibBrowse],
        };
        let shown = self.lib().tab_index(page);
        let tabs = labels.into_iter().enumerate().map(|(i, label)| {
            let id = lid::tab(i);
            let focused = self.focused(id);
            let mut tab = widgets::button(id, focused, t(self.state.lang, label));
            if i == shown {
                // The tab shown: lit, with a bar under its label.
                tab = tab.child(
                    div()
                        .absolute()
                        .left(space(4))
                        .right(space(4))
                        .bottom(space(1))
                        .h(theme::focus_border())
                        .rounded(theme::thin())
                        .bg(rgb(theme::BRAND)),
                );
            } else if !focused {
                tab = tab.text_color(rgb(theme::MUTED));
            }
            self.squeeze(self.wired(tab, id, cx))
        });
        div().flex().gap(space(3)).children(tabs)
    }

    /// The entry of a list row (the part left of its buttons).
    pub(super) fn library_item(
        &self,
        page: Page,
        id: FocusId,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let lang = self.state.lang;
        let lib = self.lib();
        let focused = self.focused(id);
        let i = id.index as usize;
        // Waiting for a sign-in: dimmed, still where it is.
        let lock = self.state.locked(id);
        let el = match (page, id.name) {
            // Which instance the page is about; Left and Right (or A) step to the next one.
            (_, "instance") => {
                let chosen = lib.instance_of(&lib.instance);
                let name =
                    chosen.map_or_else(|| lib.instance.clone(), |c| c.name.get(lang).to_string());
                let help = chosen.map_or_else(Default::default, |c| {
                    instance_line_rich(lang, c, &lib.game_version(c), unix_now())
                });
                widgets::choice(
                    id,
                    focused,
                    RowText::new(t(lang, Str::LibInstance))
                        .locked(lock)
                        .help_rich(help),
                    name,
                )
            }
            (Page::Instances, "inst") => {
                let Some(inst) = lib.instance_list().get(i) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                let favourite = lib.favourite.as_deref() == Some(inst.id.as_str());
                let state = favourite.then(|| SharedString::from(t(lang, Str::LibFavouriteMark)));
                widgets::item(
                    id,
                    focused,
                    RowText::new(inst.name.get(lang).to_string())
                        .locked(lock)
                        .help_rich(instance_line_rich(
                            lang,
                            inst,
                            &lib.game_version(inst),
                            unix_now(),
                        )),
                    state,
                )
            }
            (Page::Mods, "mod") => {
                let Some(m) = lib.mods.ready().and_then(|m| m.get(i)) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                // On the ready pack's list, not in the game yet: said in the value's place, no switch.
                if m.pending {
                    let text = RowText::new(m.name.clone()).locked(lock).help(if m.beta {
                        "beta"
                    } else {
                        "Modrinth"
                    });
                    // Said quietly: the same words on every row of the list, and the mod's name is what is read
                    // (one emphasis a row).
                    let word = widgets::Rich::new()
                        .push(t(lang, Str::LibNotInstalledYet), Tone::Meta(theme::MUTED));
                    let lead = self.hit_icon(None);
                    return widgets::item_rich_with_lead(id, focused, text, Some(word), lead);
                }
                // Each part in its tone: in use and loaded in the OK green, a beta, an update or a file for another
                // version in amber (worth a look), a mod that did not load in red; the rest plain.
                let mut help = widgets::Rich::new();
                match (m.kind, m.in_use) {
                    (library::ContentKind::Shader, Some(_)) => {
                        help = help.then(t(lang, Str::LibShaderInUse), Tone::Ok);
                    }
                    (library::ContentKind::ResourcePack, Some(n)) => {
                        help = help.then(
                            fill(t(lang, Str::LibPackInUse), &[&n.to_string()]),
                            Tone::Ok,
                        );
                    }
                    _ => {}
                }
                if !m.version.is_empty() {
                    help = help.then(&m.version, Tone::Plain);
                }
                if m.beta {
                    help = help.then("beta", Tone::Warn);
                }
                if let Some(u) = lib.update_of(&m.id) {
                    help = help.then(
                        match &u.held {
                            // Held back: said with the reason, never offered.
                            Some(why) => format!("→ {} {why}", u.version),
                            None => format!("→ {}", u.version),
                        },
                        Tone::Warn,
                    );
                }
                help = if m.other_version {
                    // After a version change: said, never removed; the row's own buttons fix it.
                    // „Aktualizuj” named only where the row has it (an update that is not held back).
                    let can_update = (lib.update_of(&m.id)).is_some_and(|u| u.held.is_none());
                    let said = if can_update {
                        Str::LibOtherVersion
                    } else {
                        Str::LibOtherVersionNoUpdate
                    };
                    help.then(t(lang, said), Tone::Warn)
                } else if m.local {
                    help.then(t(lang, Str::LibLocal), Tone::Plain)
                } else {
                    help.then(m.summary.get(lang), Tone::Plain)
                };
                // What the last game made of it (a mod that is on).
                if let Some(mark) = m.loaded.as_ref().filter(|_| m.enabled) {
                    let tone = match mark {
                        library::loaded::LoadMark::Loaded => Tone::Ok,
                        library::loaded::LoadMark::Failed(_) => Tone::Danger,
                    };
                    help = help.then(mark.text(lang), tone);
                }
                let text = RowText::new(m.name.clone()).locked(lock).help_rich(help);
                // A ready pack's own mods are the pack's: a quiet „W paczce”, no switch (the only way to change
                // them is „Zrób z tego swoją grę”).
                if lib.ready_pack_shown() {
                    let word = SharedString::from(t(lang, Str::LibInPack));
                    let lead = self.hit_icon(m.icon.as_deref());
                    return widgets::item_with_lead(id, focused, text, Some(word), lead);
                }
                let word = t(lang, if m.enabled { Str::On } else { Str::Off });
                // A local file has no icon: its empty space keeps the names in one column.
                let lead = Some(self.hit_icon(m.icon.as_deref()));
                widgets::toggle_with_lead(id, focused, text, m.enabled, word, lead)
            }
            (Page::Mods, "mod-search") => widgets::text_field(
                id,
                focused,
                t(lang, lib.search_label()),
                &lib.search,
                t(lang, Str::LibSearchHelp),
                focused,
            ),
            (Page::ServerForm, "server-name" | "server-address") => {
                let (label, help) = if id == lid::SERVER_NAME && lib.server_form.world.is_some() {
                    (Str::LibServerName, Str::LibWorldNameHelp)
                } else if id == lid::SERVER_NAME {
                    (Str::LibServerName, Str::LibServerNameHelp)
                } else {
                    (Str::LibServerAddress, Str::LibServerAddressHelp)
                };
                let Some(edit) = lib.field(page, id) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                widgets::text_field(id, focused, t(lang, label), edit, t(lang, help), focused)
            }
            (Page::LaunchOpts, "launch-jvm" | "launch-env" | "launch-wrapper") => {
                let (label, help) = match id.name {
                    "launch-jvm" => (Str::AdvJvmArgs, Str::AdvLaunchJvmHelp),
                    "launch-env" => (Str::AdvEnv, Str::AdvLaunchEnvHelp),
                    _ => (Str::AdvWrapper, Str::AdvLaunchWrapperHelp),
                };
                let Some(edit) = lib.field(page, id) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                widgets::text_field(id, focused, t(lang, label), edit, t(lang, help), focused)
            }
            (Page::Screenshots, "shot") => {
                let Some(s) = lib.shots.ready().and_then(|s| s.get(i)) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                let size = format!("{:.1}\u{a0}MB", s.size as f64 / 1_048_576.0);
                let thumb = self.shot_image(&s.name, false, rems(5.33), rems(3.0));
                widgets::item_with_lead(
                    id,
                    focused,
                    RowText::new(stamp(lang, &s.made))
                        .locked(lock)
                        .help(format!("{} · {size}", s.name)),
                    Some(SharedString::from(t(lang, Str::LibShotShow))),
                    thumb,
                )
            }
            (Page::Screenshots, "shots-folder") => widgets::link(
                id,
                focused,
                RowText::new(t(lang, Str::LibOpenFolder)).locked(lock),
            ),
            (Page::SkinFiles, "skin-folder") => widgets::link(
                id,
                focused,
                RowText::new(t(lang, Str::LibOpenFolder)).locked(lock),
            ),
            (Page::Backups, "backup") => {
                let Some(b) = lib.backups.ready().and_then(|b| b.get(i)) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                let size = format!("{:.1}\u{a0}MB", b.size as f64 / 1_048_576.0);
                widgets::item(
                    id,
                    focused,
                    RowText::new(stamp(lang, &b.made))
                        .locked(lock)
                        .help(format!("{} · {size}", b.name)),
                    Some(SharedString::from(t(lang, Str::LibBackupRestore))),
                )
            }
            (Page::Mods, "mod-add-file") => widgets::link(
                id,
                focused,
                RowText::new(t(lang, Str::LibAddModFile))
                    .locked(lock)
                    .help(t(lang, Str::LibAddModFileHelp)),
            ),
            (Page::ModFiles, "mod-file") => {
                let Some(f) = lib.mod_files.ready().and_then(|f| f.get(i)) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                let folder = f
                    .path
                    .parent()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                let size = format!("{:.1}\u{a0}MB", f.size as f64 / 1_048_576.0);
                widgets::item(
                    id,
                    focused,
                    RowText::new(f.name.clone())
                        .locked(lock)
                        .help(format!("{folder} · {size}")),
                    None,
                )
            }
            (Page::Instances, "add-game") => widgets::link(
                id,
                focused,
                RowText::new(t(lang, Str::LibAddGameRow)).locked(lock),
            ),
            (
                Page::AddGame,
                "add-modrinth" | "add-curseforge" | "add-atlauncher" | "add-file" | "add-folder",
            ) => {
                let (label, help) = match id.name {
                    "add-modrinth" => (Str::LibAddModrinth, Str::LibAddModrinthHelp),
                    "add-curseforge" => (Str::LibAddCurseForge, Str::LibAddCurseForgeHelp),
                    "add-atlauncher" => (Str::LibAddAtLauncher, Str::LibAddAtLauncherHelp),
                    "add-file" => (Str::LibAddFile, Str::LibAddFileHelp),
                    _ => (Str::LibAddFolder, Str::LibAddFolderHelp),
                };
                widgets::link(
                    id,
                    focused,
                    RowText::new(t(lang, label))
                        .locked(lock)
                        .help(t(lang, help)),
                )
            }
            (Page::AddGame, "found") => {
                let Some(f) = lib.found.ready().and_then(|f| f.get(i)) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                let mc = f.minecraft.clone().unwrap_or_default();
                let help = format!(
                    "{} · Minecraft {mc} · {}",
                    f.what.get(lang),
                    f.loader.get(lang)
                );
                // Refused: said in red, it cannot be added.
                let state = f.refused.as_ref().map(|_| {
                    widgets::Rich::new().push(
                        fill(t(lang, Str::LibPackUnsupported), &[f.loader.get(lang)]),
                        Tone::Danger,
                    )
                });
                widgets::item_rich(
                    id,
                    focused,
                    RowText::new(f.name.clone()).locked(lock).help(help),
                    state,
                )
            }
            (Page::Modpacks, "pack-search") => widgets::text_field(
                id,
                focused,
                t(lang, Str::LibSearchPacks),
                &lib.pack_search,
                t(lang, Str::LibSearchHelp),
                focused,
            ),
            (Page::Modpacks, "pack-mc") => widgets::choice(
                id,
                focused,
                RowText::new(t(lang, Str::LibPackMinecraft)).locked(lock),
                lib.pack_mc
                    .clone()
                    .unwrap_or_else(|| t(lang, Str::LibPackAnyVersion).to_string()),
            ),
            (Page::Modpacks, "pack-loader") => widgets::choice(
                id,
                focused,
                RowText::new(t(lang, Str::LibPackLoader)).locked(lock),
                t(
                    lang,
                    if lib.pack_all {
                        Str::LibPackAllLoaders
                    } else {
                        Str::LibPackFabricOnly
                    },
                ),
            ),
            (Page::Modpacks, "pack-hit") => {
                let Some(h) = lib.pack_hits.ready().and_then(|h| h.get(i)) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                let lead = self.hit_icon(h.icon.as_deref());
                // A source without descriptions in its list (ATLauncher) says only the author, no dangling dot.
                let help = match h.description.trim() {
                    "" => h.author.clone(),
                    d => format!("{} · {d}", h.author),
                };
                let text = RowText::new(h.title.clone()).locked(lock).help(help);
                // A source that publishes no counts (ATLauncher) shows none, never „0 pobrań”. A count is meta (teal);
                // a pack the launcher cannot install says so in red.
                let state = if h.installable {
                    h.downloads.map(|n| {
                        widgets::Rich::new().push(downloads(lang, n), Tone::Meta(theme::META_COUNT))
                    })
                } else {
                    let why = fill(
                        t(lang, Str::LibPackUnsupported),
                        &[&loader_words(&h.others)],
                    );
                    Some(widgets::Rich::new().push(why, Tone::Danger))
                };
                widgets::item_rich_with_lead(id, focused, text, state, lead)
            }
            (Page::ManualFiles, "manual-file") => {
                let Some(f) = lib.manual_files.get(i) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                // Found in green; still to download in amber (the player's step).
                let state = if f.found {
                    widgets::Rich::new().push(t(lang, Str::LibManualFound), Tone::Ok)
                } else {
                    widgets::Rich::new().push(t(lang, Str::LibManualMissing), Tone::Warn)
                };
                widgets::item_rich(
                    id,
                    focused,
                    RowText::new(f.name.clone())
                        .locked(lock)
                        .help(f.file_name.clone()),
                    Some(state),
                )
            }
            (Page::ManualFiles, "manual-retry") => {
                let found = lib.manual_files.iter().filter(|f| f.found).count();
                let total = lib.manual_files.len();
                widgets::link(
                    id,
                    focused,
                    RowText::new(t(lang, Str::LibManualRetry))
                        .locked(lock)
                        .help(fill(
                            t(lang, Str::LibManualRetryHelp),
                            &[&found.to_string(), &total.to_string()],
                        )),
                )
            }
            (Page::ModpackPage, "pack-version") => {
                let Some(v) = lib.pack_page.ready().and_then(|p| p.versions.get(i)) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                let mut help = vec![date(lang, &v.date), loader_words(&v.loaders)];
                if v.beta {
                    help.push("beta".into());
                }
                // Said in red, as on the list of packs (review 1.0 #25).
                let state = (!v.installable).then(|| {
                    widgets::Rich::new().push(
                        fill(
                            t(lang, Str::LibPackUnsupported),
                            &[&loader_words(&v.loaders)],
                        ),
                        Tone::Danger,
                    )
                });
                widgets::item_rich(
                    id,
                    focused,
                    RowText::new(format!(
                        "{} · Minecraft {}",
                        v.number,
                        v.minecraft.join(", ")
                    ))
                    .locked(lock)
                    .help(help.join(" · ")),
                    state,
                )
            }
            (Page::NewGame, "new-name") => widgets::text_field(
                id,
                focused,
                t(lang, Str::LibGameName),
                &lib.new_game.name,
                t(lang, Str::LibGameNameHelp),
                focused,
            ),
            // The loader of the new game: each one the version runs (what we add to it: the version
            // row's icons alone).
            (Page::NewGame, "new-loader") => {
                let version = lib.new_game_version().unwrap_or_default().to_string();
                let loader = lib.new_game_loader();
                let text = RowText::new(t(lang, Str::LibLoader))
                    .locked(lock)
                    .help(t(lang, Str::LibLoaderHelp));
                let name = match loader {
                    Loader::NeoForge
                        if lib
                            .versions
                            .ready()
                            .is_some_and(|i| i.neoforge_beta(&version)) =>
                    {
                        "NeoForge beta".to_string()
                    }
                    other => loader_name(other).to_string(),
                };
                if self.state.steps(id) {
                    widgets::choice(id, focused, text, name)
                } else {
                    let name = widgets::Rich::new().push(name, loader_tone(loader));
                    widgets::item_rich(id, focused, text, Some(name))
                }
            }
            (Page::NewGame, "new-kind") => widgets::choice(
                id,
                focused,
                RowText::new(t(lang, Str::LibVersionKind))
                    .locked(lock)
                    .help(t(lang, Str::LibVersionKindHelp)),
                t(lang, lib.new_game.kind.label()),
            ),
            (Page::NewGame, "new-version") => {
                let version = lib.new_game_version().unwrap_or_default().to_string();
                // What the version gets from us: the icons alone; a game Mojang shipped broken
                // is said, as it is no support of ours.
                let help = if pgl_core::pad::game_fault(&version) {
                    t(lang, Str::LibGameVersionFault)
                } else {
                    t(lang, Str::LibGameVersionHelp)
                };
                let text = RowText::new(t(lang, Str::LibGameVersion))
                    .locked(lock)
                    .help(help)
                    .marks(version_marks(lang, &version));
                let row = if self.state.steps(id) {
                    widgets::choice(id, focused, text, version)
                } else {
                    widgets::item(id, focused, text, Some(version.into()))
                };
                // The wheel steps the version too (down: older), one step per notch.
                row.on_scroll(
                    cx.listener(move |shell, e: &gpui::ScrollEvent, window, cx| {
                        let dy = e.delta.pixel_delta(px(16.)).y;
                        if dy.abs() >= px(1.) {
                            shell.dispatch(
                                crate::state::Msg::Adjust {
                                    id,
                                    more: dy < px(0.),
                                },
                                window,
                                cx,
                            );
                        }
                    }),
                )
            }
            (Page::Mods, "our-split") => {
                let split = lib.instance_of(&lib.instance).and_then(|i| i.split);
                let lead = brand::split_icon(rems(ICON_REM), theme::INK).flex_none();
                let text = RowText::new(t(lang, Str::LibSplit))
                    .locked(lock)
                    .help(t(lang, Str::LibSplitSlotHelp));
                match split {
                    // Off in the Library (or the pad is): shown off, A says why.
                    Some(on) if lib.split_on() => {
                        let word = t(lang, if on { Str::On } else { Str::Off });
                        widgets::toggle_with_lead(
                            id,
                            focused,
                            text,
                            on,
                            word,
                            Some(lead.into_any_element()),
                        )
                    }
                    Some(_) => {
                        let why = if lib.pad_support {
                            Str::LibSplitSupportOff
                        } else {
                            Str::LibSplitNeedsPad
                        };
                        widgets::item_with_lead(
                            id,
                            focused,
                            text.unavailable(t(lang, why)),
                            None,
                            lead.opacity(0.5).into_any_element(),
                        )
                    }
                    None => widgets::item_with_lead(
                        id,
                        focused,
                        text,
                        Some(
                            fill(
                                t(lang, Str::LibPadOnlyOn),
                                &[pgl_core::pad::minecraft_wanted().as_str()],
                            )
                            .into(),
                        ),
                        lead.into_any_element(),
                    ),
                }
            }
            (Page::Hub, "pad-support") => {
                let on = lib.pad_support;
                let word = t(lang, if on { Str::On } else { Str::Off });
                let text =
                    RowText::new(t(lang, Str::LibPadSupport)).help(t(lang, Str::LibPadSupportHelp));
                let lead = brand::pad_support_icon(rems(ICON_REM), theme::INK)
                    .flex_none()
                    .into_any_element();
                widgets::toggle_with_lead(id, focused, text, on, word, Some(lead))
            }
            (Page::Hub, "split-support") => {
                let on = lib.split_on();
                let word = t(lang, if on { Str::On } else { Str::Off });
                let text = RowText::new(t(lang, Str::LibSplitSupport));
                let text = if lib.pad_support {
                    text.help(t(lang, Str::LibSplitSupportHelp))
                } else {
                    text.unavailable(t(lang, Str::LibSplitNeedsPad))
                };
                let lead = brand::split_icon(rems(ICON_REM), theme::INK)
                    .flex_none()
                    .into_any_element();
                widgets::toggle_with_lead(id, focused, text, on, word, Some(lead))
            }
            (Page::Hub, "lan-support") => {
                let on = lib.lan_support;
                let word = t(lang, if on { Str::On } else { Str::Off });
                let text =
                    RowText::new(t(lang, Str::LibLanSupport)).help(t(lang, Str::LibLanSupportHelp));
                let lead = brand::lan_icon(rems(ICON_REM), theme::INK)
                    .flex_none()
                    .into_any_element();
                widgets::toggle_with_lead(id, focused, text, on, word, Some(lead))
            }
            // Zainstalowane while „Wsparcie pada” is on: ours, listed with its version, no Usuń.
            (Page::Mods, "pad-installed") => {
                let lead = brand::pad_icon(rems(ICON_REM), theme::INK)
                    .flex_none()
                    .into_any_element();
                let text = RowText::new(PAD_NAME).locked(lock).help(format!(
                    "{} · {}",
                    pgl_core::pad::VERSION,
                    t(lang, Str::LibPadHelp)
                ));
                widgets::item_with_lead(
                    id,
                    focused,
                    text,
                    Some(t(lang, Str::LibFromUsShort).into()),
                    lead,
                )
            }
            (Page::Mods, "our-pad") => {
                let pad = lib.instance_of(&lib.instance).and_then(|i| i.pad);
                let lead = || {
                    brand::pad_icon(rems(ICON_REM), theme::INK)
                        .flex_none()
                        .into_any_element()
                };
                let text = RowText::new(PAD_NAME)
                    .locked(lock)
                    .help(t(lang, Str::LibPadHelp));
                match pad {
                    Some(on) => {
                        let word = t(lang, if on { Str::On } else { Str::Off });
                        widgets::toggle_with_lead(id, focused, text, on, word, Some(lead()))
                    }
                    // Not built for this game's version: said on the row, never shown on. A version
                    // without Fabric gets the pad later (every version).
                    None => {
                        let said = fill(
                            t(lang, Str::LibPadOnlyOn),
                            &[pgl_core::pad::minecraft_wanted().as_str()],
                        );
                        widgets::item_with_lead(id, focused, text, Some(said.into()), lead())
                    }
                }
            }
            (Page::Mods, "mod-kind") => {
                let kind = match lib.mods_kind {
                    library::ContentKind::Mod => Str::LibKindMods,
                    library::ContentKind::Shader => Str::LibKindShaders,
                    library::ContentKind::ResourcePack => Str::LibKindPacks,
                };
                widgets::choice(
                    id,
                    focused,
                    RowText::new(t(lang, Str::LibKind))
                        .locked(lock)
                        .help(t(lang, Str::LibKindHelp)),
                    t(lang, kind),
                )
            }
            (Page::Mods, "hit") => {
                let Some(h) = lib.hits.ready().and_then(|h| h.get(i)) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                let lead = self.hit_icon(h.icon.as_deref());
                let text = RowText::new(h.name.clone()).locked(lock).help(format!(
                    "{} · {}",
                    h.author,
                    h.summary.get(lang)
                ));
                // Installed in green; a download count is meta, in the count colour.
                let state = if h.installed {
                    widgets::Rich::new().push(t(lang, Str::LibInstalled).to_lowercase(), Tone::Ok)
                } else {
                    widgets::Rich::new()
                        .push(downloads(lang, h.downloads), Tone::Meta(theme::META_COUNT))
                };
                widgets::item_rich_with_lead(id, focused, text, Some(state), lead)
            }
            (Page::Servers, "server") => {
                let Some(s) = lib.server_at(i) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                // Ours are listed first; the font has no star to mark them with.
                let name = s.name.clone();
                // A server that answers is online (its ping in green, the players as a count); no answer in red.
                let state = match (s.ping_ms, s.players) {
                    _ if s.pinging => widgets::Rich::from(t(lang, Str::LibPinging)),
                    (Some(ms), Some((on, max))) => widgets::Rich::new()
                        .push(format!("{ms}\u{a0}ms"), Tone::Ok)
                        .then(format!("{on}/{max}"), Tone::Meta(theme::META_COUNT)),
                    (Some(ms), None) => {
                        widgets::Rich::new().push(format!("{ms}\u{a0}ms"), Tone::Ok)
                    }
                    (None, _) => widgets::Rich::new().push(t(lang, Str::LibNoAnswer), Tone::Danger),
                };
                widgets::item_rich(
                    id,
                    focused,
                    RowText::new(name).locked(lock).help(s.address.clone()),
                    Some(state),
                )
            }
            (Page::Servers, "lan-game") => {
                let (game, item) = library::split_item(i);
                let games = (lib.game_id(game)).map_or(Vec::new(), |id| lib.lan_games_in(id));
                let Some(g) = games.get(item) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                widgets::item(
                    id,
                    focused,
                    RowText::new(format!("LAN: {}", g.host))
                        .locked(lock)
                        .help(format!("Minecraft {} · {}", g.minecraft, g.address)),
                    Some(t(lang, Str::LibLanJoin).into()),
                )
            }
            (Page::Worlds, "kept-world") => {
                let Some(w) = lib.kept_worlds.get(i) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                widgets::item(
                    id,
                    focused,
                    RowText::new(w.name.clone())
                        .locked(lock)
                        .help(format!("Minecraft {}", w.minecraft)),
                    None,
                )
            }
            (Page::Worlds, "world") => {
                let Some(w) = lib.world_at(i) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                let help = format!(
                    "{} · {} · {}",
                    t(lang, mode_name(w.mode)),
                    w.minecraft,
                    played(lang, w.last_played_days)
                );
                widgets::item(
                    id,
                    focused,
                    RowText::new(w.name.clone()).locked(lock).help(help),
                    Some(size(lang, w.size_mb).into()),
                )
            }
            (Page::WorldTarget, "target") => {
                let targets = lib.targets();
                let Some(target) = targets.get(i) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                let from = lib.instance_of(&lib.instance).map(|g| g.minecraft.clone());
                let fit = (lib.sending.as_ref()).and_then(|w| {
                    LibraryState::target_fit(w, from.as_deref().unwrap_or_default(), target)
                });
                let help = widgets::Rich::new()
                    .then(format!("Minecraft {}", target.minecraft), Tone::Plain)
                    .then(loader_label(target), loader_tone(target.loader));
                // An older game may not open what is sent, a newer one upgrades it: both worth a look first.
                let fit = match fit {
                    Some(library::TargetFit::Unknown) => Some(t(lang, Str::LibOlder)),
                    Some(library::TargetFit::Newer) => Some(t(lang, Str::LibUpgrades)),
                    _ => None,
                };
                // What is being sent is there already: said first, in the OK green.
                let mut state = widgets::Rich::new();
                if lib.already_there(&target.id) {
                    state = state.then(t(lang, Str::LibAlreadyThere), Tone::Ok);
                }
                if let Some(fit) = fit {
                    state = state.then(fit, Tone::Warn);
                }
                widgets::item_rich(
                    id,
                    focused,
                    RowText::new(target.name.get(lang).to_string())
                        .locked(lock)
                        .help_rich(help),
                    (!state.text.is_empty()).then_some(state),
                )
            }
            (Page::Versions, "loader-version") => widgets::item(
                id,
                focused,
                RowText::new(t(lang, Str::LibLoaderVersions))
                    .locked(lock)
                    .help(t(lang, Str::LibLoaderVersionsHelp)),
                None,
            ),
            (Page::LoaderVersions, "loader-row") => {
                let Some((l, r)) =
                    (lib.loader_list.ready()).and_then(|l| l.rows.get(i).map(|r| (l, r)))
                else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                // A beta and a version without our pad in amber, the newest that fits in green, what a mod refuses in red.
                let mut help = if r.stable {
                    widgets::Rich::new().then(t(lang, Str::LibLoaderStable), Tone::Plain)
                } else {
                    widgets::Rich::new().then(t(lang, Str::LibLoaderBeta), Tone::Warn)
                };
                if l.best.as_deref() == Some(r.version.as_str()) {
                    help = help.then(t(lang, Str::LibLoaderNewestFit), Tone::Ok);
                }
                match &r.refused_by {
                    Some(m) => {
                        help = help.then(fill(t(lang, Str::LibLoaderRefused), &[m]), Tone::Danger)
                    }
                    // Most rows fit: said plain, so the one green on the list is the version to pick.
                    None if r.fits => help = help.then(t(lang, Str::LibLoaderFits), Tone::Plain),
                    None => {}
                }
                if r.drops_pad {
                    help = help.then(t(lang, Str::LibLoaderNoPad), Tone::Warn);
                }
                // The game's own version is where it stands: in green.
                let state = if r.current {
                    Some(widgets::Rich::new().push(t(lang, Str::LibCurrent), Tone::Ok))
                } else if r.pack {
                    Some(widgets::Rich::from(t(lang, Str::LibLoaderPack)))
                } else {
                    None
                };
                // The pack's version says so on its row even when it is the current one.
                if r.pack && r.current {
                    help = help.then(t(lang, Str::LibLoaderPack), Tone::Plain);
                }
                widgets::item_rich(
                    id,
                    focused,
                    RowText::new(r.version.clone()).locked(lock).help_rich(help),
                    state,
                )
            }
            (Page::Versions, "loader") => widgets::choice(
                id,
                focused,
                RowText::new(t(lang, Str::LibLoader))
                    .locked(lock)
                    .help(t(lang, Str::LibLoaderHelp)),
                loader_name(lib.shown_loader()),
            ),
            // „Ikona”: a picture of the player's own (a desktop's file chooser), its own logo shown while it wears one.
            (Page::Logo, "logo-upload") => {
                let inst = lib.instance_of(&lib.instance);
                // The Modrinth icon worn is not a picture of his own.
                let modrinth_worn = lib.logo_modrinth.as_ref().is_some_and(|(_, worn)| *worn);
                let own = inst.and_then(|g| match &g.icon {
                    library::PackIcon::Custom(_) if !modrinth_worn => Some(g),
                    _ => None,
                });
                let lead = match own {
                    Some(g) => logo_lead(&g.id, &g.icon, lock),
                    None => logo_slot(),
                };
                let state = own.map(|_| SharedString::from(t(lang, Str::LibChosen)));
                widgets::item_with_lead(
                    id,
                    focused,
                    RowText::new(t(lang, Str::LibIconUpload))
                        .locked(lock)
                        .help(t(lang, Str::LibIconUploadHelp)),
                    state,
                    lead,
                )
            }
            // „Ikona”: „Ikona z Modrintha”, the pack's own icon kept apart from his pick.
            (Page::Logo, "logo-modrinth") => {
                let Some((px, worn)) = lib.logo_modrinth.clone() else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                let state = worn.then(|| SharedString::from(t(lang, Str::LibChosen)));
                widgets::item_with_lead(
                    id,
                    focused,
                    RowText::new(t(lang, Str::LibIconModrinth))
                        .locked(lock)
                        .help(t(lang, Str::LibIconModrinthHelp)),
                    state,
                    logo_lead(&lib.instance, &library::PackIcon::Custom(px), lock),
                )
            }
            // „Ikona”: colour tile `i` (the mark on it, as the game would wear it), the worn one marked; its name is
            // read out (the tile shows only the colour) and „wybrane” is written under the worn one, so the choice is
            // never told by colour alone.
            (Page::Logo, "logo") => {
                let Some(colour) = theme::ICON_COLOURS.get(i) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                let inst = lib.instance_of(&lib.instance);
                let chosen = inst
                    .and_then(|g| library::worn_colour(&g.id, &g.icon))
                    .is_some_and(|c| c == colour);
                let label = t(lang, colour.name);
                let spoken = if chosen {
                    format!("{label}, {}", t(lang, Str::LibChosen))
                } else {
                    label.to_string()
                };
                let icon = library::PackIcon::Colour(colour.id);
                widgets::control(id, focused, spoken.into())
                    .p(space(2))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(space(1))
                    .child(icon_face("", &icon, LOGO_TILE_REM, lock))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .justify_center()
                            .h(rems(theme::CAPTION.size * theme::CAPTION.line))
                            .text(theme::CAPTION)
                            .text_color(rgb(theme::MUTED))
                            .truncate()
                            .children(chosen.then(|| t(lang, Str::LibChosen))),
                    )
            }
            // „Wybierz wersję” over Nowa gra (a modal: any page).
            (_, "pick-version") => {
                let list = lib.new_game_versions();
                let Some(v) = list.get(i).map(|v| (*v).to_string()) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                let chosen = lib.new_game_version() == Some(v.as_str());
                let state = chosen.then(|| SharedString::from(t(lang, Str::LibChosen)));
                let text = RowText::new(v.clone())
                    .locked(lock)
                    .marks(version_marks(lang, &v));
                widgets::item(id, focused, text, state)
            }
            (Page::Versions, "version") => {
                let shown = lib.shown_versions();
                let Some((v, fabric)) = shown.get(i).map(|v| (*v).clone()) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                let current = lib.versions.ready().map(|c| &c.current);
                let is_current =
                    current.is_some_and(|(cv, cl)| *cv == v.id && *cl == lib.shown_loader());
                // The date plain; a beta and a version without Fabric in amber (worth a look before choosing it).
                let mut help = widgets::Rich::new().then(&v.released, Tone::Plain);
                let neoforge = lib.shown_loader() == Loader::NeoForge;
                if neoforge && lib.versions.ready().is_some_and(|i| i.neoforge_beta(&v.id)) {
                    help = help
                        .then("NeoForge", loader_tone(Loader::NeoForge))
                        .push(" beta", Tone::Warn);
                }
                if library::lacks_shown_loader(lib.shown_loader(), fabric) {
                    let word = match lang {
                        Lang::Pl => "bez Fabric",
                        Lang::En => "no Fabric",
                    };
                    help = help.then(word, Tone::Warn);
                }
                // The game's version now: in green.
                let state = is_current
                    .then(|| widgets::Rich::new().push(t(lang, Str::LibCurrent), Tone::Ok));
                widgets::item_rich(
                    id,
                    focused,
                    RowText::new(v.id.clone())
                        .locked(lock)
                        .help_rich(help)
                        .marks(version_marks(lang, &v.id)),
                    state,
                )
            }
            (Page::Split, "players") => {
                let n = lib.players;
                widgets::stepper(
                    id,
                    focused,
                    RowText::new(t(lang, Str::LibPlayers))
                        .locked(lock)
                        .help(t(lang, Str::LibPlayersHelp)),
                    n.to_string(),
                    n > 2,
                    n < library::MAX_PLAYERS,
                )
            }
            (Page::Split, "split-layout") => widgets::choice(
                id,
                focused,
                RowText::new(t(lang, Str::SplitLayout))
                    .locked(lock)
                    .help(t(lang, Str::SplitLayoutHelp)),
                t(
                    lang,
                    if lib.split_side_by_side {
                        Str::SplitSideBySide
                    } else {
                        Str::SplitTopBottom
                    },
                ),
            ),
            (Page::Split, "split-res") => {
                let game = lib.split_seed();
                let name = game.map(|g| g.name.get(lang)).unwrap_or_default();
                widgets::stepper(
                    id,
                    focused,
                    RowText::new(t(lang, Str::AdvGameRes))
                        .locked(lock)
                        .help(t(lang, Str::SplitGameResHelp).replace("{}", name)),
                    crate::i18n::game_size_value(lang, game.and_then(|g| lib.game_size(&g.id))),
                    lib.split_height_step(false).is_some(),
                    lib.split_height_step(true).is_some(),
                )
            }
            (Page::Split, "split-start") => widgets::item(
                id,
                focused,
                RowText::new(t(lang, Str::SplitNext)).locked(lock),
                None,
            ),
            (Page::SkinFiles, "skin-file-at") => {
                let Some(f) = lib.skin_files.ready().and_then(|f| f.get(i)) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                widgets::item_with_lead(
                    id,
                    focused,
                    RowText::new(f.name.clone())
                        .locked(lock)
                        .help(f.folder.clone()),
                    None,
                    list_face(lib.list_face(id), lock),
                )
            }
            (Page::Skins, "skin-model") => widgets::choice(
                id,
                focused,
                RowText::new(t(lang, Str::LibModel))
                    .locked(lock)
                    .help(t(lang, Str::LibModelHelp)),
                t(
                    lang,
                    match lib.shown_model() {
                        SkinModel::Classic => Str::LibClassic,
                        SkinModel::Slim => Str::LibSlim,
                    },
                ),
            ),
            (Page::Skins, "skin") => {
                let Some(info) = lib.skins.ready() else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                let Some(skin) = info.skins.get(i) else {
                    return widgets::item(id, focused, RowText::new("").locked(lock), None);
                };
                let worn = info.current.as_deref() == Some(skin.id.as_str());
                let state = t(
                    lang,
                    match skin.source {
                        _ if worn => Str::LibChosen,
                        library::SkinSource::Game => Str::LibGameSkin,
                        library::SkinSource::File | library::SkinSource::Chosen => Str::LibFileSkin,
                        library::SkinSource::Profile => Str::LibAccountSkin,
                        library::SkinSource::Missing => Str::LibSkinAfterInstall,
                    },
                );
                let previewed = lib.previewed_skin().is_some_and(|p| p.id == skin.id);
                let name = if previewed {
                    format!("{} ◂", skin.name.get(lang))
                } else {
                    skin.name.get(lang).to_string()
                };
                widgets::item_with_lead(
                    id,
                    focused,
                    RowText::new(name).locked(lock),
                    Some(state.into()),
                    list_face(lib.list_face(id), lock),
                )
            }
            // A cape row, as a skin's: its picture, its name (◂ on the one in the preview) and, at the right, whether
            // the account wears it now. Row 0 is „Brak peleryny”.
            (Page::Skins, "cape") => {
                let cape = i.checked_sub(1).and_then(|c| lib.capes.as_ref()?.get(c));
                let worn = match cape {
                    Some(c) => c.active,
                    None => !(lib.capes.iter().flatten()).any(|c| c.active),
                };
                let name = match cape.map(|c| c.alias.trim()) {
                    None => t(lang, Str::CapeNone).to_string(),
                    Some("") => t(lang, Str::CapeTab).to_string(),
                    Some(alias) => alias.to_string(),
                };
                let name = if lib.shown_cape_row() == i {
                    format!("{name} ◂")
                } else {
                    name
                };
                let state: widgets::Rich = if worn {
                    widgets::Rich::new().push(t(lang, Str::CapeWorn), Tone::Ok)
                } else if cape.is_some() {
                    t(lang, Str::CapeOwned).to_string().into()
                } else {
                    widgets::Rich::new()
                };
                let outer = cape.and_then(|c| c.texture.as_ref()).map(|t| t.outer());
                widgets::item_rich_with_lead(
                    id,
                    focused,
                    RowText::new(name).locked(lock),
                    Some(state),
                    cape_lead(outer.as_deref(), cape.is_some(), lock),
                )
            }
            _ => widgets::item(id, focused, RowText::new("").locked(lock), None),
        };
        self.wired(el, id, cx)
    }

    /// The packs slider: a strip of pack pictures that slides with the
    /// focus, one focus id per card in one row (Left/Right step it, A acts, the mouse hovers a
    /// card to bring it in). On Home (`home`) the installed games, each with Graj; under the
    /// Library's hub every game and then the ready packs not installed, with Zainstaluj (and how
    /// far, on the one being installed only). A card's title is the game's name (cut short with
    /// an ellipsis), under it the Minecraft version beside the card's own verb (note 7).
    pub(super) fn slider(&self, width_rem: f32, cx: &mut Context<Self>) -> Div {
        let lang = self.state.lang;
        let lib = self.lib();
        let slides = lib.slides();
        let n = slides.len();
        // As many cards as `width_rem` takes, at least two. A strip with more cards than it shows
        // keeps a margin on both sides for its arrows (always both, so the cards never change width
        // as it scrolls), so no arrow stands over a card's text.
        let fit = |rem: f32| ((rem / SLIDE_REM) as usize).clamp(2, 5).min(n.max(1));
        let scrolls = fit(width_rem - 3.0) < n;
        let shown = if scrolls {
            fit(width_rem - 3.0 - 2.0 * SLIDER_ARROW_REM)
        } else {
            fit(width_rem - 3.0)
        };
        // The card the strip is about: the focused one, else the game Play starts.
        let current = (0..n)
            .find(|&i| self.focused(lid::slide(i)))
            .or_else(|| {
                (slides.iter())
                    .position(|s| *s == library::Slide::Game(self.state.home_target.clone()))
            })
            .unwrap_or(0);
        // The strip starts at the first card while the current one fits there (so "Moja gra" is
        // not pushed out), else scrolls just far enough to show it with one card after it; never
        // past the end. The focus arrives on the current card (state), so nothing jumps.
        // Only the keys, the pad, an arrow and the wheel move it so (`slider_follow`): a card the
        // pointer hovers takes the focus where it stands, the strip stays (else it
        // jumped under the mouse).
        let follow = (current + 2)
            .saturating_sub(shown)
            .min(n.saturating_sub(shown));
        let first = match self.slider_first.get() {
            Some(kept) if !self.slider_follow.get() => kept.min(n.saturating_sub(shown)),
            _ => follow,
        };
        self.slider_first.set(Some(first));
        self.slider_follow.set(false);
        let cards = (first..(first + shown).min(n)).map(|i| {
            let id = lid::slide(i);
            let focused = self.focused(id);
            let (key, name, minecraft, verb, status) = match &slides[i] {
                library::Slide::Game(gid) => {
                    let inst = lib.instance_of(gid);
                    (
                        inst.and_then(|g| g.pack.clone()).unwrap_or_default(),
                        inst.map(|g| g.name.get(lang).to_string())
                            .unwrap_or_else(|| gid.clone()),
                        inst.map(|g| lib.game_version(g)).unwrap_or_default(),
                        Str::Play,
                        None,
                    )
                }
                library::Slide::Ready(k) => {
                    let pack = lib.packs.ready().and_then(|p| p.get(*k));
                    let status = match lib.pack_state(*k) {
                        library::PackState::Installing(p) => Some(progress_text(lang, &p)),
                        _ => None,
                    };
                    (
                        pack.map(|p| p.id.clone()).unwrap_or_default(),
                        pack.map(|p| p.title.get(lang).to_string())
                            .unwrap_or_default(),
                        pack.map_or_else(Default::default, |p| library::ShownVersion {
                            minecraft: p.minecraft.clone(),
                            latest: true,
                            pending: false,
                        }),
                        lib.pack_verb(*k),
                        status,
                    )
                }
            };
            let acts = self.state.accepts(id);
            // The card's title is the pack's name (its own line, cut short with an ellipsis);
            // under it, smaller, the game version (or how far an install is) beside the verb, so
            // each card says what A does there (the Library mixes Graj and Zainstaluj).
            // Signed out a card is only shown: its picture faded, its title dimmed and no verb
            // (A signs in, as the hint bar says).
            let locked = self.state.locked(id);
            let version = version_line(&minecraft.minecraft);
            let latest = minecraft.latest && status.is_none();
            let label = match (version_text(lang, &minecraft).as_str(), locked) {
                ("", true) => name.clone(),
                (v, true) => format!("{name}, {v}"),
                ("", false) => format!("{}: {name}", t(lang, verb)),
                (v, false) => format!("{}: {name}, {v}", t(lang, verb)),
            };
            // The card's top: a real in-game shot where there is one (`brand::PACK_SHOTS`, muted
            // grey signed out: an image's own opacity is not drawn by every renderer), else the
            // text card (packs v2): the pack's one line and a few key items as chips; a game of
            // the player's own says what it has.
            // A ready pack's clip plays there (`crate::video`; its still or its first frame until then).
            let shot = (crate::ui::brand::pack_picture(&key))
                .or_else(|| self.clip_picture(&key))
                .map(|image| {
                    gpui::img(image)
                        .w_full()
                        .h(rems(SLIDE_PICTURE_REM))
                        .object_fit(gpui::ObjectFit::Cover)
                        .rounded(theme::radius())
                        .grayscale(locked)
                        .when(locked, |d| d.opacity(theme::DISABLED_OPACITY))
                        .into_any_element()
                });
            let pack = (lib.packs.ready().into_iter().flatten()).find(|p| p.id == key);
            let (blurb, chips): (widgets::Rich, Vec<String>) = match (pack, &slides[i]) {
                // Below 12 GB Najlepsza grafika's line recommends 16 GB (the question names Płynne shadery): in amber.
                (Some(p), _)
                    if library::packs::short_of_ram(&p.id, library::packs::host_ram_mb()) =>
                {
                    (
                        widgets::Rich::new().push(t(lang, Str::LibRamCard), Tone::Warn),
                        p.chips.iter().map(|c| c.get(lang).to_string()).collect(),
                    )
                }
                (Some(p), _) => (
                    p.line.get(lang).into(),
                    p.chips.iter().map(|c| c.get(lang).to_string()).collect(),
                ),
                (None, library::Slide::Game(gid)) => (
                    lib.instance_of(gid)
                        .map(|g| instance_line_rich(lang, g, &lib.game_version(g), unix_now()))
                        .unwrap_or_default(),
                    Vec::new(),
                ),
                (None, _) => (Default::default(), Vec::new()),
            };
            // No shot: no frame where it would be (an empty box read as a broken picture). The
            // title moves up and the slot's height holds the one short line and the chips, at most
            // two rows of them – a row that does not fit is cut whole, never a chip in half. A
            // game of the player's own has no chips: its line may take two lines.
            let has_shot = shot.is_some();
            let text_block = (!has_shot).then(|| {
                let chip = |c: String| {
                    div()
                        .flex_none()
                        .h(rems(SLIDE_CHIP_REM))
                        .px(space(2))
                        .flex()
                        .items_center()
                        .rounded(theme::radius())
                        .bg(rgb(theme::RAISE))
                        .border(theme::thin())
                        .border_color(rgb(theme::LINE))
                        .text(theme::CAPTION)
                        .text_color(rgb(theme::INK))
                        .whitespace_nowrap()
                        .child(c)
                };
                let two_lines = chips.is_empty();
                div()
                    .debug_selector(move || slide_text(i))
                    .w_full()
                    .h(rems(SLIDE_PICTURE_REM - 0.25))
                    .flex()
                    .flex_col()
                    .gap(space(1))
                    .overflow_hidden()
                    .when(locked, |d| d.opacity(theme::DISABLED_OPACITY))
                    .child({
                        let line = div()
                            .flex_none()
                            .w_full()
                            .min_w_0()
                            .text(theme::CAPTION)
                            .child(widgets::rich_text(blurb, theme::MUTED, !locked));
                        if two_lines {
                            line.line_clamp(2).text_ellipsis()
                        } else {
                            line.truncate()
                        }
                    })
                    .children((!two_lines).then(|| {
                        div()
                            .w_full()
                            .h(rems(2.0 * SLIDE_CHIP_REM + 0.25))
                            .flex()
                            .flex_wrap()
                            .content_start()
                            .gap(space(1))
                            .overflow_hidden()
                            .children(chips.into_iter().map(chip))
                    }))
            });
            let pill = div()
                .debug_selector(move || slide_pill(i))
                .flex_none()
                .px(space(2))
                .rounded(theme::radius())
                .border(theme::thin())
                .border_color(rgb(if focused {
                    theme::BRAND
                } else {
                    theme::CONTROL_LINE
                }))
                .text(theme::CAPTION)
                .text_color(rgb(theme::INK))
                .when(!acts, |d| d.opacity(0.6))
                .child(t(lang, verb));
            let card = widgets::control(id, focused, label.into())
                .flex_1()
                .min_w_0()
                .p(space(2))
                .flex()
                .flex_col()
                .gap(space(1))
                .children(shot)
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .debug_selector(move || slide_title(i))
                                .w_full()
                                .min_w_0()
                                .text(theme::LABEL)
                                .text_color(rgb(widgets::row_colours(!locked).0))
                                .truncate()
                                .child(name),
                        )
                        .children(text_block)
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(space(2))
                                .child(
                                    caption(status.unwrap_or(version))
                                        .when(locked, |d| d.text_color(rgb(theme::DIMMED)))
                                        .when(latest, |d| d.flex_none())
                                        .min_w_0()
                                        .truncate(),
                                )
                                // A card is narrow: the mark as a word in the live colour (no outline), cut before
                                // the version is.
                                .children(latest.then(|| {
                                    caption(t(lang, Str::LibLatest))
                                        .debug_selector(|| LATEST_MARK.into())
                                        .text_color(rgb(if locked {
                                            theme::DIMMED
                                        } else {
                                            theme::LIVE
                                        }))
                                        .min_w_0()
                                        .truncate()
                                }))
                                .child(div().flex_1())
                                .children((!locked).then_some(pill)),
                        ),
                );
            // A card with a menu shows it as „…” in its corner (a glyph the bundled font has) (audit item 10: right click, Y and Delete were the only
            // ways): a press opens the menu, never the card's own A.
            let menu = self.state.has_card_menu(id).then(|| {
                div()
                    .debug_selector(move || slide_menu(i))
                    .absolute()
                    .top(space(1))
                    .right(space(1))
                    .px(space(2))
                    .rounded(theme::radius())
                    .bg(rgb(theme::RAISE))
                    .border(theme::thin())
                    .border_color(rgb(theme::CONTROL_LINE))
                    .text(theme::LABEL)
                    .text_color(rgb(theme::INK))
                    .cursor_pointer()
                    .hover(|d| d.border_color(rgb(theme::BRAND_HI)))
                    .child("…")
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |shell, _, window, cx| {
                            cx.stop_propagation();
                            shell.dispatch(Msg::PointerMenu { id }, window, cx);
                        }),
                    )
            });
            self.wired(card.relative().children(menu), id, cx)
                .into_any_element()
        });
        let cards: Vec<AnyElement> = cards.collect();
        // Empty places keep a short strip's cards as wide as a full one's.
        let fillers = ((n - first).min(shown)..shown).map(|_| {
            div()
                .flex_1()
                .min_w_0()
                .p(space(2))
                .border(theme::focus_border())
                .border_color(gpui::transparent_black())
                .into_any_element()
        });
        // Where more cards wait beside the strip: an arrow over that side's picture (inside the
        // strip, so it lines up with what stands above it and stays in the safe area).
        // A press on an arrow brings the card beyond it into the strip, focused (audit item 11).
        let beyond = if first > 0 { first - 1 } else { 0 };
        let after = (first + shown).min(n.saturating_sub(1));
        let more = |on: bool, glyph: &'static str, left: bool| {
            let glyph = widgets::icon(glyph, theme::INK).size(rems(1.5));
            let to = lid::slide(if left { beyond } else { after });
            on.then(|| {
                let arrow = div()
                    .debug_selector(move || format!("{SLIDER}-more-{left}"))
                    .cursor_pointer()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |shell, _, window, cx| {
                            cx.stop_propagation();
                            shell.dispatch(Msg::PointerMoved, window, cx);
                            shell.slider_follow.set(true);
                            shell.dispatch(
                                Msg::Pointer {
                                    id: to,
                                    click: false,
                                },
                                window,
                                cx,
                            );
                        }),
                    )
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .w(rems(SLIDER_ARROW_REM - 0.5))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(glyph);
                if left {
                    arrow.left_0()
                } else {
                    arrow.right_0()
                }
            })
        };
        let left_arrow = more(first > 0, widgets::CHEVRON_LEFT, true);
        let right_arrow = more(first + shown < n, widgets::CHEVRON_RIGHT, false);
        div()
            .debug_selector(move || SLIDER.into())
            .relative()
            .w_full()
            .flex()
            .gap(space(4))
            .when(scrolls, |d| d.px(rems(SLIDER_ARROW_REM)))
            // The wheel (or a trackpad's swipe) steps the strip a card at a time (audit item 11).
            .when(scrolls, |d| {
                d.on_scroll(
                    cx.listener(move |shell, ev: &gpui::ScrollEvent, window, cx| {
                        let delta = ev.delta.pixel_delta(px(SLIDER_WHEEL_STEP_PX));
                        let along = if delta.x.abs() > delta.y.abs() {
                            delta.x
                        } else {
                            delta.y
                        };
                        shell.slider_wheel += along.as_f32();
                        let step = if shell.slider_wheel <= -SLIDER_WHEEL_STEP_PX {
                            1
                        } else if shell.slider_wheel >= SLIDER_WHEEL_STEP_PX {
                            -1
                        } else {
                            return;
                        };
                        shell.slider_wheel = 0.0;
                        let to = (current as isize + step).clamp(0, n as isize - 1) as usize;
                        cx.stop_propagation();
                        shell.dispatch(Msg::PointerMoved, window, cx);
                        shell.slider_follow.set(true);
                        shell.dispatch(
                            Msg::Pointer {
                                id: lid::slide(to),
                                click: false,
                            },
                            window,
                            cx,
                        );
                    }),
                )
            })
            .children(cards)
            .children(fillers)
            .children(left_arrow)
            .children(right_arrow)
    }

    /// A hit's icon; while it loads or where there is none, an empty space of its size (never a blank square: the
    /// names stay in one column, and the Playergency tile of our own games is not lent to someone else's pack).
    fn hit_icon(&self, url: Option<&str>) -> AnyElement {
        let side = rems(ICON_REM);
        let ready = url.and_then(|u| match self.lib().icons.get(u) {
            Some(library::IconState::Ready(icon)) => Some((u, icon.clone())),
            _ => None,
        });
        if let Some((u, icon)) = ready {
            let mut cache = self.icon_images.borrow_mut();
            if cache.len() > library::ICONS_KEPT {
                cache.clear();
            }
            let image = cache
                .entry(u.to_string())
                .or_insert_with(|| {
                    let picture =
                        image::RgbaImage::from_raw(icon.size, icon.size, icon.bgra.clone())
                            .unwrap_or_else(|| image::RgbaImage::new(1, 1));
                    std::sync::Arc::new(gpui::RenderImage::new(smallvec::smallvec![
                        image::Frame::new(picture)
                    ]))
                })
                .clone();
            return gpui::img(image)
                .w(side)
                .h(side)
                .flex_none()
                .rounded(theme::radius())
                .into_any_element();
        }
        // No picture (none, or not here yet): a plain tile in its place, never a hole beside the title (review 1.0 #25).
        div()
            .w(side)
            .h(side)
            .flex_none()
            .rounded(theme::radius())
            .bg(rgb(theme::RAISE))
            .border_1()
            .border_color(rgb(theme::LINE))
            .into_any_element()
    }

    /// A screenshot of „Zrzuty ekranu” as a GPU picture (a thumbnail, or `big`), a plain box while it decodes.
    fn shot_image(&self, name: &str, big: bool, w: gpui::Rems, h: gpui::Rems) -> AnyElement {
        let lib = self.lib();
        let Some(p) = lib
            .shot_pics
            .get(&(name.to_string(), big))
            .cloned()
            .flatten()
        else {
            return div()
                .w(w)
                .h(h)
                .flex_none()
                .rounded(theme::radius())
                .bg(rgb(theme::CONTROL_LINE))
                .into_any_element();
        };
        let key = format!("shot:{}:{name}:{big}", lib.shots_game);
        let mut cache = self.icon_images.borrow_mut();
        let image = cache
            .entry(key)
            .or_insert_with(|| {
                let rgba = image::RgbaImage::from_raw(p.w, p.h, p.bgra.clone())
                    .unwrap_or_else(|| image::RgbaImage::new(1, 1));
                std::sync::Arc::new(gpui::RenderImage::new(smallvec::smallvec![
                    image::Frame::new(rgba)
                ]))
            })
            .clone();
        gpui::img(image)
            .w(w)
            .h(h)
            .flex_none()
            .object_fit(gpui::ObjectFit::Contain)
            .rounded(theme::radius())
            .into_any_element()
    }

    /// „Zrzuty ekranu”'s side: the screenshot A showed, big, with its name (nothing before one is shown).
    fn shot_preview(&self, width: f32) -> Option<Div> {
        let lib = self.lib();
        let shot = lib.shot_at.and_then(|i| lib.shots.ready()?.get(i))?.clone();
        Some(
            div()
                .flex_none()
                .w(rems(width))
                .flex()
                .flex_col()
                .gap(space(2))
                .child(self.shot_image(&shot.name, true, rems(width), rems(width * 9.0 / 16.0)))
                .child(caption(format!(
                    "{} · {}",
                    stamp(self.state.lang, &shot.made),
                    shot.name
                ))),
        )
    }

    /// A modpack page's side: its gallery picture (once it came), its name and what it says about itself.
    fn pack_preview(&self) -> Option<Div> {
        let lib = self.lib();
        let page = lib.pack_page.ready()?;
        let w = rems(PACK_PREVIEW_REM);
        let picture = (page.picture.as_ref())
            .and_then(|u| {
                lib.pictures
                    .get(u)
                    .cloned()
                    .flatten()
                    .map(|p| (u.clone(), p))
            })
            .map(|(u, p)| {
                let mut cache = self.icon_images.borrow_mut();
                let image = cache
                    .entry(format!("picture:{u}"))
                    .or_insert_with(|| {
                        let rgba = image::RgbaImage::from_raw(p.w, p.h, p.bgra.clone())
                            .unwrap_or_else(|| image::RgbaImage::new(1, 1));
                        std::sync::Arc::new(gpui::RenderImage::new(smallvec::smallvec![
                            image::Frame::new(rgba)
                        ]))
                    })
                    .clone();
                gpui::img(image)
                    .w(w)
                    .h(rems(PACK_PREVIEW_REM * 9.0 / 16.0))
                    .rounded(theme::radius())
            });
        Some(
            div()
                .debug_selector(|| PACK_PREVIEW.into())
                .flex_none()
                .w(w)
                .flex()
                .flex_col()
                .gap(space(3))
                .children(picture)
                .child(
                    div()
                        .text(theme::HEADING)
                        .text_color(rgb(theme::INK))
                        .child(page.title.clone()),
                )
                .child(
                    div()
                        .text(theme::BODY)
                        .text_color(rgb(theme::MUTED))
                        .child(page.about.clone()),
                )
                // The authors and the pack's page on its source, credited.
                .children(
                    page.author
                        .as_ref()
                        .filter(|a| !a.is_empty())
                        .map(|a| caption(fill(t(self.state.lang, Str::LibPackBy), &[a]))),
                )
                .children(page.link.as_ref().map(|l| {
                    caption(fill(
                        t(self.state.lang, Str::LibPackSourcePage),
                        &[l.trim_start_matches("https://")],
                    ))
                })),
        )
    }

    /// „Pobierz ręcznie”: the focused file's page as a QR code (the first missing one while the retry row is
    /// focused), its name and address under it.
    fn manual_preview(&self) -> Option<Div> {
        let lib = self.lib();
        let current = self.state.focus.root().current();
        let file = match current.name {
            "manual-file" => lib.manual_files.get(current.index as usize),
            _ => None,
        }
        .or_else(|| lib.manual_files.iter().find(|f| !f.found))
        .or_else(|| lib.manual_files.first())?;
        let w = rems(MANUAL_PREVIEW_REM);
        let code = pgl_core::qr_matrix(&file.page).ok().map(|m| {
            let module = crate::ui::qr::module_for_side(
                px(MANUAL_PREVIEW_REM * self.rem() * 0.8),
                self.scale(),
                m.width,
            );
            crate::ui::qr::qr_element(&m, module)
        });
        Some(
            div()
                .debug_selector(|| MANUAL_PREVIEW.into())
                .flex_none()
                .w(w)
                .flex()
                .flex_col()
                .items_center()
                .gap(space(3))
                .children(code)
                .child(
                    div()
                        .text(theme::HEADING)
                        .text_color(rgb(theme::INK))
                        .child(file.name.clone()),
                )
                .child(caption(
                    file.page.trim_start_matches("https://").to_string(),
                )),
        )
    }

    /// The layout as the players will see it, and the last session's summary under it.
    fn split_preview(&self, w: f32) -> Div {
        let lang = self.state.lang;
        let lib = self.lib();
        let h = w * 9.0 / 16.0;
        let layout = if lib.split_side_by_side {
            pgl_core::split::Layout::SideBySide
        } else {
            pgl_core::split::Layout::TopBottom
        };
        let (ow, oh) = (1600u32, 900u32);
        let tiles = pgl_core::split::layout_in(lib.players, ow, oh, layout)
            .into_iter()
            .enumerate()
            .map(|(i, tile)| {
                let f = |v: u32, of: u32| v as f32 / of as f32;
                div()
                    .absolute()
                    .left(rems(f(tile.x, ow) * w))
                    .top(rems(f(tile.y, oh) * h))
                    .w(rems(f(tile.w, ow) * w))
                    .h(rems(f(tile.h, oh) * h))
                    .p(space(1))
                    .child(
                        div()
                            .size_full()
                            .rounded(theme::radius())
                            .border(theme::thin())
                            .border_color(rgb(theme::CONTROL_LINE))
                            .bg(rgb(theme::RAISE))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .text(theme::LABEL)
                                    .text_color(rgb(theme::INK))
                                    .child(format!("{} {}", t(lang, Str::LibPlayer), i + 1)),
                            ),
                    )
            });
        let summary = &self.state.split_summary;
        div()
            .debug_selector(|| "split-preview".into())
            .flex_none()
            .w(rems(w))
            .flex()
            .flex_col()
            .gap(space(4))
            .child(
                div()
                    .relative()
                    .w(rems(w))
                    .h(rems(h))
                    .rounded(theme::radius())
                    .bg(rgb(theme::SURFACE))
                    .children(tiles),
            )
            .children((!summary.is_empty()).then(|| {
                div()
                    .debug_selector(|| "split-summary".into())
                    .flex()
                    .flex_col()
                    .gap(space(1))
                    .child(caption(t(lang, Str::SplitSummary)))
                    .children(summary.iter().map(|line| {
                        div()
                            .text(theme::LABEL)
                            .text_color(rgb(theme::INK))
                            .child(line.clone())
                    }))
            }))
    }

    /// Whether Skórka is on screen (the preview's frame clock runs only then).
    fn on_skins(&self) -> bool {
        self.state.screen() == crate::state::Screen::Library(Page::Skins)
            && !self.state.game_running
    }

    /// Whether Profil shows the signed-in account (its card draws the skin's figure).
    fn on_profile(&self) -> bool {
        self.state.screen() == crate::state::Screen::Home
            && self.state.home_tab == crate::state::HomeTab::Profile
            && self.state.shows_name_change()
            && !self.state.game_running
    }

    /// The skin preview's picture for the skin, model, turn and window as they are now, drawn
    /// only when one of them changed (the old picture leaves the GPU with it), and dropped
    /// when Skórka is not shown.
    pub(super) fn refresh_skin_picture(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let lib = &self.state.library;
        let k = self.rem() * self.scale();
        let pixels = |rem: (f32, f32)| {
            (
                ((rem.0 * k).round() as u32).max(1),
                ((rem.1 * k).round() as u32).max(1),
            )
        };
        let texture_of = |skin: &library::Skin, model: SkinModel| match &skin.alt {
            Some(alt) if model != skin.model => alt.clone(),
            _ => skin.texture.clone(),
        };
        let wanted = if self.on_skins() {
            // Skórka's preview: the skin and the cape picked there (else the ones worn), turned as the player turns it.
            lib.previewed_skin().map(|skin| {
                let (w, h) = pixels(SKIN_PICTURE_REM);
                let model = lib.shown_model();
                let cape = lib.shown_cape().filter(|c| c.texture.is_some());
                let key = library::skin3d::PictureKey::new(
                    &skin.id,
                    cape.map(|c| c.id.as_str()),
                    model,
                    &lib.skin_view,
                    w,
                    h,
                );
                (
                    key,
                    texture_of(skin, model),
                    cape.and_then(|c| c.texture.clone()),
                )
            })
        } else if self.on_profile() {
            // Profil's card: the skin and the cape the account wears, standing still at the preview's opening turn.
            lib.worn_skin().map(|(skin, model)| {
                let (w, h) = pixels(account::FIGURE_REM);
                let cape = (lib.capes.as_deref().unwrap_or_default().iter())
                    .find(|c| c.active && c.texture.is_some());
                let key = library::skin3d::PictureKey::new(
                    &skin.id,
                    cape.map(|c| c.id.as_str()),
                    model,
                    &library::skin3d::SkinView::default(),
                    w,
                    h,
                );
                (
                    key,
                    texture_of(skin, model),
                    cape.and_then(|c| c.texture.clone()),
                )
            })
        } else {
            None
        };
        if self.skin_picture.as_ref().map(|(k, _)| k) == wanted.as_ref().map(|(k, _, _)| k) {
            return;
        }
        if let Some((_, old)) = self.skin_picture.take() {
            cx.drop_image(old, Some(window));
        }
        let Some((key, texture, cape)) = wanted else {
            return;
        };
        let started = std::time::Instant::now();
        let cam = key.camera();
        let bgra = library::skin3d::render(
            &texture,
            key.model,
            cape.as_ref(),
            &cam,
            theme::SURFACE,
            true,
        );
        let took = started.elapsed();
        self.skin_draw = (took, self.skin_draw.1.max(took));
        if let Some(picture) = image::RgbaImage::from_raw(cam.width, cam.height, bgra) {
            let image = gpui::RenderImage::new(smallvec::smallvec![image::Frame::new(picture)]);
            self.skin_picture = Some((key, std::sync::Arc::new(image)));
        }
    }

    /// Starts the skin preview's frame clock when Skórka opens: the idle spin at
    /// `skin3d::IDLE_FRAME`, the stick or a drag at `ACTIVE_FRAME`. It stops by itself when the
    /// page is left, and it redraws the window only when the turn moved.
    pub(super) fn ensure_skin_frames(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.skin_frames || !self.on_skins() {
            return;
        }
        self.skin_frames = true;
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let wait = this
                    .update(cx, |shell, _| {
                        shell.state.library.skin_view.frame_interval()
                    })
                    .unwrap_or(library::skin3d::IDLE_FRAME);
                cx.background_executor().timer(wait).await;
                let go_on = this.update_in(cx, |shell, _, cx| {
                    if !shell.on_skins() {
                        shell.skin_frames = false;
                        shell.state.library.skin_view.pause();
                        return false;
                    }
                    let view = &shell.state.library.skin_view;
                    let before = (view.yaw, view.pitch);
                    shell
                        .state
                        .update(crate::state::Msg::SkinFrame(std::time::Instant::now()));
                    let view = &shell.state.library.skin_view;
                    if (view.yaw, view.pitch) != before {
                        cx.notify();
                    }
                    true
                });
                if !matches!(go_on, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// The pointer at `at` while the preview is dragged: turns it by how far it moved; a
    /// released button (`held` no longer the left one) ends the drag.
    pub(super) fn drag_skin(
        &mut self,
        at: gpui::Point<gpui::Pixels>,
        held: Option<gpui::MouseButton>,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some(from) = self.skin_drag else {
            return;
        };
        let dragging = held == Some(gpui::MouseButton::Left);
        self.skin_drag = dragging.then_some(at);
        let (dx, dy) = ((at.x - from.x).as_f32(), (at.y - from.y).as_f32());
        self.dispatch(crate::state::Msg::SkinDrag { dx, dy, dragging }, window, cx);
    }

    /// The previewed skin as a turning 3D model, its name, its model and how to turn it (by
    /// the right stick or by the mouse, as the hints follow the last input).
    fn skin_preview(&self, cx: &mut Context<Self>) -> Option<Div> {
        let lang = self.state.lang;
        let lib = self.lib();
        let skin = lib.previewed_skin()?;
        let scale = self.scale();
        let picture = self.skin_picture.as_ref().map(|(key, image)| {
            gpui::img(image.clone())
                .w(gpui::px(key.width as f32 / scale))
                .h(gpui::px(key.height as f32 / scale))
        });
        let turn = match self.state.glyph_style() {
            crate::input::GlyphStyle::Pad => Str::LibTurnPad,
            crate::input::GlyphStyle::Keys => Str::LibTurnMouse,
        };
        Some(
            div()
                .debug_selector(|| SKIN_PREVIEW.into())
                .flex_none()
                .w(rems(SKIN_PREVIEW_REM))
                .max_w_full()
                .text_center()
                .flex()
                .flex_col()
                .items_center()
                .gap(space(2))
                .p(space(4))
                .rounded(theme::radius())
                .bg(rgb(theme::SURFACE))
                .child(
                    div()
                        .id("skin-picture")
                        .w(rems(SKIN_PICTURE_REM.0))
                        .h(rems(SKIN_PICTURE_REM.1))
                        .cursor_grab()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|shell, ev: &gpui::MouseDownEvent, _, _| {
                                shell.skin_drag = Some(ev.position);
                            }),
                        )
                        .children(picture),
                )
                .child(
                    div()
                        .text(theme::LABEL)
                        .text_color(rgb(theme::INK))
                        .child(skin.name.get(lang).to_string()),
                )
                .child(caption(t(
                    lang,
                    match lib.shown_model() {
                        SkinModel::Classic => Str::LibClassic,
                        SkinModel::Slim => Str::LibSlim,
                    },
                )))
                // The cape on the figure, by its name (only for an account that has capes).
                .children((lib.cape_rows() > 0).then(|| {
                    let name = match lib.shown_cape().map(|c| c.alias.trim()) {
                        None => t(lang, Str::CapeNone).to_string(),
                        Some("") => t(lang, Str::CapeTab).to_string(),
                        Some(alias) => format!("{}: {alias}", t(lang, Str::CapeTab)),
                    };
                    caption(name).debug_selector(|| SKIN_PREVIEW_CAPE.into())
                }))
                .child(caption(t(lang, turn))),
        )
    }
}

/// The picture before a cape row, in the place and size of a skin row's head: the cape's outer side (10×16 texels)
/// as crisp squares, whole and centred; an owned cape whose picture is not cached as its outline; „Brak peleryny”
/// an empty box, so the names stay in one column.
fn cape_lead(outer: Option<&[u32]>, owned: bool, dimmed: bool) -> gpui::AnyElement {
    let slot = div()
        .flex_none()
        .w(rems(LIST_FACE_REM))
        .h(rems(LIST_FACE_REM))
        .flex()
        .justify_center();
    // Ten texels wide in the slot's height of sixteen.
    let picture = div().h_full().w(rems(LIST_FACE_REM * 10.0 / 16.0));
    let picture = match outer.filter(|o| o.len() == 160) {
        Some(px) => picture.flex().flex_col().children(px.chunks(10).map(|row| {
            div().flex_1().flex().children(row.iter().map(|argb| {
                let cell = div().flex_1();
                if argb >> 24 == 0 {
                    cell
                } else {
                    cell.bg(rgb(argb & 0xff_ffff))
                }
            }))
        })),
        None if owned => picture
            .border(theme::thin())
            .border_color(rgb(theme::MUTED)),
        None => picture,
    };
    slot.child(picture)
        .when(dimmed, |d| d.opacity(theme::DISABLED_OPACITY))
        .into_any_element()
}

/// The head before a skin row ([`LibraryState::list_face`]): Konto's face renderer, dimmed with
/// the row's text while the row waits for a sign-in. Without a face an empty box of the same
/// size keeps the names in line (no stand-in head).
fn list_face(face: Option<&[u32]>, dimmed: bool) -> gpui::AnyElement {
    let Some(face) = face else {
        return div()
            .flex_none()
            .w(rems(LIST_FACE_REM))
            .h(rems(LIST_FACE_REM))
            .into_any_element();
    };
    crate::ui::screens::account::face(Some(face), LIST_FACE_REM)
        .when(dimmed, |d| d.opacity(theme::DISABLED_OPACITY))
        .into_any_element()
}

/// A game's icon as a row's lead (dimmed signed out): its picture, or the mark on its colour – one size and one
/// rounding for all three, so a list of games shares one shape.
pub(super) fn logo_lead(id: &str, icon: &library::PackIcon, dimmed: bool) -> gpui::AnyElement {
    icon_face(id, icon, LOGO_LEAD_REM, dimmed)
}

/// A game's icon `side` rem square (dimmed: a picture greyed and faded, a colour tile faded).
fn icon_face(id: &str, icon: &library::PackIcon, side: f32, dimmed: bool) -> gpui::AnyElement {
    if let Some(colour) = library::worn_colour(id, icon) {
        return crate::ui::brand::icon_tile(colour.rgb, rems(side))
            .when(dimmed, |d| d.opacity(theme::DISABLED_OPACITY))
            .into_any_element();
    }
    let library::PackIcon::Custom(px) = icon else {
        return logo_slot();
    };
    match crate::ui::brand::picture_icon(px) {
        Some(image) => gpui::img(image)
            .flex_none()
            .w(rems(side))
            .h(rems(side))
            .rounded(theme::radius())
            .grayscale(dimmed)
            .when(dimmed, |d| d.opacity(theme::DISABLED_OPACITY))
            .into_any_element(),
        None => logo_slot(),
    }
}

/// An empty logo's place (the row lines up with those that have one).
fn logo_slot() -> gpui::AnyElement {
    div()
        .flex_none()
        .w(rems(LOGO_LEAD_REM))
        .h(rems(LOGO_LEAD_REM))
        .rounded(theme::radius())
        .border(theme::thin())
        .border_color(rgb(theme::LINE))
        .into_any_element()
}

/// The side of a logo in a row, in rem.
pub(super) const LOGO_LEAD_REM: f32 = 2.5;
/// The side of a colour tile on „Ikona”'s page, in rem (bigger than a row's lead: the tile is what is chosen).
const LOGO_TILE_REM: f32 = 3.0;

/// The side of a skin row's head, in rem (eight 4 px squares at 16 px to the rem).
const LIST_FACE_REM: f32 = 2.0;

/// The support icons of Minecraft `version` (`pgl_core::support::support_of`: what a game of it gets today), named by
/// the Library's three switches of the same features.
fn version_marks(lang: Lang, version: &str) -> widgets::Marks {
    let s = pgl_core::support::support_of(version);
    widgets::Marks::new(
        s.pad,
        s.split,
        s.lan,
        [
            t(lang, Str::LibPadSupport).into(),
            t(lang, Str::LibSplitSupport).into(),
            t(lang, Str::LibLanSupport).into(),
        ],
    )
}

#[cfg(test)]
mod tests {
    /// A ready pack's question names our mods first (the pad, the split-screen slot in
    /// preparation), then the Modrinth list with the voice chat's beta marked.
    #[test]
    fn a_pack_question_lists_our_mods_first_and_marks_a_beta() {
        use crate::i18n::{Lang, Str, t};
        let packs = crate::library::packs::ready().unwrap();
        for pack in &packs {
            for lang in [Lang::Pl, Lang::En] {
                let text = super::pack_contents(lang, pack, 16_384);
                let lines: Vec<&str> = text.lines().collect();
                assert_eq!(lines.len(), 3, "{}: {text}", pack.id);
                // Below 12 GB Najlepsza grafika's question recommends 16 GB and names Płynne shadery
                // as its second line; the other packs' questions stay as they are.
                let low = super::pack_contents(lang, pack, 8_192);
                let low: Vec<&str> = low.lines().collect();
                if pack.id == "shadery" {
                    assert_eq!(low.len(), 4, "{low:?}");
                    assert_eq!(low[1], t(lang, Str::LibRamAsk));
                    let other = &packs
                        .iter()
                        .find(|p| p.id == "shadery-plynne")
                        .unwrap()
                        .title;
                    assert!(low[1].contains(other.get(lang)), "{low:?}");
                    assert_eq!(&low[2..], &lines[1..]);
                } else {
                    assert_eq!(low, lines);
                }
                // The VR pack: no pad mod, no split screen; what it needs instead.
                if pack.vr {
                    assert_eq!(lines[1], t(lang, Str::LibVrPackNote), "{text}");
                    assert!(!text.contains("Playergency Pad ·"), "{text}");
                    assert!(lines[2].ends_with("Sodium, Vivecraft"), "{text}");
                    continue;
                }
                let ours = if lang == Lang::Pl {
                    "Od Playergency: Playergency Pad · Podzielony ekran"
                } else {
                    "From Playergency: Playergency Pad · Split screen"
                };
                assert_eq!(lines[1], ours);
                assert!(
                    lines[2].contains("Simple Voice Chat (beta)"),
                    "{}: {text}",
                    pack.id
                );
            }
        }
    }

    use super::*;

    /// Review 1.0 #24: a refused import does not ask „Zaimportować?” over a lone „Anuluj”: it says it cannot be
    /// imported and why, and its button closes it; an import that can go on still asks.
    #[test]
    fn a_refused_import_says_so_and_closes() {
        let found = crate::library::addgame::FakeGames::sample_found();
        let refused = found.iter().find(|f| f.refused.is_some()).unwrap().clone();
        let fine = found.iter().find(|f| f.refused.is_none()).unwrap().clone();
        let refused = library::Confirm::Import(refused);
        let fine = library::Confirm::Import(fine);
        for lang in [Lang::Pl, Lang::En] {
            let (kind, title, text, _) = confirm_text(lang, &refused);
            assert_eq!((kind, title), (Notice::Error, Str::LibImportRefusedTitle));
            assert!(!t(lang, title).ends_with('?'), "{}", t(lang, title));
            assert!(text.contains("Quilt"), "{text}");
            assert!(
                !text.contains(t(lang, Str::LibImportText).split(" – ").nth(1).unwrap()),
                "{text}"
            );
            assert_eq!(confirm_text(lang, &fine).1, Str::LibImportTitle);
        }
        assert!(library::LibraryState::only_cancel(&refused));
        assert_eq!(cancel_label(&refused), Str::Close);
        assert_eq!(cancel_label(&fine), Str::Cancel);
    }

    /// An instance that replaces part of the game (Better than Adventure) asks as any import does, with one line
    /// more under the question; one without that line asks as before.
    #[test]
    fn an_import_that_replaces_part_of_the_game_says_so_under_the_question() {
        use crate::library::addgame::CHANGES_GAME;
        let found = crate::library::addgame::FakeGames::sample_found();
        let bta = (found.iter())
            .find(|f| f.name.starts_with("Better than Adventure"))
            .unwrap()
            .clone();
        let mut plain = bta.clone();
        plain.note = None;
        for lang in [Lang::Pl, Lang::En] {
            let (kind, title, text, verb) =
                confirm_text(lang, &library::Confirm::Import(bta.clone()));
            assert_eq!(
                (kind, title, verb),
                (Notice::Info, Str::LibImportTitle, Str::LibImport)
            );
            let line = if lang == Lang::Pl {
                CHANGES_GAME.0
            } else {
                CHANGES_GAME.1
            };
            let (_, _, before, _) = confirm_text(lang, &library::Confirm::Import(plain.clone()));
            assert_eq!(text, format!("{before}\n{line}"));
            assert!(!before.contains(line));
        }
    }

    #[test]
    fn texts_of_the_shell_screens() {
        assert_eq!(date(Lang::Pl, "2026-09-24"), "24.09.2026");
        assert_eq!(date(Lang::En, "2026-09-04"), "4 Sep 2026");
        assert_eq!(stamp(Lang::Pl, "2026-12-12 18:45"), "12.12.2026 18:45");
        assert_eq!(stamp(Lang::En, "2026-12-05 09:12"), "5 Dec 2026 09:12");
        for odd in ["", "2026-13-01", "2026-9-24", "dziś"] {
            assert_eq!(date(Lang::Pl, odd), odd);
        }
        assert_eq!(size(Lang::Pl, 312), "312\u{a0}MB");
        assert_eq!(size(Lang::Pl, 1480), "1,5\u{a0}GB");
        assert_eq!(size(Lang::En, 1480), "1.5\u{a0}GB");
        assert_eq!(downloads(Lang::Pl, 98_400_000), "98,4\u{a0}mln pobrań");
        let pl = |n| downloads(Lang::Pl, n);
        assert_eq!(pl(0), "0\u{a0}pobrań");
        assert_eq!(pl(1), "1\u{a0}pobranie");
        for n in [2, 3, 4, 22, 104, 742] {
            assert!(pl(n).ends_with("\u{a0}pobrania"), "{}", pl(n));
        }
        for n in [5, 11, 12, 14, 20, 112, 745] {
            assert!(pl(n).ends_with("\u{a0}pobrań"), "{}", pl(n));
        }
        assert_eq!(pl(742), "742\u{a0}pobrania");
        assert_eq!(pl(1_000), "1,0\u{a0}tys. pobrań");
        assert_eq!(pl(12_345), "12,3\u{a0}tys. pobrań");
        assert_eq!(pl(999_949), "999,9\u{a0}tys. pobrań");
        assert_eq!(pl(999_950), "1,0\u{a0}mln pobrań");
        assert_eq!(pl(40_000), "40,0\u{a0}tys. pobrań");
        assert_eq!(pl(1_240_000), "1,2\u{a0}mln pobrań");
        // Never „0,0 mln”.
        assert!(!pl(40_000).contains("0,0\u{a0}mln"));
        let en = |n| downloads(Lang::En, n);
        assert_eq!(en(1), "1 download");
        assert_eq!(en(742), "742 downloads");
        assert_eq!(en(12_345), "12.3K downloads");
        assert_eq!(en(1_240_000), "1.2M downloads");
        assert_eq!(played(Lang::Pl, Some(1)), "wczoraj");
        assert_eq!(played(Lang::En, None), "never played");
        assert_eq!(fill("„{}” · {} ({})", &["a", "b", "3"]), "„a” · b (3)");
        assert_eq!(mods_count(Lang::Pl, 1), "1\u{a0}mod");
        assert_eq!(mods_count(Lang::Pl, 3), "3\u{a0}mody");
        assert_eq!(mods_count(Lang::Pl, 12), "12\u{a0}modów");
        assert_eq!(mods_count(Lang::Pl, 22), "22\u{a0}mody");
        assert_eq!(mods_count(Lang::En, 1), "1\u{a0}mod");
    }
}
