//! The tuning options of Zaawansowane as plain rules, free of GPUI: which values each option
//! offers on this machine, what one step left or right does, what its default is.
//!
//! The screen edits a [`Tuning`]: the parts of the instance's settings a player may tune
//! here (memory, JVM arguments, GameMode). The name and the versions are not in it:
//! they come from what the backend last reported. (That report can be older than the file,
//! while the versions' reset runs; the backend therefore writes the stored versions on every
//! save, never the ones a save brings.) A stored value that is not on an option's list (set by hand or with the CLI)
//! is shown as it is and is not "changed" by opening the screen; a step from it goes to the
//! nearest value of the list in that direction.

use pgl_core::instance::HEAP_MB;
use pgl_core::{GameModePref, GamescopeOpts, HostInfo, InstanceConfig};

/// The memory stepper moves in steps of this many MB.
pub const HEAP_STEP_MB: u32 = 512;
/// The least memory the stepper offers: under it the game with mods does not start.
pub const HEAP_MIN_MB: u32 = 2048;
/// What is left for the system when the game takes the most the stepper offers.
pub const HEAP_RESERVE_MB: u64 = 2048;

/// One tuning option of Zaawansowane: a row with its own "Przywróć domyślne".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Opt {
    Heap,
    /// „Rozdzielczość gry” (`pgl_core::gameres`): kept per game in `launcher.toml`, offered in Steam's gaming mode.
    GameRes,
    GameMode,
    JvmArgs,
    /// „Język gry”: the pack's language, or the launcher's (`pgl_core::gamelang`).
    GameLang,
    /// „MangoHud”: the performance overlay, kept per device (`launcher.toml`), not per game.
    MangoHud,
    /// „Java gry”: „Automatyczna” (the launcher's runtime) or one of the system's Javas that fits the game.
    Java,
    /// „Zmienne środowiskowe” (`pgl_core::launchopts`): typed on „Opcje uruchamiania”, as the JVM arguments.
    Env,
    /// „Polecenie startowe”: a wrapper program before java, typed there too.
    Wrapper,
}

impl Opt {
    pub const ALL: [Opt; 9] = [
        Opt::Heap,
        Opt::GameRes,
        Opt::GameMode,
        Opt::MangoHud,
        Opt::JvmArgs,
        Opt::Env,
        Opt::Wrapper,
        Opt::GameLang,
        Opt::Java,
    ];

    /// Whether the option is typed on „Opcje uruchamiania” (A there opens it) rather than stepped.
    pub fn is_typed(self) -> bool {
        matches!(self, Opt::JvmArgs | Opt::Env | Opt::Wrapper)
    }
}

/// The most memory the stepper offers on `host`: what the machine has less
/// [`HEAP_RESERVE_MB`], never above core's own limit, rounded down to a step, and never under
/// [`HEAP_MIN_MB`] (a machine that small, or one whose memory could not be read, gets the one
/// value).
pub fn heap_max_mb(host: &HostInfo) -> u32 {
    let room = host
        .total_ram_mb
        .saturating_sub(HEAP_RESERVE_MB)
        .min(u64::from(*HEAP_MB.end()));
    let room = u32::try_from(room).unwrap_or(*HEAP_MB.end());
    (room / HEAP_STEP_MB * HEAP_STEP_MB).max(HEAP_MIN_MB)
}

/// „Język gry”'s choices: „Jak w launcherze” (`None`), then the launcher's two languages, then a language the
/// player picked in game (kept as the pack's), where the setting holds one of those.
pub const GAME_LANGS: [&str; 2] = ["pl_pl", "en_us"];

fn game_lang_choices(current: Option<&str>) -> Vec<Option<String>> {
    let mut v: Vec<Option<String>> = std::iter::once(None)
        .chain(GAME_LANGS.iter().map(|c| Some(c.to_string())))
        .collect();
    if let Some(c) = current
        && !GAME_LANGS.contains(&c)
    {
        v.push(Some(c.to_string()));
    }
    v
}

/// What a player may tune under Zaawansowane, apart from the rest of the instance.
#[derive(Debug, Clone, Eq)]
pub struct Tuning {
    /// `None`: the launcher picks (`HostInfo::recommended_heap_mb`).
    pub java_heap_mb: Option<u32>,
    pub extra_jvm_args: Vec<String>,
    pub gamemode: GameModePref,
    /// The game's own gamescope options as its file holds them. No row shows them any more and no start of the
    /// launcher's uses them (the backend starts every game without); kept only so that saving the other rows
    /// writes the file's table back as it was.
    pub gamescope: GamescopeOpts,
    /// `None`: „Jak w launcherze”.
    pub game_lang: Option<String>,
    /// The device's „MangoHud” (`AppSettings::mangohud`): not the instance's, saved apart when it changed.
    pub mangohud: bool,
    /// „Rozdzielczość gry” (`AppSettings::game_height`): the height the game is drawn at, `None` the screen's own.
    /// Not the instance's, saved apart when it changed.
    pub game_height: Option<u32>,
    /// The gaming-mode screen the sizes are offered for (the state fills it in; `None` outside gaming mode). Not part
    /// of the value.
    pub game_screen: Option<(u32, u32)>,
    /// „Java gry”: `None` is „Automatyczna”.
    pub java_path: Option<std::path::PathBuf>,
    /// What „Java gry” steps through after „Automatyczna”: the system's Javas that fit the game (the state fills
    /// it in). Not part of the value: two tunings that differ only here are equal.
    pub java_choices: Vec<std::path::PathBuf>,
    /// „Zmienne środowiskowe”.
    pub env: std::collections::BTreeMap<String, String>,
    /// „Polecenie startowe”'s words.
    pub wrapper: Vec<String>,
}

impl PartialEq for Tuning {
    fn eq(&self, o: &Self) -> bool {
        self.java_heap_mb == o.java_heap_mb
            && self.extra_jvm_args == o.extra_jvm_args
            && self.gamemode == o.gamemode
            && self.gamescope == o.gamescope
            && self.game_lang == o.game_lang
            && self.mangohud == o.mangohud
            && self.game_height == o.game_height
            && self.java_path == o.java_path
            && self.env == o.env
            && self.wrapper == o.wrapper
    }
}

impl Tuning {
    /// The tuning part of an instance's settings.
    pub fn of(config: &InstanceConfig) -> Tuning {
        Tuning {
            java_heap_mb: config.java_heap_mb,
            extra_jvm_args: config.extra_jvm_args.clone(),
            gamemode: config.gamemode,
            gamescope: config.gamescope.clone(),
            game_lang: config.game_lang.clone(),
            mangohud: false,
            game_height: None,
            game_screen: None,
            java_path: config.java_path.clone(),
            java_choices: Vec::new(),
            env: config.env.clone(),
            wrapper: config.wrapper.clone(),
        }
    }

    /// `config` with this tuning in it; its name and versions stay as they are.
    pub fn apply(&self, config: &InstanceConfig) -> InstanceConfig {
        InstanceConfig {
            java_heap_mb: self.java_heap_mb,
            extra_jvm_args: self.extra_jvm_args.clone(),
            gamemode: self.gamemode,
            gamescope: self.gamescope.clone(),
            game_lang: self.game_lang.clone(),
            java_path: self.java_path.clone(),
            env: self.env.clone(),
            wrapper: self.wrapper.clone(),
            ..config.clone()
        }
    }

    /// Whether `opt` stands at its default.
    pub fn is_default(&self, opt: Opt) -> bool {
        match opt {
            Opt::Heap => self.java_heap_mb.is_none(),
            Opt::GameMode => self.gamemode == GameModePref::default(),
            Opt::JvmArgs => self.extra_jvm_args.is_empty(),
            Opt::GameLang => self.game_lang.is_none(),
            Opt::MangoHud => !self.mangohud,
            // A larger screen's choice stands at this screen's own size: nothing to put back here.
            Opt::GameRes => self.game_size().is_none(),
            Opt::Java => self.java_path.is_none(),
            Opt::Env => self.env.is_empty(),
            Opt::Wrapper => self.wrapper.is_empty(),
        }
    }

    /// Puts `opt`, and nothing else, back to its default.
    pub fn restore(&mut self, opt: Opt) {
        match opt {
            Opt::Heap => self.java_heap_mb = None,
            Opt::GameMode => self.gamemode = GameModePref::default(),
            Opt::JvmArgs => self.extra_jvm_args.clear(),
            Opt::GameLang => self.game_lang = None,
            Opt::MangoHud => self.mangohud = false,
            Opt::GameRes => self.game_height = None,
            Opt::Java => self.java_path = None,
            Opt::Env => self.env.clear(),
            Opt::Wrapper => self.wrapper.clear(),
        }
    }

    /// The size the game is drawn at when it is smaller than the screen.
    pub fn game_size(&self) -> Option<(u32, u32)> {
        pgl_core::gameres::size_at(self.game_height, self.game_screen?)
    }

    /// Whether a step (`more`: to the right) from where `opt` stands leads anywhere. The
    /// options with a few named values go round; the numbers stop at their ends.
    pub fn can_step(&self, opt: Opt, host: &HostInfo, more: bool) -> bool {
        self.stepped(opt, host, more).is_some()
    }

    /// Takes one step; false when there was none to take.
    pub fn step(&mut self, opt: Opt, host: &HostInfo, more: bool) -> bool {
        match self.stepped(opt, host, more) {
            Some(next) => {
                *self = next;
                true
            }
            None => false,
        }
    }

    /// This tuning one step on, when the step leads anywhere.
    fn stepped(&self, opt: Opt, host: &HostInfo, more: bool) -> Option<Tuning> {
        let mut next = self.clone();
        match opt {
            Opt::Heap => {
                // "Default" stands where the launcher's own pick is.
                let from = self
                    .java_heap_mb
                    .unwrap_or_else(|| host.recommended_heap_mb());
                next.java_heap_mb = Some(heap_step(from, heap_max_mb(host), more)?);
            }
            Opt::GameMode => {
                next.gamemode = match self.gamemode {
                    GameModePref::Auto => GameModePref::Off,
                    GameModePref::Off => GameModePref::Auto,
                };
            }
            Opt::GameLang => {
                let choices = game_lang_choices(self.game_lang.as_deref());
                let at = (choices.iter())
                    .position(|c| *c == self.game_lang)
                    .unwrap_or(0);
                let to = if more { at + 1 } else { at + choices.len() - 1 } % choices.len();
                next.game_lang = choices[to].clone();
            }
            // Only where the program is: absent is said on the row, never an error.
            Opt::MangoHud if host.mangohud.is_none() => return None,
            Opt::MangoHud => next.mangohud = !self.mangohud,
            Opt::Java => {
                // „Automatyczna”, then the fitting Javas; a path set by hand (not among them) is stepped from as
                // if it stood at „Automatyczna”.
                let choices: Vec<Option<std::path::PathBuf>> = std::iter::once(None)
                    .chain(self.java_choices.iter().cloned().map(Some))
                    .collect();
                if choices.len() < 2 {
                    return None;
                }
                let at = (choices.iter())
                    .position(|c| *c == self.java_path)
                    .unwrap_or(0);
                let to = if more { at + 1 } else { at + choices.len() - 1 } % choices.len();
                next.java_path = choices[to].clone();
            }
            Opt::GameRes => {
                next.game_height =
                    pgl_core::gameres::step(self.game_height, self.game_screen?, more)?;
            }
            // Typed on „Opcje uruchamiania”, not stepped.
            Opt::JvmArgs | Opt::Env | Opt::Wrapper => return None,
        }
        Some(next)
    }
}

/// The step of the memory stepper next to `from` in one direction: the nearest multiple of
/// [`HEAP_STEP_MB`] between [`HEAP_MIN_MB`] and `max` that is above (`more`) or below it.
fn heap_step(from: u32, max: u32, more: bool) -> Option<u32> {
    if more {
        let up = (from / HEAP_STEP_MB)
            .checked_add(1)?
            .checked_mul(HEAP_STEP_MB)?
            .max(HEAP_MIN_MB);
        (up <= max).then_some(up)
    } else {
        let down = (from.checked_sub(1)? / HEAP_STEP_MB * HEAP_STEP_MB).min(max);
        (down >= HEAP_MIN_MB).then_some(down)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(total_ram_mb: u64) -> HostInfo {
        HostInfo {
            total_ram_mb,
            ..HostInfo::from_sources(|_| None, |_| None, |_| None)
        }
    }

    fn defaults() -> Tuning {
        Tuning::of(&InstanceConfig::new("main", "26.3"))
    }

    #[test]
    fn ram_stepper_bounds() {
        let host = host(16384);
        assert_eq!(HEAP_MIN_MB, 2048);
        assert_eq!(HEAP_STEP_MB, 512);
        assert_eq!(heap_max_mb(&host), 14336);
        assert_eq!(host.recommended_heap_mb(), 8192);

        // "Default" is no stored value; a step from it starts at what the launcher would pick.
        let mut t = defaults();
        assert_eq!(t.java_heap_mb, None);
        assert!(t.step(Opt::Heap, &host, true));
        assert_eq!(t.java_heap_mb, Some(8704));
        let mut t = defaults();
        assert!(t.step(Opt::Heap, &host, false));
        assert_eq!(t.java_heap_mb, Some(7680));

        // The ends: nothing under 2048, nothing over what the machine has less 2048.
        let mut t = defaults();
        t.java_heap_mb = Some(2048);
        assert!(!t.can_step(Opt::Heap, &host, false));
        assert!(!t.step(Opt::Heap, &host, false));
        assert_eq!(t.java_heap_mb, Some(2048));
        assert!(t.step(Opt::Heap, &host, true));
        assert_eq!(t.java_heap_mb, Some(2560));
        t.java_heap_mb = Some(14336);
        assert!(!t.can_step(Opt::Heap, &host, true));
        assert!(t.step(Opt::Heap, &host, false));
        assert_eq!(t.java_heap_mb, Some(13824));

        // Every value the stepper reaches is one core accepts.
        let mut t = defaults();
        t.java_heap_mb = Some(2048);
        let mut seen = vec![2048];
        while t.step(Opt::Heap, &host, true) {
            seen.push(t.java_heap_mb.unwrap());
        }
        assert_eq!(seen.len(), 25);
        assert!(seen.iter().all(|mb| mb % 512 == 0 && HEAP_MB.contains(mb)));
        assert_eq!(seen.last(), Some(&14336));
    }

    #[test]
    fn the_memory_limit_survives_odd_machines() {
        // Memory unknown (0), or less than the reserve: the one value, never a negative room.
        assert_eq!(heap_max_mb(&host(0)), 2048);
        assert_eq!(heap_max_mb(&host(3000)), 2048);
        let mut t = defaults();
        assert!(!t.step(Opt::Heap, &host(0), true));
        assert!(!t.step(Opt::Heap, &host(0), false));
        // A machine with more memory than core allows the game.
        assert_eq!(heap_max_mb(&host(1_000_000)), 65536);
        // Rounded down to a step.
        assert_eq!(heap_max_mb(&host(15_600)), 13312);
    }

    #[test]
    fn stored_values_off_the_lists_are_kept_until_stepped() {
        let host = host(16384);
        let mut t = defaults();
        // Set by hand: between two steps, under the least, over the most.
        t.java_heap_mb = Some(3000);
        assert!(t.step(Opt::Heap, &host, true));
        assert_eq!(t.java_heap_mb, Some(3072));
        t.java_heap_mb = Some(3000);
        assert!(t.step(Opt::Heap, &host, false));
        assert_eq!(t.java_heap_mb, Some(2560));
        t.java_heap_mb = Some(1024);
        assert!(!t.can_step(Opt::Heap, &host, false));
        assert!(t.step(Opt::Heap, &host, true));
        assert_eq!(t.java_heap_mb, Some(2048));
        t.java_heap_mb = Some(32768);
        assert!(!t.can_step(Opt::Heap, &host, true));
        assert!(t.step(Opt::Heap, &host, false));
        assert_eq!(t.java_heap_mb, Some(14336));
    }

    #[test]
    fn the_switch_flips_either_way() {
        let host = host(16384);
        let mut t = defaults();
        for more in [true, false] {
            assert!(t.step(Opt::GameMode, &host, more));
            assert_eq!(t.gamemode, GameModePref::Off);
            assert!(t.step(Opt::GameMode, &host, more));
            assert_eq!(t.gamemode, GameModePref::Auto);
        }
        // JVM arguments cannot be typed here: no step either way.
        assert!(!t.can_step(Opt::JvmArgs, &host, true));
        assert!(!t.can_step(Opt::JvmArgs, &host, false));
    }

    #[test]
    fn restore_default_per_option() {
        let changed = Tuning {
            java_heap_mb: Some(6144),
            extra_jvm_args: vec!["-XX:+UseZGC".into()],
            env: [("MANGOHUD".to_string(), "1".to_string())].into(),
            wrapper: vec!["prime-run".into()],
            gamemode: GameModePref::Off,
            game_height: Some(1080),
            game_screen: Some((3840, 2160)),
            gamescope: GamescopeOpts {
                enabled: true,
                width: 1920,
                height: 1080,
                refresh: 120,
                upscale: Some("fsr".into()),
            },
            game_lang: Some("de_de".into()),
            mangohud: true,
            java_path: Some("/usr/lib/jvm/21/bin/java".into()),
            java_choices: Vec::new(),
        };
        for opt in Opt::ALL {
            assert!(!changed.is_default(opt), "{opt:?}");
            assert!(defaults().is_default(opt), "{opt:?}");
        }

        let mut t = changed.clone();
        t.restore(Opt::Heap);
        assert_eq!(
            t,
            Tuning {
                java_heap_mb: None,
                ..changed.clone()
            }
        );

        let mut t = changed.clone();
        t.restore(Opt::JvmArgs);
        assert_eq!(
            t,
            Tuning {
                extra_jvm_args: vec![],
                ..changed.clone()
            }
        );

        let mut t = changed.clone();
        t.restore(Opt::GameMode);
        assert_eq!(
            t,
            Tuning {
                gamemode: GameModePref::Auto,
                ..changed.clone()
            }
        );

        // All of them restored is a fresh instance's tuning, but for the file's gamescope table: no row shows it,
        // so none puts it back, and a save writes it as it was (an older file's `enabled = true` stays in the file;
        // the launcher's starts leave it out, `PlanOpts::no_gamescope`).
        let kept = changed.gamescope.clone();
        let mut t = changed;
        for opt in Opt::ALL {
            t.restore(opt);
            assert!(t.is_default(opt), "{opt:?}");
        }
        assert_eq!(
            t,
            Tuning {
                gamescope: kept.clone(),
                ..defaults()
            }
        );
        let mut config = InstanceConfig::new("main", "26.3");
        config.gamescope = kept.clone();
        assert_eq!(Tuning::of(&config).gamescope, kept);
        assert_eq!(t.apply(&config).gamescope, kept);
    }

    #[test]
    fn a_tuning_never_carries_the_versions() {
        let stored = InstanceConfig {
            fabric_loader: Some("0.20.1".into()),
            java_heap_mb: Some(4096),
            ..InstanceConfig::new("main", "26.3")
        };
        let mut draft = Tuning::of(&stored);
        draft.java_heap_mb = Some(6144);
        // The versions were reset meanwhile: the save keeps the new ones.
        let newer = InstanceConfig {
            minecraft: "26.4".into(),
            fabric_loader: Some("0.21.0".into()),
            ..stored.clone()
        };
        let saved = draft.apply(&newer);
        assert_eq!(saved.minecraft, "26.4");
        assert_eq!(saved.fabric_loader.as_deref(), Some("0.21.0"));
        assert_eq!(saved.java_heap_mb, Some(6144));
        assert_eq!(Tuning::of(&saved), draft);
    }

    /// „Język gry” goes round „Jak w launcherze” → Polski → English; a language picked in game is one more stop
    /// while it is the setting; A puts „Jak w launcherze” back.
    #[test]
    fn the_games_size_steps_down_from_the_screens_own() {
        let host = host(16384);
        let mut t = defaults();
        assert!(
            !t.can_step(Opt::GameRes, &host, false),
            "not in gaming mode"
        );
        t.game_screen = Some((3840, 2160));
        assert!(t.is_default(Opt::GameRes) && !t.can_step(Opt::GameRes, &host, true));
        assert!(t.step(Opt::GameRes, &host, false) && t.step(Opt::GameRes, &host, false));
        assert_eq!(
            (t.game_height, t.game_size()),
            (Some(1440), Some((2560, 1440)))
        );
        assert!(!t.is_default(Opt::GameRes));
        // On the Deck's own screen that choice is the screen's size, and kept for the TV.
        t.game_screen = Some((1280, 800));
        assert!(t.is_default(Opt::GameRes) && t.game_height == Some(1440));
        t.game_screen = Some((3840, 2160));
        t.restore(Opt::GameRes);
        assert_eq!(t, defaults());
        // The game's own file never holds it.
        t.game_height = Some(1080);
        let cfg = InstanceConfig::new("main", "26.3");
        assert_eq!(t.apply(&cfg), cfg);
    }

    #[test]
    fn game_language_steps_round_and_restores() {
        let host = host(16384);
        let mut t = defaults();
        assert!(t.is_default(Opt::GameLang));
        assert!(t.step(Opt::GameLang, &host, true));
        assert_eq!(t.game_lang.as_deref(), Some("pl_pl"));
        assert!(t.step(Opt::GameLang, &host, true));
        assert_eq!(t.game_lang.as_deref(), Some("en_us"));
        assert!(t.step(Opt::GameLang, &host, true));
        assert_eq!(t.game_lang, None);
        assert!(t.step(Opt::GameLang, &host, false));
        assert_eq!(t.game_lang.as_deref(), Some("en_us"));
        t.game_lang = Some("de_de".into());
        assert!(t.step(Opt::GameLang, &host, true));
        assert_eq!(t.game_lang, None);
        t.game_lang = Some("de_de".into());
        assert!(t.step(Opt::GameLang, &host, false));
        assert_eq!(t.game_lang.as_deref(), Some("en_us"));
        t.restore(Opt::GameLang);
        assert!(t.is_default(Opt::GameLang));
        let cfg = InstanceConfig::new("main", "26.3");
        let mut t = Tuning::of(&cfg);
        t.game_lang = Some("pl_pl".into());
        assert_eq!(t.apply(&cfg).game_lang.as_deref(), Some("pl_pl"));
    }

    /// „MangoHud” toggles only where the program is; „Java gry” goes round „Automatyczna” and the fitting Javas.
    #[test]
    fn mangohud_and_java_rows_step() {
        let mut h = host(16384);
        let mut t = defaults();
        assert!(t.is_default(Opt::MangoHud) && !t.can_step(Opt::MangoHud, &h, true));
        h.mangohud = Some("/usr/bin/mangohud".into());
        assert!(t.step(Opt::MangoHud, &h, true));
        assert!(t.mangohud && !t.is_default(Opt::MangoHud));
        // The device's switch is never written into the instance.
        assert_eq!(
            t.apply(&InstanceConfig::new("main", "26.3")).java_path,
            None
        );
        t.restore(Opt::MangoHud);
        assert!(!t.mangohud);

        assert!(
            !t.can_step(Opt::Java, &h, true),
            "no Java found: nothing to step to"
        );
        // Absolute on this host (Windows: a drive letter).
        let root = if cfg!(windows) {
            r"C:\jvm"
        } else {
            "/usr/lib/jvm"
        };
        let (a, b) = (
            std::path::Path::new(root).join("21/bin/java"),
            std::path::Path::new(root).join("25/bin/java"),
        );
        t.java_choices = vec![b.clone(), a.clone()];
        assert_eq!(t, defaults(), "the choices are not part of the value");
        assert!(t.step(Opt::Java, &h, true));
        assert_eq!(t.java_path.as_ref(), Some(&b));
        assert!(t.step(Opt::Java, &h, true));
        assert_eq!(t.java_path.as_ref(), Some(&a));
        assert!(t.step(Opt::Java, &h, true));
        assert_eq!(t.java_path, None);
        assert!(t.step(Opt::Java, &h, false));
        assert_eq!(t.java_path.as_ref(), Some(&a));
        let cfg = t.apply(&InstanceConfig::new("main", "26.3"));
        assert_eq!(cfg.java_path.as_ref(), Some(&a));
        assert!(cfg.validate().is_ok());
        t.restore(Opt::Java);
        assert!(t.is_default(Opt::Java));
    }
}
