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
use crate::state::{Msg, ids};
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
/// kinds of row are on screen.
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
    let settings = || vec![nav(Dir::Down), accept()];
    let konto = || vec![nav(Dir::Down), accept(), accept()];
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
        ("advanced-gamescope", advanced(ids::ADV_GAMESCOPE)),
        ("advanced-gamescope-size", advanced(ids::ADV_GAMESCOPE_SIZE)),
        (
            "advanced-gamescope-refresh",
            advanced(ids::ADV_GAMESCOPE_REFRESH),
        ),
        (
            "advanced-gamescope-filter",
            advanced(ids::ADV_GAMESCOPE_FILTER),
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
            "advanced-no-gamescope",
            advanced_on(
                HostInfo::from_sources(|_| None, |_| None, |_| None),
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
                    LaunchWarning::NestedGamescopeSkipped,
                    LaunchWarning::GamescopeMissing,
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
        ("account-out", with(signed_out(), konto())),
        (
            // Konto opens on „Dodaj konto”; the primary's „Usuń” is the row above.
            "confirm-remove-account",
            with(konto(), vec![nav(Dir::Up), accept()]),
        ),
        (
            // Home's Profil tab with the name-change line focused, its QR code shown (A on it).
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
            // Profil's linking method with its QR code shown (A on its row).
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
        // A Flatpak in Steam's Gaming Mode: the system installs it, nothing to press.
        (
            "updates-by-system",
            with(
                settings(),
                vec![
                    update(UpdateEvent::Kind {
                        kind: pgl_update::InstallKind::Flatpak,
                        channel: pgl_update::Channel::Stable,
                    }),
                    update(UpdateEvent::BySystem),
                    update(offer()),
                    click(ids::OPEN_UPDATES),
                ],
            ),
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
                name.starts_with("confirm") || name.starts_with("update-"),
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
        assert!(!reach("advanced-gaming-mode").is_available(ids::ADV_GAMESCOPE));
        assert!(!reach("advanced-no-gamescope").is_available(ids::ADV_GAMESCOPE_SIZE));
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
