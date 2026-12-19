//! „Wersja loadera”, the app's side of `pgl_core::loaderfit`: the automatic fix's button
//! („Zmień Fabric na 0.16.10”), the sentence that says which two mods disagree when no version fits them all, and the
//! list Wersja gry opens (every version of its loader for its Minecraft, each marked).

use pgl_core::loaderfit::{self, Fit, Pick, Span};

use super::{ModFix, Text};

/// One version of the list „Wersja loadera” shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderRow {
    pub version: String,
    pub stable: bool,
    /// The game's version now.
    pub current: bool,
    /// The version the game's pack names (only in a pack's game that recorded it).
    pub pack: bool,
    /// Fits every installed mod (and keeps our pad where the game has it).
    pub fits: bool,
    /// The first mod that refuses it (its name).
    pub refused_by: Option<String>,
    /// Our pad jar would not run on it (where the game has the pad now).
    pub drops_pad: bool,
}

/// The game's loader versions as the page shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderList {
    pub instance: String,
    /// The loader as Wersja gry names it (what a pick saves).
    pub kind: super::Loader,
    /// The loader's name (`Fabric`, `NeoForge`, …).
    pub loader: String,
    pub minecraft: String,
    pub current: String,
    /// The version the game's pack names, where it is a pack's game that recorded it.
    pub pack: Option<String>,
    /// The automatic pick: the newest version that fits every mod (`None`: the game's own fits, or none does).
    pub best: Option<String>,
    /// Why none fits, when none does (the same sentence as the pre-flight's message).
    pub conflict: Option<Text>,
    pub rows: Vec<LoaderRow>,
}

/// The rows of `fit` as the page shows them, the pack's version marked.
pub fn list(instance: &str, minecraft: &str, fit: &Fit, pack: Option<String>) -> LoaderList {
    let rows = (fit.rows.iter())
        .map(|r| LoaderRow {
            version: r.version.clone(),
            stable: r.stable,
            current: r.version == fit.current,
            pack: pack.as_deref() == Some(r.version.as_str()),
            fits: r.fits(),
            refused_by: r.refused_by.first().map(|&i| fit.needs[i].name.clone()),
            drops_pad: r.pad == Some(false),
        })
        .collect();
    let (best, conflict) = match fit.pick() {
        Pick::Keep => (None, None),
        Pick::Change(v) => (Some(v), None),
        p @ Pick::Conflict { .. } => (None, conflict_text(fit, &p)),
    };
    LoaderList {
        instance: instance.to_string(),
        kind: match fit.loader {
            loaderfit::Loader::Fabric => super::Loader::Fabric,
            loaderfit::Loader::Quilt => super::Loader::Quilt,
            loaderfit::Loader::LegacyFabric => super::Loader::LegacyFabric,
            loaderfit::Loader::Babric => super::Loader::Babric,
            loaderfit::Loader::Forge => super::Loader::Forge,
            loaderfit::Loader::NeoForge => super::Loader::NeoForge,
        },
        loader: fit.loader.name().to_string(),
        minecraft: minecraft.to_string(),
        current: fit.current.clone(),
        pack,
        best,
        conflict,
        rows,
    }
}

/// The automatic fix of `fit`: the change, or the sentence of the conflict; nothing when the game's own version fits.
pub fn fix_of(fit: &Fit) -> Option<ModFix> {
    match fit.pick() {
        Pick::Keep => None,
        Pick::Change(to) => Some(ModFix::ChangeLoader {
            loader: fit.loader.name().to_string(),
            to,
        }),
        p @ Pick::Conflict { .. } => conflict_text(fit, &p).map(ModFix::LoaderConflict),
    }
}

/// Game `instance`'s loader moved to `version` (its loader stays; nothing but `instance.toml` changes: worlds, mods
/// and configs are the game folder's, the install of the new version is the next Play's, hash-checked as always).
pub fn save_loader(layout: &pgl_core::Layout, instance: &str, version: &str) -> Result<(), String> {
    let mut cfg = pgl_core::instance::load(layout, instance).map_err(|e| e.to_string())?;
    let (loader, _) =
        loaderfit::Loader::of(&cfg).ok_or_else(|| "a vanilla game has no loader".to_string())?;
    loader.set(&mut cfg, version);
    pgl_core::instance::save(layout, &cfg).map_err(|e| e.to_string())
}

/// What need `i` accepts, as the end of a sentence about it.
fn span_text(fit: &Fit, i: usize) -> Text {
    let l = fit.loader.name();
    let n = &fit.needs[i];
    match loaderfit::span(&fit.rows, i) {
        Span::AtLeast(v) => Text::new(
            format!("wymaga {l} co najmniej {v}"),
            format!("needs {l} {v} or newer"),
        ),
        Span::AtMost(v) => Text::new(
            format!("działa tylko do {l} {v}"),
            format!("works only up to {l} {v}"),
        ),
        Span::Between(a, b) => Text::new(
            format!("działa tylko z\u{a0}{l} od {a} do {b}"),
            format!("works only with {l} {a} to {b}"),
        ),
        Span::Nothing => Text::new(
            format!(
                "wymaga {l} {}, a\u{a0}takiej wersji nie ma dla tej wersji gry",
                n.text
            ),
            format!(
                "needs {l} {}, which this game version does not have",
                n.text
            ),
        ),
        Span::Any => Text::new(
            format!("działa z\u{a0}każdą wersją {l}"),
            format!("works with every {l} version"),
        ),
    }
}

/// The sentence of a conflict: which mod wants what, and that no version fits both (or that every version the mods
/// accept would drop our pad).
pub fn conflict_text(fit: &Fit, pick: &Pick) -> Option<Text> {
    let Pick::Conflict { a, b, pad } = *pick else {
        return None;
    };
    let l = fit.loader.name();
    if pad {
        return Some(Text::new(
            format!(
                "Każda wersja {l}, która pasuje do modów tej gry, wyłączyłaby sterowanie padem (nasz mod jej nie \
                 obsługuje)."
            ),
            format!(
                "Every {l} version this game's mods accept would turn the pad controls off (our mod does not support it)."
            ),
        ));
    }
    let na = fit.needs.get(a)?;
    let sa = span_text(fit, a);
    Some(
        match b.and_then(|b| fit.needs.get(b).map(|n| (n, span_text(fit, b)))) {
            Some((nb, sb)) => Text::new(
                format!(
                    "{} {}, a\u{a0}{} {}. Żadna wersja {l} nie pasuje do obu.",
                    na.name, sa.pl, nb.name, sb.pl
                ),
                format!(
                    "{} {}, and {} {}. No {l} version fits both.",
                    na.name, sa.en, nb.name, sb.en
                ),
            ),
            None => Text::new(
                format!("{} {}.", na.name, sa.pl),
                format!("{} {}.", na.name, sa.en),
            ),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use pgl_core::fabric::LoaderRef;
    use pgl_core::loaderfit::{Loader, Need, Range};
    use pgl_core::modcheck::version::parse_any;

    fn need(name: &str, pred: &str) -> Need {
        Need {
            name: name.into(),
            version: "1.0".into(),
            file: format!("{name}.jar"),
            text: pred.into(),
            range: Range::Fabric(parse_any(&[pred.to_string()]).unwrap()),
        }
    }

    fn fit(needs: Vec<Need>, current: &str, pad: &dyn Fn(&str) -> Option<bool>) -> Fit {
        let list: Vec<LoaderRef> = ["0.17.2", "0.17.0", "0.16.14", "0.16.10"]
            .iter()
            .map(|v| LoaderRef {
                version: v.to_string(),
                stable: true,
            })
            .collect();
        Fit {
            loader: Loader::Fabric,
            current: current.into(),
            rows: loaderfit::rows(&list, &needs, "26.3", pad),
            needs,
        }
    }

    #[test]
    fn the_fix_names_the_newest_version_that_fits() {
        let f = fit(vec![need("Sodium", ">=0.17.0")], "0.16.10", &|_| None);
        assert_eq!(
            fix_of(&f),
            Some(ModFix::ChangeLoader {
                loader: "Fabric".into(),
                to: "0.17.2".into()
            })
        );
        assert_eq!(
            crate::i18n::fix_label(crate::i18n::Lang::Pl, &fix_of(&f).unwrap()),
            "Zmień Fabric na 0.17.2"
        );
        assert_eq!(
            crate::i18n::fix_label(crate::i18n::Lang::En, &fix_of(&f).unwrap()),
            "Change Fabric to 0.17.2"
        );
        let f = fit(vec![need("Sodium", ">=0.16.0")], "0.16.10", &|_| None);
        assert_eq!(fix_of(&f), None);
    }

    #[test]
    fn a_conflict_says_which_mod_wants_what() {
        let f = fit(
            vec![need("X", ">=0.17"), need("Y", "<0.17")],
            "0.16.10",
            &|_| None,
        );
        let Some(ModFix::LoaderConflict(t)) = fix_of(&f) else {
            panic!("{:?}", fix_of(&f));
        };
        assert_eq!(
            t.pl,
            "X wymaga Fabric co najmniej 0.17.0, a\u{a0}Y działa tylko do Fabric 0.16.14. Żadna wersja Fabric nie \
             pasuje do obu."
        );
        assert_eq!(
            t.en,
            "X needs Fabric 0.17.0 or newer, and Y works only up to Fabric 0.16.14. No Fabric version fits both."
        );
        let f = fit(vec![need("Z", ">=1.0")], "0.16.10", &|_| None);
        let Some(ModFix::LoaderConflict(t)) = fix_of(&f) else {
            panic!();
        };
        assert_eq!(
            t.pl,
            "Z wymaga Fabric >=1.0, a\u{a0}takiej wersji nie ma dla tej wersji gry."
        );
        // Every version the mods take drops our pad: said so, never picked.
        let f = fit(vec![need("Z", ">=0.17.0")], "0.16.10", &|v| {
            Some(!v.starts_with("0.17"))
        });
        let Some(ModFix::LoaderConflict(t)) = fix_of(&f) else {
            panic!();
        };
        assert!(t.pl.contains("sterowanie padem"), "{}", t.pl);
    }

    /// A loader change writes the game's `instance.toml` and nothing else: its worlds, mods and configs stay byte for
    /// byte (the install of the new version is the next Play's).
    #[test]
    fn a_loader_change_leaves_worlds_mods_and_configs_alone() {
        let dir = tempfile::tempdir().unwrap();
        let layout = pgl_core::Layout::new(dir.path().to_path_buf());
        let mut cfg = pgl_core::instance::InstanceConfig::new("gra", "26.3");
        cfg.fabric_loader = Some("0.19.5".into());
        pgl_core::instance::create(&layout, &cfg).unwrap();
        let game = layout.instance("gra").unwrap().join(".minecraft");
        let files = [
            ("mods/sodium.jar", &b"jar"[..]),
            ("saves/World/level.dat", b"level"),
            ("config/sodium.json", b"{}"),
            ("options.txt", b"lang:pl_pl"),
        ];
        for (f, body) in files {
            std::fs::create_dir_all(game.join(f).parent().unwrap()).unwrap();
            std::fs::write(game.join(f), body).unwrap();
        }
        save_loader(&layout, "gra", "0.20.4").unwrap();
        let after = pgl_core::instance::load(&layout, "gra").unwrap();
        assert_eq!(after.fabric_loader.as_deref(), Some("0.20.4"));
        assert_eq!(
            (after.minecraft.as_str(), after.loader),
            ("26.3", cfg.loader)
        );
        for (f, body) in files {
            assert_eq!(std::fs::read(game.join(f)).unwrap(), body, "{f}");
        }
        // A Forge game moves its Forge, never a Fabric loader.
        let mut forge = pgl_core::instance::InstanceConfig::new("kuźnia", "1.20.1");
        forge.name = "kuznia".into();
        forge.forge = Some("1.20.1-47.4.28".into());
        pgl_core::instance::create(&layout, &forge).unwrap();
        save_loader(&layout, "kuznia", "1.20.1-47.2.0").unwrap();
        let after = pgl_core::instance::load(&layout, "kuznia").unwrap();
        assert_eq!(after.forge.as_deref(), Some("1.20.1-47.2.0"));
        assert_eq!(after.fabric_loader, None);
    }

    #[test]
    fn the_list_marks_each_version() {
        let f = fit(vec![need("Old", "<0.17")], "0.16.10", &|v| {
            Some(v != "0.16.14")
        });
        let l = list("gra", "26.3", &f, Some("0.16.10".into()));
        assert_eq!(l.loader, "Fabric");
        assert_eq!(l.best, None, "the game's own fits");
        let r = |v: &str| l.rows.iter().find(|r| r.version == v).unwrap().clone();
        assert!(r("0.16.10").current && r("0.16.10").pack && r("0.16.10").fits);
        assert_eq!(r("0.17.2").refused_by.as_deref(), Some("Old"));
        assert!(!r("0.17.2").fits);
        assert!(r("0.16.14").drops_pad && !r("0.16.14").fits);
    }
}
