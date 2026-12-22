//! Ustawienia: the default path. Rows that open the other screens and the language; nothing
//! here tunes the game (that is Zaawansowane). Under the rows, the way back and the quit item.
//!
//! This module also holds the one list of states of the settings screens, for the layout
//! tests and for the example that holds a state still for a shot ([`showcase`]).

use gpui::{
    Div, InteractiveElement as _, ParentElement as _, ScrollHandle, Stateful,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use pgl_core::launch::LaunchWarning;
use pgl_core::mojang::version::JavaReq;
use pgl_core::{ErrorKind, GamescopeOpts, HostInfo, InstanceConfig, Phase, Progress};

use crate::backend::{BackendEvent, Failure, JavaTile, NoSettings, Origin};
use crate::focus::FocusId;
use crate::input::{Dir, NavInput, PadEvent, PadInfo};
use crate::state::{AppState, Msg, ids};
use crate::theme::{self, space};

/// The width of the rows, in rem: the frame's grid, so the rows run from the header's left
/// edge to where the bar's hints end, as Zaawansowane's do.
pub const ROWS_REM: f32 = theme::GRID_COLS - 2.0 * theme::SAFE_X;

/// The settings' body. One child per focus row (the scroll follows the focused row by its
/// index): `rows` in the reducer's order, then the way back with the quit item beside it.
/// Everything comes with its mouse handlers attached.
pub fn body(
    rows: Vec<Stateful<Div>>,
    back: impl gpui::IntoElement,
    quit: Stateful<Div>,
    scroll: &ScrollHandle,
) -> Stateful<Div> {
    list("settings", ROWS_REM, scroll)
        .children(rows.into_iter().map(|row| row.w_full()))
        .child(
            // Set apart from the rows (more room above than between them), the way back at
            // the left and leaving the launcher at the far right: not a seventh row, and not
            // glued to "Wstecz".
            div()
                .w_full()
                .mt(space(4))
                .flex()
                .items_center()
                .justify_between()
                .child(back)
                .child(quit),
        )
}

/// A column of setting rows, `width_rem` wide, that scrolls when the screen is too low for
/// all of them.
pub(crate) fn list(id: &'static str, width_rem: f32, scroll: &ScrollHandle) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .items_start()
        .gap(space(2))
        .w(rems(width_rem))
        .max_w_full()
        .max_h_full()
        .overflow_y_scroll()
        .track_scroll(scroll)
}

/// A desktop PC with 16 GB, gamescope and GameMode: the host of [`showcase`]'s states, the
/// same on every machine, so the shots are too.
pub fn showcase_host() -> HostInfo {
    HostInfo {
        total_ram_mb: 16384,
        gamescope: Some("/usr/bin/gamescope".into()),
        gamemoderun: Some("/usr/bin/gamemoderun".into()),
        mangohud: Some("/usr/bin/mangohud".into()),
        ..HostInfo::from_sources(|_| None, |_| None, |_| None)
    }
}

/// The report [`showcase`]'s „diagnostics-report” has saved (the example says so after its steps: no message
/// writes a report).
pub const SHOWCASE_REPORT: &str =
    "/home/gracz/.local/share/playergency-launcher/logs/diagnostics-1796076000.txt";

/// The system's Javas of [`showcase`]'s „Java gry” state.
pub fn showcase_javas() -> Vec<pgl_core::java::SystemJava> {
    vec![
        pgl_core::java::SystemJava {
            path: "/usr/lib/jvm/java-25-openjdk/bin/java".into(),
            major: 25,
        },
        pgl_core::java::SystemJava {
            path: "/usr/lib/jvm/java-21-openjdk/bin/java".into(),
            major: 21,
        },
        pgl_core::java::SystemJava {
            path: "/usr/lib/jvm/java-17-openjdk/bin/java".into(),
            major: 17,
        },
    ]
}

/// The files of [`showcase`]'s „Dzienniki i awarie” state: a JVM crash, the game's last log, a run, launcher.log.
pub fn showcase_logs() -> Vec<crate::state::LogEntry> {
    use pgl_core::runlogs::LogKind;
    let entry = |kind, name: &str, cause: Option<&str>| crate::state::LogEntry {
        kind,
        name: name.into(),
        path: format!("/nonexistent/pgl-showcase/{name}").into(),
        cause: cause.map(str::to_string),
    };
    vec![
        entry(
            LogKind::JvmCrash,
            "main-jvm-crash-20261129-201512.txt",
            Some(
                "SIGSEGV (0xb) at pc=0x00007f3a1c2b4f10, pid=4132, tid=4170 – C  [libgallium-26.1.2.so+0x9b4f10]",
            ),
        ),
        entry(LogKind::Latest, "latest.log", None),
        entry(LogKind::Run, "main-20261129-195830.log", None),
        entry(LogKind::Launcher, "launcher.log", None),
    ]
}

/// The lines of [`showcase_logs`]' launcher.log as the view shows them.
pub const SHOWCASE_LAUNCHER_LOG: [&str; 6] = [
    "1796076000 update: none newer on the test channel",
    "1796076012 sign-in: PglGracz1 (a1b2c3d4…)",
    "1796076015 game input: pad 045e:028e bound to the launcher",
    "1796076090 start: main 26.3 (Fabric 0.20.1)",
    "1796077200 game exited: main, code 0",
    "1796077260 update: none newer on the test channel",
];

/// The lines of [`showcase_logs`]' crash file as the view shows them.
pub const SHOWCASE_HS_ERR: [&str; 14] = [
    "#",
    "# A fatal error has been detected by the Java Runtime Environment:",
    "#",
    "#  SIGSEGV (0xb) at pc=0x00007f3a1c2b4f10, pid=4132, tid=4170",
    "#",
    "# JRE version: OpenJDK Runtime Environment Microsoft-11371464 (21.0.7+6) (build 21.0.7+6-LTS)",
    "# Java VM: OpenJDK 64-Bit Server VM Microsoft-11371464 (21.0.7+6-LTS, mixed mode, tiered, compressed oops)",
    "# Problematic frame:",
    "# C  [libgallium-26.1.2.so+0x9b4f10]",
    "#",
    "---------------  S U M M A R Y ------------",
    "",
    "Command Line: -Xmx4096M -Xms2048M net.fabricmc.loader.impl.launch.knot.KnotClient --accessToken ***",
    "Host: AMD Ryzen 5 5600 6-Core Processor, 12 cores, 15G, SteamOS Holo",
];

/// The instance of [`showcase`]'s states: memory at its default, the rest tuned, so both
/// kinds of row are on screen. Its file still asks for gamescope, as an older launcher's did: no row
/// shows that any more.
pub fn showcase_config() -> InstanceConfig {
    InstanceConfig {
        fabric_loader: Some("0.20.1".into()),
        extra_jvm_args: vec!["-XX:+UseZGC".into(), "-Xss2M".into()],
        gamescope: GamescopeOpts {
            enabled: true,
            width: 1920,
            height: 1080,
            ..GamescopeOpts::default()
        },
        ..InstanceConfig::new("main", "26.3")
    }
}

/// Sixteen JVM arguments (the G1 list of the Minecraft guides): what "a real list" looks
/// like in the row.
pub const LONG_JVM_ARGS: [&str; 16] = [
    "-XX:+UseG1GC",
    "-XX:+ParallelRefProcEnabled",
    "-XX:MaxGCPauseMillis=200",
    "-XX:+UnlockExperimentalVMOptions",
    "-XX:+DisableExplicitGC",
    "-XX:+AlwaysPreTouch",
    "-XX:G1NewSizePercent=30",
    "-XX:G1MaxNewSizePercent=40",
    "-XX:G1HeapRegionSize=8M",
    "-XX:G1ReservePercent=20",
    "-XX:G1HeapWastePercent=5",
    "-XX:G1MixedGCCountTarget=4",
    "-XX:InitiatingHeapOccupancyPercent=15",
    "-XX:SurvivorRatio=32",
    "-XX:+PerfDisableSharedMem",
    "-XX:MaxTenuringThreshold=1",
];

/// Every state of the settings, Zaawansowane, the account and the About screen, by name, as
/// the messages that bring `home::showcase_base` there: one list for the layout tests and for
/// the example that holds a state still for a shot (`examples/home.rs`).
/// The version the update states offer.
pub const OFFER_VERSION: &str = "0.2.0";

/// A long update note for the dialog's fit tests and shots: a real release's notes (1.0.0-test.12), one paragraph
/// of sentences as releases write them, with a path, quotes of both kinds and a parenthesis.
pub const LONG_NOTES_PL: &str = "Pierwsze uruchomienie: nowy krok VR (tylko gdy jest SteamVR – włączenie od razu ustawia paczkę VR do gry); krok Steam znika, gdy instalator już dodał launcher do Steam. Linux: ./install.sh bez argumentów instaluje launcher i sam dodaje go do Steam. W Bibliotece „Ustaw” to teraz „Wybierz”. Na padzie A nie przerywa już logowania, a podpowiedzi od początku pokazują przyciski pada. Gra uruchamia się offline tylko wtedy, gdy serwery logowania są niedostępne – sama, bez pytania (okno „Graj offline” usunięte). Automatyczne aktualizacje nie pobierają tej samej wersji ponownie. Profil w dwóch kolumnach bez przewijania, kod QR w okienku, pad przechodzi w prawo i w lewo między kolumnami; peleryny wybierasz w Skórce przełącznikiem „Skórka | Peleryna” z podglądem 3D. Światy: gry bez światów są teraz osiągalne padem. Żyroskop pada nie gubi się już po szybkim ponownym podłączeniu. Steam Deck: ./install.sh dodaje launcher do Steam także przy zamkniętym Steamie, a „Dodaj do Steam” nie tworzy drugiego skrótu, gdy launcher już tam jest. Steam Deck, Steam Frame i Bazzite w trybie gry: skrót wersji testowej w Steamie zmienia nazwę przy następnym uruchomieniu systemu lub sesji, zanim wystartuje Steam. Drobne poprawki. Wersja testowa nazywa się teraz Playergency Launcher Test i przy drugim uruchomieniu przenosi się do własnego folderu (Linux: ~/.local/share/playergency-launcher-test, Windows: Playergency Launcher Test) razem z kontami, grami i światami; wersję produkcyjną instaluj na komputerze testowym dopiero po tym przeniesieniu.";
pub const LONG_NOTES_EN: &str = "First start: a new VR step (only with SteamVR – switching it on sets the VR pack as your game); the Steam step is skipped when the installer already added the launcher to Steam. Linux: ./install.sh with no arguments installs the launcher and adds it to Steam. In the Library, \"Set\" is now \"Choose\". On a pad, A no longer cancels a sign-in, and the hints show pad buttons from the start. The game starts offline only when the sign-in servers cannot be reached, by itself (the \"Play offline\" dialog is gone). Automatic updates no longer download the same version again. Profile in two columns with no scrolling, the QR code in a dialog, the pad moves right and left between the columns; you choose capes in Skin with the „Skin | Cape” switch and a 3D preview. Worlds: games without worlds can now be reached with a pad. Gyro no longer drops after a quick pad replug. Steam Deck: ./install.sh adds the launcher to Steam even when Steam is closed, and „Add to Steam” no longer makes a second shortcut when the launcher is already there. Steam Deck, Steam Frame and Bazzite in Gaming Mode: the test version's Steam shortcut is renamed at the next system or session start, before Steam starts. Small fixes. The test version is now called Playergency Launcher Test and moves to its own folder at its second start (Linux: ~/.local/share/playergency-launcher-test, Windows: Playergency Launcher Test), with your accounts, games and worlds; install the production launcher on a test machine only after that move.";

/// `n` made-up capes for the showcase (nothing of Mojang's: plain fields with a stripe), `worn` the one worn.
pub fn showcase_capes(n: usize, worn: Option<usize>) -> Vec<crate::library::skins::OwnedCape> {
    const CAPES: [(&str, u32, u32); 5] = [
        ("Aurora", 0x1f4f8f, 0x7fe0c0),
        ("Pine", 0x2f5a2a, 0xd8c070),
        ("Ember", 0x8a2a1a, 0xf0a040),
        ("Frost", 0xb8d0e8, 0x4070b0),
        ("Dusk", 0x40285a, 0xe080b0),
    ];
    (CAPES.iter().take(n).enumerate())
        .map(
            |(i, (alias, base, mark))| crate::library::skins::OwnedCape {
                id: format!("showcase-cape-{i}"),
                alias: (*alias).into(),
                active: worn == Some(i),
                texture: Some(crate::library::skins::demo_cape(*base, *mark)),
            },
        )
        .collect()
}

/// What a named state needs before its first message: the `-game-res` ones are Steam's gaming mode on a Deck-sized
/// screen, where „Rozdzielczość gry” is offered.
pub fn showcase_prepare(name: &str, state: &mut AppState) {
    if name.contains("-game-res") {
        state.gaming_mode = true;
        state.library.gaming = true;
        state.set_screen_px((1280, 800));
    }
}

/// What a named state needs that no message brings: the saved report's line, and on the split setup's cards the
/// keyboards' access (the app reads it from the host when „Dalej” is pressed) with the pads that joined. For the
/// example and the layout tests, after the state's messages.
pub fn showcase_finish(name: &str, state: &mut AppState) {
    use pgl_core::split::seats::Access;
    if let Some(modal) = long_dialog(name, state.lang) {
        state.open_modal(modal);
        return;
    }
    if name == "diagnostics-report" {
        state.report_written(Ok(std::path::Path::new(SHOWCASE_REPORT)));
    }
    let (access, failed, pads) = match name {
        "split-lobby" | "split-lobby-game-res" => (Access::OneKeyboard, false, 2),
        "split-lobby-four" => (Access::OneKeyboard, false, 4),
        "split-lobby-allow" => (Access::Missing, false, 1),
        "split-lobby-allow-failed" => (Access::Missing, true, 1),
        "split-lobby-keys" => (Access::Ready, false, 1),
        _ => return,
    };
    // No pad of the host's: an event node joins as it is.
    state.demo = true;
    state.sys_input = std::path::PathBuf::from("/nonexistent/pgl-showcase-input");
    if let Some(setup) = &mut state.split_setup {
        setup.keyboard_offered = true;
        setup.access = access;
        setup.allow_failed = failed;
    }
    for pad in 0..pads {
        state.update(Msg::Pad(crate::input::PadEvent::NavOf(
            format!("/dev/input/event{}", 7 + pad),
            crate::input::NavInput::Accept,
        )));
    }
}

/// The dialogs with long synthetic content (Home's showcase names them, `showcase_finish` opens them): every dialog stays inside the
/// window's safe area with its title and answers in place, and its text scrolls.
pub const LONG_DIALOGS: [&str; 5] = [
    "dialog-long-missing",
    "dialog-long-mods",
    "dialog-long-plan",
    "dialog-long-remove",
    "dialog-long-info",
];

/// Dialog `name` of [`LONG_DIALOGS`] in `lang`; `None` for any other name.
pub fn long_dialog(name: &str, lang: crate::i18n::Lang) -> Option<crate::state::Modal> {
    use crate::library::{Confirm, ContentKind, ModPlan, PlanLine, RemoveInfo, Text};
    use crate::state::{Modal, ModsBlock};
    let names = |n: usize, what: &str| -> Vec<String> {
        (1..=n)
            .map(|i| format!("{what} {i} z bardzo długą nazwą projektu"))
            .collect()
    };
    let line = |name: String, dependency: bool| PlanLine {
        name,
        version: "1.2.3+mc26.3-fabric".into(),
        dependency,
    };
    Some(match name {
        "dialog-long-missing" => Modal::Missing(pgl_core::preflight::Component::ALL.to_vec()),
        "dialog-long-mods" => Modal::Mods(ModsBlock {
            instance: "main".into(),
            findings: vec![pgl_core::modcheck::Finding::Game {
                by: pgl_core::modcheck::Side {
                    id: "sodium".into(),
                    name: "Sodium".into(),
                    version: "0.9.3".into(),
                    file: Some("sodium-0.9.3.jar".into()),
                },
                part: pgl_core::modcheck::GamePart::Loader,
                predicate: ">=0.20.0".into(),
                have: "0.19.5".into(),
            }],
            fixes: Some(Vec::new()),
            notes: (1..=14)
                .map(|i| Text {
                    pl: format!(
                        "Mod {i} z bardzo długą nazwą chce innej wersji Fabric Loadera niż mod {}.",
                        i + 1
                    ),
                    en: format!(
                        "Mod {i} with a very long name wants another Fabric Loader than mod {}.",
                        i + 1
                    ),
                })
                .collect(),
        }),
        "dialog-long-plan" => Modal::Library(Confirm::Install(ModPlan {
            token: 1,
            name: "Paczka z bardzo wieloma modami".into(),
            kind: ContentKind::Mod,
            items: (names(36, "Mod").into_iter().enumerate())
                .map(|(i, n)| line(n, i % 3 == 1))
                .collect(),
            already: names(8, "Biblioteka"),
            problems: Vec::new(),
            offer: None,
        })),
        "dialog-long-remove" => Modal::Library(Confirm::RemoveMod(RemoveInfo {
            id: "core.jar".into(),
            name: "Biblioteka rdzeniowa".into(),
            needed_by: Vec::new(),
            orphans: names(24, "Zależność"),
        })),
        "dialog-long-info" => Modal::Info(
            match lang {
                crate::i18n::Lang::Pl => LONG_NOTES_PL,
                crate::i18n::Lang::En => LONG_NOTES_EN,
            }
            .replace(". ", ".\n"),
        ),
        _ => return None,
    })
}

pub fn showcase() -> Vec<(&'static str, Vec<Msg>)> {
    use crate::update::Event as UpdateEvent;
    let update = Msg::Update;
    let own_install = || {
        vec![update(UpdateEvent::Kind {
            kind: pgl_update::InstallKind::Own,
            channel: pgl_update::Channel::Test,
        })]
    };
    let offer = || {
        UpdateEvent::Available {
        version: OFFER_VERSION.into(),
        changelog_pl: "Pad w\u{a0}ekwipunku działa jak w\u{a0}Bedrocku. Podzielony ekran pamięta układ. Poprawki zapisu światów.".into(),
        changelog_en: "The pad in inventories works as in Bedrock. Split screen remembers its layout. World saving fixes.".into(),
        size: 61_000_000,
    }
    };
    let event = Msg::Backend;
    let nav = |dir| Msg::Nav(NavInput::Move(dir));
    let accept = || Msg::Nav(NavInput::Accept);
    let click = |id: FocusId| Msg::Pointer { id, click: true };
    let hover = |id: FocusId| Msg::Pointer { id, click: false };
    let java = || JavaReq {
        component: "java-runtime-delta".into(),
        major_version: 21,
    };
    let instance = |host: HostInfo, java: Option<JavaReq>| {
        event(BackendEvent::Instance(showcase_config(), host, java))
    };
    // Home → Ustawienia, as a player gets there.
    let settings = || vec![nav(Dir::Down), nav(Dir::Right), accept()];
    // Konto from Graj's button under the tile (the accounts list; Ustawienia's first row opens the same screen).
    let konto = || vec![nav(Dir::Down), accept()];
    let join = |parts: Vec<Vec<Msg>>| parts.into_iter().flatten().collect::<Vec<_>>();
    // The Library knows the games (as in the app, from the backend's first target): Zaawansowane's title names the
    // one its settings are about.
    let games = || {
        Msg::Library(crate::library::Event::Instances(Ok(
            crate::library::fake::instances(),
        )))
    };
    // Zaawansowane on `host`, the row `id` focused.
    let advanced_on = |host: HostInfo, java: Option<JavaReq>, id: FocusId| {
        join(vec![
            vec![instance(host, java)],
            settings(),
            vec![games(), click(ids::OPEN_ADVANCED), hover(id)],
        ])
    };
    let advanced = |id: FocusId| advanced_on(showcase_host(), Some(java()), id);
    let with = |mut steps: Vec<Msg>, more: Vec<Msg>| {
        steps.extend(more);
        steps
    };
    let unsupported = || {
        vec![
            accept(),
            event(BackendEvent::Failed(
                Origin::Play,
                Failure {
                    kind: ErrorKind::Unsupported,
                    auth: None,
                    service: None,
                },
            )),
            Msg::Nav(NavInput::Back),
        ]
    };
    let reset_offered = || {
        join(vec![
            vec![instance(showcase_host(), Some(java()))],
            unsupported(),
            settings(),
            vec![games(), click(ids::OPEN_ADVANCED)],
        ])
    };
    let confirm_repair = || with(advanced(ids::ADV_REPAIR), vec![accept()]);
    // Zaawansowane as the settings open it, after the backend said there are no settings.
    let without = |why: NoSettings| {
        join(vec![
            vec![event(BackendEvent::NoInstance(why))],
            settings(),
            vec![games(), click(ids::OPEN_ADVANCED)],
        ])
    };
    let signed_out = || {
        vec![
            event(BackendEvent::Accounts(vec![])),
            event(BackendEvent::Home(JavaTile::NeedsLogin)),
        ]
    };
    vec![
        ("settings", settings()),
        (
            "settings-quit",
            with(settings(), vec![Msg::PointerMoved, hover(ids::QUIT)]),
        ),
        ("advanced-heap", advanced(ids::ADV_HEAP)),
        (
            "advanced-heap-changed",
            with(
                advanced(ids::ADV_HEAP),
                vec![nav(Dir::Left), nav(Dir::Left), nav(Dir::Left)],
            ),
        ),
        // „Rozdzielczość gry” (gaming mode only; the names say so to `examples/home.rs`): the screen's own size, two
        // sizes down, and a game from before 1.6.
        ("advanced-game-res", advanced(ids::ADV_GAME_RES)),
        (
            "advanced-game-res-smaller",
            with(
                advanced(ids::ADV_GAME_RES),
                vec![nav(Dir::Left), nav(Dir::Left)],
            ),
        ),
        (
            "advanced-game-res-old",
            join(vec![
                vec![event(BackendEvent::Instance(
                    InstanceConfig::new("main", "b1.7.3"),
                    showcase_host(),
                    Some(java()),
                ))],
                settings(),
                vec![games(), click(ids::OPEN_ADVANCED), hover(ids::ADV_GAME_RES)],
            ]),
        ),
        ("advanced-gamemode", advanced(ids::ADV_GAMEMODE)),
        (
            "advanced-mangohud",
            with(advanced(ids::ADV_MANGOHUD), vec![nav(Dir::Right)]),
        ),
        (
            // Two Javas of the system fit the game: the arrows reach the newer.
            "advanced-java-path",
            with(
                advanced(ids::ADV_JAVA_PATH),
                vec![
                    event(BackendEvent::SystemJavas(showcase_javas())),
                    nav(Dir::Right),
                ],
            ),
        ),
        ("advanced-logs", advanced(ids::ADV_LOGS)),
        (
            // „Dzienniki i awarie” on a JVM crash: its cause on top, the file's lines under it.
            "advanced-logs-crash",
            with(
                advanced(ids::ADV_LOGS),
                vec![
                    accept(),
                    Msg::LogsListed(showcase_logs()),
                    Msg::LogLines {
                        lines: Some(SHOWCASE_HS_ERR.iter().map(|l| (*l).to_string()).collect()),
                        shown: 30,
                    },
                ],
            ),
        ),
        (
            // The launcher's own log, last in the list: one step back from the first file.
            "advanced-logs-launcher",
            with(
                advanced(ids::ADV_LOGS),
                vec![
                    accept(),
                    Msg::LogsListed(showcase_logs()),
                    click(ids::LOG_PREV),
                    Msg::LogLines {
                        lines: Some(
                            SHOWCASE_LAUNCHER_LOG
                                .iter()
                                .map(|l| (*l).to_string())
                                .collect(),
                        ),
                        shown: 30,
                    },
                ],
            ),
        ),
        (
            "advanced-logs-none",
            with(
                advanced(ids::ADV_LOGS),
                vec![accept(), Msg::LogsListed(Vec::new())],
            ),
        ),
        ("advanced-game-lang", advanced(ids::ADV_GAME_LANG)),
        ("advanced-java", advanced(ids::ADV_JAVA)),
        ("advanced-repair", advanced(ids::ADV_REPAIR)),
        ("advanced-jvm-args", advanced(ids::ADV_JVM_ARGS)),
        (
            // A list as people paste it from a guide: every argument is shown whole.
            "advanced-jvm-args-long",
            join(vec![
                vec![event(BackendEvent::Instance(
                    InstanceConfig {
                        extra_jvm_args: LONG_JVM_ARGS.iter().map(|arg| (*arg).into()).collect(),
                        ..showcase_config()
                    },
                    showcase_host(),
                    Some(java()),
                ))],
                settings(),
                vec![games(), click(ids::OPEN_ADVANCED), hover(ids::ADV_JVM_ARGS)],
            ]),
        ),
        ("advanced-env", advanced(ids::ADV_ENV)),
        ("advanced-wrapper", advanced(ids::ADV_WRAPPER)),
        ("advanced-shots", advanced(ids::ADV_SHOTS)),
        // „Opcje uruchamiania” (A on a typed option): the three fields, the wrapper's focused.
        (
            "launch-opts",
            with(advanced(ids::ADV_WRAPPER), vec![accept()]),
        ),
        // „Zrzuty ekranu” of the game (the shell serves its sample shots), the second one shown big.
        (
            "shots",
            with(
                advanced(ids::ADV_SHOTS),
                join(vec![
                    vec![accept()],
                    crate::library::Services::fake()
                        .serve(crate::library::Request::Shots {
                            instance: showcase_config().name,
                        })
                        .into_iter()
                        .map(Msg::Library)
                        .collect(),
                    vec![Msg::Pointer {
                        id: crate::library::ids::shot(1),
                        click: true,
                    }],
                ]),
            ),
        ),
        ("advanced-version", advanced(ids::ADV_VERSION)),
        ("advanced-back", advanced(ids::BACK)),
        (
            // Steam's gaming mode: one section says why the screen settings are not here.
            "advanced-gaming-mode",
            advanced_on(
                HostInfo {
                    gaming_mode: true,
                    ..showcase_host()
                },
                Some(java()),
                ids::ADV_HEAP,
            ),
        ),
        (
            "advanced-no-gamemode",
            advanced_on(
                HostInfo::from_sources(|_| None, |_| None, |_| None),
                Some(java()),
                ids::ADV_GAMEMODE,
            ),
        ),
        (
            // Nothing installed yet: no Java to check.
            "advanced-java-none",
            advanced_on(showcase_host(), None, ids::ADV_JAVA),
        ),
        (
            "advanced-java-checking",
            with(
                advanced(ids::ADV_JAVA),
                vec![
                    accept(),
                    event(BackendEvent::JavaProgress(Progress::step(
                        Phase::Runtime,
                        12,
                        80,
                    ))),
                ],
            ),
        ),
        (
            "advanced-java-current",
            with(
                advanced(ids::ADV_JAVA),
                vec![accept(), event(BackendEvent::JavaUpdated(false))],
            ),
        ),
        ("confirm-repair", confirm_repair()),
        (
            "advanced-repairing",
            with(
                confirm_repair(),
                vec![
                    nav(Dir::Right),
                    accept(),
                    event(BackendEvent::Progress(Progress::step(
                        Phase::Libraries,
                        1840,
                        4213,
                    ))),
                ],
            ),
        ),
        (
            "advanced-repaired",
            with(
                confirm_repair(),
                vec![nav(Dir::Right), accept(), event(BackendEvent::Repaired)],
            ),
        ),
        (
            // No settings yet (a first start without the internet): nothing to tune, and
            // the rows say so.
            "advanced-no-settings",
            without(NoSettings::NotMade),
        ),
        (
            // A settings file nobody can read: the screen opens on the row that mends it.
            "advanced-unreadable",
            without(NoSettings::Unreadable),
        ),
        (
            // A message from elsewhere while the screen is open (the longest there is: both
            // of a start's warnings): it stands in the foot, over no row.
            "advanced-toast",
            with(
                advanced(ids::ADV_VERSION),
                vec![event(BackendEvent::Warnings(vec![
                    LaunchWarning::OptionLeftOut,
                    LaunchWarning::WrapperMissing,
                ]))],
            ),
        ),
        ("advanced-version-reset", reset_offered()),
        (
            "confirm-restore-versions",
            with(reset_offered(), vec![accept()]),
        ),
        (
            "advanced-versions-restored",
            with(
                reset_offered(),
                vec![
                    accept(),
                    nav(Dir::Right),
                    accept(),
                    event(BackendEvent::VersionsRestored),
                ],
            ),
        ),
        // Diagnostyka; the example writes a report there ([`SHOWCASE_REPORT`]): its line and „Otwórz folder”.
        (
            "diagnostics-report",
            with(settings(), vec![click(ids::OPEN_DIAGNOSTICS)]),
        ),
        // Konto from Ustawienia (its first row), as a player gets there.
        ("account-in", konto()),
        // The same screen opened from Ustawienia's row.
        ("account-from-settings", {
            let mut steps = settings();
            steps.push(accept());
            steps
        }),
        ("account-out", with(signed_out(), konto())),
        (
            // Konto opens on „Dodaj konto”; the primary's „Usuń” is the row above.
            "confirm-remove-account",
            with(konto(), vec![nav(Dir::Up), accept()]),
        ),
        (
            // Home's Profil with the name card's code in its dialog (A on „Pokaż kod QR”).
            "profile-name-qr",
            vec![
                Msg::Pointer {
                    id: ids::home_tab(crate::state::HomeTab::Profile.index()),
                    click: true,
                },
                nav(Dir::Down),
                nav(Dir::Down),
                accept(),
            ],
        ),
        (
            // Profil with nobody signed in: the person icon, the sign-in line, no name or linking rows.
            "profile-signed-out",
            with(
                signed_out(),
                vec![
                    Msg::Pointer {
                        id: ids::home_tab(crate::state::HomeTab::Profile.index()),
                        click: true,
                    },
                    nav(Dir::Down),
                ],
            ),
        ),
        (
            // Profil of an account that wears a cape (the card's figure wears it), the focus on „Wyloguj”.
            "profile-capes",
            vec![
                Msg::Backend(BackendEvent::Capes(Some(showcase_capes(5, Some(0))))),
                Msg::Pointer {
                    id: ids::home_tab(crate::state::HomeTab::Profile.index()),
                    click: true,
                },
                nav(Dir::Down),
            ],
        ),
        (
            // Profil's right column reached with Right: from „Wyloguj” over „Skórka” and „Konta” to the linking
            // card's first button.
            "profile-right",
            vec![
                Msg::Pointer {
                    id: ids::home_tab(crate::state::HomeTab::Profile.index()),
                    click: true,
                },
                nav(Dir::Down),
                nav(Dir::Right),
                nav(Dir::Right),
                nav(Dir::Right),
            ],
        ),
        (
            // „Konta” on Profil's card (the accounts list), focused.
            "profile-accounts",
            vec![
                Msg::Pointer {
                    id: ids::home_tab(crate::state::HomeTab::Profile.index()),
                    click: true,
                },
                nav(Dir::Down),
                nav(Dir::Right),
                nav(Dir::Right),
            ],
        ),
        (
            // Profil's linking method with its code in its dialog (A on its button).
            "profile-link-qr",
            vec![
                Msg::Pointer {
                    id: ids::home_tab(crate::state::HomeTab::Profile.index()),
                    click: true,
                },
                nav(Dir::Down),
                nav(Dir::Down),
                nav(Dir::Down),
                accept(),
            ],
        ),
        (
            // A second account Microsoft refused: three buttons beside the longest name.
            "account-sign-in-again",
            vec![
                Msg::Backend(BackendEvent::Accounts(vec![
                    crate::backend::demo::demo_player(),
                    crate::backend::PlayerSummary {
                        name: "Kasia_Demo_12345".into(),
                        uuid: "00000000-0000-0000-0000-000000000001".into(),
                        needs_sign_in: true,
                    },
                ])),
                nav(Dir::Down),
                accept(),
            ],
        ),
        (
            "account-two",
            vec![
                Msg::Backend(BackendEvent::Accounts(vec![
                    crate::backend::demo::demo_player(),
                    // As long as a Minecraft name gets: it stays on one line beside both buttons.
                    crate::backend::PlayerSummary {
                        name: "Kasia_Demo_12345".into(),
                        uuid: "00000000-0000-0000-0000-000000000001".into(),
                        needs_sign_in: false,
                    },
                ])),
                nav(Dir::Down),
                accept(),
            ],
        ),
        (
            "about",
            with(
                settings(),
                vec![click(ids::OPEN_UPDATES), click(ids::OPEN_ABOUT)],
            ),
        ),
        // Aktualizacje (stage 4 A): our own install on the test channel, then what the updater says.
        (
            "updates",
            with(
                settings(),
                join(vec![own_install(), vec![click(ids::OPEN_UPDATES)]]),
            ),
        ),
        (
            "updates-available",
            with(
                settings(),
                join(vec![
                    own_install(),
                    vec![update(offer())],
                    vec![click(ids::OPEN_UPDATES)],
                ]),
            ),
        ),
        (
            "updates-downloading",
            with(
                settings(),
                join(vec![
                    own_install(),
                    vec![
                        update(offer()),
                        update(UpdateEvent::Downloading { pct: 42 }),
                    ],
                    vec![click(ids::OPEN_UPDATES)],
                ]),
            ),
        ),
        (
            "updates-installed",
            with(
                settings(),
                join(vec![
                    own_install(),
                    vec![click(ids::OPEN_UPDATES)],
                    vec![
                        update(offer()),
                        update(UpdateEvent::Installed {
                            version: OFFER_VERSION.into(),
                            auto: true,
                        }),
                    ],
                ]),
            ),
        ),
        (
            "updates-failed",
            with(
                settings(),
                join(vec![
                    own_install(),
                    vec![update(UpdateEvent::Failed {
                        fail: crate::update::Fail::Signature,
                        manual: true,
                    })],
                    vec![click(ids::OPEN_UPDATES)],
                ]),
            ),
        ),
        // A Flatpak's „Aktualizuj” the portal did not deploy (Gaming Mode cannot ask its one-time question): the way
        // on, at once, over Home where the offer was taken.
        (
            "update-portal-refused",
            vec![
                update(UpdateEvent::Kind {
                    kind: pgl_update::InstallKind::Flatpak,
                    channel: pgl_update::Channel::Stable,
                }),
                update(offer()),
                Msg::Nav(NavInput::Accept),
                update(UpdateEvent::Failed {
                    fail: crate::update::Fail::Portal,
                    manual: true,
                }),
            ],
        ),
        (
            "updates-unmanaged",
            with(settings(), vec![click(ids::OPEN_UPDATES)]),
        ),
        // The banner on Home: „Dostępna nowa wersja” with what is new.
        (
            "update-offer",
            join(vec![own_install(), vec![update(offer())]]),
        ),
        // The same with a long note (a real release's): the panel stays inside the window, the notes scroll.
        (
            "update-offer-long",
            join(vec![
                own_install(),
                vec![update(UpdateEvent::Available {
                    version: OFFER_VERSION.into(),
                    changelog_pl: LONG_NOTES_PL.into(),
                    changelog_en: LONG_NOTES_EN.into(),
                    size: 61_000_000,
                })],
            ]),
        ),
        (
            "update-ready",
            join(vec![
                own_install(),
                vec![
                    update(offer()),
                    Msg::Nav(NavInput::Accept),
                    update(UpdateEvent::Installed {
                        version: OFFER_VERSION.into(),
                        auto: false,
                    }),
                ],
            ]),
        ),
        // Sterowanie padem (note 10), from Graj: no pad (Xbox glyphs), and a DualSense used to open it.
        ("pad-controls", vec![click(ids::OPEN_PAD)]),
        (
            "pad-controls-playstation",
            join(vec![
                vec![Msg::Pad(PadEvent::Connected(
                    PadInfo {
                        name: "DualSense Wireless Controller".into(),
                        vendor: Some(crate::padpic::SONY),
                        product: Some(0x0ce6),
                    },
                    true,
                ))],
                vec![
                    // The mouse moves onto the row (a resting pointer's hover after the keys does not count).
                    Msg::PointerMoved,
                    hover(ids::OPEN_PAD),
                    Msg::Pad(PadEvent::Nav(NavInput::Accept)),
                ],
            ]),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::AppSettings;
    use crate::state::{Modal, Screen};
    use crate::ui::screens::home;

    #[test]
    fn the_showcase_reaches_what_its_names_say() {
        let reach = |name: &str| {
            let mut state = home::showcase_base(&AppSettings::default());
            let (_, steps) = showcase()
                .into_iter()
                .find(|(n, _)| *n == name)
                .unwrap_or_else(|| panic!("no state named {name}"));
            showcase_prepare(name, &mut state);
            for msg in steps {
                state.update(msg);
            }
            state
        };
        let mut names: Vec<&str> = showcase().into_iter().map(|(n, _)| n).collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count, "a name is used twice");
        for name in &names {
            let state = reach(name);
            let screen = match *name {
                n if n.starts_with("settings") => Screen::Settings,
                n if n.starts_with("account") || n == "confirm-remove-account" => Screen::Account,
                "diagnostics-report" => Screen::Diagnostics,
                n if n.starts_with("profile-") => Screen::Home,
                "about" => Screen::About,
                n if n.starts_with("updates") => Screen::Updates,
                n if n.starts_with("update-") => Screen::Home,
                "launch-opts" => Screen::Library(crate::library::Page::LaunchOpts),
                "shots" => Screen::Library(crate::library::Page::Screenshots),
                n if n.starts_with("pad-controls") => {
                    Screen::Library(crate::library::Page::PadControls)
                }
                _ => Screen::Advanced,
            };
            assert_eq!(state.screen(), screen, "{name}");
            assert_eq!(
                state.modal().is_some(),
                name.starts_with("confirm")
                    || name.starts_with("update-")
                    || (name.starts_with("profile-") && name.ends_with("-qr")),
                "{name}"
            );
        }
        // Each row of Zaawansowane has a state with it focused.
        for id in ids::TUNING {
            assert!(
                names.iter().any(|n| reach(n).focus.current() == id),
                "{id:?}"
            );
        }
        assert_eq!(reach("settings-quit").focus.current(), ids::QUIT);
        assert_eq!(
            reach("advanced-heap-changed").tuning.unwrap().java_heap_mb,
            Some(6656)
        );
        assert!(!reach("advanced-java-none").is_available(ids::ADV_JAVA));
        assert!(reach("advanced-java-checking").java_check);
        assert_eq!(
            reach("advanced-java-current").note,
            Some((ids::ADV_JAVA, crate::i18n::Str::JavaCurrent))
        );
        assert!(reach("advanced-repairing").repairing);
        assert!(reach("advanced-repaired").note.is_some());
        assert_eq!(reach("confirm-repair").modal(), Some(&Modal::ConfirmRepair));
        let reset = reach("advanced-version-reset");
        assert!(reset.version_reset_offered());
        assert_eq!(reset.focus.current(), ids::ADV_VERSION);
        assert_eq!(
            reach("confirm-restore-versions").modal(),
            Some(&Modal::ConfirmRestoreVersions)
        );
        assert!(reach("advanced-versions-restored").note.is_some());
        // Without settings: nothing to edit; with a file nobody can read the screen opens on
        // the row that offers the reset.
        for name in ["advanced-no-settings", "advanced-unreadable"] {
            let state = reach(name);
            assert_eq!((&state.instance, &state.tuning), (&None, &None), "{name}");
            assert!(!state.is_available(ids::ADV_HEAP), "{name}");
            assert!(!state.is_available(ids::ADV_JAVA), "{name}");
        }
        assert!(!reach("advanced-no-settings").version_reset_offered());
        let unreadable = reach("advanced-unreadable");
        assert!(unreadable.version_reset_offered());
        assert_eq!(unreadable.focus.current(), ids::ADV_VERSION);
        assert!(unreadable.accepts(ids::ADV_VERSION));
        assert!(reach("advanced-toast").toast.is_some());
        assert_eq!(
            reach("advanced-jvm-args-long")
                .tuning
                .unwrap()
                .extra_jvm_args
                .len(),
            LONG_JVM_ARGS.len()
        );
        assert!(matches!(
            reach("confirm-remove-account").modal(),
            Some(Modal::ConfirmRemoveAccount { .. })
        ));
        assert!(reach("account-out").accounts.is_empty());
        let ps = reach("pad-controls-playstation");
        assert_eq!(
            crate::padpic::family(&ps.pads, false),
            crate::padpic::Family::PlayStation
        );
        assert_eq!(ps.glyph_style(), crate::input::GlyphStyle::Pad);
        assert_eq!(
            crate::padpic::family(&reach("pad-controls").pads, false),
            crate::padpic::Family::Xbox
        );
    }
}
