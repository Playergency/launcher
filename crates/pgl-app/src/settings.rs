//! The launcher's own settings (`launcher.toml` in the data folder): the language and whether
//! the first-start Steam offer was answered. Game settings live with the instance, not here
//! (but „Rozdzielczość gry”, [`AppSettings::game_height`]).

use std::collections::BTreeMap;

use pgl_core::{Error, Layout, Result};
use serde::{Deserialize, Serialize};

use crate::i18n::Lang;

/// The file's name under the data root.
pub const FILE: &str = "launcher.toml";

/// Overrides the saved language for one run (`pl` or `en`): the test rig's switch. Never
/// `$LANG`: the language is a setting.
pub const LANG_ENV: &str = "PGL_LANG";

/// What the launcher remembers about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettings {
    pub lang: Lang,
    /// The first start's setup („Pierwsze uruchomienie”: language, Steam, account) is unfinished, and resumes at
    /// this step (the furthest one reached; [`SetupStep`]). `None` once it is finished, and for a data folder older
    /// than it (a `launcher.toml` without the mark, or games already made), with [`LANG_ENV`] set, in a demo and in a
    /// scenario: those never see it. Only a fresh data folder starts with `Some(SetupStep::Language)`.
    pub first_start: Option<SetupStep>,
    /// The first-start offer to add the launcher to Steam was answered: added on at least
    /// one account, only a Flatpak Steam is there (not supported; nothing more to offer), or
    /// „Nie pytaj ponownie” was chosen. Never offered again on this device then.
    pub steam_setup_done: bool,
    /// The launcher was added to Steam on at least one account (the Steam screen then offers
    /// to add it again).
    pub steam_added: bool,
    /// The instance Home's Play starts (the star in the Library); `None`: the one played last
    /// (`backend::play_target`). One at most.
    pub favourite: Option<String>,
    /// „Wsparcie pada” in the Library (packs v2; on by default): off, our pad mod goes into
    /// no game. Kept as core's marker in the data folder (`pgl_core::pad::GLOBAL_OFF_MARKER`), which every pad
    /// sync reads, not in this file.
    pub pad: bool,
    /// „Gra w sieci LAN” in the Library (on by default, beside the pad's and the
    /// split's): on, our jar goes into every game it fits even with [`Self::pad`] off, for LAN hosting and joining
    /// (the late join on 1.14–1.19.1-pre5, our pre-1.3 servers), working on keyboard and mouse with the pad's
    /// features inactive. Off, the launcher's own LAN (Otwórz na LAN, Gry w sieci LAN) is hidden and refused. Kept as
    /// core's marker in the data folder (`pgl_core::pad::LAN_OFF_MARKER`, absent = on: a data folder of an older
    /// launcher has LAN on), not in this file.
    pub lan: bool,
    /// „Podzielony ekran” in the Library (on by default): off, Home's Podzielony ekran tab is hidden and no
    /// split session starts. It counts only with [`Self::pad`] on (split needs the pad): [`Self::split_on`].
    pub split: bool,
    /// Podzielony ekran's „Układ” for two players: side by side (else top and bottom), kept per device.
    pub split_side_by_side: bool,
    /// Ustawienia → Aktualizacje: when updates install („Pytaj” by default).
    pub update_mode: pgl_update::Mode,
    /// Ustawienia → Aktualizacje: the channel; `None` = the install record's (install.sh `--channel`), else stable.
    pub update_channel: Option<pgl_update::Channel>,
    /// „MangoHud” in Zaawansowane (batch B): the performance overlay around every game on this device (off by
    /// default; only where the program is installed, never in Steam's gaming mode, whose own overlay it is).
    pub mangohud: bool,
    /// Home's Steam hint („Uruchom launcher przez Steam, żeby działał pad”) was put away with „Nie pokazuj więcej”
    /// : never shown again on this device.
    pub steam_pad_hint_hidden: bool,
    /// „Wsparcie VR” in Ustawienia (off by default): on, the Library shows its VR section (the VR
    /// pack and the VR games); off, nothing of VR is shown anywhere and Home's Play never starts a VR game. Installed
    /// VR games stay on disk either way.
    pub vr: bool,
    /// The first start's VR step switched VR on before anyone signed in: the VR pack installs (and becomes the set
    /// game) at the next sign-in, also after a quit in between (`library::LibraryState::signed_in_now`).
    pub vr_pack_waits: bool,
    /// „Status na Discordzie” in Ustawienia (on by default): off, the launcher never connects to Discord
    /// (`crate::discord`).
    pub discord: bool,
    /// „Rozdzielczość gry” in Zaawansowane: the height a game is drawn at in Steam's gaming mode
    /// (`pgl_core::gameres`), by the game's id; a game without one has the screen's own size. Here and not in the
    /// game's `instance.toml`, which an older launcher refuses with a field it does not know (this file's unknown
    /// keys it ignores); no pack update writes this file.
    pub game_height: BTreeMap<String, u32>,
}

impl Default for AppSettings {
    fn default() -> Self {
        AppSettings {
            lang: Lang::default(),
            first_start: None,
            steam_setup_done: false,
            steam_added: false,
            favourite: None,
            pad: true,
            lan: true,
            split: true,
            split_side_by_side: false,
            update_mode: pgl_update::Mode::Ask,
            update_channel: None,
            mangohud: false,
            steam_pad_hint_hidden: false,
            vr: false,
            vr_pack_waits: false,
            discord: true,
            game_height: BTreeMap::new(),
        }
    }
}

/// The file's shape. Unknown keys are ignored, so an older launcher reads a newer file.
#[derive(Debug, Default, Serialize, Deserialize)]
struct OnDisk {
    #[serde(default)]
    lang: Option<String>,
    /// The mark of a build whose first start asked for the language alone: read as the setup at its first step.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    lang_pending: bool,
    /// The first start's setup is unfinished and resumes at this step (written only then): a save made during it
    /// does not make a fresh data folder look like an earlier launcher's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    first_start: Option<String>,
    #[serde(default)]
    steam_setup_done: bool,
    /// Missing in a file of a launcher before whose "done" meant "added".
    #[serde(default)]
    steam_added: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    favourite: Option<String>,
    /// Missing: on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    split: Option<bool>,
    #[serde(default)]
    split_side_by_side: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    update_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    update_channel: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    mangohud: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    steam_pad_hint_hidden: bool,
    /// Missing: off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    vr: bool,
    /// Written only while the VR pack waits for a sign-in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    vr_pack_waits: bool,
    /// Missing: on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    discord: Option<bool>,
    /// A table, so the last key. Read loosely: a value that is no height is no choice, the rest of the file counts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    game_height: BTreeMap<String, toml::Value>,
}

/// A step of the first start's setup, in the order shown. Which of them a start shows is the app's to decide
/// (`AppState`): the language always, Steam where its offer would be made, VR where an OpenVR runtime (SteamVR) is
/// found, the account while nobody is signed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SetupStep {
    Language,
    Steam,
    Vr,
    Account,
}

impl SetupStep {
    pub const ALL: [SetupStep; 4] = [
        SetupStep::Language,
        SetupStep::Steam,
        SetupStep::Vr,
        SetupStep::Account,
    ];

    /// The step's word in `launcher.toml`.
    pub fn code(self) -> &'static str {
        match self {
            SetupStep::Language => "language",
            SetupStep::Steam => "steam",
            SetupStep::Vr => "vr",
            SetupStep::Account => "account",
        }
    }

    /// The step a word in `launcher.toml` names; an unknown word (a later launcher's step) is the last one known.
    pub fn from_code(code: &str) -> SetupStep {
        (SetupStep::ALL.into_iter())
            .find(|s| s.code() == code.trim())
            .unwrap_or(SetupStep::Account)
    }
}

/// `pl` / `en`, as the file and [`LANG_ENV`] spell a language.
pub fn lang_code(lang: Lang) -> &'static str {
    match lang {
        Lang::Pl => "pl",
        Lang::En => "en",
    }
}

/// The language a code names; anything else is `None`.
pub fn lang_from_code(code: &str) -> Option<Lang> {
    match code.trim() {
        "pl" => Some(Lang::Pl),
        "en" => Some(Lang::En),
        _ => None,
    }
}

/// The system's language as a guess for the first start's language screen: the locale of `LC_ALL`, `LC_MESSAGES`
/// or `LANG` (the first set, `C`/`POSIX` count as none), else the first of `os_langs` (Windows' display languages);
/// Polish when it starts with `pl`, English for anything else or nothing.
pub fn system_lang(env: impl Fn(&str) -> Option<String>, os_langs: &[String]) -> Lang {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(&env)
        .map(|v| v.trim().to_ascii_lowercase())
        .find(|v| !v.is_empty() && v != "c" && v != "posix" && !v.starts_with("c."))
        .or_else(|| {
            (os_langs.iter())
                .map(|l| l.trim().to_ascii_lowercase())
                .find(|l| !l.is_empty())
        });
    match locale {
        Some(l) if l.starts_with("pl") => Lang::Pl,
        _ => Lang::En,
    }
}

/// Windows' display languages, the preferred first (`setup::sys::ui_languages`); none elsewhere (the locale
/// variables say it there).
pub fn os_langs() -> Vec<String> {
    #[cfg(windows)]
    {
        crate::setup::sys::ui_languages()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

impl AppSettings {
    /// The settings in `text`; the defaults (Polish, offer not answered) for whatever is
    /// missing or cannot be read.
    pub fn parse(text: &str) -> AppSettings {
        let disk: OnDisk = toml::from_str(text).unwrap_or_default();
        AppSettings {
            lang: disk
                .lang
                .as_deref()
                .and_then(lang_from_code)
                .unwrap_or_default(),
            first_start: match (&disk.first_start, disk.lang_pending) {
                (Some(step), _) => Some(SetupStep::from_code(step)),
                (None, true) => Some(SetupStep::Language),
                (None, false) => None,
            },
            steam_setup_done: disk.steam_setup_done,
            steam_added: disk.steam_added.unwrap_or(disk.steam_setup_done),
            // Only a name an instance can have: anything else is no favourite.
            favourite: disk.favourite.filter(|f| pgl_core::instance::valid_name(f)),
            pad: true,
            lan: true,
            split: disk.split.unwrap_or(true),
            split_side_by_side: disk.split_side_by_side,
            update_mode: disk
                .update_mode
                .as_deref()
                .and_then(pgl_update::Mode::from_code)
                .unwrap_or_default(),
            update_channel: disk
                .update_channel
                .as_deref()
                .and_then(pgl_update::Channel::from_code),
            mangohud: disk.mangohud,
            steam_pad_hint_hidden: disk.steam_pad_hint_hidden,
            vr: disk.vr,
            vr_pack_waits: disk.vr_pack_waits,
            discord: disk.discord.unwrap_or(true),
            game_height: (disk.game_height.into_iter())
                .filter(|(game, _)| pgl_core::instance::valid_name(game))
                .filter_map(|(game, h)| Some((game, u32::try_from(h.as_integer()?).ok()?)))
                .filter(|(_, h)| pgl_core::gameres::HEIGHTS.contains(h))
                .collect(),
        }
    }

    /// Whether split screen is offered: its switch on and the pad's (split needs the pad).
    pub fn split_on(&self) -> bool {
        self.split && self.pad
    }

    /// Reads `launcher.toml`; a missing or broken file gives the defaults. Never writes. A missing file in a data
    /// folder with no games yet is a fresh install: its language is still to be chosen ([`Self::lang_chosen`]). A
    /// data folder of an earlier launcher (a `launcher.toml` of any content, or games made) keeps its language
    /// (Polish when none was saved) and is never asked.
    pub fn load(layout: &Layout) -> AppSettings {
        let mut s = match std::fs::read_to_string(layout.root().join(FILE)) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => AppSettings {
                first_start: (!layout.instances().exists()).then_some(SetupStep::Language),
                ..AppSettings::default()
            },
            Err(_) => AppSettings::default(),
        };
        s.pad = pgl_core::pad::globally_wanted(layout.root());
        s.lan = pgl_core::pad::lan_wanted(layout.root());
        s
    }

    /// The settings with the language of [`LANG_ENV`], when `env` has a valid one (then no first start's setup at
    /// all: the rig's runs are never stopped by any of its steps).
    pub fn with_env_lang(mut self, env: impl Fn(&str) -> Option<String>) -> AppSettings {
        if let Some(lang) = env(LANG_ENV).as_deref().and_then(lang_from_code) {
            self.lang = lang;
            self.first_start = None;
        }
        self
    }

    /// The language was chosen, or never needed to be: false only while the first start's setup has not passed its
    /// language step.
    pub fn lang_chosen(&self) -> bool {
        self.first_start != Some(SetupStep::Language)
    }

    /// While the language is still to be chosen: the system's guess ([`system_lang`]) shown meanwhile, and the
    /// language screen's button focused first.
    pub fn with_system_guess(
        mut self,
        env: impl Fn(&str) -> Option<String>,
        os_langs: &[String],
    ) -> AppSettings {
        if !self.lang_chosen() {
            self.lang = system_lang(env, os_langs);
        }
        self
    }

    pub(crate) fn to_toml(&self) -> Result<String> {
        toml::to_string(&OnDisk {
            lang: Some(lang_code(self.lang).to_string()),
            lang_pending: false,
            first_start: self.first_start.map(|s| s.code().to_string()),
            steam_setup_done: self.steam_setup_done,
            steam_added: Some(self.steam_added),
            favourite: self.favourite.clone(),
            split: (!self.split).then_some(false),
            split_side_by_side: self.split_side_by_side,
            update_mode: (self.update_mode != pgl_update::Mode::Ask)
                .then(|| self.update_mode.code().to_string()),
            update_channel: self.update_channel.map(|c| c.code().to_string()),
            mangohud: self.mangohud,
            steam_pad_hint_hidden: self.steam_pad_hint_hidden,
            vr: self.vr,
            vr_pack_waits: self.vr_pack_waits,
            discord: (!self.discord).then_some(false),
            game_height: (self.game_height.iter())
                .map(|(game, h)| (game.clone(), toml::Value::from(i64::from(*h))))
                .collect(),
        })
        .map_err(|e| Error::Config(format!("{FILE}: {e}")))
    }

    /// Writes `launcher.toml` atomically (0600). The caller holds the data folder's lock.
    pub fn save(&self, layout: &Layout) -> Result<()> {
        pgl_core::write_atomic(&layout.root().join(FILE), self.to_toml()?.as_bytes(), 0o600)?;
        pgl_core::pad::set_globally_wanted(layout.root(), self.pad)?;
        pgl_core::pad::set_lan_wanted(layout.root(), self.lan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_broken_file_gives_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        // A fresh data folder: the defaults, its language still to be chosen.
        assert_eq!(
            AppSettings::load(&layout),
            AppSettings {
                first_start: Some(SetupStep::Language),
                ..AppSettings::default()
            }
        );
        assert_eq!(AppSettings::default().lang, Lang::Pl);
        assert!(AppSettings::default().lang_chosen());
        assert!(!AppSettings::default().steam_setup_done);
        std::fs::write(dir.path().join(FILE), "lang = [[[").unwrap();
        assert_eq!(AppSettings::load(&layout), AppSettings::default());
        // An unknown language falls back alone; the rest of the file still counts.
        assert_eq!(
            AppSettings::parse("lang = \"de\"\nsteam_setup_done = true\nfuture = 1\n"),
            AppSettings {
                lang: Lang::Pl,
                steam_setup_done: true,
                steam_added: true,
                favourite: None,
                ..Default::default()
            }
        );
        // A favourite only with a name an instance can have.
        assert_eq!(
            AppSettings::parse("favourite = \"wydajnosc\"\n")
                .favourite
                .as_deref(),
            Some("wydajnosc")
        );
        assert_eq!(AppSettings::parse("favourite = \"../x\"\n").favourite, None);
        // Answered without being added (only a Flatpak Steam).
        assert_eq!(
            AppSettings::parse("steam_setup_done = true\nsteam_added = false\n"),
            AppSettings {
                lang: Lang::Pl,
                steam_setup_done: true,
                steam_added: false,
                favourite: None,
                ..Default::default()
            }
        );
    }

    /// „Rozdzielczość gry” per game: kept in this file, nothing written while no game has one, a value that is no
    /// height dropped alone; an older launcher's shape of the file (without the key) reads the rest.
    #[test]
    fn game_heights_round_trip_and_an_older_launcher_reads_the_file() {
        let plain = AppSettings::default().to_toml().unwrap();
        assert!(!plain.contains("game_height"), "{plain}");
        let set = AppSettings {
            game_height: [("main".to_string(), 1440), ("grafika".to_string(), 1080)].into(),
            mangohud: true,
            ..AppSettings::default()
        };
        let text = set.to_toml().unwrap();
        assert_eq!(AppSettings::parse(&text), set);
        assert!(
            text.contains("[game_height]\ngrafika = 1080\nmain = 1440\n"),
            "{text}"
        );
        #[derive(Deserialize)]
        struct Older {
            lang: Option<String>,
            mangohud: bool,
        }
        let older: Older = toml::from_str(&text).unwrap();
        assert!(older.mangohud && older.lang.as_deref() == Some("pl"));
        let odd = AppSettings::parse(
            "mangohud = true\n[game_height]\nmain = \"big\"\ngrafika = 1440\nx = -1\ny = 7\n\"../z\" = 720\n",
        );
        assert!(odd.mangohud);
        assert_eq!(odd.game_height, [("grafika".to_string(), 1440)].into());
    }

    #[test]
    fn save_then_load_round_trips_and_is_private() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let settings = AppSettings {
            lang: Lang::En,
            steam_setup_done: true,
            steam_added: true,
            favourite: None,
            ..Default::default()
        };
        settings.save(&layout).unwrap();
        assert_eq!(AppSettings::load(&layout), settings);
        let starred = AppSettings {
            favourite: Some("shadery".into()),
            ..settings.clone()
        };
        starred.save(&layout).unwrap();
        assert_eq!(AppSettings::load(&layout), starred);
        settings.save(&layout).unwrap();
        let path = dir.path().join(FILE);
        pgl_core::testing::assert_mode(&path, 0o600);
        // What the test rig writes by hand reads the same.
        assert_eq!(
            AppSettings::parse("lang = \"en\"\nsteam_setup_done = true\n"),
            settings
        );
        // The update choices round-trip; the defaults are not written.
        let updates = AppSettings {
            update_mode: pgl_update::Mode::Auto,
            update_channel: Some(pgl_update::Channel::Test),
            ..settings.clone()
        };
        updates.save(&layout).unwrap();
        assert_eq!(AppSettings::load(&layout), updates);
        settings.save(&layout).unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(!text.contains("update_"), "{text}");
        // No temp file is left beside it.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    /// „Gra w sieci LAN” is on in a data folder of an older launcher (no marker, its
    /// `launcher.toml` as it was, with the pad on or off), and both switches round-trip through core's markers.
    #[test]
    fn lan_play_is_on_in_an_old_data_folder_and_round_trips() {
        for pad_was_off in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let layout = Layout::new(dir.path());
            std::fs::write(
                dir.path().join(FILE),
                "lang = \"pl\"\nsteam_setup_done = true\n",
            )
            .unwrap();
            if pad_was_off {
                pgl_core::pad::set_globally_wanted(dir.path(), false).unwrap();
            }
            let old = AppSettings::load(&layout);
            assert!(old.lan, "an older data folder has LAN on");
            assert_eq!(old.pad, !pad_was_off);
            for (pad, lan) in [(true, false), (false, false), (false, true), (true, true)] {
                let s = AppSettings {
                    pad,
                    lan,
                    ..old.clone()
                };
                s.save(&layout).unwrap();
                let back = AppSettings::load(&layout);
                assert_eq!((back.pad, back.lan), (pad, lan));
                assert_eq!(pgl_core::pad::lan_wanted(dir.path()), lan);
                let text = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
                assert!(
                    !text.lines().any(|l| l.starts_with("lan ")),
                    "kept as core's marker, not in the file: {text}"
                );
            }
        }
    }

    /// „Wsparcie VR” is off in a new or older data folder (no key) and round-trips through `launcher.toml`.
    #[test]
    fn vr_support_is_off_by_default_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        assert!(!AppSettings::default().vr);
        assert!(!AppSettings::load(&layout).vr, "no file");
        std::fs::write(
            dir.path().join(FILE),
            "lang = \"pl\"\nsteam_setup_done = true\n",
        )
        .unwrap();
        let old = AppSettings::load(&layout);
        assert!(!old.vr, "an older launcher's file");
        let on = AppSettings {
            vr: true,
            ..old.clone()
        };
        on.save(&layout).unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(text.lines().any(|l| l == "vr = true"), "{text}");
        assert_eq!(AppSettings::load(&layout), on);
        old.save(&layout).unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(!text.contains("vr"), "off is the missing key: {text}");
        assert!(!AppSettings::load(&layout).vr);
    }

    /// „Status na Discordzie” is on in a new or older data folder (no key), and only „off” is written.
    #[test]
    fn discord_status_is_on_by_default_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        assert!(AppSettings::default().discord);
        assert!(AppSettings::load(&layout).discord, "no file");
        assert!(
            AppSettings::parse("lang = \"en\"\n").discord,
            "an older launcher's file"
        );
        let off = AppSettings {
            discord: false,
            ..AppSettings::default()
        };
        off.save(&layout).unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(text.lines().any(|l| l == "discord = false"), "{text}");
        assert_eq!(AppSettings::load(&layout), off);
        AppSettings::default().save(&layout).unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(!text.contains("discord"), "on is the missing key: {text}");
        assert!(AppSettings::load(&layout).discord);
    }

    #[test]
    fn the_rig_can_override_the_language_but_lang_cannot() {
        let saved = AppSettings {
            lang: Lang::Pl,
            steam_setup_done: true,
            steam_added: true,
            favourite: None,
            ..Default::default()
        };
        let env = |name: &'static str, value: &'static str| {
            move |k: &str| (k == name).then(|| value.to_string())
        };
        let s = || saved.clone();
        assert_eq!(s().with_env_lang(env(LANG_ENV, "en")).lang, Lang::En);
        assert_eq!(s().with_env_lang(env(LANG_ENV, "klingon")).lang, Lang::Pl);
        assert_eq!(s().with_env_lang(env("LANG", "en")).lang, Lang::Pl);
        assert!(s().with_env_lang(env(LANG_ENV, "en")).steam_setup_done);
    }

    /// The first start's setup is shown to a fresh data folder only: not to a `launcher.toml` of an earlier launcher
    /// (with or without `lang`, as `scripts/update-from-oldest` seeds one), not to a folder with games made, not with
    /// the rig's `PGL_LANG`. A save made during it keeps it (at the furthest step reached), its end drops the mark;
    /// the mark of the build that asked for the language alone still asks.
    #[test]
    fn only_a_fresh_data_folder_gets_the_first_start_setup_and_resumes_it() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let fresh = AppSettings::load(&layout);
        assert_eq!(fresh.first_start, Some(SetupStep::Language));
        assert!(!fresh.lang_chosen());
        // A save before the choice (a favourite, Steam's answer): still asked at the next start.
        fresh.save(&layout).unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(
            text.lines().any(|l| l == "first_start = \"language\""),
            "{text}"
        );
        assert!(!AppSettings::load(&layout).lang_chosen());
        // The backend makes the default game meanwhile: the mark still asks.
        std::fs::create_dir_all(layout.instances().join("main")).unwrap();
        assert!(!AppSettings::load(&layout).lang_chosen());
        std::fs::remove_dir_all(layout.instances()).unwrap();
        // Each later step reached is kept: a quit resumes there, the language chosen.
        for step in [SetupStep::Steam, SetupStep::Vr, SetupStep::Account] {
            let reached = AppSettings {
                lang: Lang::En,
                first_start: Some(step),
                ..AppSettings::load(&layout)
            };
            reached.save(&layout).unwrap();
            let again = AppSettings::load(&layout);
            assert_eq!((again.first_start, again.lang), (Some(step), Lang::En));
            assert!(again.lang_chosen());
        }
        // Finished: saved, never shown again; the mark is gone from the file.
        let done = AppSettings {
            first_start: None,
            ..AppSettings::load(&layout)
        };
        done.save(&layout).unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(
            !text.contains("first_start") && !text.contains("lang_pending"),
            "{text}"
        );
        let again = AppSettings::load(&layout);
        assert_eq!((again.first_start, again.lang), (None, Lang::En));
        // The language-only build's mark: the setup from its first step.
        std::fs::write(
            dir.path().join(FILE),
            "lang = \"en\"\nlang_pending = true\n",
        )
        .unwrap();
        assert_eq!(
            AppSettings::load(&layout).first_start,
            Some(SetupStep::Language)
        );
        // A later launcher's step this one does not know: its last step.
        std::fs::write(dir.path().join(FILE), "first_start = \"later\"\n").unwrap();
        assert_eq!(
            AppSettings::load(&layout).first_start,
            Some(SetupStep::Account)
        );
        // An earlier launcher's file: with its language, or without one (Polish, as it always was).
        for old in [
            "lang = \"pl\"\nsteam_setup_done = true\n",
            "update_mode = \"auto\"\nupdate_channel = \"test\"\nsteam_setup_done = true\n",
            "lang = \"pl\"\n",
            "",
        ] {
            std::fs::write(dir.path().join(FILE), old).unwrap();
            let s = AppSettings::load(&layout);
            assert_eq!(s.first_start, None, "{old:?}");
            assert_eq!(s.lang, Lang::Pl, "{old:?}");
        }
        // No file, but games made: an earlier launcher's folder, not asked.
        std::fs::remove_file(dir.path().join(FILE)).unwrap();
        std::fs::create_dir_all(layout.instances().join("main")).unwrap();
        assert_eq!(AppSettings::load(&layout).first_start, None);
        // The rig's PGL_LANG: no setup at all (no step of it), in its language, wherever it had got to.
        let rig = |k: &str| (k == LANG_ENV).then(|| "en".to_string());
        for step in SetupStep::ALL {
            let pending = AppSettings {
                first_start: Some(step),
                ..AppSettings::default()
            };
            let s = pending.with_env_lang(rig).with_system_guess(|_| None, &[]);
            assert_eq!((s.first_start, s.lang), (None, Lang::En), "{step:?}");
        }
        // Without it, the system's guess is shown meanwhile; a chosen language is never guessed over.
        let pending = AppSettings {
            first_start: Some(SetupStep::Language),
            ..AppSettings::default()
        };
        let pl = |k: &str| (k == "LANG").then(|| "pl_PL.UTF-8".to_string());
        let s = pending.clone().with_env_lang(pl).with_system_guess(pl, &[]);
        assert!(!s.lang_chosen());
        assert_eq!(s.lang, Lang::Pl);
        let en = |k: &str| (k == "LANG").then(|| "en_US.UTF-8".to_string());
        assert_eq!(pending.clone().with_system_guess(en, &[]).lang, Lang::En);
        let past = AppSettings {
            first_start: Some(SetupStep::Steam),
            ..AppSettings::default()
        };
        assert_eq!(past.with_system_guess(en, &[]).lang, Lang::Pl);
        assert_eq!(
            AppSettings::default().with_system_guess(en, &[]).lang,
            Lang::Pl
        );
    }

    /// The guess: the locale variables in their order of precedence, then Windows' display languages; Polish only for
    /// a `pl` locale, English for any other or none.
    #[test]
    fn the_system_language_guess() {
        let vars = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                (pairs.iter())
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        let none: &[String] = &[];
        assert_eq!(
            system_lang(vars(&[("LANG", "pl_PL.UTF-8")]), none),
            Lang::Pl
        );
        assert_eq!(
            system_lang(vars(&[("LANG", "en_GB.UTF-8")]), none),
            Lang::En
        );
        assert_eq!(
            system_lang(vars(&[("LANG", "de_DE.UTF-8")]), none),
            Lang::En
        );
        assert_eq!(
            system_lang(
                vars(&[("LANG", "en_US.UTF-8"), ("LC_ALL", "pl_PL.UTF-8")]),
                none
            ),
            Lang::Pl
        );
        assert_eq!(
            system_lang(
                vars(&[("LANG", "pl_PL.UTF-8"), ("LC_MESSAGES", "en_US.UTF-8")]),
                none
            ),
            Lang::En
        );
        // C and POSIX say nothing: the next variable, then Windows' languages.
        assert_eq!(
            system_lang(vars(&[("LC_ALL", "C"), ("LANG", "pl_PL.UTF-8")]), none),
            Lang::Pl
        );
        assert_eq!(system_lang(vars(&[("LANG", "C.UTF-8")]), none), Lang::En);
        assert_eq!(system_lang(|_| None, &["pl-PL".to_string()]), Lang::Pl);
        assert_eq!(
            system_lang(|_| None, &["en-US".to_string(), "pl-PL".to_string()]),
            Lang::En
        );
        assert_eq!(system_lang(|_| None, none), Lang::En);
    }
}
