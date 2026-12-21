//! What a Minecraft version gets from us today, as the launcher's version lists show it: three icons – pad, split
//! screen, LAN – beside every version that has each, and nothing else (icons only, no text notice). One pure rule, used by every list (Nowa gra, Wersja gry, the game cards) and the support table:
//!
//! - **pad**: only a released module's version (26.3, 26.4 in 1.0) with a jar of ours ([`crate::pad::has_module`]).
//! - **split**: every version whose game opens a world (split screen on every version).
//! - **lan**: every version with Mojang's own „Otwórz w sieci LAN”: 1.3 and later, the snapshots included
//!   ([`before_lan`]: the cut is Mojang's id `1.3`, by its release time, checked over every id of the manifest copy in
//!   `docs/data/mojang-versions.tsv`), whose game opens a world.
//!
//! A game Mojang shipped broken (no world opens, [`crate::pad::game_fault`]) shows none.

/// The three features of one version (see the module's text).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Support {
    pub pad: bool,
    pub split: bool,
    pub lan: bool,
}

/// What Minecraft `minecraft` (a Mojang id) gets today (see the module's text).
pub fn support_of(minecraft: &str) -> Support {
    let plays = !crate::pad::game_fault(minecraft);
    Support {
        pad: plays && crate::modules::released(minecraft) && crate::pad::has_module(minecraft),
        split: plays,
        lan: plays && !before_lan(minecraft),
    }
}

/// Whether a pre-1.3 `minecraft` plays split and LAN on one of our old servers (`legacyserver::lan_hostable`): only in
/// the build that has them (feature `old-versions`: the rig and the dev build); the shipped launcher has none yet.
pub fn old_lan_hostable(minecraft: &str) -> bool {
    #[cfg(feature = "old-versions")]
    return crate::legacyserver::lan_hostable(minecraft);
    #[cfg(not(feature = "old-versions"))]
    {
        let _ = minecraft;
        false
    }
}

/// What `minecraft`'s module can do as built, released or not (the support table's "later").
pub fn built(minecraft: &str) -> Support {
    crate::modules::built(|| support_of(minecraft))
}

/// Whether `minecraft` is older than 1.3, the first version with an integrated server and its own LAN: the ids of
/// Mojang's `old_alpha` and `old_beta` types (pre-Classic `rd-`, Classic `c0.`, Indev `in-`, Infdev `inf-`, Alpha
/// `a1.`, Beta `b1.`) and the releases 1.0–1.2.5. The manifest has no snapshot between 1.2.5 and 1.3 (checked over
/// every id in `docs/data/mojang-versions.tsv` by its release time).
pub fn before_lan(minecraft: &str) -> bool {
    const OLD: [&str; 6] = ["rd-", "c0.", "in-", "inf-", "a1.", "b1."];
    if OLD.iter().any(|p| minecraft.starts_with(p)) {
        return true;
    }
    let mut parts = minecraft.split('.');
    parts.next() == Some("1")
        && parts
            .clone()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        && parts
            .next()
            .and_then(|minor| minor.parse::<u32>().ok())
            .is_some_and(|minor| minor <= 2)
}

/// The support table's language (the README is English, the landing page Polish and English).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableLang {
    En,
    Pl,
}

/// One cell of the support table: shipped now, coming in an update (the module is built, not released), or neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cell {
    Yes,
    Later,
    No,
}

/// The support table's rows (generated from the released-modules list, never kept by hand): every
/// module of `data/modules.toml`, the released ones first, each with pad, split screen and LAN.
pub fn table_rows() -> Vec<(&'static str, [Cell; 3])> {
    let cell = |now: bool, built: bool| match (now, built) {
        (true, _) => Cell::Yes,
        (false, true) => Cell::Later,
        _ => Cell::No,
    };
    let mut mods: Vec<&crate::modules::Module> = crate::modules::modules().iter().collect();
    mods.sort_by_key(|m| !m.released);
    // An unreleased module's pad is "later": its jar is not in a shipped build (only the released
    // modules' jars are embedded). Split and LAN need no jar of ours (the icons' rules).
    let yes = |b: bool| if b { Cell::Yes } else { Cell::No };
    mods.into_iter()
        .map(|m| {
            let v = m.version.as_str();
            if !m.released {
                let s = support_of(v);
                // A pre-1.3 module brings its LAN with it (the launcher's own old servers), so its LAN is "later".
                let lan = if s.lan {
                    Cell::Yes
                } else if before_lan(v) {
                    Cell::Later
                } else {
                    Cell::No
                };
                return (v, [Cell::Later, yes(s.split), lan]);
            }
            let b = built(v);
            (
                v,
                [
                    cell(b.pad, b.pad),
                    cell(b.split, b.split),
                    cell(b.lan, b.lan),
                ],
            )
        })
        .collect()
}

struct Words {
    head: [&'static str; 4],
    yes: &'static str,
    later: &'static str,
    no: &'static str,
    others: &'static str,
    planned: &'static str,
    considered: &'static str,
}

fn words(lang: TableLang) -> Words {
    match lang {
        TableLang::En => Words {
            head: ["Minecraft", "Gamepad", "Split screen", "LAN"],
            yes: "Yes",
            later: "Later",
            no: "–",
            others: "Every other version: split screen, and LAN from 1.3, without the gamepad.",
            planned: "Planned",
            considered: "considered",
        },
        TableLang::Pl => Words {
            head: ["Minecraft", "Pad", "Podzielony ekran", "LAN"],
            yes: "Tak",
            later: "Później",
            no: "–",
            others: "Pozostałe wersje: podzielony ekran i LAN od 1.3, bez pada.",
            planned: "W planach",
            considered: "rozważane",
        },
    }
}

fn planned_items(lang: TableLang, w: &Words) -> Vec<String> {
    crate::modules::planned()
        .iter()
        .map(|p| {
            let text = match lang {
                TableLang::En => p.en.as_str(),
                TableLang::Pl => p.pl.as_str(),
            };
            match p.status {
                crate::modules::Status::Planned => text.to_string(),
                crate::modules::Status::Considered => format!("{text} ({})", w.considered),
            }
        })
        .collect()
}

fn cell_word(w: &Words, c: Cell) -> &'static str {
    match c {
        Cell::Yes => w.yes,
        Cell::Later => w.later,
        Cell::No => w.no,
    }
}

/// The support table as Markdown (the README): the versions table, the line on every other version, the planned list.
pub fn table_markdown(lang: TableLang) -> String {
    let w = words(lang);
    let mut out = format!("| {} |\n|---|---|---|---|\n", w.head.join(" | "));
    for (v, cells) in table_rows() {
        let c = cells.map(|c| cell_word(&w, c));
        out += &format!("| {v} | {} | {} | {} |\n", c[0], c[1], c[2]);
    }
    out += &format!("\n{}\n\n**{}**\n\n", w.others, w.planned);
    for item in planned_items(lang, &w) {
        out += &format!("- {item}\n");
    }
    out
}

/// The README's part of the support table: the versions table and the line on every other version, without the
/// planned list (the public README makes no promises). `pgl support-table --format readme` prints it; the README
/// carries it between [`README_START`] and [`README_END`], and a test fails when the two differ.
pub fn table_readme(lang: TableLang) -> String {
    let full = table_markdown(lang);
    let planned = format!("\n**{}**\n", words(lang).planned);
    full[..full.find(&planned).unwrap_or(full.len())]
        .trim_end()
        .to_string()
}

/// The markers around the generated table in the public README.
pub const README_START: &str = "<!-- support-table: generated by `pgl support-table --format readme`, never edited by hand -->";
/// See [`README_START`].
pub const README_END: &str = "<!-- /support-table -->";

/// The support table as an HTML fragment (the landing page; no script, no style: classes only): a table with a class
/// per cell (`yes`, `later`, `no`), the line on every other version, the planned list. Every text is escaped.
pub fn table_html(lang: TableLang) -> String {
    let w = words(lang);
    let esc = |t: &str| {
        t.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let mut out = String::from("<table class=\"pgl-support\">\n<thead><tr>");
    for h in w.head {
        out += &format!("<th scope=\"col\">{}</th>", esc(h));
    }
    out += "</tr></thead>\n<tbody>\n";
    for (v, cells) in table_rows() {
        out += &format!("<tr><th scope=\"row\">{}</th>", esc(v));
        for c in cells {
            let class = match c {
                Cell::Yes => "yes",
                Cell::Later => "later",
                Cell::No => "no",
            };
            out += &format!("<td class=\"{class}\">{}</td>", esc(cell_word(&w, c)));
        }
        out += "</tr>\n";
    }
    out += &format!(
        "</tbody>\n</table>\n<p class=\"pgl-support-others\">{}</p>\n<h3>{}</h3>\n<ul class=\"pgl-planned\">\n",
        esc(w.others),
        esc(w.planned)
    );
    for item in planned_items(lang, &w) {
        out += &format!("<li>{}</li>\n", esc(&item));
    }
    out += "</ul>\n";
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The public README (public/README.md here, README.md in the public tree) carries exactly the generated table.
    #[test]
    fn readme_carries_the_generated_support_table() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let found = ["public/README.md", "README.md"]
            .iter()
            .filter_map(|p| std::fs::read_to_string(root.join(p)).ok())
            .map(|t| t.replace("\r\n", "\n"))
            .collect::<Vec<_>>();
        if found.is_empty() {
            // A test binary run away from its source tree (the ARM64 check's qemu run): nothing to compare.
            eprintln!("no README beside the sources: skipped");
            return;
        }
        let text = (found.into_iter())
            .find(|t| t.contains(README_START))
            .expect("a README with the support table's markers");
        let start = text.find(README_START).unwrap() + README_START.len();
        let end = text[start..].find(README_END).expect("the end marker") + start;
        assert_eq!(
            text[start..end].trim(),
            table_readme(TableLang::En),
            "the README's support table is stale: paste `pgl support-table --format readme` between its markers"
        );
    }

    fn s(pad: bool, split: bool, lan: bool) -> Support {
        Support { pad, split, lan }
    }

    /// The icons' rules, for every id of Mojang's manifest in the shipped scope: the pad only on a
    /// released module, split on every version, LAN from 1.3; a broken game none.
    #[test]
    fn icons_pad_on_released_modules_split_everywhere_lan_from_1_3() {
        for (id, want) in [
            ("26.3", s(true, true, true)),
            ("26.4", s(true, true, true)),
            ("1.20.1", s(false, true, true)),
            ("1.8.9", s(false, true, true)),
            ("1.3", s(false, true, true)),
            ("1.2.5", s(false, true, false)),
            ("b1.7.3", s(false, true, false)),
            ("rd-132211", s(false, true, false)),
            ("13w47a", s(false, false, false)),
            ("15w41a", s(false, false, false)),
            ("99w99z", s(false, true, true)),
        ] {
            assert_eq!(
                crate::modules::scoped(false, || support_of(id)),
                want,
                "{id}"
            );
        }
        crate::modules::scoped(false, || {
            for (id, _, _) in manifest() {
                let plays = !crate::pad::game_fault(id);
                let want = s(
                    plays && crate::modules::is_released(id),
                    plays,
                    plays && !before_lan(id),
                );
                assert_eq!(support_of(id), want, "{id}");
            }
        });
    }

    /// The shipped launcher's scope: every Mojang id outside a
    /// released module runs vanilla – no pad jar with any loader, no join jar, Mojang's own Java, no late join, no move
    /// onto Fabric or Ornithe, no server of ours, no icon, the pad "later" where a module is built – and a released id
    /// keeps everything.
    #[test]
    fn outside_a_released_module_the_game_runs_vanilla() {
        use crate::{instance, modules, pad};
        let mojang = crate::mojang::version::JavaReq {
            component: "jre-legacy".into(),
            major_version: 8,
        };
        let cfg = |id: &str, loader: Option<&str>| -> crate::InstanceConfig {
            let loader = loader.map_or(String::new(), |l| format!("fabric_loader = \"{l}\"\n"));
            toml::from_str(&format!("name = \"t\"\nminecraft = \"{id}\"\n{loader}")).unwrap()
        };
        modules::scoped(false, || {
            let mut vanilla = 0;
            for (id, _, _) in manifest() {
                if modules::is_released(id) {
                    continue;
                }
                vanilla += 1;
                for loader in [None, Some(pad::LOADER), Some("0.20.1")] {
                    assert_eq!(pad::jar_for(id, loader), None, "{id} {loader:?}");
                    assert!(!pad::applies(id, loader), "{id} {loader:?}");
                    assert_eq!(
                        pad::why_not(id, loader),
                        Some(pad::NotHere::NotReleased),
                        "{id}"
                    );
                    let java = pad::game_java(id, loader, true, mojang.clone());
                    assert_eq!(
                        (java.component.as_str(), java.major_version),
                        ("jre-legacy", 8),
                        "{id}"
                    );
                    assert!(!pad::joins_late(id, loader, true), "{id}");
                    assert!(!pad::alpha_join_for(id, loader), "{id}");
                }
                assert!(pad::join_jar(id).is_none(), "{id}");
                assert!(!pad::has_module(id) && !pad::fits_minecraft(id), "{id}");
                assert!(!pad::moves_onto_fabric(id), "{id}");
                assert!(!instance::wants_fabric(&cfg(id, None)), "{id}");
                assert!(!instance::wants_ornithe(&cfg(id, None)), "{id}");
                assert!(!old_lan_hostable(id), "{id}");
                assert!(!support_of(id).pad, "{id}");
                // A module built but not released: the pad comes later, never "not for this version".
                if built(id).pad {
                    assert!(pad::comes_later(id), "{id}");
                }
            }
            assert!(vanilla > 900, "{vanilla}");
            for id in modules::released_versions() {
                assert_eq!(support_of(id), s(true, true, true), "{id}");
                assert!(pad::jar_for(id, Some(pad::LOADER)).is_some(), "{id}");
                assert!(pad::has_module(id) && pad::moves_onto_fabric(id), "{id}");
                assert!(instance::wants_fabric(&cfg(id, None)), "{id}");
            }
            assert_eq!(pad::minecraft_wanted(), "26.3, 26.4, 26.4.1");
            // What the modules can do as built stays readable where the build carries their jars (`all-jars`).
            if crate::pad::ALL_JARS {
                assert_eq!(built("1.8.9"), s(true, true, true));
                assert_eq!(built("b1.7.3"), s(true, true, false));
                assert_eq!(built("1.20.1"), s(true, true, true));
            }
            // A listed module not released yet is "later" whatever the build carries.
            for m in modules::modules().iter().filter(|m| !m.released) {
                assert!(pad::comes_later(&m.version), "{}", m.version);
            }
        });
    }

    /// The shipped launcher still starts every Mojang version, only without our mods. In the shipped
    /// scope (and in this crate's own build, which carries the released jars only) the old eras and a snapshot plan a
    /// vanilla game: no loader moved onto, no pad or join jar, Mojang's own Java, no Pad icon.
    #[test]
    fn old_versions_still_start_vanilla() {
        use crate::{instance, modules, pad};
        let mojang = crate::mojang::version::JavaReq {
            component: "jre-legacy".into(),
            major_version: 8,
        };
        modules::scoped(false, || {
            for id in [
                "a1.2.6",
                "b1.7.3",
                "1.2.5",
                "1.8.9",
                "1.20.1",
                "26.4-snapshot-2",
            ] {
                let cfg: crate::InstanceConfig =
                    toml::from_str(&format!("name = \"t\"\nminecraft = \"{id}\"\n")).unwrap();
                assert!(
                    !instance::wants_fabric(&cfg) && !instance::wants_ornithe(&cfg),
                    "{id}"
                );
                assert_eq!(pad::jar_for(id, None), None, "{id}");
                assert!(pad::join_jar(id).is_none(), "{id}");
                let java = pad::game_java(id, None, true, mojang.clone());
                assert_eq!(
                    (java.component.as_str(), java.major_version),
                    ("jre-legacy", 8),
                    "{id}"
                );
                // Our pad never; split and LAN as the icons' rules say.
                assert!(!support_of(id).pad, "{id}");
            }
        });
    }

    /// The table follows the list: 26.3, 26.4 and 26.4.1 shipped with all three, the candidates "later", online play only
    /// "considered"; Markdown and HTML say the same, the HTML escaped and without a script.
    #[test]
    fn the_support_table_is_generated_from_the_module_list() {
        let rows = crate::modules::scoped(false, table_rows);
        assert_eq!(rows, table_rows(), "the same in either scope");
        let yes = [Cell::Yes; 3];
        assert_eq!(&rows[..3], &[("26.3", yes), ("26.4", yes), ("26.4.1", yes)]);
        for (v, cells) in &rows[3..] {
            let lan = if before_lan(v) {
                Cell::Later
            } else {
                Cell::Yes
            };
            assert_eq!(cells, &[Cell::Later, Cell::Yes, lan], "{v}");
        }
        assert_eq!(rows.len(), crate::modules::modules().len());
        let md = table_markdown(TableLang::En);
        assert!(md.starts_with("| Minecraft | Gamepad | Split screen | LAN |\n|---|---|---|---|\n| 26.3 | Yes | Yes | Yes |\n| 26.4 | Yes | Yes | Yes |\n| 26.4.1 | Yes | Yes | Yes |\n"), "{md}");
        assert!(md.contains("| 1.8.9 | Later | Yes | Yes |"), "{md}");
        assert!(md.contains("| b1.7.3 | Later | Yes | Later |"), "{md}");
        assert!(
            md.contains("- LAN play on versions before 1.3 through the launcher's own servers (considered)\n"),
            "{md}"
        );
        assert!(!md.to_lowercase().contains("voxy"), "{md}");
        assert!(
            md.contains(
                "- Online play over the internet with the launcher's own relay (considered)\n"
            ),
            "{md}"
        );
        assert!(!md.contains("CurseForge (considered)"));
        let pl = table_markdown(TableLang::Pl);
        assert!(
            pl.contains("| 26.4.1 | Tak | Tak | Tak |")
                && pl.contains("(rozważane)")
                && pl.contains("**W planach**"),
            "{pl}"
        );
        let html = table_html(TableLang::En);
        assert!(html.starts_with("<table class=\"pgl-support\">"), "{html}");
        assert!(
            html.contains("<tr><th scope=\"row\">26.3</th><td class=\"yes\">Yes</td>"),
            "{html}"
        );
        assert!(html.contains("<td class=\"later\">Later</td>"));
        assert!(
            html.contains("launcher&#39;s")
                || html.contains("launcher's own relay (considered)</li>"),
            "{html}"
        );
        assert!(!html.contains("<script") && !html.contains("style="));
        assert_eq!(
            table_html(TableLang::Pl).matches("<tr>").count(),
            rows.len() + 1
        );
        assert_eq!(table_markdown(TableLang::En), md, "deterministic");
    }

    /// The ids of Mojang's manifest as the repository keeps it: (id, type, release time).
    fn manifest() -> Vec<(&'static str, &'static str, &'static str)> {
        include_str!("../../../docs/data/mojang-versions.tsv")
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .filter_map(|l| {
                let mut f = l.split('\t');
                Some((f.next()?, f.next()?, f.next()?))
            })
            .collect()
    }

    /// The era cut read from the id agrees with the release time for every id Mojang lists (1.3 came out
    /// 2012-07-25), so April Fools names, 26.x pre-releases and Classic ids land on the right side.
    #[test]
    fn the_lan_era_is_cut_at_1_3_for_every_manifest_id() {
        let rows = manifest();
        assert!(rows.len() > 900, "{}", rows.len());
        let cut = rows
            .iter()
            .find(|(id, ..)| *id == "1.3")
            .map(|(_, _, t)| *t)
            .unwrap();
        for (id, kind, time) in rows {
            assert_eq!(before_lan(id), time < cut, "{id} ({kind}, {time})");
        }
    }
}
