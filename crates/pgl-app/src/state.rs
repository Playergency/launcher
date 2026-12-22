//! What the launcher shows and what an input does to it, free of GPUI and of the clock.
//!
//! [`AppState::update`] is the one path for every input: the pad, the keyboard and the mouse
//! arrive as [`Msg`]s, so they cannot behave differently. It returns the commands for the
//! backend; the two things only the window can do (quit, write the diagnostics report) are
//! left as requests the shell picks up ([`AppState::take_quit`], [`AppState::take_report`]).
//!
//! Rules that hold on every screen: B closes a message, else goes back one screen, and on Home
//! does nothing (it never quits); there is always exactly one focused item; while a game runs
//! no navigation is taken.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use pgl_core::mojang::version::JavaReq;
use pgl_core::preflight::Component;
use pgl_core::{AuthError, ErrorKind, HostInfo, InstanceConfig, Progress, QrMatrix};

use crate::backend::demo::Scenario;
use crate::backend::{
    BackendEvent, Cmd, Failure, JavaTile, JobKind, Lacks, NextStep, NoSettings, Origin,
    PlayerSummary, SkinAction, SkinFailure, SteamOutcome,
};
use crate::focus::{FocusId, FocusStack, Layer};
use crate::i18n::{self, Lang, Str, t};
use crate::input::{Device, Dir, GlyphStyle, NavInput, PadEvent, PadInfo};
use crate::library::{self, LibraryState, Page};
use crate::settings::{AppSettings, SetupStep};
use crate::tuning::Tuning;
use crate::update::{Prompt, Request as UpdateReq, Status as UpdateStatus};

/// The focusable items of the shell's screens.
pub mod ids {
    use crate::focus::FocusId;

    pub const JAVA: FocusId = FocusId::new("java");
    /// Graj's way to Konto (the accounts: switch, add, remove), first in the row under the tile.
    pub const ACCOUNT: FocusId = FocusId::new("account");
    /// „Konta” on Profil's card: the same list.
    pub const PROFILE_ACCOUNTS: FocusId = FocusId::new("profile-accounts");
    pub const SETTINGS: FocusId = FocusId::new("settings");
    /// The on-screen way back, for the mouse; the same as B.
    pub const BACK: FocusId = FocusId::new("back");
    pub const QUIT: FocusId = FocusId::new("quit");
    /// "Zapisz raport" on Home, after a game that ended with an error.
    pub const CRASH_REPORT: FocusId = FocusId::new("crash-report");
    /// „Nie pokazuj więcej” beside Home's Steam hint.
    pub const STEAM_HINT_HIDE: FocusId = FocusId::new("steam-hint-hide");
    /// Graj's „Sterowanie padem” (the controls picture moved here from the Library),
    /// on the signed-in line while „Wsparcie pada” is on.
    pub const OPEN_PAD: FocusId = FocusId::new("open-pad");
    /// "Wyloguj" or "Zaloguj się" on the account screen (the first account's).
    pub const ACCOUNT_ACTION: FocusId = account_action(0);
    /// The next step of a sign-in that failed, on the sign-in screen itself.
    pub const LOGIN_STEP: FocusId = FocusId::new("login-step");
    /// „Kopiuj link” and „Kopiuj kod” beside the sign-in code. Microsoft sends no link with the
    /// code in it (`verification_uri_complete` is not supported there), so the link and the code are copied apart.
    /// „Otwórz w przeglądarce” (a desktop): the sign-in page in the system's browser, the code to the clipboard.
    pub const LOGIN_OPEN: FocusId = FocusId::new("login-open");
    pub const LOGIN_COPY_CODE: FocusId = FocusId::new("login-copy-code");
    /// Where the focus rests while a sign-in is under way and has nothing to press (the wait for a code; the code
    /// where it cannot be copied or opened, Steam's gaming mode): what the screen shows, the card or the code. It
    /// takes no A, so an A pressed twice never calls the sign-in off; B goes back as everywhere.
    pub const LOGIN_REST: FocusId = FocusId::new("login-rest");
    pub const OPEN_ACCOUNT: FocusId = FocusId::new("open-account");
    pub const LANGUAGE: FocusId = FocusId::new("language");
    /// The first start's language step: „Polski” and „English”.
    pub const LANG_PL: FocusId = FocusId::new("lang-pl");
    pub const LANG_EN: FocusId = FocusId::new("lang-en");
    /// The first start's Steam step: „Dodaj”, „Później”, „Nie pytaj ponownie” (the offer's three answers).
    pub const SETUP_STEAM_ADD: FocusId = FocusId::new("setup-steam-add");
    pub const SETUP_STEAM_LATER: FocusId = FocusId::new("setup-steam-later");
    pub const SETUP_STEAM_NEVER: FocusId = FocusId::new("setup-steam-never");
    /// The first start's account step: „Zaloguj się”, „Pomiń – zaloguję się później”, and once signed in
    /// „Gotowe – Graj”.
    pub const SETUP_SIGN_IN: FocusId = FocusId::new("setup-sign-in");
    pub const SETUP_SKIP: FocusId = FocusId::new("setup-skip");
    pub const SETUP_DONE: FocusId = FocusId::new("setup-done");
    /// The first start's VR step: „Dalej” (on with the switch as it stands) and „Pomiń” (on with VR as it was before the
    /// step); the switch is Ustawienia's own (`library::ids::VR_SUPPORT`).
    pub const SETUP_NEXT: FocusId = FocusId::new("setup-next");
    pub const SETUP_VR_SKIP: FocusId = FocusId::new("setup-vr-skip");
    pub const OPEN_STEAM: FocusId = FocusId::new("open-steam");
    /// „Status na Discordzie” (on by default), beside Konto.
    pub const DISCORD: FocusId = FocusId::new("discord-status");
    /// "Dodaj do Steam" (or "Dodaj ponownie") on the Steam screen.
    pub const STEAM_ADD: FocusId = FocusId::new("steam-add");
    /// After an answer: try again ("Spróbuj ponownie", "Sprawdź ponownie").
    pub const STEAM_RETRY: FocusId = FocusId::new("steam-retry");
    /// After an answer: "Gotowe", back to where the screen was opened from.
    pub const STEAM_DONE: FocusId = FocusId::new("steam-done");
    /// After an answer with an account whose files could not be written: the diagnostics.
    pub const STEAM_DIAG: FocusId = FocusId::new("steam-diag");
    pub const OPEN_ADVANCED: FocusId = FocusId::new("open-advanced");
    pub const OPEN_DIAGNOSTICS: FocusId = FocusId::new("open-diagnostics");
    pub const OPEN_ABOUT: FocusId = FocusId::new("open-about");
    /// Ustawienia → Aktualizacje, and that screen's rows: the mode, the channel, its one button.
    pub const OPEN_UPDATES: FocusId = FocusId::new("open-updates");
    pub const UPDATE_MODE: FocusId = FocusId::new("update-mode");
    pub const UPDATE_ACTION: FocusId = FocusId::new("update-action");
    pub const DIAG_GRID: FocusId = FocusId::new("diag-grid");
    pub const DIAG_HANDOVER: FocusId = FocusId::new("diag-handover");
    pub const DIAG_REPORT: FocusId = FocusId::new("diag-report");
    pub const DIAG_GAME_LOG: FocusId = FocusId::new("diag-game-log");
    /// „Otwórz folder” under „Zapisz raport” once a report is saved (the desktop only): the folder it is in.
    pub const DIAG_REPORT_FOLDER: FocusId = FocusId::new("diag-report-folder");
    /// A failure message's main button (its next step).
    pub const MODAL_STEP: FocusId = FocusId::new("modal-step");
    pub const MODAL_BACK: FocusId = FocusId::new("modal-back");
    pub const MODAL_YES: FocusId = FocusId::new("modal-yes");
    pub const MODAL_NO: FocusId = FocusId::new("modal-no");
    pub const MODAL_OK: FocusId = FocusId::new("modal-ok");
    /// "Kopiuj diagnostykę" of the message that lists what Play is missing.
    pub const MODAL_COPY: FocusId = FocusId::new("modal-copy");
    /// A question's second way: „Usuń z zależnościami”, „Zainstaluj z Iris”.
    pub const MODAL_ALT: FocusId = FocusId::new("modal-alt");
    /// A card's or Edytuj's menu items (notes 16, 19; at most nine: an own game's Edytuj with Mody, Shadery, Paczki
    /// zasobów, Wersja gry, Ikona, Aktualizuj paczkę, Duplikuj, Eksportuj and Usuń).
    pub const MODAL_ITEM: [FocusId; 10] = [
        FocusId::new("modal-item-0"),
        FocusId::new("modal-item-1"),
        FocusId::new("modal-item-2"),
        FocusId::new("modal-item-3"),
        FocusId::new("modal-item-4"),
        FocusId::new("modal-item-5"),
        FocusId::new("modal-item-6"),
        FocusId::new("modal-item-7"),
        FocusId::new("modal-item-8"),
        FocusId::new("modal-item-9"),
    ];
    /// The remove / Odinstaluj question's „Zachowaj światy” and „Zachowaj serwery” (note 20).
    pub const MODAL_KEEP_WORLDS: FocusId = FocusId::new("modal-keep-worlds");
    pub const MODAL_KEEP_SERVERS: FocusId = FocusId::new("modal-keep-servers");
    /// The fixes the message about mods that cannot load together offers (at most four).
    pub const MODAL_FIX: [FocusId; 4] = [
        FocusId::new("modal-fix-0"),
        FocusId::new("modal-fix-1"),
        FocusId::new("modal-fix-2"),
        FocusId::new("modal-fix-3"),
    ];

    // Zaawansowane: one row per tuning option, then what can be done to the install.
    pub const ADV_HEAP: FocusId = FocusId::new("adv-heap");
    pub const ADV_GAMEMODE: FocusId = FocusId::new("adv-gamemode");
    /// „MangoHud” (the device's, beside GameMode).
    pub const ADV_MANGOHUD: FocusId = FocusId::new("adv-mangohud");
    /// „Rozdzielczość gry”, in Steam's gaming mode only.
    pub const ADV_GAME_RES: FocusId = FocusId::new("adv-game-res");
    /// „Java gry”: „Automatyczna” or a system Java.
    pub const ADV_JAVA_PATH: FocusId = FocusId::new("adv-java-path");
    /// „Dzienniki i awarie”: the game's last logs and crash reports.
    pub const ADV_LOGS: FocusId = FocusId::new("adv-logs");
    /// „Zrzuty ekranu”: the game's screenshots (a library page).
    pub const ADV_SHOTS: FocusId = FocusId::new("adv-shots");
    /// That view's buttons: the file before, the file after, „Otwórz folder” (the desktop only).
    pub const LOG_PREV: FocusId = FocusId::new("log-prev");
    pub const LOG_NEXT: FocusId = FocusId::new("log-next");
    pub const LOG_FOLDER: FocusId = FocusId::new("log-folder");
    /// „Język gry” (`pgl_core::gamelang`).
    pub const ADV_GAME_LANG: FocusId = FocusId::new("adv-game-lang");
    /// The Java runtime in use and "Sprawdź aktualizację Javy".
    pub const ADV_JAVA: FocusId = FocusId::new("adv-java");
    pub const ADV_REPAIR: FocusId = FocusId::new("adv-repair");
    pub const ADV_JVM_ARGS: FocusId = FocusId::new("adv-jvm-args");
    /// „Zmienne środowiskowe” and „Polecenie startowe”: typed, as the JVM arguments, on „Opcje uruchamiania”.
    pub const ADV_ENV: FocusId = FocusId::new("adv-env");
    pub const ADV_WRAPPER: FocusId = FocusId::new("adv-wrapper");
    /// The game's versions (read-only), and their reset when they cannot be played.
    pub const ADV_VERSION: FocusId = FocusId::new("adv-version");

    /// Every item that tunes the game or changes its install: they live under Zaawansowane
    /// and nowhere else.
    pub const TUNING: [FocusId; 14] = [
        ADV_HEAP,
        ADV_GAME_RES,
        ADV_GAMEMODE,
        ADV_MANGOHUD,
        ADV_GAME_LANG,
        ADV_JAVA_PATH,
        ADV_JAVA,
        ADV_REPAIR,
        ADV_LOGS,
        ADV_SHOTS,
        ADV_JVM_ARGS,
        ADV_ENV,
        ADV_WRAPPER,
        ADV_VERSION,
    ];

    /// The tuning option a row of Zaawansowane edits; `None` for every other item.
    pub fn option(id: FocusId) -> Option<crate::tuning::Opt> {
        use crate::tuning::Opt;
        Some(match id {
            ADV_HEAP => Opt::Heap,
            ADV_GAME_RES => Opt::GameRes,
            ADV_GAMEMODE => Opt::GameMode,
            ADV_JVM_ARGS => Opt::JvmArgs,
            ADV_ENV => Opt::Env,
            ADV_WRAPPER => Opt::Wrapper,
            ADV_GAME_LANG => Opt::GameLang,
            ADV_MANGOHUD => Opt::MangoHud,
            ADV_JAVA_PATH => Opt::Java,
            _ => return None,
        })
    }

    /// The `index`-th of Home's tabs (`HomeTab::ALL`).
    pub const fn home_tab(index: usize) -> FocusId {
        FocusId::at("home-tab", index as u32)
    }

    /// The button of the `index`-th account on the account screen.
    pub const fn account_action(index: u32) -> FocusId {
        FocusId::at("account-action", index)
    }

    /// Konto's „Ustaw jako główne” of the `index`-th stored account (never the primary's).
    pub const fn account_primary(index: u32) -> FocusId {
        FocusId::at("account-primary", index)
    }

    /// Konto's „Usuń z tego urządzenia” of the `index`-th stored account.
    pub const fn account_remove(index: u32) -> FocusId {
        FocusId::at("account-remove", index)
    }

    /// Konto's „Zaloguj ponownie” of the `index`-th stored account (one whose saved sign-in
    /// Microsoft refused).
    pub const fn account_signin(index: u32) -> FocusId {
        FocusId::at("account-signin", index)
    }

    /// Konto's „Dodaj konto” (a device-code sign-in of one more account).
    pub const ACCOUNT_ADD: FocusId = FocusId::new("account-add");
    /// Konto's name-change line (its QR code shown or hidden).
    pub const ACCOUNT_NAME: FocusId = FocusId::new("account-name");
    /// Profil's „Dodaj serwer” of the `index`-th way to link accounts that uses a server.
    pub const fn account_link_server(index: u32) -> FocusId {
        FocusId::at("account-link-server", index)
    }

    /// Profil's „Pokaż kod QR” of the `index`-th way to link Java and Bedrock accounts.
    pub const fn account_link(index: u32) -> FocusId {
        FocusId::at("account-link", index)
    }

    /// The `index`-th tile of the diagnostics grid, counted row by row.
    pub const fn grid(index: u32) -> FocusId {
        FocusId::at("grid", index)
    }
}

/// The diagnostics grid: 20 rows of 10 tiles.
pub const GRID_ROWS: usize = 20;
pub const GRID_COLS: usize = 10;
/// Raw pad events kept for the diagnostics screen, newest first.
pub const RAW_EVENTS_KEPT: usize = 10;
/// How long a toast stays.
pub const TOAST_TIME: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Screen {
    Home,
    Login,
    Account,
    Settings,
    Advanced,
    Steam,
    Diagnostics,
    About,
    /// Ustawienia → Aktualizacje (the launcher's own updates).
    Updates,
    /// Another launcher holds the data folder: nothing but "close".
    Busy,
    /// The first start of a fresh install: „Pierwsze uruchomienie”, one screen of steps (language, Steam, account;
    /// [`Setup`]), before anything else (`AppSettings::first_start`).
    FirstStart,
    /// A shell screen of a feature to come (`library`).
    Library(Page),
}

impl Screen {
    pub const ALL: [Screen; 22] = [
        Screen::Home,
        Screen::Login,
        Screen::Account,
        Screen::Settings,
        Screen::Advanced,
        Screen::Steam,
        Screen::Diagnostics,
        Screen::About,
        Screen::Updates,
        Screen::Busy,
        Screen::FirstStart,
        Screen::Library(Page::Mods),
        Screen::Library(Page::Servers),
        Screen::Library(Page::ServerForm),
        Screen::Library(Page::Worlds),
        Screen::Library(Page::WorldTarget),
        Screen::Library(Page::Versions),
        Screen::Library(Page::Split),
        Screen::Library(Page::Skins),
        Screen::Library(Page::PadControls),
        // Nowa gra: its own screen in the rig's matrix for „Wybierz wersję”, the modal over it.
        Screen::Library(Page::NewGame),
        // „Ikona” of a game of the player's own.
        Screen::Library(Page::Logo),
    ];

    /// The title in the frame's header.
    pub fn title(self) -> Str {
        match self {
            Screen::Home | Screen::Busy => Str::AppName,
            Screen::FirstStart => Str::FirstStartTitle,
            Screen::Login => Str::LoginTitle,
            Screen::Account => Str::Account,
            Screen::Settings => Str::Settings,
            Screen::Advanced => Str::Advanced,
            Screen::Steam => Str::Steam,
            Screen::Diagnostics => Str::Diagnostics,
            Screen::About => Str::About,
            Screen::Updates => Str::Updates,
            Screen::Library(page) => page.title(),
        }
    }
}

/// `template` with its `{}` filled.
fn library_ui_fill(template: &str, part: &str) -> String {
    template.replacen("{}", part, 1)
}

/// Home's tabs, console style, along its top: LB/RB (Page Up/Page Down), the mouse, or
/// Left/Right on the tab bar switch them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HomeTab {
    /// Home as it always was: the Java tile, Konto, Ustawienia, Wyjdź (and the skin).
    #[default]
    Play,
    /// The player's games: Polecamy's ready packs, then every other game, each with Wybierz and Edytuj
    /// (`library::LibraryState::tiles`).
    Library,
    /// The servers of the game folder Play starts (`Page::Servers`, inside Home).
    Servers,
    /// Its worlds (`Page::Worlds`).
    Worlds,
    /// Split screen's setup (`Page::Split`).
    Split,
    /// The account and its skins.
    Profile,
}

impl HomeTab {
    pub const ALL: [HomeTab; 6] = [
        HomeTab::Play,
        HomeTab::Library,
        HomeTab::Servers,
        HomeTab::Worlds,
        HomeTab::Split,
        HomeTab::Profile,
    ];

    pub fn title(self) -> Str {
        match self {
            HomeTab::Play => Str::Play,
            HomeTab::Library => Str::TabLibrary,
            HomeTab::Servers => Str::LibServers,
            HomeTab::Worlds => Str::LibWorlds,
            HomeTab::Split => Str::LibSplit,
            HomeTab::Profile => Str::TabProfile,
        }
    }

    /// The shell page this tab shows inside Home.
    pub fn page(self) -> Option<Page> {
        match self {
            HomeTab::Servers => Some(Page::Servers),
            HomeTab::Worlds => Some(Page::Worlds),
            HomeTab::Split => Some(Page::Split),
            HomeTab::Play | HomeTab::Library | HomeTab::Profile => None,
        }
    }

    /// The tab that shows `page`.
    pub fn of(page: Page) -> Option<HomeTab> {
        HomeTab::ALL.into_iter().find(|t| t.page() == Some(page))
    }

    pub fn index(self) -> usize {
        self as usize
    }

    /// The tabs shown: every one, Podzielony ekran only while split screen is on in the
    /// Library (packs v2). A tab keeps its focus id ([`HomeTab::index`]) either way.
    pub fn shown(split: bool) -> Vec<HomeTab> {
        (HomeTab::ALL.into_iter())
            .filter(|t| split || *t != HomeTab::Split)
            .collect()
    }

    /// The tab beside this one among those shown (`next` false: to the left); the ends stay
    /// where they are.
    pub fn beside(self, next: bool, split: bool) -> HomeTab {
        let tabs = HomeTab::shown(split);
        let i = tabs.iter().position(|t| *t == self).unwrap_or(0);
        let j = if next {
            (i + 1).min(tabs.len() - 1)
        } else {
            i.saturating_sub(1)
        };
        tabs[j]
    }
}

/// What the Java tile on Home is doing, read off everything the state knows. The drawing, what
/// A does on the tile and whether the hint bar promises "A" all read this one value, so they
/// cannot disagree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hero {
    /// The backend has not said anything yet.
    Checking,
    /// No game at all (the player removed every one, „Moja gra” too): A opens Biblioteka, where a
    /// new pack or a ready one is made.
    NoGame,
    SignIn,
    /// Never installed: Play downloads the game first.
    Install,
    /// Installed for other versions: Play downloads what changed first.
    Update,
    /// Installed, but damaged: Play puts the files right first.
    Repair,
    Play,
    /// Ready, and the last game here ended with an error (its exit code): the tile says so,
    /// and A plays again.
    Crashed(i32),
    /// Play was pressed and the backend has not answered yet (it signs in first).
    Starting,
    /// A Java runtime update, before the install proper or on its own.
    UpdatingJava(Progress),
    Installing(Progress),
    /// The game process was started and its window is not up yet ([`BackendEvent::GameWindowUp`]).
    Launching,
    Running,
}

impl Hero {
    /// Whether A on the tile does anything.
    pub fn acts(self) -> bool {
        matches!(
            self,
            Hero::NoGame
                | Hero::SignIn
                | Hero::Install
                | Hero::Update
                | Hero::Repair
                | Hero::Play
                | Hero::Crashed(_)
        )
    }
}

/// What the install on the tile is for: said while it runs ("installing", "updating",
/// "repairing").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    Install,
    Update,
    Repair,
}

/// What a toast is about; it picks the icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Warning,
    Error,
}

/// A message over the screen. It takes the focus until it is answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Modal {
    ConfirmLogout,
    /// „Usuń z tego urządzenia” of this account? (Usuń / Anuluj, the focus on „Anuluj”.)
    ConfirmRemoveAccount {
        uuid: String,
        name: String,
    },
    /// The first start outside Steam: add the launcher to Steam? (Dodaj / Później)
    OfferSteam,
    ConfirmSteamRestart,
    ConfirmRepair,
    /// Put the game back on the default versions?
    ConfirmRestoreVersions,
    /// A question of a shell screen (remove a mod, delete a world, …).
    Library(library::Confirm),
    Failure(Failure),
    /// Play was refused: what is missing (`pgl_core::preflight`), each with its fix.
    Missing(Vec<Component>),
    /// Play was refused: mods that cannot load together (`pgl_core::modcheck`), with the fixes once known.
    Mods(ModsBlock),
    /// End the running game? (Zakończ grę / Anuluj, the focus on "Anuluj": unsaved progress may be lost.)
    ConfirmStopGame,
    Info(String),
    /// A slider card's menu (notes 16, 19).
    Card(library::CardMenu),
    /// „Wybierz wersję” over Nowa gra: the versions of the kind chosen, one per row in a list
    /// that scrolls, the focus on the version chosen; A or a click picks it, B, Esc or a click outside leaves the
    /// version as it was.
    VersionPick,
    /// A QR code of Profil (the name-change page, a linking method's page) with its address, over the page:
    /// the page itself never grows, so nothing of it goes under the fold. „Zamknij”, B, Esc
    /// or a click outside closes it.
    Qr(QrPage),
    /// „Dostępna nowa wersja X” with what is new (Aktualizuj / Później): the updates' banner.
    UpdateOffer,
    /// The asked update is installed: restart now? (Uruchom ponownie / Później)
    UpdateReady,
}

/// Which page a [`Modal::Qr`] code leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrPage {
    /// minecraft.net's profile page, where the name is changed (`i18n::NAME_CHANGE_URL`).
    NameChange,
    /// The official page of linking method `i` (`account::LINK_METHODS`).
    Link(usize),
}

/// The message about mods that cannot load together: what the check found, and the fixes (`None` while the
/// services work them out: the solver downloads versions to read them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModsBlock {
    pub instance: String,
    pub findings: Vec<pgl_core::modcheck::Finding>,
    pub fixes: Option<Vec<library::ModFix>>,
    /// Lines that come with the fixes but are none (no loader version fits every mod: which two disagree).
    pub notes: Vec<library::Text>,
}

/// The sign-in page's address as the browser gets it: `https://` only, nothing a shell or a browser could read as
/// more than one address.
pub fn browser_url(uri: &str) -> Option<&str> {
    let ok = uri.starts_with("https://")
        && uri.len() > "https://".len()
        && !uri.chars().any(|c| c.is_whitespace() || c.is_control());
    ok.then_some(uri)
}

/// Where a question's focus starts (review before 1.0, item 8: on a pad A cancelled an install the player had just
/// asked for, elsewhere A confirmed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// „Anuluj”: its „Tak” removes, overwrites, ends or upgrades something for good.
    Cancel,
    /// The action: its „Tak” only adds, installs, copies or offers, and nothing there is lost.
    Action,
}

/// The drawn column of a focus row, by its first item, on the screens laid out in columns whose rows are listed
/// one column after the other (`focus::Layer::set_columns`; found by the shell's test
/// `left_and_right_reach_what_is_drawn_beside`):
/// - Graj: „Sterowanie padem” (and, after a crash, the report's button) stands right of „Ustawienia” and
///   „Wyjdź”, a line lower;
/// - Profil (`wide`: its two columns are drawn): the linking card stands right of the account card and the name
///   card.
///
/// Every other row answers `None` (its screen is one column, or lists a line of both columns as one row, as
/// Ustawienia does).
pub fn drawn_column(id: FocusId, wide: bool) -> Option<u8> {
    match id.name {
        "account" | "settings" | "quit" => Some(0),
        "open-pad" | "crash-report" => Some(1),
        "account-action" | "open-skins" | "profile-accounts" | "account-name" if wide => Some(0),
        "account-link" | "account-link-server" if wide => Some(1),
        _ => None,
    }
}

/// The one rule for the first focus of a question: a destructive one starts on „Anuluj”, a harmless one on its
/// action. `None` for a message that is not a yes/no question (a failure, a list of fixes, a menu), and for the Steam
/// offer, whose answers are its own track's. Every question is named here, with no catch-all: a new one has to choose.
pub fn question_focus(modal: &Modal) -> Option<Answer> {
    use Answer::{Action, Cancel};
    use library::Confirm as C;
    Some(match modal {
        // Signing out needs a new sign-in; removing an account loses its saved sign-in.
        Modal::ConfirmLogout | Modal::ConfirmRemoveAccount { .. } => Cancel,
        // Closing Steam interrupts what runs in it; ending the game may lose unsaved progress.
        Modal::ConfirmSteamRestart | Modal::ConfirmStopGame => Cancel,
        // A repair only downloads broken files again.
        Modal::ConfirmRepair => Action,
        // The default version is the newest: the game upgrades its worlds, which the old one no longer opens.
        Modal::ConfirmRestoreVersions => Cancel,
        Modal::UpdateOffer | Modal::UpdateReady => Action,
        Modal::Library(confirm) => match confirm {
            C::RemoveMod(_)
            | C::RemoveInstance { .. }
            | C::RemoveServer { .. }
            | C::DeleteWorld { .. }
            | C::DeleteShot { .. }
            | C::DeleteBackup { .. } => Cancel,
            // Warnings: a loader the pack or a mod refuses, a world into a game that may be older, one already there,
            // a world upgraded for good.
            C::LoaderPick { .. }
            | C::OlderTarget { .. }
            | C::WorldThere { .. }
            | C::UpgradeTarget { .. } => Cancel,
            // A pack's update that moves the game to a newer Minecraft converts its worlds for good.
            C::UpdateModpack { moves: Some(_), .. } => Cancel,
            // A blocked plan or a refused import has only „Anuluj” (the layer has nothing else).
            C::Install(_)
            | C::InstallPack(_)
            | C::InstallModpack { .. }
            | C::Import(_)
            | C::UpdateModpack { .. }
            | C::Duplicate { .. }
            | C::Export { .. }
            | C::NewPackWithWorld { .. } => Action,
        },
        Modal::OfferSteam
        | Modal::Failure(_)
        | Modal::Missing(_)
        | Modal::Mods(_)
        | Modal::Info(_)
        | Modal::Qr(_)
        | Modal::Card(_)
        | Modal::VersionPick => return None,
    })
}

/// What Aktualizacje's one button does now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateAction {
    /// „Sprawdź aktualizacje”.
    Check,
    /// „Aktualizuj do X”.
    Install,
    /// „Uruchom ponownie”.
    Restart,
}

/// How this launcher was started, as far as Steam is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SteamStart {
    /// Not said (a state made by a test, or before the app has told): nothing about Steam
    /// happens by itself.
    Unknown,
    /// From the desktop, outside Steam: the first such start offers to add the launcher.
    Desktop,
    /// By Steam, from our shortcut: its library pictures are refreshed, without a word.
    BySteam,
}

/// What the Steam screen shows under its buttons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SteamView {
    /// Nothing was asked for since the screen was opened.
    Idle,
    /// Asked, not answered. `closing`: Steam is closed first, which can take a minute.
    Working { closing: bool },
    /// How the last attempt ended. Never `NeedsRestart`: that is a question, asked at once.
    Done(SteamOutcome),
}

/// How an answer about Steam reads: fine, something to look at, or failed.
pub fn steam_tone(outcome: &SteamOutcome) -> ToastKind {
    match outcome {
        SteamOutcome::Applied {
            accounts, flatpak, ..
        } => {
            let added = accounts
                .iter()
                .filter(|a| a.report.problem.is_none())
                .count();
            let tidy = accounts.iter().all(|a| a.duplicates == 0);
            if added == accounts.len() && added > 0 && tidy && !flatpak {
                ToastKind::Info
            } else if added == 0 && !accounts.is_empty() {
                ToastKind::Error
            } else {
                ToastKind::Warning
            }
        }
        SteamOutcome::NeedsRestart | SteamOutcome::DesktopOnly => ToastKind::Info,
        SteamOutcome::NoSteam | SteamOutcome::FlatpakOnly { .. } => ToastKind::Warning,
        SteamOutcome::ShutdownTimedOut => ToastKind::Error,
    }
}

/// What the Steam screen offers after an answer: "Gotowe" (or "Wstecz") first, as every screen's way back
/// (review item 18), then the action the text names (it takes the focus, `layer_for`): "Spróbuj/Sprawdź ponownie" where trying again can help, the
/// diagnostics where files could not be written, "Gotowe" alone where nothing is left to do
/// here. Never "Dodaj" where adding cannot work.
pub fn steam_actions(outcome: &SteamOutcome) -> Vec<FocusId> {
    match outcome {
        SteamOutcome::Applied { accounts, .. } => {
            let failed = accounts.iter().filter(|a| a.report.problem.is_some());
            let unwritten = failed.clone().any(|a| {
                !matches!(
                    a.report.problem,
                    Some(pgl_core::steam::shortcut::UserProblem::CorruptVdf(_))
                )
            });
            if accounts.is_empty() {
                // Steam has no account yet: the text asks to sign in, then "Sprawdź ponownie".
                vec![ids::STEAM_DONE, ids::STEAM_RETRY]
            } else if failed.count() == 0 {
                vec![ids::STEAM_DONE]
            } else if unwritten {
                vec![ids::STEAM_DONE, ids::STEAM_RETRY, ids::STEAM_DIAG]
            } else {
                vec![ids::STEAM_DONE, ids::STEAM_RETRY]
            }
        }
        SteamOutcome::NoSteam => vec![ids::STEAM_DONE, ids::STEAM_RETRY],
        SteamOutcome::ShutdownTimedOut => vec![ids::STEAM_DONE, ids::STEAM_RETRY],
        SteamOutcome::FlatpakOnly { .. }
        | SteamOutcome::DesktopOnly
        | SteamOutcome::NeedsRestart => vec![ids::STEAM_DONE],
    }
}

/// What a scenario demo of the Steam flow stands in for: the facts of the real start, kept
/// while the scenario plays a start from the desktop in their place.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RealStart {
    gaming_mode: bool,
    steam_start: SteamStart,
    steam_setup_done: bool,
    steam_added: bool,
}

/// What "try again" on a failure message does.
// One at most, held while a message is open: its size does not matter (`Cmd::SaveInstance` carries the settings).
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq)]
enum Retry {
    /// Nothing can be repeated: the message offers only "Wstecz".
    Nothing,
    /// Send this command again.
    Send(Cmd),
}

/// Why the launcher shows nothing but "close" ([`Screen::Busy`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    /// Another launcher holds the data folder.
    Busy,
    /// The launcher could not start its own work (no backend).
    Broken,
}

/// What the sign-in screen shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginView {
    Idle,
    /// Asked for a code, none yet.
    Starting,
    Code {
        uri: String,
        user_code: String,
        qr: QrMatrix,
        expires_at: Instant,
    },
    /// Mojang has not approved the launcher yet.
    WaitingApproval,
    /// This build has no client id.
    NotConfigured,
    Failed(Failure),
}

/// One file of „Dzienniki i awarie” (`pgl_core::runlogs::LogFile` with its cause line read).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub kind: pgl_core::runlogs::LogKind,
    pub name: String,
    pub path: std::path::PathBuf,
    /// The line that says why (a crash file's), redacted.
    pub cause: Option<String>,
}

/// How many rows Page Up and Page Down move the focus on a screen without tabs (audit item 9).
pub const PAGE_ROWS: usize = 10;

/// Everything that changes the state.
// The settings by value (about 370 bytes since a game's own variables and wrapper): a few a minute, so boxing them
// would only cost every place that matches on it.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Msg {
    /// The keyboard (and a pad, through [`Msg::Pad`]).
    Nav(NavInput),
    /// A click or a tap on a hint of the bar (or on a control that stands for an input: a message's Anuluj, the
    /// version list's outside): what that input does, as the mouse (audit items 3, 22).
    Hint(NavInput),
    /// Tab (`forward`) or Shift+Tab on the keyboard: the focus to the next item in reading order (audit item 1).
    TabStep {
        forward: bool,
    },
    /// The wheel brought a search list (Mody's Przeglądaj, Paczki z Modrinth) to its end: its next page is asked for,
    /// as when the focus reaches its last hit (audit item 19).
    ListEnd,
    /// Home (`end` false) or End on the keyboard outside a text field: the first or the last row, the log's top or
    /// bottom (audit items 9, 31).
    Jump {
        end: bool,
    },
    /// The mouse: hovering focuses, a click also activates.
    Pointer {
        id: FocusId,
        click: bool,
    },
    /// A right click on item `id`: its menu where it has one (a slider card).
    PointerMenu {
        id: FocusId,
    },
    /// The pointer left the item `id` (the shell's hover handler going false).
    PointerLeft {
        id: FocusId,
    },
    /// The pointer really moved over the window (the shell sends it only for a new position, and
    /// only while the hints are not drawn for the mouse already): the hints follow the mouse.
    PointerMoved,
    /// A frame of the skin preview's turn (the shell's frame clock, only while Skórka is open).
    SkinFrame(Instant),
    /// The mouse dragging the skin preview by `dx`, `dy` logical pixels; `dragging` false when
    /// the button is let go.
    SkinDrag {
        dx: f32,
        dy: f32,
        dragging: bool,
    },
    /// The mouse on an arrow of a setting row: one step, as Left or Right on that row.
    Adjust {
        id: FocusId,
        more: bool,
    },
    Backend(BackendEvent),
    Pad(PadEvent),
    /// Zaawansowane's „Dzienniki i awarie”: the game's files as the shell listed them (`pgl_core::runlogs`).
    LogsListed(Vec<LogEntry>),
    /// The shown file's last lines as the shell read them (made fit to share and redacted; `None`: unreadable),
    /// and how many fit the view.
    LogLines {
        lines: Option<Vec<String>>,
        shown: usize,
    },
    /// The mouse wheel over a log's lines: this many lines down (up when negative).
    LogScroll(i32),
    /// Whether the launcher's window is the active one, told by the shell on every change: the question to end the
    /// game closes when it goes (`stop_guard`).
    WindowActive {
        active: bool,
    },
    /// The clock, about once a second while something on screen depends on it.
    Tick(Instant),
    /// The window was asked to close; `game_running` is the backend's own answer.
    CloseRequested {
        game_running: bool,
    },
    /// The launcher is about to end from outside (SIGTERM: Steam's "Exit game", a session
    /// ending): what Zaawansowane holds is saved, nothing else changes.
    Terminating,
    /// The updates worker's word (`crate::update`).
    Update(crate::update::Event),
    /// An answer for the shell screens (`library::Services::serve`).
    Library(library::Event),
    /// A physical keyboard typed into the focused text field (GPUI's key events, while a field
    /// has the focus; the keys bound to navigation there are only the arrows up and down,
    /// Enter, Esc and Page Up/Down).
    Field(FieldInput),
    /// The mouse (or a tap) on the on-screen keyboard's key covering cell `row`, `col`.
    OskKey {
        row: usize,
        col: usize,
    },
}

/// What a physical keyboard does in a text field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldInput {
    /// Typed characters (as the platform composed them: AltGr's Polish letters, shifted ones).
    Text(String),
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
    /// Shift with Left, Right, Home or End: the selection grows or shrinks (audit item 5).
    Extend(crate::osk::edit::Extend),
    /// Ctrl+A.
    SelectAll,
    /// Ctrl+X, once the shell put the selection on the clipboard.
    Cut,
    /// Ctrl+V or Shift+Insert: the clipboard's text, as the shell read it.
    Paste(String),
}

/// A line a binary that embeds the shell shows on every screen, in its own words in both languages (the dev
/// build's "Test build – offline play", `crates/pgl-dev`), so the shipped launcher carries none of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Banner {
    pub pl: &'static str,
    pub en: &'static str,
}

impl Banner {
    pub fn text(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::Pl => self.pl,
            Lang::En => self.en,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AppState {
    pub lang: Lang,
    /// `--demo`: canned answers; the frame says so.
    pub demo: bool,
    /// Shown at the header's right on every screen, in place of the demo mark (`crate::app::Variant`).
    pub banner: Option<Banner>,
    /// The player is fixed by the backend (the dev build's offline player): no sign-in, no sign-out (Konto shows
    /// the player and „Skórka”, no account button), and the sign-in screen is never opened.
    pub fixed_player: bool,
    /// VR can run here: an OpenVR runtime (SteamVR, also the Steam Frame's) with its client library was found
    /// (`pgl_core::vr::detect`, the same check the Library's VR pack waits for). Set by the app before the first start
    /// is settled, read only for a first start; the setup's VR step shows only with it.
    pub vr_possible: bool,
    /// Profil is drawn in two columns (the shell says so from the window's width): Left and Right step between
    /// them ([`drawn_column`]).
    pub profile_wide: bool,
    /// The open dialog's text (the update's notes, any other dialog's lines), for the shell to scroll (it owns the
    /// scrolled part): Up and Down pressed there with no answer row that way since it last looked (down counts up),
    /// and whether a dialog was opened anew (the text starts at its top).
    pub notes_step: i32,
    pub notes_top: bool,
    /// What each stored account is positively known to own (uuid, Java, Bedrock for PC), from its sign-in.
    pub editions: std::collections::BTreeMap<String, (bool, bool)>,
    /// What the backend does not serve: those controls are not shown.
    pub lacks: Lacks,
    /// Started by Steam's gaming mode (from `HostInfo`).
    pub gaming_mode: bool,
    /// The machine (`HostInfo::detect` at the start; unknown in tests): the split setup's heaps and memory line.
    pub machine: HostInfo,
    screens: Vec<Screen>,
    /// The focused item of each screen below the top one, to come back to.
    came_from: Vec<FocusId>,
    modal: Option<Modal>,
    pub focus: FocusStack,
    /// The Java tile as shown; `None` until the backend's first answer.
    pub java: Option<JavaTile>,
    /// The tile's resting state as the backend last reported it.
    resting: Option<JavaTile>,
    /// A Java runtime update before the install proper: shown without a step number.
    pub java_progress: Option<Progress>,
    /// Play was sent from the tile and nothing has come back yet.
    starting: bool,
    /// Writes to the game's files the shell screens have out (a backup, a mod install): Play
    /// waits for them.
    library_writes: usize,
    /// A Play pressed while a pack's move by itself ran (the only write out): it goes on once the move answers
    /// (`library::Effect::PackMoved`), instead of being refused. With the server a „Dołącz” joins.
    play_after_move: Option<(String, Option<String>)>,
    /// The server a Play that waits for its ready pack's sync joins once that answers (`library::Effect::PackSynced`):
    /// „Dołącz” on a server of a ready pack's game.
    join_after_sync: Option<String>,
    pub login: LoginView,
    /// The stored accounts, the primary first ([`BackendEvent::Accounts`]).
    pub accounts: Vec<PlayerSummary>,
    /// The cached skin faces of stored accounts, by uuid ([`BackendEvent::AccountFaces`]).
    pub faces: std::collections::BTreeMap<String, Vec<u32>>,
    /// The Xbox gamertags of stored accounts, by uuid ([`BackendEvent::AccountGamertags`]).
    pub gamertags: std::collections::BTreeMap<String, String>,
    pub instance: Option<(InstanceConfig, HostInfo, Option<JavaReq>)>,
    /// Why there is no `instance`, once the backend has said so; `None` before its first
    /// answer about it (and while there is one).
    pub no_settings: Option<NoSettings>,
    /// The tuning as edited under Zaawansowane, kept while that screen is open and saved when
    /// it is left, if it differs from the instance's. `None` everywhere else, and while the
    /// instance's settings are not known.
    pub tuning: Option<Tuning>,
    /// The game's versions cannot be played (or its settings cannot be read): Zaawansowane
    /// offers to put the default versions back.
    reset_offered: bool,
    /// "Sprawdź aktualizację Javy" was chosen and has not been answered.
    pub java_check: bool,
    /// "Napraw instalację" was confirmed and has not ended.
    pub repairing: bool,
    /// The versions' reset was confirmed and has not ended.
    resetting: bool,
    /// What a row of Zaawansowane says in place of its explanation: how what was last done
    /// there ended. Kept until something new is started there or the screen is left. (Away
    /// from that screen the same is told as a toast.)
    pub note: Option<(FocusId, Str)>,
    pub game_running: bool,
    /// The Play that runs went on offline (narrow offline play, `BackendEvent::Offline`): Home's tile says
    /// „Gra offline – serwery logowania są niedostępne” until the game ends.
    pub offline_play: bool,
    /// The device's „MangoHud” (`AppSettings::mangohud`), changed in Zaawansowane.
    pub mangohud: bool,
    /// „Status na Discordzie” (`AppSettings::discord`): off, the shell's presence never connects.
    pub discord: bool,
    /// The system's Javas, as the backend found them (`BackendEvent::SystemJavas`): „Java gry”'s choices.
    pub system_javas: Vec<pgl_core::java::SystemJava>,
    /// [`Cmd::FindJavas`] was sent (once per run, when Zaawansowane first opens).
    javas_asked: bool,
    /// Serwery was shown on Home: [`Cmd::LanWatch`] goes with the update's commands.
    lan_watch_due: bool,
    /// The running game's window is up (false from `GameStarted` until `GameWindowUp`).
    pub game_window: bool,
    /// The exit code of the last game, when it ended with an error and nothing was started
    /// since: Home's tile shows it ([`Hero::Crashed`]).
    crashed: Option<i32>,
    /// Why the crashed game failed, when its log said (Fabric's refusal of the mods): Home shows it.
    pub crash_why: Option<String>,
    /// The game whose Mods message was offered after an install on Mody (`Effect::LoaderNeeded`): its fix does not
    /// start the game, as the pre-flight's does.
    pub fix_without_play: Option<String>,
    /// The redacted JVM crash report of the crashed game (`BackendEvent::GameCrashReport`): Home names it.
    pub crash_report: Option<std::path::PathBuf>,
    /// The last split session's end, one plain-Polish line per player (or why it never started); S6.6's screen
    /// shows it, until then a toast does.
    pub split_summary: Vec<String>,
    /// Pre-1.3 games opened to the LAN by other launchers (`BackendEvent::LanGames`; alpha7): player 1's world list
    /// offers those of his game's version as servers.
    pub lan_games: Vec<pgl_core::lan::Game>,
    /// The Play command last sent (alpha8: a LAN Play carries its world or address): what „Spróbuj ponownie” repeats.
    last_play: Option<Cmd>,
    /// A split start waiting for ready packs to be installed, and the pack installing now.
    pub split_installing: Option<crate::backend::SplitRequest>,
    pub split_installing_pack: Option<String>,
    /// The game that ended last was a split session's (its summary came after its exit): a crash report that
    /// follows goes into that summary too, which is what the split tab shows.
    split_ended: bool,
    /// The split setup after „Dalej” (`split_setup`): its cards, each driven only by its own pad. `None` on the
    /// tab's first step.
    pub split_setup: Option<crate::split_setup::Setup>,
    /// A split session runs (asked for, until its summary or failure): in gaming mode the launcher draws nothing.
    pub split_running: bool,
    /// The accounts index's pad hints (port → uuid, `BackendEvent::PadHints`).
    pub pad_hints: std::collections::BTreeMap<String, String>,
    /// The window's size in device pixels (the shell sets it): a split session's sway fills it.
    pub outer_px: (u32, u32),
    /// Where pads and keyboards are listed (`/sys/class/input`; a test's folder).
    pub sys_input: std::path::PathBuf,
    /// The file name of the report written while the tile said so: Home's offer then says
    /// where it went, and its button writes nothing more.
    pub saved_report: Option<String>,
    pub toast: Option<String>,
    /// The launcher's own updates (Ustawienia → Aktualizacje, the offer).
    pub update: crate::update::UpdateView,
    /// What the toast on screen is about.
    pub toast_kind: ToastKind,
    toast_since: Option<Instant>,
    /// How many whole days ago the game last ran; `None` when it never did (or not known).
    pub last_played: Option<u32>,
    /// The instance Home's Play starts (`BackendEvent::Target`; the backend works it out: the
    /// favourite, else the last played, else the default).
    pub home_target: String,
    /// The last tick's time; `None` before the first. The sign-in countdown is computed from
    /// it, and from nothing else: a clock that is held still holds the countdown still. The
    /// shell ticks once whenever it starts its clock and right before a sign-in code is taken
    /// in, so a code is never counted from an older moment.
    pub now: Option<Instant>,
    /// A scenario demo's frozen time: every tick reads as this moment, so no countdown moves
    /// and no toast goes away (see [`AppState::begin_scenario`]).
    pub frozen_now: Option<Instant>,
    /// What keeps a pad from ending a running game by accident (`crate::stop_guard`).
    pub stop_guard: crate::stop_guard::StopGuard,
    /// The scenario a scenario demo plays (its name), for the test rig's state probe.
    pub scenario: Option<String>,
    /// How many times a scenario demo has started: 1 at the start, one more per switch; 0
    /// outside a scenario demo. The state probe writes a line whenever it changes.
    pub epoch: u32,
    /// Every pad gilrs sees, and whether its input is used.
    pub pads: Vec<(PadInfo, bool)>,
    /// A Steam of this user ran when the launcher started from the desktop: Steam Input may hold
    /// the pads, so a start through Steam is suggested until a pad is heard.
    pub steam_desktop_running: bool,
    /// A pad has driven the launcher in this run.
    pub pad_heard: bool,
    /// The Steam hint was put away for good (`AppSettings::steam_pad_hint_hidden`).
    pub steam_pad_hint_hidden: bool,
    /// What the player touched last (`None` until the first input): the hints' glyphs follow it
    /// ([`AppState::glyph_style`]).
    pub last_input: Option<Device>,
    /// The last input that was not the pointer (a key or the pad; `None` before any): a click on a text field on a
    /// desktop opens the on-screen keyboard unless this was the keyboard (audit item 26).
    pub last_key_or_pad: Option<Device>,
    /// Whether the pointer has really moved (or clicked) since the last key or pad input: only then does a hover move
    /// the focus (audit item 4: a resting pointer under a list the keys scroll took the focus back). On at the start.
    pub pointer_live: bool,
    /// The item the last click landed on, until a key or the pad: a click on it again is a second tap (audit item 26).
    clicked: Option<FocusId>,
    /// The click being applied is such a second tap.
    tap_again: bool,
    /// Where the message being applied came from (`update` sets it first): a field opens the
    /// on-screen keyboard for the pad and a tap in gaming mode, the physical Enter submits it.
    source: Option<Device>,
    /// The on-screen keyboard, open over the text field it types into.
    osk: Option<(FocusId, crate::osk::Keyboard)>,
    pub pad_error: Option<String>,
    /// Raw pad events for the diagnostics screen, newest first.
    pub raw_events: VecDeque<String>,
    /// The diagnostics screen shows its 200-tile grid.
    pub grid: bool,
    /// The log of the last game this launcher ran (not the hand-over test's): Diagnostics
    /// offers it, and the report carries its end.
    pub game_log: Option<std::path::PathBuf>,
    /// The diagnostics screen shows the game log's last lines ([`AppState::game_log_lines`]).
    pub log_open: bool,
    /// The game log's last lines as the shell read them (made fit to share); `None` while
    /// not read, or when the file could not be read.
    pub game_log_lines: Option<Vec<String>>,
    /// The first of [`AppState::game_log_lines`] on screen.
    pub log_top: usize,
    /// The shell is to read the game log's last lines.
    read_log: bool,
    /// Zaawansowane's „Dzienniki i awarie”: the game's files (crashes first, then logs) and the one shown.
    pub log_files: Vec<LogEntry>,
    pub log_at: usize,
    /// The shell is to list the game's files for the view (`Msg::LogsListed` answers).
    list_logs: bool,
    /// The shell is to open the shown file's folder (the desktop only).
    open_log_folder: bool,
    /// The hand-over probe was started from the diagnostics screen and has not ended.
    pub handover: bool,
    /// The line under the diagnostics items.
    pub diag_status: Option<String>,
    /// The folder of the report that line names, while it names one (its „Otwórz folder”).
    pub report_dir: Option<std::path::PathBuf>,
    /// The shell is to open [`AppState::report_dir`].
    open_report_folder: bool,
    steam_setup_done: bool,
    steam_added: bool,
    /// How the launcher was started (set by the app before the first event).
    pub steam_start: SteamStart,
    /// The first `Home` was seen: what a start does about Steam by itself was done.
    steam_greeted: bool,
    /// The first start's setup while it is unfinished (`AppSettings::first_start`); `None` once finished and for
    /// every install that never needed it.
    setup: Option<Setup>,
    /// A first start's setup was shown in this run: Steam's offer was its step (or could not be made), so the
    /// offer's message never follows it.
    setup_ran: bool,
    /// The Steam screen's state.
    pub steam: SteamView,
    /// The real start, while a Steam scenario demo plays another ([`AppState::stage`]).
    real_start: Option<RealStart>,
    /// What the open failure message's "try again" repeats: decided by what failed, as the
    /// backend names it, never by what happened to be sent last.
    retry: Retry,
    /// What the open failure message is about: its heading (`i18n::failure_title`).
    pub failed: Origin,
    /// The instance settings last sent to be saved (to send again if that save fails).
    instance_save: Option<InstanceConfig>,
    /// Which text [`Screen::Busy`] shows.
    pub stopped: Stopped,
    /// The shell screens' data and choices.
    pub library: LibraryState,
    /// The tab Home shows.
    pub home_tab: HomeTab,
    quit: bool,
    report: bool,
    /// The report asked for is also to be copied (where a clipboard can be trusted) and its answer is a message.
    copy_report: bool,
    /// Text a button asked to put on the clipboard (the sign-in's link or code); the shell writes it.
    copy_text: Option<String>,
    /// An address to open in the system's browser now, once (`take_open_url`).
    open_url: Option<String>,
    /// The copy button whose text is on the clipboard: it says „Skopiowano” until a new code comes.
    pub copied: Option<FocusId>,
    /// What the last Play was missing (empty once a Play starts): the report lists it.
    pub missing: Vec<Component>,
    /// The item the pointer last focused by hovering, and whether it has left that item since.
    pointer_focus: Option<FocusId>,
    pointer_left: bool,
    /// The player asked the running game to end ("Zakończ grę"): its exit is not a crash.
    pub stopping: bool,
}

/// The first start's setup („Pierwsze uruchomienie”) while it runs: the step shown, the furthest reached (saved, a
/// quit resumes there), which of the steps this start shows (the language always), and the account signed in on its
/// account step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    pub at: SetupStep,
    reached: SetupStep,
    steam: bool,
    vr: bool,
    account: bool,
    /// The name of the account signed in on the account step: the step says so and offers „Gotowe – Graj”.
    pub signed_in: Option<String>,
    /// The set game (the favourite) before the VR step switched „Wsparcie VR” on, put back when it goes off there
    /// again; `None` while the step has not switched it on (also after a quit: then a VR game set is only dropped).
    vr_before: Option<Option<String>>,
}

impl Setup {
    /// The steps this start shows, in order.
    pub fn steps(&self) -> Vec<SetupStep> {
        (SetupStep::ALL.into_iter())
            .filter(|s| match s {
                SetupStep::Language => true,
                SetupStep::Steam => self.steam,
                SetupStep::Vr => self.vr,
                SetupStep::Account => self.account,
            })
            .collect()
    }

    /// The step shown as „Krok n z m”: its number from 1 and the count.
    pub fn position(&self) -> (usize, usize) {
        let steps = self.steps();
        let n = steps.iter().position(|s| *s == self.at).unwrap_or(0);
        (n + 1, steps.len())
    }
}

impl AppState {
    /// The app on Home, before the backend has said anything; a fresh install's first start's setup over it first
    /// ([`AppSettings::first_start`]), at the step it had reached. The app settles which steps it shows once it knows
    /// how it was started ([`AppState::settle_first_start`]).
    pub fn new(settings: &AppSettings) -> AppState {
        let mut state = Self::on(settings, Screen::Home);
        if let Some(at) = settings.first_start {
            state.begin_first_start(at);
        }
        state
    }

    /// Another launcher holds the data folder: one screen that says so; A or B quits.
    pub fn busy(settings: &AppSettings) -> AppState {
        Self::on(settings, Screen::Busy)
    }

    /// The launcher could not start its backend: one screen that says so; A or B quits.
    pub fn broken(settings: &AppSettings) -> AppState {
        AppState {
            stopped: Stopped::Broken,
            ..Self::on(settings, Screen::Busy)
        }
    }

    fn on(settings: &AppSettings, screen: Screen) -> AppState {
        let mut state = AppState {
            lang: settings.lang,
            setup: None,
            setup_ran: false,
            mangohud: settings.mangohud,
            discord: settings.discord,
            system_javas: Vec::new(),
            javas_asked: false,
            lan_watch_due: false,
            demo: false,
            banner: None,
            fixed_player: false,
            vr_possible: false,
            profile_wide: true,
            notes_step: 0,
            notes_top: false,
            editions: Default::default(),
            lacks: Lacks::NOTHING,
            gaming_mode: false,
            machine: HostInfo::from_sources(|_| None, |_| None, |_| None),
            screens: vec![screen],
            came_from: Vec::new(),
            modal: None,
            focus: FocusStack::new(Layer::single(ids::BACK, vec![])),
            java: None,
            resting: None,
            java_progress: None,
            starting: false,
            library_writes: 0,
            play_after_move: None,
            join_after_sync: None,
            login: LoginView::Idle,
            accounts: Vec::new(),
            faces: Default::default(),
            gamertags: Default::default(),
            instance: None,
            no_settings: None,
            tuning: None,
            reset_offered: false,
            java_check: false,
            repairing: false,
            resetting: false,
            note: None,
            game_running: false,
            offline_play: false,
            game_window: false,
            crashed: None,
            crash_why: None,
            fix_without_play: None,
            crash_report: None,
            split_summary: Vec::new(),
            lan_games: Vec::new(),
            last_play: None,
            split_installing: None,
            split_installing_pack: None,
            split_ended: false,
            split_setup: None,
            split_running: false,
            pad_hints: std::collections::BTreeMap::new(),
            outer_px: (1280, 800),
            sys_input: std::path::PathBuf::from("/sys/class/input"),
            saved_report: None,
            toast: None,
            toast_kind: ToastKind::Info,
            toast_since: None,
            update: crate::update::UpdateView::new(settings),
            last_played: None,
            home_target: pgl_core::instance::DEFAULT_INSTANCE.to_string(),
            frozen_now: None,
            stop_guard: Default::default(),
            scenario: None,
            epoch: 0,
            now: None,
            pads: Vec::new(),
            steam_desktop_running: false,
            pad_heard: false,
            steam_pad_hint_hidden: settings.steam_pad_hint_hidden,
            last_input: None,
            source: None,
            osk: None,
            pad_error: None,
            raw_events: VecDeque::new(),
            grid: false,
            game_log: None,
            log_open: false,
            game_log_lines: None,
            log_files: Vec::new(),
            log_at: 0,
            list_logs: false,
            open_log_folder: false,
            log_top: 0,
            read_log: false,
            handover: false,
            diag_status: None,
            report_dir: None,
            open_report_folder: false,
            steam_setup_done: settings.steam_setup_done,
            steam_added: settings.steam_added,
            steam_start: SteamStart::Unknown,
            steam_greeted: false,
            steam: SteamView::Idle,
            real_start: None,
            retry: Retry::Nothing,
            failed: Origin::Backend,
            instance_save: None,
            stopped: Stopped::Busy,
            library: LibraryState::new("main"),
            home_tab: HomeTab::Play,
            quit: false,
            report: false,
            copy_report: false,
            copy_text: None,
            open_url: None,
            copied: None,
            missing: Vec::new(),
            pointer_focus: None,
            pointer_left: false,
            last_key_or_pad: None,
            // At rest until it really moves (review item 16): a pointer that happens to rest over the window when
            // it opens must not take Home's focus off the tile.
            pointer_live: false,
            clicked: None,
            tap_again: false,
            stopping: false,
        };
        state.library.favourite = settings.favourite.clone();
        state.library.pad_support = settings.pad;
        state.library.split_support = settings.split;
        state.library.lan_support = settings.lan;
        // „Wsparcie VR”: the runtime is looked for only with the switch on (never a file read for a player without VR).
        state.library.set_vr_support(settings.vr);
        state.library.vr_pack_waits = settings.vr && settings.vr_pack_waits;
        state.library.split_side_by_side = settings.split_side_by_side;
        state.library.game_height = settings.game_height.clone();
        state.focus = FocusStack::new(state.layer_for(screen));
        state
    }

    /// The screen on top.
    pub fn screen(&self) -> Screen {
        self.screens.last().copied().unwrap_or(Screen::Home)
    }

    pub fn modal(&self) -> Option<&Modal> {
        self.modal.as_ref()
    }

    /// The launcher's own settings as they stand.
    pub fn settings(&self) -> AppSettings {
        AppSettings {
            lang: self.lang,
            first_start: self.setup.as_ref().map(|s| s.reached),
            steam_setup_done: self.steam_setup_done,
            steam_added: self.steam_added,
            favourite: self.library.favourite.clone(),
            pad: self.library.pad_support,
            lan: self.library.lan_support,
            split: self.library.split_support,
            split_side_by_side: self.library.split_side_by_side,
            update_mode: self.update.mode,
            update_channel: self.update.channel_choice,
            mangohud: self.mangohud,
            steam_pad_hint_hidden: self.steam_pad_hint_hidden,
            vr: self.library.vr_support,
            vr_pack_waits: self.library.vr_pack_waits,
            discord: self.discord,
            game_height: self.library.game_height.clone(),
        }
    }

    /// The screen's size in device pixels ([`AppState::outer_px`], told by the shell at every frame); in Steam's gaming
    /// mode „Rozdzielczość gry” offers its sizes for it.
    pub fn set_screen_px(&mut self, px: (u32, u32)) {
        self.outer_px = px;
        self.library.game_screen = self.gaming_mode.then_some(px);
        if let Some(tuning) = &mut self.tuning {
            tuning.game_screen = self.library.game_screen;
        }
    }

    /// The size of a split session's output: the screen's, in Steam's gaming mode player 1's game's own size
    /// („Rozdzielczość gry”). A ready pack still to install goes by the game it becomes.
    pub fn split_outer(&self, setup: &crate::split_setup::Setup) -> (u32, u32) {
        let host = setup.pack_of(0);
        let host = (host.strip_prefix(crate::split_setup::INSTALL_PREFIX)).unwrap_or(host);
        self.library.game_size(host).unwrap_or(self.outer_px)
    }

    /// The name Home's tile puts in front of the versions: the instance's, when it is not the
    /// default one (the default's tile reads as it always has).
    /// The name of the game Zaawansowane's settings are about (the game Graj starts, the backend's target), once the
    /// Library knows it.
    pub fn advanced_game(&self, lang: Lang) -> Option<String> {
        self.instance.as_ref()?;
        (self.library.instance_of(&self.home_target)).map(|i| i.name.get(lang).to_string())
    }

    pub fn target_title(&self) -> Option<String> {
        if self.home_target == pgl_core::instance::DEFAULT_INSTANCE {
            return None;
        }
        Some(match self.library.instance_of(&self.home_target) {
            Some(inst) => inst.name.get(self.lang).to_string(),
            None => self.home_target.clone(),
        })
    }

    /// True once: the user asked to close the launcher and nothing stands in the way.
    pub fn take_quit(&mut self) -> bool {
        std::mem::take(&mut self.quit)
    }

    /// True once: the diagnostics report is to be written (the shell holds what goes in it).
    /// Whether `id` is drawn focused: it has the focus, unless the pointer made that focus and has left it since
    /// . A focus that moved on by any other way is shown.
    pub fn shows_focus(&self, id: FocusId) -> bool {
        self.focus.current() == id && !(self.pointer_left && self.pointer_focus == Some(id))
    }

    pub fn take_report(&mut self) -> bool {
        std::mem::take(&mut self.report)
    }

    /// Whether the report being written was asked for by "Kopiuj diagnostykę" (copy it, answer with a message).
    pub fn take_copy_report(&mut self) -> bool {
        std::mem::take(&mut self.copy_report)
    }

    /// The text to put on the clipboard now, once.
    pub fn take_copy_text(&mut self) -> Option<String> {
        self.copy_text.take()
    }

    /// The address to open in the system's browser now, once.
    pub fn take_open_url(&mut self) -> Option<String> {
        self.open_url.take()
    }

    /// Whether the sign-in code has its copy buttons: on a desktop (Steam's gaming mode has no clipboard anything can
    /// paste from; the QR code is the way there).
    pub fn login_copies(&self) -> bool {
        matches!(self.login, LoginView::Code { .. }) && !self.gaming_mode
    }

    /// Whether a sign-in is under way with nothing to press for it: the wait for a code, and a code without its
    /// copy buttons (gaming mode). The focus then rests on what is shown ([`ids::LOGIN_REST`]), not on „Wstecz”.
    pub fn login_rests(&self) -> bool {
        match self.login {
            LoginView::Starting => true,
            LoginView::Code { .. } => !self.login_copies(),
            _ => false,
        }
    }

    /// True once: the game log is to be read for its view ([`AppState::game_log_read`]).
    pub fn take_log_read(&mut self) -> bool {
        std::mem::take(&mut self.read_log)
    }

    /// The game log's last lines (or `None`: it could not be read), for its view. The view
    /// opens on the last lines that fill it: where a crash is told.
    pub fn game_log_read(&mut self, lines: Option<Vec<String>>, shown: usize) {
        self.log_top = lines
            .as_ref()
            .map_or(0, |l| l.len().saturating_sub(shown.max(1)));
        self.game_log_lines = lines;
    }

    /// One line up or down in the game log's view.
    fn scroll_log(&mut self, down: bool) {
        self.scroll_log_by(if down { 1 } else { -1 });
    }

    /// `lines` down (up when negative) in the game log's view, kept inside the log (Page Up/Down a page, Home/End
    /// its ends: audit item 31).
    fn scroll_log_by(&mut self, lines: isize) {
        let last = self
            .game_log_lines
            .as_ref()
            .map_or(0, |l| l.len().saturating_sub(1));
        self.log_top = self.log_top.saturating_add_signed(lines).min(last);
    }

    /// The game log's view is closed (B, a screen left): the focus goes back to its button.
    fn close_log(&mut self) {
        self.log_open = false;
        self.game_log_lines = None;
        self.log_top = 0;
        self.log_files.clear();
        self.log_at = 0;
    }

    /// True once: the shell is to list the game's files for „Dzienniki i awarie”.
    pub fn take_log_list(&mut self) -> bool {
        std::mem::take(&mut self.list_logs)
    }

    /// True once: the shell is to open the shown file's folder.
    pub fn take_open_log_folder(&mut self) -> bool {
        std::mem::take(&mut self.open_log_folder)
    }

    /// Once: the saved report's folder the shell is to open.
    pub fn take_open_report_folder(&mut self) -> Option<std::path::PathBuf> {
        std::mem::take(&mut self.open_report_folder)
            .then(|| self.report_dir.clone())
            .flatten()
    }

    /// The file „Dzienniki i awarie” shows, when it shows one.
    pub fn shown_log(&self) -> Option<&LogEntry> {
        (self.log_open && self.screen() == Screen::Advanced)
            .then(|| self.log_files.get(self.log_at))
            .flatten()
    }

    /// How the report the window was asked for went: the diagnostics screen's line says
    /// where it is (or that it failed), and while Home's tile says the game ended with an
    /// error, Home's offer remembers it.
    pub fn report_written(&mut self, written: Result<&std::path::Path, ()>) {
        self.report_done(written, false, false);
    }

    /// [`AppState::report_written`] with whether the text is on the clipboard too, and whether it was asked for
    /// by "Kopiuj diagnostykę": that one answers with a message (where the file is), not only the screen's line.
    pub fn report_done(
        &mut self,
        written: Result<&std::path::Path, ()>,
        copied: bool,
        message: bool,
    ) {
        self.report_dir = written.ok().and_then(|path| path.parent().map(Into::into));
        let text = match written {
            Ok(path) => {
                if self.crashed.is_some() {
                    self.saved_report = path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned());
                }
                let path = path.display().to_string();
                if copied {
                    i18n::report_copied(self.lang, &path)
                } else {
                    i18n::report_saved(self.lang, &path)
                }
            }
            Err(()) => t(self.lang, Str::DiagReportFailed).to_string(),
        };
        self.diag_status = Some(text.clone());
        // Its „Otwórz folder” comes or goes now, not at the next input (this is no message).
        self.focus.replace_root_rows(self.rows_for(self.screen()));
        if message {
            self.open_modal(Modal::Info(text));
        }
    }

    /// What the last game did is no longer what Home is about: something new was started.
    /// The line under Home's column after a crash, besides the report's offer: the JVM's crash report and where it
    /// is, else what Fabric said.
    pub fn crash_note(&self) -> Option<String> {
        match (&self.crash_report, &self.crash_why) {
            (Some(path), _) => Some(i18n::jvm_crash(self.lang, path)),
            (None, Some(why)) => Some(format!("{} {why}", t(self.lang, Str::FabricRefused))),
            (None, None) => None,
        }
    }

    fn clear_crash(&mut self) {
        self.crashed = None;
        self.crash_why = None;
        self.crash_report = None;
        self.saved_report = None;
    }

    /// Whether something on screen needs [`Msg::Tick`]: a toast to take away, a code counting
    /// down, the diagnostics screen's measurements. Otherwise no timer runs at all.
    pub fn needs_tick(&self) -> bool {
        self.toast.is_some()
            || (self.game_running && matches!(self.modal, Some(Modal::ConfirmStopGame)))
            || matches!(self.login, LoginView::Code { .. })
            || self.screen() == Screen::Diagnostics
    }

    /// A scenario demo starts: its name is kept for the state probe (epoch 1), and the clock
    /// stops at `at`, so every later tick reads as `at`.
    pub fn begin_scenario(&mut self, scenario: &impl std::fmt::Display, at: Instant) {
        self.scenario = Some(scenario.to_string());
        self.epoch = 1;
        self.frozen_now = Some(at);
        self.now = Some(at);
        if let Ok(scenario) = scenario.to_string().parse() {
            self.stage(scenario);
        }
    }

    /// A scenario demo of the Steam flow plays a start from the desktop (the first one, or a
    /// later one), whatever the real start was: the test rig runs the launcher the way
    /// gaming mode does, where the Steam screen cannot be opened. Every other scenario gets
    /// the real start back. Outside a scenario demo this is never called.
    fn stage(&mut self, scenario: Scenario) {
        self.unstage();
        if let Some(first_start) = scenario.desktop_start() {
            self.real_start = Some(RealStart {
                gaming_mode: self.gaming_mode,
                steam_start: self.steam_start,
                steam_setup_done: self.steam_setup_done,
                steam_added: self.steam_added,
            });
            self.gaming_mode = false;
            self.steam_start = SteamStart::Desktop;
            self.steam_setup_done = !first_start;
            self.steam_added = !first_start;
        }
    }

    /// Puts the real start back in place of the one a Steam scenario demo played.
    fn unstage(&mut self) {
        if let Some(real) = self.real_start.take() {
            self.gaming_mode = real.gaming_mode;
            self.steam_start = real.steam_start;
            self.steam_setup_done = real.steam_setup_done;
            self.steam_added = real.steam_added;
        }
    }

    /// Whether the launcher was already added to Steam from here (the Steam screen then
    /// says so first and offers to add it again).
    pub fn steam_added(&self) -> bool {
        self.steam_added
    }

    /// Shows `view` on the Steam screen; its buttons change with it, and the focus goes to the
    /// first, the fitting one (`steam_actions`).
    fn set_steam(&mut self, view: SteamView) {
        self.steam = view;
        if self.screen() == Screen::Steam {
            self.focus.replace_root(self.layer_for(Screen::Steam));
        }
    }

    /// What the first `Home` of a run does about Steam: started by Steam, the library
    /// pictures are refreshed without a word; started from the desktop and the offer not
    /// answered yet (added, or „Nie pytaj ponownie”), the launcher offers to add itself on every
    /// such start (only on Home with nothing open: a start that opens another screen has asked
    /// for that screen).
    fn greet_steam(&mut self) -> Vec<Cmd> {
        match self.steam_start {
            SteamStart::BySteam => vec![Cmd::SteamArtworkOnly],
            SteamStart::Desktop => {
                if self.offers_steam()
                    && !self.setup_ran
                    && self.modal.is_none()
                    && self.screen() == Screen::Home
                {
                    self.open_modal(Modal::OfferSteam);
                }
                Vec::new()
            }
            SteamStart::Unknown => Vec::new(),
        }
    }

    /// Whether a start from here offers to add the launcher to Steam (Steam's offer, or the first start's Steam
    /// step): a desktop start (not Steam's, not its gaming mode) and the offer not answered yet.
    pub fn offers_steam(&self) -> bool {
        self.steam_start == SteamStart::Desktop && !self.gaming_mode && !self.steam_setup_done
    }

    /// A Steam account here already has the launcher's entry (install.sh added it; `backend::steam_entry_exists`,
    /// asked by the app before [`Self::settle_first_start`] while [`Self::offers_steam`]): the offer counts as
    /// answered and added, so the first start has no Steam step and Home never asks. Kept with the next save of the
    /// settings; until then each such start finds the entry again.
    pub fn steam_entry_found(&mut self) {
        self.steam_setup_done = true;
        self.steam_added = true;
    }

    /// "Dodaj do Steam" (also "Spróbuj ponownie"): the Steam screen opens (unless it is open)
    /// and shows how it goes.
    fn add_to_steam(&mut self) -> Vec<Cmd> {
        if matches!(self.steam, SteamView::Working { .. }) {
            return Vec::new();
        }
        if self.screen() != Screen::Steam {
            self.push(Screen::Steam);
        }
        vec![Cmd::SteamApply { restart: false }]
    }

    /// The backend's answer to `SteamApply`.
    fn on_steam(&mut self, outcome: SteamOutcome) -> Vec<Cmd> {
        if outcome == SteamOutcome::NeedsRestart {
            // A question, wherever the user is: closing Steam is theirs to allow.
            self.set_steam(SteamView::Idle);
            self.open_modal(Modal::ConfirmSteamRestart);
            return Vec::new();
        }
        let mut cmds = Vec::new();
        let added = matches!(&outcome, SteamOutcome::Applied { accounts, .. }
            if accounts.iter().any(|a| a.report.problem.is_none()));
        // Only a Flatpak Steam: nothing more can be done from here, so the offer is answered.
        let answered = added || matches!(outcome, SteamOutcome::FlatpakOnly { .. });
        if (answered && !self.steam_setup_done) || (added && !self.steam_added) {
            self.steam_setup_done |= answered;
            self.steam_added |= added;
            cmds.push(Cmd::SaveSettings(self.settings()));
        }
        if self.screen() == Screen::Steam {
            self.set_steam(SteamView::Done(outcome));
        } else {
            // The screen was left while it worked: one line says how it ended.
            let headline = i18n::steam_headline(self.lang, &outcome);
            self.show_toast_as(steam_tone(&outcome), headline);
            self.steam = SteamView::Idle;
        }
        cmds
    }

    /// Shows a short message for [`TOAST_TIME`].
    pub fn show_toast(&mut self, text: impl Into<String>) {
        self.show_toast_as(ToastKind::Info, text);
    }

    /// Whether Home offers "Zapisz raport" under its column: for as long as the tile says
    /// that the last game ended with an error ([`Hero::Crashed`]). It stands where a toast
    /// does, so a toast covers it for its six seconds. Once the report is written the offer
    /// says where ([`AppState::saved_report`]).
    pub fn offers_report(&self) -> bool {
        self.toast.is_none() && matches!(self.hero(), Hero::Crashed(_))
    }

    /// [`AppState::show_toast`] for something that went wrong or was left out.
    pub fn show_toast_as(&mut self, kind: ToastKind, text: impl Into<String>) {
        self.toast = Some(text.into());
        self.toast_kind = kind;
        self.toast_since = None;
    }

    /// False for an item that is shown but cannot be used here; its activation is ignored and
    /// the shell draws it as unavailable. The one rule both sides read.
    pub fn is_available(&self, id: FocusId) -> bool {
        self.why_unavailable(id).is_none()
    }

    /// Whether Zaawansowane offers to put the default game versions back.
    pub fn version_reset_offered(&self) -> bool {
        self.reset_offered
    }

    /// Why an item cannot be used here, for its row; `None` while it can.
    pub fn why_unavailable(&self, id: FocusId) -> Option<Str> {
        if id == ids::OPEN_STEAM {
            // Steam's files can only be changed from the desktop, while Steam can be closed.
            return self.gaming_mode.then_some(Str::SteamDesktopOnly);
        }
        if id == ids::ADV_JAVA {
            return match &self.instance {
                Some((_, _, Some(_))) => None,
                // Nothing is installed yet: no Java to check.
                Some(_) => Some(Str::AdvJavaNone),
                None => Some(self.why_no_settings()),
            };
        }
        if id == ids::ADV_REPAIR {
            // A repair installs what the settings name: without them it can only fail.
            return match &self.instance {
                Some(_) => None,
                None => Some(self.why_no_settings()),
            };
        }
        let opt = ids::option(id)?;
        let (Some((_, host, _)), Some(_)) = (&self.instance, &self.tuning) else {
            // The instance's settings are not known: nothing to edit.
            return Some(self.why_no_settings());
        };
        // The oldest games open a fixed window whatever they are told; the row says where the size still counts.
        if opt == crate::tuning::Opt::GameRes
            && let Some((config, _, _)) = &self.instance
            && !pgl_core::gameres::takes_size(&config.minecraft)
        {
            return Some(Str::AdvGameResOld);
        }
        // Steam's gaming mode has its own performance overlay (MangoHud itself): the row says where it is.
        if opt == crate::tuning::Opt::MangoHud && (self.gaming_mode || host.gaming_mode) {
            return Some(Str::MangoHudInGamingMode);
        }
        None
    }

    /// Why the start's own rows are not on the screen, when they are not: a platform that starts the game its own
    /// way. One section in their place says so ([`AppState::advanced_rows`]). `None` otherwise, and while there
    /// are no settings at all.
    pub fn screen_rows_folded(&self) -> Option<Str> {
        self.instance.as_ref()?;
        self.tuning.as_ref()?;
        self.lacks.launch_tuning.then_some(Str::OwnStartTitle)
    }

    /// The rows Zaawansowane shows, in order: the tuning rows, without the start's own where the platform starts
    /// the game its own way ([`AppState::screen_rows_folded`]). While there
    /// are no settings to show, none of the tuning rows can do anything: the screen says why
    /// in one message ([`AppState::advanced_message`]) and keeps only what works: the way
    /// back, and, for a file that cannot be read or a version that cannot be started, the
    /// game version's row, which puts the defaults back.
    pub fn advanced_rows(&self) -> Vec<FocusId> {
        let lacks = self.lacks;
        let shown = |id: &FocusId| {
            !(lacks.launch_tuning
                && matches!(
                    *id,
                    ids::ADV_GAMEMODE
                        | ids::ADV_GAME_RES
                        | ids::ADV_MANGOHUD
                        | ids::ADV_JAVA_PATH
                        | ids::ADV_JVM_ARGS
                        | ids::ADV_ENV
                        | ids::ADV_WRAPPER
                        | ids::ADV_GAME_LANG
                ))
                && !(lacks.java_update && *id == ids::ADV_JAVA)
                && !(lacks.version_reset && *id == ids::ADV_VERSION)
                // Only where it works: Steam's gaming mode, on a screen with something smaller to offer.
                && (*id != ids::ADV_GAME_RES || self.library.offers_game_size())
        };
        match (&self.instance, self.no_settings) {
            (Some(_), _) => ids::TUNING.into_iter().filter(shown).collect(),
            // The versions can be put back: the way out of a file nobody can read, or of a
            // version the launcher cannot start.
            (None, Some(NoSettings::Unreadable)) if !lacks.version_reset => vec![ids::ADV_VERSION],
            (None, _) if self.version_reset_offered() && !lacks.version_reset => {
                vec![ids::ADV_VERSION]
            }
            (None, _) => Vec::new(),
        }
    }

    /// Whether a row of Zaawansowane only shows a value right now: the game's versions until
    /// they can be put back. Such a row is drawn quietly and the focus passes it by: A and the
    /// arrows would do nothing there. (The JVM arguments, the variables and the launch command
    /// are typed on „Opcje uruchamiania”: A opens it.)
    pub fn read_only(&self, id: FocusId) -> bool {
        match id {
            ids::ADV_VERSION => !self.reset_offered,
            _ => false,
        }
    }

    /// The one message Zaawansowane shows in place of its rows while there are no settings.
    pub fn advanced_message(&self) -> Option<Str> {
        self.instance.is_none().then(|| self.why_no_settings())
    }

    /// What a row of Zaawansowane says while there are no settings to show: that the
    /// launcher is still finding out, that there are none yet, or that they cannot be read.
    fn why_no_settings(&self) -> Str {
        match self.no_settings {
            None => Str::TileChecking,
            Some(NoSettings::NotMade) => Str::AdvNoSettings,
            // Without a reset to point at (the dev build): the file to fix.
            Some(NoSettings::Unreadable) if self.lacks.version_reset => {
                Str::AdvSettingsUnreadableFile
            }
            Some(NoSettings::Unreadable) => Str::AdvSettingsUnreadable,
        }
    }

    /// Whether Left and Right change the value of `id` where it stands (the language, a
    /// tuning row with a step to take): the hint bar says so, and only then.
    pub fn steps(&self, id: FocusId) -> bool {
        if self.modal.is_some() {
            return false;
        }
        if id == ids::LANGUAGE {
            return self.screen() == Screen::Settings;
        }
        if id == ids::UPDATE_MODE {
            return self.screen() == Screen::Updates;
        }
        if let Some(page) = self.chooser_page()
            && id.name != ids::home_tab(0).name
        {
            return self.library.steps(page, id);
        }
        match (ids::option(id), &self.instance, &self.tuning) {
            (Some(opt), Some((_, host, _)), Some(tuning)) => {
                self.screen() == Screen::Advanced
                    && self.is_available(id)
                    && (tuning.can_step(opt, host, false) || tuning.can_step(opt, host, true))
            }
            _ => false,
        }
    }

    /// What the hint bar says A does on `id`. One rule: an item whose own label is what A
    /// does (a button, a row that opens a screen) gets „Wybierz”; where the label does not
    /// say it, the bar names the action: Home's tile by its verb (Graj, Zainstaluj, …), a row
    /// of Zaawansowane by „Przywróć domyślne”.
    pub fn accept_label(&self, id: FocusId) -> Str {
        if self.locked(id) {
            return Str::SignIn;
        }
        if ids::option(id).is_some_and(|o| o.is_typed()) {
            return Str::Change;
        }
        if ids::option(id).is_some() || id == ids::ADV_VERSION {
            return Str::RestoreDefault;
        }
        if let Some(page) = self.library_page()
            && self.modal.is_none()
            && let Some(label) = self.library.accept_label(page, id)
        {
            return label;
        }
        // Home's Biblioteka: Ustaw, Edytuj (or Zainstaluj), as the library words them.
        if self.screen() == Screen::Home
            && self.home_tab == HomeTab::Library
            && self.modal.is_none()
            && library::is_tile_item(id)
            && let Some(label) = self.library.accept_label(Page::Hub, id)
        {
            return label;
        }
        // „Status na Discordzie”: Włącz / Wyłącz, as the support switches.
        if self.screen() == Screen::Settings && self.modal.is_none() && id == ids::DISCORD {
            return if self.discord {
                Str::LibTurnOff
            } else {
                Str::LibTurnOn
            };
        }
        // Ustawienia's three support switches: Włącz / Wyłącz, as the library words them.
        if self.modal.is_none() && self.shows_support_switch(id) {
            return self
                .library
                .accept_label(Page::Hub, id)
                .unwrap_or(Str::Select);
        }
        // A card of a packs slider on Home: Graj, or Zainstaluj under the Library's hub.
        if id.name == library::ids::slide(0).name
            && self.screen() == Screen::Home
            && let Some(label) = self.library.accept_label(Page::Hub, id)
        {
            return label;
        }
        if id != ids::JAVA {
            return Str::Select;
        }
        match self.hero() {
            Hero::NoGame => Str::TabLibrary,
            Hero::SignIn => Str::SignIn,
            Hero::Install => Str::VerbInstall,
            Hero::Update => Str::VerbUpdate,
            Hero::Repair => Str::VerbRepair,
            Hero::Play => Str::Play,
            Hero::Crashed(_) => Str::PlayAgain,
            Hero::Launching | Hero::Running if self.can_stop() => Str::StopGame,
            // At work the tile takes no A, and the bar promises none.
            Hero::Checking
            | Hero::Starting
            | Hero::UpdatingJava(_)
            | Hero::Installing(_)
            | Hero::Launching
            | Hero::Running => Str::Select,
        }
    }

    /// The hint for A on `id`: [`AppState::accept_label`] where A does something
    /// ([`AppState::accepts`]). On a row whose value Left and Right change
    /// ([`AppState::steps`]) the bar says „Zmień” for those, and A is named only when it
    /// does something of its own there (it puts the default back), never as a second way to
    /// step.
    pub fn accept_hint(&self, id: FocusId) -> Option<Str> {
        let label = self.accept_label(id);
        (self.accepts(id) && !(self.steps(id) && label == Str::Select)).then_some(label)
    }

    /// The hint for B: „Wstecz”, and in a message that B answers with its own button's word
    /// (Steam's offer: „Później”; closing Steam and signing out: „Anuluj”), that word.
    pub fn back_label(&self) -> Str {
        match self.modal {
            Some(Modal::OfferSteam | Modal::UpdateOffer | Modal::UpdateReady) => Str::Later,
            Some(
                Modal::ConfirmSteamRestart
                | Modal::ConfirmLogout
                | Modal::ConfirmRemoveAccount { .. }
                | Modal::Library(_)
                | Modal::ConfirmStopGame,
            ) => Str::Cancel,
            // A Tak/Nie question: B is its „Nie”.
            Some(Modal::ConfirmRepair | Modal::ConfirmRestoreVersions) => Str::No,
            _ => Str::Back,
        }
    }

    /// Whether A does anything on `id`: false for an unavailable item, for the tiles of the
    /// diagnostics grid (which are only walked over) and for the Java tile while it has
    /// nothing to start. The shell promises "A", and shows the hand, only then.
    pub fn accepts(&self, id: FocusId) -> bool {
        if !self.is_available(id) || id.name == ids::grid(0).name || id == ids::LOGIN_REST {
            return false;
        }
        if self.locked(id) {
            return true;
        }
        if let Some(page) = self.library_page()
            && self.modal.is_none()
            && !self.library.accepts(page, id)
        {
            return false;
        }
        if self.modal.is_none() && self.shows_support_switch(id) {
            return self.library.accepts(Page::Hub, id);
        }
        if self.screen() == Screen::Home
            && self.home_tab == HomeTab::Library
            && self.modal.is_none()
            && library::is_tile_item(id)
        {
            return self.library.accepts(Page::Hub, id);
        }
        if id.name == library::ids::slide(0).name
            && self.screen() == Screen::Home
            && self.modal.is_none()
        {
            // No second Play while one is on its way or the game runs (as the tile).
            let game = matches!(
                self.library.slides().get(id.index as usize),
                Some(library::Slide::Game(_))
            );
            return self.library.accepts(Page::Hub, id)
                && !(game && (self.starting || self.game_running));
        }
        if let Some(opt) = ids::option(id) {
            // A typed one opens „Opcje uruchamiania”; any other puts the option's default back, only when it is not
            // there already.
            return self
                .tuning
                .as_ref()
                .is_some_and(|t| opt.is_typed() || !t.is_default(opt));
        }
        match id {
            ids::JAVA => self.hero().acts() || self.can_stop(),
            ids::ADV_JAVA => !self.java_check,
            ids::ADV_REPAIR => !self.repairing,
            ids::ADV_VERSION => self.reset_offered && !self.resetting,
            _ => true,
        }
    }

    /// Whether the tile offers to end the running game: a Play's game (not the hand-over probe) runs, and no end was
    /// asked for yet.
    pub fn can_stop(&self) -> bool {
        self.game_running && !self.handover && !self.stopping
    }

    /// What the install that runs (or would run) is for, from the tile's last resting state.
    pub fn work(&self) -> Work {
        match self.resting {
            Some(JavaTile::UpdateAvailable { .. }) => Work::Update,
            Some(JavaTile::RepairNeeded) => Work::Repair,
            _ => Work::Install,
        }
    }

    /// The step the sign-in screen offers after a failed sign-in (new code, sign in, try
    /// again), beside the way back. `None` when the only way on is the way back.
    pub fn login_step(&self) -> Option<NextStep> {
        match &self.login {
            LoginView::Failed(failure) => match i18n::failure_text(self.lang, failure).1 {
                NextStep::Back => None,
                step => Some(step),
            },
            _ => None,
        }
    }

    /// What the Java tile is doing (see [`Hero`]).
    pub fn hero(&self) -> Hero {
        if self.starting {
            return Hero::Starting;
        }
        if let Some(progress) = self.java_progress {
            return Hero::UpdatingJava(progress);
        }
        if self.library.no_games() && !self.game_running {
            return Hero::NoGame;
        }
        if let (Some(JavaTile::Ready { .. }), Some(code)) = (&self.java, self.crashed) {
            return Hero::Crashed(code);
        }
        match &self.java {
            None => Hero::Checking,
            Some(JavaTile::NeedsLogin) => Hero::SignIn,
            Some(JavaTile::InstallNeeded) => Hero::Install,
            Some(JavaTile::UpdateAvailable { .. }) => Hero::Update,
            Some(JavaTile::RepairNeeded) => Hero::Repair,
            Some(JavaTile::Ready { .. }) => Hero::Play,
            Some(JavaTile::Installing(progress)) => Hero::Installing(*progress),
            Some(JavaTile::Running) if !self.game_window => Hero::Launching,
            Some(JavaTile::Running) => Hero::Running,
        }
    }

    /// Whether nobody is signed in: the backend has answered (the tile is past its first check)
    /// and there is no account. The dev build's fixed player is never signed out. Before the
    /// first answer nothing is locked, so a signed-in start never flashes everything muted.
    pub fn signed_out(&self) -> bool {
        !self.fixed_player && self.accounts.is_empty() && self.java.is_some()
    }

    /// Whether `id` waits for a sign-in (before signing in what needs an
    /// account is inactive): signed out, an item [`library::needs_account`] names. One rule for
    /// all of them: it stays where it is in the focus rows (the pad never meets a gap and never
    /// strands), is drawn muted, the hint bar names A „Zaloguj się”, and A opens the sign-in –
    /// as Home's tile says. Never inside a message.
    pub fn locked(&self, id: FocusId) -> bool {
        self.signed_out() && self.modal.is_none() && library::needs_account(id.name)
    }

    /// How many sign-in or sign-out buttons Profil (and Konto signed out) show: one – „Wyloguj”
    /// for the primary, whose card it stands under, or, signed out, the one that signs in; none
    /// for a fixed player, who can neither sign in nor out. Konto signed in lists every account
    /// with its own buttons instead.
    pub fn account_actions(&self) -> usize {
        usize::from(!self.fixed_player)
    }

    /// Biblioteka: a short row of tiles above the games' heading (the VR section's one or two packs) leaves the
    /// heading's buttons standing to its right, a line lower. Right at that row's end reaches „Stwórz własną grę”
    /// as Down does, and Left from it comes back to the row's end. `None` everywhere else.
    fn games_head_beside(&self, id: FocusId, dir: Dir) -> Option<FocusId> {
        if self.screen() != Screen::Home || self.home_tab != HomeTab::Library {
            return None;
        }
        let rows = self.focus.top().rows();
        let head = rows
            .iter()
            .position(|r| r.first() == Some(&library::ids::NEW_GAME))?;
        let above = rows.get(head.checked_sub(1)?)?;
        let tiles = (above.iter())
            .filter(|i| i.name == library::ids::tile_set(0).name)
            .count();
        if tiles == 0 || tiles >= library::TILES_PER_ROW {
            return None;
        }
        match dir {
            Dir::Right if above.last() == Some(&id) => Some(library::ids::NEW_GAME),
            Dir::Left if id == library::ids::NEW_GAME => above.last().copied(),
            _ => None,
        }
    }

    /// Whether Profil's card has „Konta” (the accounts list): while somebody is signed in. Signed out the card's
    /// button signs in, and a fixed player has no accounts to choose from.
    pub fn profile_accounts(&self) -> bool {
        !self.fixed_player && !self.accounts.is_empty()
    }

    /// The focusable items of a screen, row by row. Rows of different lengths are drawn
    /// left-aligned (see `focus`).
    pub fn rows_for(&self, s: Screen) -> Vec<Vec<FocusId>> {
        match s {
            // The tabs first, then what the tab shows.
            Screen::Home => {
                let tabs = (HomeTab::shown(self.library.split_on()).into_iter())
                    .map(|t| ids::home_tab(t.index()))
                    .collect();
                let content: Vec<Vec<FocusId>> = match self.home_tab {
                    HomeTab::Play => [
                        vec![ids::JAVA],
                        vec![ids::ACCOUNT, ids::SETTINGS, ids::QUIT],
                    ]
                    .into_iter()
                    .chain(self.library.pad_support.then(|| vec![ids::OPEN_PAD]))
                    .chain(self.offers_report().then(|| vec![ids::CRASH_REPORT]))
                    .chain(self.steam_hint_shown().then(|| vec![ids::STEAM_HINT_HIDE]))
                    // The installed games' slider at the foot, each card with Graj; a message
                    // under the column stands in its place while it is shown.
                    .chain(
                        (self.toast.is_none() && !self.offers_report() && !self.steam_hint_shown())
                            .then(|| self.library.slider_row())
                            .flatten(),
                    )
                    .collect(),
                    // Polecamy's tiles, the player's other games, „Nowa gra” and „Dodaj grę”.
                    HomeTab::Library => self.library.tile_rows(),
                    // A page inside Home: its rows, with the tab as its way back (the tab bar
                    // above is the way out), so that row is not repeated.
                    // Serwery and Światy: every game with its own listed under it.
                    HomeTab::Servers | HomeTab::Worlds | HomeTab::Split => {
                        let page = self.home_tab.page().unwrap_or(Page::Servers);
                        let mut rows = self
                            .library
                            .rows(page, ids::home_tab(self.home_tab.index()));
                        rows.pop();
                        rows
                    }
                    // Konto's buttons but the way back: Home has none.
                    HomeTab::Profile => {
                        // The card's buttons first (they stand in the card), then the name-change line and the
                        // linking buttons of each method.
                        let mut rows = vec![
                            (0..self.account_actions())
                                .map(|i| ids::account_action(i as u32))
                                .chain([library::ids::OPEN_SKINS])
                                // „Konta” while somebody is signed in (signed out the card's button signs in).
                                .chain(self.profile_accounts().then_some(ids::PROFILE_ACCOUNTS))
                                .collect(),
                        ];
                        if self.shows_name_change() {
                            rows.push(vec![ids::ACCOUNT_NAME]);
                            rows.extend(
                                crate::ui::screens::account::LINK_METHODS
                                    .iter()
                                    .enumerate()
                                    .map(|(i, m)| {
                                        let mut row = vec![ids::account_link(i as u32)];
                                        if m.server.is_some() {
                                            row.push(ids::account_link_server(i as u32));
                                        }
                                        row
                                    }),
                            );
                        }
                        rows
                    }
                };
                std::iter::once(tabs).chain(content).collect()
            }
            // Signed in: one row per stored account („Ustaw jako główne” but on the primary,
            // „Usuń z tego urządzenia”), then „Dodaj konto”, Skórka and the way back. Signed
            // out (or a build with a fixed player): the button that signs in, Skórka, back.
            // An account Microsoft refused starts its row with „Zaloguj ponownie”.
            Screen::Account if !self.fixed_player && !self.accounts.is_empty() => self
                .accounts
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    let i = i as u32;
                    let again = a.needs_sign_in.then_some(ids::account_signin(i));
                    let primary = (i > 0).then_some(ids::account_primary(i));
                    again
                        .into_iter()
                        .chain(primary)
                        .chain([ids::account_remove(i)])
                        .collect()
                })
                .chain([vec![ids::BACK, ids::ACCOUNT_ADD, library::ids::OPEN_SKINS]])
                .collect(),
            Screen::Account => vec![
                std::iter::once(ids::BACK)
                    .chain((0..self.account_actions()).map(|i| ids::account_action(i as u32)))
                    .chain([library::ids::OPEN_SKINS])
                    .collect(),
            ],
            // Two columns (review item 12), one focus row a line of both: „Ogólne” (Konto, Język, Aktualizacje,
            // Dodaj do Steam, Diagnostyka, Zaawansowane) and „Funkcje” (the support switches, VR, Discord). Up and
            // Down walk a column, Left and Right cross. Then the way back and the quit item.
            Screen::Settings => vec![
                vec![ids::OPEN_ACCOUNT, library::ids::PAD_SUPPORT],
                vec![ids::LANGUAGE, library::ids::SPLIT_SUPPORT],
                vec![ids::OPEN_UPDATES, library::ids::LAN_SUPPORT],
                vec![ids::OPEN_STEAM, library::ids::VR_SUPPORT],
                vec![ids::OPEN_DIAGNOSTICS, ids::DISCORD],
                vec![ids::OPEN_ADVANCED],
                vec![ids::BACK, ids::QUIT],
            ],
            // The mode (A, Left and Right change it; the channel is the build's: crate::update::channel), then the
            // button row as drawn: the
            // screen's one button (there only when it can do something), the way back and „O launcherze” (the
            // version, the licences: Settings has no room for an eighth row on the Deck). One row, so Left
            // and Right walk it (the button beside „Wstecz” was reached only with Up).
            Screen::Updates => vec![
                vec![ids::UPDATE_MODE],
                std::iter::once(ids::BACK)
                    .chain(self.update_action().map(|_| ids::UPDATE_ACTION))
                    .chain([ids::OPEN_ABOUT])
                    .collect(),
            ],
            // A row that only shows a value is drawn but never focused.
            // „Dzienniki i awarie”: the way back, the files before and after, the folder (the desktop); Up and
            // Down scroll the lines.
            Screen::Advanced if self.log_open => vec![
                [
                    Some(ids::BACK),
                    (self.log_files.len() > 1).then_some(ids::LOG_PREV),
                    (self.log_files.len() > 1).then_some(ids::LOG_NEXT),
                    (self.library.open_folders && !self.log_files.is_empty())
                        .then_some(ids::LOG_FOLDER),
                ]
                .into_iter()
                .flatten()
                .collect(),
            ],
            Screen::Advanced => self
                .advanced_rows()
                .into_iter()
                .filter(|id| !self.read_only(*id))
                .chain([ids::BACK])
                .map(|id| vec![id])
                .collect(),
            // The way back for the mouse sits above the tiles.
            Screen::Diagnostics if self.grid => std::iter::once(vec![ids::BACK])
                .chain((0..GRID_ROWS).map(|r| {
                    (0..GRID_COLS)
                        .map(|c| ids::grid((r * GRID_COLS + c) as u32))
                        .collect()
                }))
                .collect(),
            // The game log's view: the way back; Up and Down scroll the lines.
            Screen::Diagnostics if self.log_open => vec![vec![ids::BACK]],
            Screen::Diagnostics => [
                Some(ids::DIAG_GRID),
                (!self.lacks.handover).then_some(ids::DIAG_HANDOVER),
                self.game_log.is_some().then_some(ids::DIAG_GAME_LOG),
                Some(ids::DIAG_REPORT),
                (self.library.open_folders && self.report_dir.is_some())
                    .then_some(ids::DIAG_REPORT_FOLDER),
                Some(ids::BACK),
            ]
            .into_iter()
            .flatten()
            .map(|id| vec![id])
            .collect(),
            // The way back first, then the step (review item 18: „Wstecz” is the first button of a screen's last
            // row); the focus starts on the step (`layer_for`).
            Screen::Login if self.login_step().is_some() => {
                vec![vec![ids::BACK, ids::LOGIN_STEP]]
            }
            // A desktop: the page in the browser (the code copied with it, review item 6), the code alone.
            Screen::Login if self.login_copies() => {
                vec![vec![ids::BACK, ids::LOGIN_OPEN, ids::LOGIN_COPY_CODE]]
            }
            // Nothing to press for the sign-in: the focus rests on what is shown, the way back under it.
            Screen::Login if self.login_rests() => {
                vec![vec![ids::LOGIN_REST], vec![ids::BACK]]
            }
            // The action and the way back side by side, as on the sign-in screen.
            // The action and the way back side by side; at work only the way back (the work
            // goes on without the screen); after an answer what fits it.
            Screen::Steam => match &self.steam {
                SteamView::Idle => vec![vec![ids::BACK, ids::STEAM_ADD]],
                SteamView::Working { .. } => vec![vec![ids::BACK]],
                SteamView::Done(outcome) => vec![steam_actions(outcome)],
            },
            Screen::Login | Screen::About => {
                vec![vec![ids::BACK]]
            }
            Screen::Busy => vec![vec![ids::QUIT]],
            Screen::FirstStart => self.setup_rows(),
            Screen::Library(page) => self.library.rows(page, ids::BACK),
        }
    }

    /// A fresh focus layer for a screen, its first item focused.
    /// Where Konto's focus starts: never a „Usuń z tego urządzenia” – the primary's „Zaloguj
    /// ponownie” when it needs one, else „Dodaj konto”. `None` signed out (its own button).
    fn account_landing(&self) -> Option<FocusId> {
        if self.fixed_player {
            return None;
        }
        let first = self.accounts.first()?;
        Some(if first.needs_sign_in {
            ids::account_signin(0)
        } else {
            ids::ACCOUNT_ADD
        })
    }

    pub fn layer_for(&self, s: Screen) -> Layer {
        let rows = self.rows_for(s);
        // Home starts on what its tab shows (the tile), not on the tab bar above it.
        let first = (s == Screen::Home)
            .then(|| rows.get(1).and_then(|r| r.first()).copied())
            .flatten();
        let mut layer = Layer::single(ids::BACK, rows);
        layer.set_columns(self.columns());
        if let Some(first) = first {
            layer.set(first);
        }
        // „Wstecz” stands first in its row (review item 18): a card screen starts on what comes after it, never on
        // the way back while there is something to do.
        if matches!(s, Screen::Login | Screen::Account | Screen::Steam)
            && matches!(layer.current(), ids::BACK | ids::STEAM_DONE)
            && let Some(next) = layer.rows()[layer.row_of_current()].get(1).copied()
        {
            layer.set(next);
        }
        if s == Screen::Account
            && let Some(landing) = self.account_landing()
        {
            layer.set(landing);
        }
        if s == Screen::Login && self.login_rests() {
            layer.set(ids::LOGIN_REST);
        }
        if s == Screen::FirstStart {
            layer.set(self.setup_landing());
        }
        layer
    }

    /// How the screens drawn in columns are laid out, for Left and Right between them ([`drawn_column`]).
    fn columns(&self) -> Option<crate::focus::ColumnOf> {
        Some(if self.profile_wide {
            |id| drawn_column(id, true)
        } else {
            |id| drawn_column(id, false)
        })
    }

    /// The shell's word on Profil's layout (two columns from `account::PROFILE_WIDE_REM`): in one column there is
    /// nothing beside anything, and Left and Right stay inside a row.
    pub fn set_profile_wide(&mut self, wide: bool) {
        if self.profile_wide != wide {
            self.profile_wide = wide;
            self.focus_root_columns();
        }
    }

    /// Shows Home's `tab`, the focus on its tab. The library's counts are read again.
    /// Profil shows the name-change line under the card: while somebody is signed in (not in a build with a fixed player).
    pub fn shows_name_change(&self) -> bool {
        !self.fixed_player && !self.accounts.is_empty()
    }

    fn show_home_tab(&mut self, tab: HomeTab) {
        if tab == HomeTab::Library && self.home_tab != HomeTab::Library {
            self.library.open(Page::Hub);
        }
        if let Some(page) = tab.page()
            && self.home_tab != tab
        {
            self.library.open(page);
            if page == Page::Servers && self.library.lan_support {
                self.lan_watch_due = true;
            }
        }
        // Profil's card draws the worn skin as a figure: the skins, read again each time the tab opens.
        if tab == HomeTab::Profile {
            self.library.ask_skins();
        }
        self.home_tab = tab;
        self.focus_root_on(ids::home_tab(tab.index()));
    }

    /// The shell page whose choice rows the input steps: [`AppState::library_page`], or the hub
    /// on Home's Biblioteka tab (its instance chooser).
    fn chooser_page(&self) -> Option<Page> {
        self.library_page().or_else(|| {
            (self.screen() == Screen::Home && self.home_tab == HomeTab::Library)
                .then_some(Page::Hub)
        })
    }

    /// The shell page on screen: a screen of its own, or one of Home's tabs.
    pub fn library_page(&self) -> Option<Page> {
        match self.screen() {
            Screen::Library(page) => Some(page),
            Screen::Home => self.home_tab.page(),
            _ => None,
        }
    }

    /// The way back of the shell page on screen: „Wstecz”, or on Home its tab.
    fn library_back(&self) -> FocusId {
        match self.screen() {
            Screen::Home => ids::home_tab(self.home_tab.index()),
            _ => ids::BACK,
        }
    }

    /// How the hints' glyphs are drawn: for the pad while the pad was used last, for the
    /// keyboard once the keyboard or the mouse was (the mouse has no buttons to name, so its
    /// player gets the keys that do the same). Before any input: the pad if one is connected,
    /// the keyboard if none is; and the keyboard again when the last pad has gone. In Steam's gaming mode the pad
    /// is there whatever the list says (the Deck's own, a TV's pad not yet seen): pad glyphs from the first frame,
    /// keys only once a key was pressed (the pointer does not count there, `note_input`).
    pub fn glyph_style(&self) -> GlyphStyle {
        let pad = self.gaming_mode || self.pads.iter().any(|(_, used)| *used);
        match self.last_input {
            Some(Device::Pad) | None if pad => GlyphStyle::Pad,
            _ => GlyphStyle::Keys,
        }
    }

    /// Whether the mouse moving now would change anything: the hints, or a pointer at rest waking (the shell asks
    /// before it sends [`Msg::PointerMoved`], so a moving pointer does not redraw the window for nothing).
    pub fn pointer_counts(&self) -> bool {
        !self.pointer_live || (!self.gaming_mode && self.last_input != Some(Device::Mouse))
    }

    /// Notes which device `msg` came from. The pointer does not count in Steam's gaming mode:
    /// there it is the Deck's touch screen or a trackpad, not a mouse beside a keyboard, so a
    /// touch must not put key caps on a screen with no keyboard.
    fn note_input(&mut self, msg: &Msg) {
        let device = match msg {
            Msg::Nav(_) | Msg::TabStep { .. } | Msg::Jump { .. } => Device::Keyboard,
            Msg::Pad(PadEvent::Nav(_) | PadEvent::NavOf(..)) => Device::Pad,
            Msg::Pad(PadEvent::Look(xy)) if *xy != [0, 0] => Device::Pad,
            Msg::Pad(PadEvent::Osk(_)) => Device::Pad,
            Msg::Field(_) => Device::Keyboard,
            Msg::OskKey { .. } if !self.gaming_mode => Device::Mouse,
            Msg::SkinDrag { .. } if !self.gaming_mode => Device::Mouse,
            Msg::Pointer { click: true, .. }
            | Msg::Adjust { .. }
            | Msg::PointerMoved
            | Msg::Hint(_)
                if !self.gaming_mode =>
            {
                Device::Mouse
            }
            _ => return,
        };
        self.pad_heard |= device == Device::Pad;
        self.last_input = Some(device);
    }

    /// Whether the pointer still counts after `msg` (audit item 4): a key or the pad puts it to rest, a real move, a
    /// click, a drag or a wheel wakes it. In gaming mode too (a trackpad's hover follows the same rule).
    fn note_pointer(&mut self, msg: &Msg) {
        match msg {
            Msg::Nav(_)
            | Msg::TabStep { .. }
            | Msg::Jump { .. }
            | Msg::Field(_)
            | Msg::Pad(PadEvent::Nav(_) | PadEvent::NavOf(..) | PadEvent::Osk(_)) => {
                self.pointer_live = false;
                self.clicked = None;
                self.last_key_or_pad = Some(if matches!(msg, Msg::Pad(_)) {
                    Device::Pad
                } else {
                    Device::Keyboard
                });
            }
            Msg::Pad(PadEvent::Look(xy)) if *xy != [0, 0] => {
                self.pointer_live = false;
                self.last_key_or_pad = Some(Device::Pad);
            }
            Msg::PointerMoved
            | Msg::Pointer { click: true, .. }
            | Msg::PointerMenu { .. }
            | Msg::Adjust { .. }
            | Msg::SkinDrag { .. }
            | Msg::OskKey { .. }
            | Msg::LogScroll(_)
            | Msg::Hint(_) => self.pointer_live = true,
            _ => {}
        }
    }

    /// Home's one line for a desktop start beside a running Steam that took the pads (Bazzite and
    /// the Deck's desktop: Steam Input grabs the pads for its own virtual ones, which reach only a game Steam
    /// started): „Uruchom launcher przez Steam, żeby działał pad”, and whether our shortcut is there. Gone once a pad
    /// is heard or put away with „Nie pokazuj więcej” (remembered), never in Steam's gaming mode or in a start by Steam.
    pub fn steam_pad_hint(&self) -> Option<String> {
        let shown = self.steam_start == SteamStart::Desktop
            && !self.gaming_mode
            && self.steam_desktop_running
            && !self.pad_heard
            && !self.steam_pad_hint_hidden;
        shown.then(|| {
            let status = if self.steam_added {
                Str::SteamPadHintAdded
            } else {
                Str::SteamPadHintNotAdded
            };
            format!(
                "{} · {}",
                crate::i18n::t(self.lang, Str::SteamPadHint),
                crate::i18n::t(self.lang, status)
            )
        })
    }

    /// Whether Home's message slot holds the Steam hint now (no report offer or toast takes it).
    pub fn steam_hint_shown(&self) -> bool {
        !self.offers_report() && self.toast.is_none() && self.steam_pad_hint().is_some()
    }

    /// The first key or pad move after the mouse scrolled the focused row out of view: the focus goes to `id`, the
    /// row nearest to it in view, instead of moving on from the row out of view (the shell picks it). The press counts
    /// as the keys' or the pad's like any other (the hints, the pointer put to rest).
    pub fn focus_seen(&mut self, id: FocusId, by: &Msg) {
        self.note_input(by);
        self.note_pointer(by);
        self.pointer_focus = None;
        self.pointer_left = false;
        self.focus.top_mut().set(id);
    }

    /// Applies one message and returns what the backend is to do.
    pub fn update(&mut self, msg: Msg) -> Vec<Cmd> {
        self.note_input(&msg);
        self.note_pointer(&msg);
        self.source = match &msg {
            Msg::Nav(_) | Msg::TabStep { .. } | Msg::Jump { .. } | Msg::Field(_) => {
                Some(Device::Keyboard)
            }
            Msg::Pad(_) => Some(Device::Pad),
            Msg::Pointer { .. } | Msg::OskKey { .. } | Msg::Hint(_) => Some(Device::Mouse),
            _ => None,
        };
        // A hint clicked is its input, from the mouse.
        let msg = match msg {
            Msg::Hint(input) => Msg::Nav(input),
            msg => msg,
        };
        let mut cmds = match self.on_osk_or_field(&msg) {
            Some(cmds) => cmds,
            None => self.update_inner(msg),
        };
        // Serwery shown on Home: the LAN games of a pre-1.3 game are listed under it (alpha8), so the backend's one
        // listener starts.
        if std::mem::take(&mut self.lan_watch_due) && !cmds.contains(&Cmd::LanWatch) {
            cmds.push(Cmd::LanWatch);
        }
        self.sync_osk();
        self.prompt_update();
        // The last hit of Mody's search reached: its next page is asked for.
        if self.modal.is_none()
            && let Some(page) = self.library_page()
        {
            let at = self.focus.current();
            self.library.reached(page, at);
        }
        cmds
    }

    fn update_inner(&mut self, msg: Msg) -> Vec<Cmd> {
        let mut cmds = match msg {
            Msg::PointerMoved => Vec::new(),
            Msg::PointerLeft { id } => {
                // Only the highlight the pointer made goes: the focus stays where it is, for the keys.
                if self.pointer_focus == Some(id) && self.focus.current() == id {
                    self.pointer_left = true;
                }
                Vec::new()
            }
            Msg::SkinFrame(now) => {
                // A frozen clock (a shot held still) stops the turn where it is.
                self.library.skin_view.frame(self.frozen_now.unwrap_or(now));
                Vec::new()
            }
            Msg::SkinDrag { dx, dy, dragging } => {
                let now = self.frozen_now.unwrap_or_else(Instant::now);
                self.library.skin_view.drag(dx, dy, dragging, now);
                Vec::new()
            }
            Msg::Nav(input) if self.split_routes() => {
                self.split_press(crate::split_setup::Who::Keyboard, input)
            }
            Msg::Nav(input) => self.on_nav(input),
            Msg::TabStep { forward } if self.split_routes() => {
                let dir = if forward { Dir::Down } else { Dir::Up };
                self.split_press(crate::split_setup::Who::Keyboard, NavInput::Move(dir))
            }
            Msg::TabStep { forward } => self.tab_step(forward),
            Msg::ListEnd => {
                if self.modal.is_none()
                    && let Some(page) = self.library_page()
                    && let Some(&last) = (self.focus.root().rows().iter().flatten())
                        .rfind(|id| id.name == "hit" || id.name == library::ids::pack_hit(0).name)
                {
                    self.library.reached(page, last);
                }
                Vec::new()
            }
            Msg::Jump { .. } if self.split_routes() => Vec::new(),
            Msg::Jump { end } => self.jump(end),
            // Made a `Nav` in `update`; here only for a caller of `update_inner` itself.
            Msg::Hint(input) => self.on_nav(input),
            Msg::Pointer { id, click } if self.split_routes() && id.name.starts_with("split-") => {
                if click {
                    self.split_click(id)
                } else {
                    Vec::new()
                }
            }
            // A hover under a pointer at rest (content scrolled under it by a key) leaves the keys' focus alone.
            Msg::Pointer { click: false, .. } if !self.pointer_live => Vec::new(),
            Msg::Pointer { id, click } => {
                // A second tap: on the item the last click landed on, still focused (audit item 26).
                self.tap_again = click && self.clicked == Some(id) && self.focus.current() == id;
                let stop_question = matches!(self.modal, Some(Modal::ConfirmStopGame));
                if stop_question {
                    self.stop_guard
                        .touch(self.frozen_now.unwrap_or_else(Instant::now));
                }
                if self.game_running && !stop_question && id != ids::JAVA {
                    // The game has the screen. A mouse can still ask to quit, and is told why not, or end
                    // the game from the tile (below).
                    if click && id == ids::QUIT && self.focus.top().contains(id) {
                        self.ask_quit()
                    } else {
                        Vec::new()
                    }
                } else if self.focus.top_mut().set(id) {
                    if click {
                        self.clicked = Some(id);
                    }
                    self.pointer_focus = Some(id);
                    self.pointer_left = false;
                    if click { self.activate(id) } else { Vec::new() }
                } else {
                    Vec::new()
                }
            }
            // A right click: the item focused, then its menu (as Y).
            Msg::PointerMenu { id } => {
                if !self.game_running && self.modal.is_none() && self.focus.top_mut().set(id) {
                    self.pointer_focus = Some(id);
                    self.pointer_left = false;
                    self.open_card_menu(id)
                } else {
                    Vec::new()
                }
            }
            Msg::Adjust { id, more } => {
                // With a message open its layer is on top, and the row is not in it.
                if self.game_running || !self.focus.top_mut().set(id) {
                    return Vec::new();
                }
                if self.screen() == Screen::Advanced {
                    self.adjust(id, more);
                    return Vec::new();
                }
                // A click on a choice row's arrow anywhere else: what Left or Right does on the row (nothing where
                // the row does not step: the focus never moves sideways from a click).
                if !self.steps(id) {
                    return Vec::new();
                }
                let dir = if more { Dir::Right } else { Dir::Left };
                self.on_nav(NavInput::Move(dir))
            }
            Msg::Backend(event) => self.on_backend(event),
            Msg::Pad(event) => self.on_pad(event),
            Msg::LogsListed(files) => {
                // The answer to the listing asked for.
                self.list_logs = false;
                self.log_files = files;
                self.log_at = 0;
                self.game_log_lines = None;
                self.read_log = !self.log_files.is_empty();
                // The buttons that move between files and open the folder are there now.
                self.focus.replace_root(self.layer_for(self.screen()));
                Vec::new()
            }
            Msg::LogLines { lines, shown } => {
                self.read_log = false;
                self.game_log_read(lines, shown);
                // A crash file opens at its beginning, where the cause is.
                if self
                    .log_files
                    .get(self.log_at)
                    .is_some_and(|f| f.kind.opens_at_top())
                {
                    self.log_top = 0;
                }
                Vec::new()
            }
            Msg::LogScroll(lines) => {
                for _ in 0..lines.unsigned_abs().min(50) {
                    self.scroll_log(lines > 0);
                }
                Vec::new()
            }
            Msg::WindowActive { active } => {
                if !active && matches!(self.modal, Some(Modal::ConfirmStopGame)) {
                    // Nothing is left open behind the game: the question is asked again when wanted.
                    self.close_modal();
                    self.stop_guard.reset();
                }
                Vec::new()
            }
            Msg::Tick(now) => {
                self.on_tick(now);
                self.check_stop_idle(self.frozen_now.unwrap_or(now));
                Vec::new()
            }
            Msg::CloseRequested { game_running } => {
                if game_running || self.game_running {
                    self.show_toast(t(self.lang, Str::CloseGameFirst));
                    Vec::new()
                } else {
                    // Closed from Zaawansowane: what was changed there is saved first (the
                    // backend applies the save before it ends).
                    self.quit = true;
                    self.leave_advanced()
                }
            }
            Msg::Terminating => self.leave_advanced(),
            Msg::Update(event) => self.on_update(event),
            Msg::Library(event) => {
                if let library::Event::Answer(act, _) = &event
                    && act.writes_game_files()
                {
                    self.library_writes = self.library_writes.saturating_sub(1);
                }
                // A split start's ready-pack install: its answer and the games list after it.
                let split_pack = match (&event, self.split_installing_pack.clone()) {
                    (
                        library::Event::Answer(library::Act::NewPackInstance { pack }, outcome),
                        Some(id),
                    ) if pack.id == id => Some((id, outcome.clone())),
                    _ => None,
                };
                let instances_read = matches!(event, library::Event::Instances(_));
                if let Some(cmds) = self.on_mod_fix(&event) {
                    return cmds;
                }
                let page = self.library_page();
                let effect = self.library.on_event(event, page, self.library_back());
                let mut split_cmds = Vec::new();
                match split_pack {
                    Some((id, library::Outcome::Failed(why))) => {
                        self.split_install_failed(&id, why)
                    }
                    Some(_) => {
                        // Made: the games list read again names its id.
                        self.split_installing_pack = None;
                        self.library.ask_instances();
                    }
                    None if instances_read && self.split_installing.is_some() => {
                        split_cmds = self.split_install_next();
                    }
                    None => {}
                }
                // On Home the focus stays on the tab bar while a tab's list arrives.
                let mut cmds = if self.screen() == Screen::Home
                    && matches!(effect, library::Effect::Focus(_))
                {
                    Vec::new()
                } else {
                    self.apply(effect)
                };
                cmds.extend(split_cmds);
                cmds
            }
            // Handled by `on_osk_or_field`.
            Msg::Field(_) | Msg::OskKey { .. } => Vec::new(),
        };
        // A write of the library (a game being removed, a world moved) still runs: a repair, a
        // Java update or a versions reset waits for it, as Play does.
        let job = |c: &Cmd| matches!(c, Cmd::UpdateJava | Cmd::Repair | Cmd::RestoreVersions);
        if self.library_writes > 0 && cmds.iter().any(job) {
            cmds.retain(|c| !job(c));
            self.show_toast_as(ToastKind::Warning, t(self.lang, Str::LibWritesBusy));
        }
        cmds.extend(self.follow_current());
        self.library.target.clone_from(&self.home_target);
        self.sync_draft();
        for cmd in &cmds {
            match cmd {
                Cmd::SaveInstance(config) => self.instance_save = Some(config.clone()),
                // Asked for (also by "try again"): the row waits for the answer, and what it
                // said about the last time goes.
                Cmd::UpdateJava => (self.java_check, self.note) = (true, None),
                Cmd::Repair => (self.repairing, self.note) = (true, None),
                Cmd::RestoreVersions => (self.resetting, self.note) = (true, None),
                // Also by "try again": the Steam screen waits for the answer.
                Cmd::SteamApply { restart } => {
                    self.set_steam(SteamView::Working { closing: *restart })
                }
                _ => {}
            }
            // Anything started (from Zaawansowane too) is newer than the last game: the tile
            // stops saying how that one ended.
            if matches!(cmd, Cmd::UpdateJava | Cmd::Repair | Cmd::RestoreVersions) {
                self.clear_crash();
            }
        }
        // Signed in or out: Home's slider and what waits for a sign-in follow (the VR step's pack too).
        self.library.signed_out = self.signed_out();
        // The wait ended: saved without it (a save made earlier in this message still had it).
        if (self.fixed_player || !self.accounts.is_empty()) && self.library.signed_in_now() {
            cmds.retain(|c| !matches!(c, Cmd::SaveSettings(_)));
            cmds.push(Cmd::SaveSettings(self.settings()));
        }
        // No file chooser opens in gaming mode: Dodaj grę lists the instances found there.
        self.library.gaming = self.gaming_mode;
        self.set_screen_px(self.outer_px);
        // Live data may have changed what the screen offers; the focus stays where it is.
        let before = self.focus.root().current();
        let rows = self.rows_for(self.screen());
        let first = rows.get(1).and_then(|r| r.first()).copied();
        let gone = !rows.iter().flatten().any(|id| *id == before);
        self.focus.replace_root_rows(rows);
        // A Konto button that went away (a removed card, a „Zaloguj ponownie” done) hands the
        // focus to Konto's safe start, never to the „Usuń” that took its place.
        if self.screen() == Screen::Account
            && gone
            && let Some(landing) = self.account_landing()
        {
            self.focus_root_on(landing);
        }
        // An item of Home that went away hands the focus to the tile, not to the tab bar.
        let tab = ids::home_tab(0).name;
        if self.screen() == Screen::Home
            && before.name != tab
            && self.focus.root().current().name == tab
            && let Some(first) = first
        {
            self.focus_root_on(first);
        }
        cmds
    }

    // ---- text fields and the on-screen keyboard ----

    /// The page and id of the focused text field, if the focus is on one (and no message or
    /// game has the screen).
    pub fn focused_field(&self) -> Option<(Page, FocusId)> {
        let Screen::Library(page) = self.screen() else {
            return None;
        };
        let id = self.focus.current();
        (self.modal.is_none() && !self.game_running && self.library.field(page, id).is_some())
            .then_some((page, id))
    }

    /// The on-screen keyboard, when it is open (over [`AppState::focused_field`]).
    pub fn osk(&self) -> Option<&crate::osk::Keyboard> {
        self.osk.as_ref().map(|(_, k)| k)
    }

    /// Whether the on-screen keyboard is open (the pad thread then sends its controls).
    pub fn osk_open(&self) -> bool {
        self.osk.is_some()
    }

    /// The keyboard closes when its field is no longer the focused one (a click elsewhere, a
    /// message, the game, another screen).
    fn sync_osk(&mut self) {
        if let Some((id, _)) = &self.osk
            && self.focused_field().map(|(_, f)| f) != Some(*id)
        {
            self.osk = None;
        }
    }

    /// The messages a text field or the keyboard takes before navigation does; `None`: the
    /// message goes the usual way.
    fn on_osk_or_field(&mut self, msg: &Msg) -> Option<Vec<Cmd>> {
        use crate::osk::Op;
        let open = self.osk.is_some();
        let op = match msg {
            Msg::Pad(PadEvent::Osk(input)) => {
                let Some((_, k)) = &mut self.osk else {
                    return Some(Vec::new());
                };
                k.input(*input)
            }
            Msg::Pad(PadEvent::Nav(nav) | PadEvent::NavOf(_, nav)) if open => {
                self.osk.as_mut().and_then(|(_, k)| k.nav(*nav))
            }
            Msg::OskKey { row, col } => {
                let Some((_, k)) = &mut self.osk else {
                    return Some(Vec::new());
                };
                k.click(*row, *col)
            }
            Msg::TabStep { .. } if open => {
                self.osk = None;
                return None;
            }
            Msg::Nav(nav) if open => {
                // A physical key hides the keyboard at once; Esc only that.
                self.osk = None;
                if *nav == NavInput::Back {
                    return Some(Vec::new());
                }
                return None;
            }
            Msg::Field(input) => {
                self.osk = None;
                if let Some((page, id)) = self.focused_field()
                    && let Some(field) = self.library.field_mut(page, id)
                {
                    match input {
                        FieldInput::Text(text) => field.type_str(text),
                        FieldInput::Backspace => {
                            field.apply(Op::Backspace);
                        }
                        FieldInput::Delete => field.delete_forward(),
                        FieldInput::Left => {
                            field.apply(Op::Left);
                        }
                        FieldInput::Right => {
                            field.apply(Op::Right);
                        }
                        FieldInput::Home => field.to_end(false),
                        FieldInput::End => field.to_end(true),
                        FieldInput::Extend(to) => field.extend(*to),
                        FieldInput::SelectAll => field.select_all(),
                        FieldInput::Cut => field.cut_selection(),
                        FieldInput::Paste(text) => field.paste(text),
                    }
                }
                return Some(Vec::new());
            }
            // The pointer passing over the page on its way to the keys: no hover moves the
            // focus off the field while the keyboard is open.
            Msg::Pointer { click: false, .. } if open => return Some(Vec::new()),
            Msg::Pointer { id, click: true } if self.osk.as_ref().is_some_and(|(f, _)| f != id) => {
                // A click elsewhere closes the keyboard, and does what it does.
                self.osk = None;
                return None;
            }
            _ => return None,
        };
        let Some(op) = op else {
            return Some(Vec::new());
        };
        let Some((page, id)) = self.focused_field() else {
            self.osk = None;
            return Some(Vec::new());
        };
        let effect = match op {
            Op::Hide => {
                self.osk = None;
                return Some(Vec::new());
            }
            Op::Done => {
                self.osk = None;
                self.library.finish(page, id)
            }
            Op::Enter => self.library.submit(page, id),
            op => {
                if let Some(field) = self.library.field_mut(page, id) {
                    field.apply(op);
                }
                return Some(Vec::new());
            }
        };
        let cmds = self.apply(effect);
        // Enter on the name goes on to the address with the keyboard still open.
        let now = self.focused_field().map(|(_, f)| f);
        if let (Some((field, _)), Some(now)) = (&mut self.osk, now) {
            *field = now;
        }
        Some(cmds)
    }

    // ---- input ----

    /// After a move of the focus by a key or the pad (`from_slider`: it stood on a packs slider's card before): the
    /// focus that came onto a composite row lands on the item that row shows.
    fn land_focus(&mut self, from_slider: bool) {
        // Coming onto a packs slider from another row the focus lands on the card of the game
        // Play starts (the strip already stands on it), not on the card under the button
        // left: the strip never jumps when the focus arrives.
        if !from_slider
            && self.modal.is_none()
            && self.focus.current().name == library::ids::slide(0).name
            && let Some(i) = (self.library.slides().iter())
                .position(|s| *s == library::Slide::Game(self.home_target.clone()))
        {
            self.focus.top_mut().set(library::ids::slide(i));
        }
        // Coming up onto Home's tab bar the focus lands on the tab shown.
        if self.screen() == Screen::Home
            && self.modal.is_none()
            && self.focus.current().name == ids::home_tab(0).name
        {
            self.focus_root_on(ids::home_tab(self.home_tab.index()));
        }
        // So on Sterowanie padem's tabs: coming up from „Wstecz” lands on the view shown.
        if self.screen() == Screen::Library(Page::PadControls)
            && self.modal.is_none()
            && self.focus.current().name == library::ids::tab(0).name
        {
            self.focus_root_on(library::ids::tab(self.library.pad_view));
        }
    }

    /// Tab (`forward`) or Shift+Tab (audit item 1): the next item in reading order, wrapping round; Home's tab bar, a
    /// packs slider and Sterowanie padem's tabs are one stop each (Left and Right move inside them). Only the focus
    /// moves: nothing is stepped or switched, so Tab is safe on a choice row.
    fn tab_step(&mut self, forward: bool) -> Vec<Cmd> {
        if self.game_running {
            // The game has the screen: as any other key, the focus goes back to the tile.
            return self.on_nav(NavInput::Move(Dir::Down));
        }
        self.pointer_focus = None;
        self.pointer_left = false;
        let pad_tabs = self.screen() == Screen::Library(Page::PadControls);
        let one_stop = |row: &[FocusId]| {
            row.first().is_some_and(|id| {
                id.name == ids::home_tab(0).name
                    || id.name == library::ids::slide(0).name
                    || (pad_tabs && id.name == library::ids::tab(0).name)
            })
        };
        let from_slider = self.focus.current().name == library::ids::slide(0).name;
        self.focus.top_mut().step(forward, one_stop);
        self.land_focus(from_slider);
        Vec::new()
    }

    fn on_nav(&mut self, input: NavInput) -> Vec<Cmd> {
        // An item the pointer focused and left is not drawn focused (`shows_focus`): A there only shows it again,
        // never acts on what the player cannot see (review item 16: Enter opened Skórka from a Home with no ring).
        let hidden = !self.shows_focus(self.focus.current());
        // A key or the pad: the focus is theirs again, and shown.
        self.pointer_focus = None;
        self.pointer_left = false;
        if hidden && input == NavInput::Accept && !self.game_running {
            return Vec::new();
        }
        if self.game_running {
            // The game has the screen. The pad never reaches the launcher then (`pad::spawn`, and `on_pad` below);
            // the keyboard only when the player came back to its window (the shell checks that). Then: the question
            // to end the game answers as any message, Enter on the tile asks it, Enter on the quit item is told why
            // not; anything else puts the focus back on the tile, so "Zakończ grę" is always one Enter away.
            if matches!(self.modal, Some(Modal::ConfirmStopGame)) {
                self.stop_guard
                    .touch(self.frozen_now.unwrap_or_else(Instant::now));
            } else {
                match input {
                    NavInput::Accept if self.focus.current() == ids::QUIT => {
                        return self.ask_quit();
                    }
                    NavInput::Accept if self.focus.current() == ids::JAVA => {
                        return self.activate(ids::JAVA);
                    }
                    _ => {
                        self.focus.top_mut().set(ids::JAVA);
                        return Vec::new();
                    }
                }
            }
        }
        match input {
            NavInput::Move(dir) => {
                let id = self.focus.current();
                // The update's dialog has one row of answers: Up and Down scroll its notes (the shell does, where
                // they are longer than the window; nothing a pad cannot read stays under the fold).
                if matches!(self.modal, Some(Modal::UpdateOffer))
                    && matches!(dir, Dir::Up | Dir::Down)
                {
                    self.notes_step += if dir == Dir::Down { 1 } else { -1 };
                    return Vec::new();
                }
                if self.modal.is_none()
                    && matches!(self.screen(), Screen::Diagnostics | Screen::Advanced)
                    && self.log_open
                    && matches!(dir, Dir::Up | Dir::Down)
                {
                    self.scroll_log(dir == Dir::Down);
                    return Vec::new();
                }
                // Down from Home's tab bar goes into the tab, at its first item.
                if self.modal.is_none()
                    && dir == Dir::Down
                    && self.screen() == Screen::Home
                    && id.name == ids::home_tab(0).name
                    && let Some(first) = (self.rows_for(Screen::Home).get(1))
                        .and_then(|r| r.first())
                        .copied()
                {
                    self.focus_root_on(first);
                    return Vec::new();
                }
                if self.modal.is_none() && matches!(dir, Dir::Left | Dir::Right) {
                    if let Some(to) = self.games_head_beside(id, dir) {
                        self.focus_root_on(to);
                        return Vec::new();
                    }
                    // On Home's tab bar Left and Right switch the tab itself.
                    if self.screen() == Screen::Home && id.name == ids::home_tab(0).name {
                        self.show_home_tab(
                            (self.home_tab).beside(dir == Dir::Right, self.library.split_on()),
                        );
                        return Vec::new();
                    }
                    if self.screen() == Screen::Settings && id == ids::LANGUAGE {
                        return self.switch_language();
                    }
                    if self.screen() == Screen::Updates && id == ids::UPDATE_MODE {
                        return self.step_update_mode(dir == Dir::Right);
                    }
                    if let Some(page) = self.chooser_page()
                        && self.library.steps(page, id)
                    {
                        self.library.adjust(page, id, dir == Dir::Right);
                        if page == Page::PadControls {
                            self.focus_root_on(library::ids::tab(self.library.pad_view));
                        }
                        if page == Page::Skins && id.name == library::ids::tab(0).name {
                            self.focus_root_on(library::ids::tab(self.library.tab_index(page)));
                        }
                        // The game's size: single play reads it from launcher.toml at its next start.
                        if id == library::ids::SPLIT_RES {
                            return vec![Cmd::SaveSettings(self.settings())];
                        }
                        return Vec::new();
                    }
                    // On a tuning row Left and Right change its value; the focus stays.
                    if self.screen() == Screen::Advanced && ids::option(id).is_some() {
                        self.adjust(id, dir == Dir::Right);
                        return Vec::new();
                    }
                }
                let from_slider = self.focus.current().name == library::ids::slide(0).name;
                let moved = self.focus.top_mut().move_dir(dir);
                // A dialog's text longer than its window: Up and Down with no answer row that way scroll it (one row
                // of answers: they always do, as the update's), so nothing a pad cannot read stays under the fold.
                if !moved
                    && matches!(dir, Dir::Up | Dir::Down)
                    && (self.modal.as_ref())
                        .is_some_and(|m| !matches!(m, Modal::VersionPick | Modal::Qr(_)))
                {
                    self.notes_step += if dir == Dir::Down { 1 } else { -1 };
                    return Vec::new();
                }
                // Skórka: Left or Right with nowhere to go along the row turns the model (audit item 28: the right
                // stick and a mouse drag were the only ways).
                if !moved
                    && self.modal.is_none()
                    && matches!(dir, Dir::Left | Dir::Right)
                    && self.screen() == Screen::Library(Page::Skins)
                {
                    let now = self.frozen_now.unwrap_or_else(Instant::now);
                    self.library.skin_view.nudge(dir == Dir::Right, now);
                }
                self.land_focus(from_slider);
                Vec::new()
            }
            NavInput::Accept => self.activate(self.focus.current()),
            NavInput::Back => self.back(),
            // LB and RB switch the tabs of a shell screen that has them (and the focus goes
            // to the tab now shown); elsewhere, and the menu button everywhere, nothing yet.
            NavInput::PrevTab | NavInput::NextTab => {
                if let (Screen::Home, None) = (self.screen(), &self.modal) {
                    self.show_home_tab(
                        (self.home_tab).beside(input == NavInput::NextTab, self.library.split_on()),
                    );
                    return Vec::new();
                }
                // „Wybierz wersję”: LB and RB move the focus a page of the list; A picks.
                if let Some(Modal::VersionPick) = &self.modal {
                    let n = self.library.new_game_versions().len();
                    if n > 0 {
                        let at = self.focus.current().index as usize;
                        let to = if input == NavInput::NextTab {
                            (at + library::VERSION_PAGE).min(n - 1)
                        } else {
                            at.saturating_sub(library::VERSION_PAGE)
                        };
                        self.focus.top_mut().set(library::ids::pick_version(to));
                    }
                    return Vec::new();
                }
                let next = input == NavInput::NextTab;
                if let (Screen::Library(page), None) = (self.screen(), &self.modal) {
                    // A row that pages (Nowa gra's version) takes LB and RB first.
                    if self.library.page(page, self.focus.current(), next) {
                        return Vec::new();
                    }
                    if let Some(tab) = self.library.tab(page, next) {
                        self.focus_root_on(tab);
                        return Vec::new();
                    }
                }
                // No tabs here: Page Up and Page Down (the keyboard's; the pad's LB and RB stay as they were) page
                // the log or the list (audit items 9, 31).
                if self.source == Some(Device::Keyboard) {
                    self.page(next);
                }
                Vec::new()
            }
            NavInput::Menu => Vec::new(),
            NavInput::Options => self.open_card_menu(self.focus.current()),
        }
    }

    /// A page down (`next`) or up for the keyboard on a screen without tabs: the open log by its view's height, else
    /// the focus [`PAGE_ROWS`] rows.
    fn page(&mut self, next: bool) {
        if self.modal.is_none() && self.log_open {
            let rows = PAGE_ROWS as isize;
            self.scroll_log_by(if next { rows } else { -rows });
            return;
        }
        let from_slider = self.focus.current().name == library::ids::slide(0).name;
        let dir = if next { Dir::Down } else { Dir::Up };
        for _ in 0..PAGE_ROWS {
            if !self.focus.top_mut().move_dir(dir) {
                break;
            }
        }
        self.land_focus(from_slider);
    }

    /// Home (`end` false) or End outside a text field (audit item 9): the log's top or bottom, else the first or the
    /// last row.
    fn jump(&mut self, end: bool) -> Vec<Cmd> {
        if self.game_running {
            return Vec::new();
        }
        self.pointer_focus = None;
        self.pointer_left = false;
        if self.modal.is_none() && self.log_open {
            self.scroll_log_by(if end { isize::MAX / 2 } else { isize::MIN / 2 });
            return Vec::new();
        }
        let from_slider = self.focus.current().name == library::ids::slide(0).name;
        let rows = self.focus.top().rows().to_vec();
        let target = if end { rows.last() } else { rows.first() };
        if let Some(&id) = target.and_then(|r| r.first()) {
            self.focus.top_mut().set(id);
        }
        self.land_focus(from_slider);
        Vec::new()
    }

    /// Y, keyboard Delete or a right click on a packs slider's card: its menu (notes 16, 19);
    /// anywhere else, and on a ready pack not installed, nothing.
    fn open_card_menu(&mut self, id: FocusId) -> Vec<Cmd> {
        if self.modal.is_some() || id.name != library::ids::slide(0).name || self.game_running {
            return Vec::new();
        }
        if self.screen() != Screen::Home {
            return Vec::new();
        }
        if let Some(menu) = self.library.card_menu(id.index as usize) {
            self.open_modal(Modal::Card(menu));
        }
        Vec::new()
    }

    /// Whether Y opens a menu on the focused item (the hint bar's „Y Opcje”).
    pub fn has_card_menu(&self, id: FocusId) -> bool {
        if self.modal.is_some() || id.name != library::ids::slide(0).name || self.game_running {
            return false;
        }
        self.screen() == Screen::Home && self.library.card_menu(id.index as usize).is_some()
    }

    fn back(&mut self) -> Vec<Cmd> {
        if self.modal.is_some() {
            self.close_modal();
            return Vec::new();
        }
        // Esc in a text field (the keyboard's): first only out of the field, to the next item, so a typed text is not
        // lost with the page; the next Esc goes back (audit item 20).
        if self.source == Some(Device::Keyboard)
            && let Some((page, id)) = self.focused_field()
            && self
                .library
                .field(page, id)
                .is_some_and(|f| !f.text().is_empty())
        {
            return self.tab_step(true);
        }
        match self.screen() {
            // B never quits the launcher by accident. On a tab other than Graj it goes somewhere though (audit item
            // 6): from inside the tab to the tab bar, from the bar to Graj. On Graj it does nothing.
            Screen::Home if self.home_tab == HomeTab::Play => Vec::new(),
            Screen::Home => {
                let tab = ids::home_tab(self.home_tab.index());
                if self.focus.current().name != tab.name && self.focus.top().contains(tab) {
                    self.focus_root_on(tab);
                } else if self.focus.current().name == tab.name && self.home_tab != HomeTab::Play {
                    self.show_home_tab(HomeTab::Play);
                    self.focus_root_on(ids::home_tab(HomeTab::Play.index()));
                }
                Vec::new()
            }
            Screen::Busy => {
                self.quit = true;
                Vec::new()
            }
            // The step before; a sign-in under way is called off first (its intro again). The first step has
            // nothing to go back to.
            Screen::FirstStart => self.setup_back(),
            Screen::Diagnostics if self.grid => {
                self.grid = false;
                let mut layer = self.layer_for(Screen::Diagnostics);
                layer.set(ids::DIAG_GRID);
                self.focus.replace_root(layer);
                Vec::new()
            }
            Screen::Diagnostics if self.log_open => {
                self.close_log();
                let mut layer = self.layer_for(Screen::Diagnostics);
                layer.set(ids::DIAG_GAME_LOG);
                self.focus.replace_root(layer);
                Vec::new()
            }
            Screen::Advanced if self.log_open => {
                self.close_log();
                let mut layer = self.layer_for(Screen::Advanced);
                layer.set(ids::ADV_LOGS);
                self.focus.replace_root(layer);
                Vec::new()
            }
            Screen::Login => {
                self.login = LoginView::Idle;
                let mut cmds = self.pop();
                cmds.push(Cmd::CancelLogin);
                cmds
            }
            _ => self.pop(),
        }
    }

    /// One step of a tuning row's value (Left or Right on it, or the mouse on its arrows).
    /// A row that cannot be changed here stays as it is.
    fn adjust(&mut self, id: FocusId, more: bool) {
        if self.modal.is_some() || self.screen() != Screen::Advanced || !self.is_available(id) {
            return;
        }
        if let (Some(opt), Some((_, host, _)), Some(tuning)) =
            (ids::option(id), &self.instance, &mut self.tuning)
        {
            tuning.step(opt, host, more);
        }
    }

    /// The quit item: closes the launcher, or says why not while a game runs.
    fn ask_quit(&mut self) -> Vec<Cmd> {
        if self.game_running {
            self.show_toast(t(self.lang, Str::CloseGameFirst));
        } else {
            self.quit = true;
        }
        Vec::new()
    }

    /// Says how something started from a row of Zaawansowane ended: on that row while the
    /// screen is open (a toast would lie over the list's rows), as a toast anywhere else.
    fn tell(&mut self, row: FocusId, how: Str) {
        if self.screen() == Screen::Advanced {
            self.note = Some((row, how));
        } else {
            self.show_toast(t(self.lang, how));
        }
    }

    /// Zaawansowane is left: what was changed there is saved, and shown as saved at once.
    /// The backend's answer follows and is what is stored, also when the save failed.
    /// Without a change nothing is sent.
    fn leave_advanced(&mut self) -> Vec<Cmd> {
        let Some(draft) = self.tuning.take() else {
            return Vec::new();
        };
        let mut cmds = Vec::new();
        // The device's switch goes to launcher.toml, never into the game's settings.
        if draft.mangohud != self.mangohud {
            self.mangohud = draft.mangohud;
            cmds.push(Cmd::SaveSettings(self.settings()));
        }
        // So does the game's size, by the game.
        if let Some((config, _, _)) = &self.instance
            && self.library.game_height.get(&config.name).copied() != draft.game_height
        {
            let game = config.name.clone();
            self.library.set_game_height(&game, draft.game_height);
            cmds.push(Cmd::SaveSettings(self.settings()));
        }
        if let Some((config, _, _)) = &mut self.instance {
            let changed = draft.apply(config);
            if changed != *config {
                *config = changed;
                cmds.push(Cmd::SaveInstance(config.clone()));
            }
        }
        cmds
    }

    /// „Java gry”'s choices for the game whose settings are shown: the system's Javas that fit its Java (all of
    /// them while the game is not installed and its Java is not known).
    fn java_choices(&self) -> Vec<std::path::PathBuf> {
        let need = match &self.instance {
            Some((_, _, Some(java))) => Some(java.major_version),
            _ => None,
        };
        (self.system_javas.iter())
            .filter(|j| need.is_none_or(|n| pgl_core::java::fits(j.major, n)))
            .map(|j| j.path.clone())
            .collect()
    }

    /// The edited tuning exists exactly while Zaawansowane is open and the instance's
    /// settings are known. It starts as the instance's own; later reports of the instance
    /// (a repair, a reset of the versions) leave the edits alone.
    fn sync_draft(&mut self) {
        if !self.screens.contains(&Screen::Advanced) {
            self.tuning = None;
            self.note = None;
        } else if self.tuning.is_none()
            && let Some((config, _, _)) = &self.instance
        {
            let mut draft = Tuning::of(config);
            draft.mangohud = self.mangohud;
            draft.game_height = self.library.game_height.get(&config.name).copied();
            draft.game_screen = self.library.game_screen;
            draft.java_choices = self.java_choices();
            self.tuning = Some(draft);
        }
    }

    fn activate(&mut self, id: FocusId) -> Vec<Cmd> {
        if !self.is_available(id) {
            return Vec::new();
        }
        if let Some(modal) = self.modal.clone() {
            return self.answer(&modal, id);
        }
        if self.locked(id) {
            return self.start_login();
        }
        if self.screen() == Screen::Advanced
            && let Some(opt) = ids::option(id).filter(|o| o.is_typed())
        {
            // A on a typed row opens „Opcje uruchamiania” on its field, with the draft's values.
            if let Some(tuning) = &self.tuning {
                self.library.launch_form =
                    library::LaunchForm::of(&tuning.extra_jvm_args, &tuning.env, &tuning.wrapper);
            }
            let cmds = self.push(Screen::Library(Page::LaunchOpts));
            self.focus_root_on(match opt {
                crate::tuning::Opt::Env => library::ids::LAUNCH_ENV,
                crate::tuning::Opt::Wrapper => library::ids::LAUNCH_WRAPPER,
                _ => library::ids::LAUNCH_JVM,
            });
            return cmds;
        }
        if self.screen() == Screen::Advanced
            && let Some(opt) = ids::option(id)
        {
            // A on a tuning row puts that row's default back, and no other's.
            if let Some(tuning) = &mut self.tuning {
                tuning.restore(opt);
            }
            return Vec::new();
        }
        match (self.screen(), id) {
            (_, ids::BACK) => self.back(),
            (Screen::Home | Screen::Settings | Screen::Busy, ids::QUIT) => self.ask_quit(),
            (Screen::FirstStart, ids::LANG_PL) => self.choose_language(Lang::Pl),
            (Screen::FirstStart, ids::LANG_EN) => self.choose_language(Lang::En),
            (Screen::FirstStart, ids::SETUP_STEAM_ADD) => {
                let mut cmds = self.setup_next();
                cmds.extend(self.add_to_steam());
                cmds
            }
            (Screen::FirstStart, ids::SETUP_STEAM_LATER) => self.setup_next(),
            // „Nie pytaj ponownie”: answered for good, as the offer's own button.
            (Screen::FirstStart, ids::SETUP_STEAM_NEVER) => {
                self.steam_setup_done = true;
                let mut cmds = self.setup_next();
                if !cmds.iter().any(|c| matches!(c, Cmd::SaveSettings(_))) {
                    cmds.push(Cmd::SaveSettings(self.settings()));
                }
                cmds
            }
            (Screen::FirstStart, ids::SETUP_SIGN_IN) => self.start_login(),
            (Screen::FirstStart, ids::SETUP_SKIP) => {
                let mut cmds = self.cancel_setup_login();
                cmds.extend(self.finish_first_start());
                cmds
            }
            (Screen::FirstStart, ids::SETUP_DONE) => self.finish_first_start(),
            (Screen::FirstStart, library::ids::VR_SUPPORT) => {
                let on = !self.library.vr_support;
                self.setup_vr(on)
            }
            (Screen::FirstStart, ids::SETUP_NEXT) => self.setup_next(),
            (Screen::FirstStart, ids::SETUP_VR_SKIP) => {
                let mut cmds = if self.library.vr_support
                    && self.setup.as_ref().is_some_and(|s| s.vr_before.is_some())
                {
                    self.setup_vr(false)
                } else {
                    Vec::new()
                };
                cmds.extend(self.setup_next());
                cmds
            }
            (Screen::Advanced, ids::ADV_JAVA) => {
                if self.java_check {
                    Vec::new()
                } else {
                    vec![Cmd::UpdateJava]
                }
            }
            // „Zrzuty ekranu” of the game Zaawansowane is about.
            (Screen::Advanced, ids::ADV_SHOTS) => {
                if let Some((config, ..)) = &self.instance {
                    self.library.shots_game = config.name.clone();
                    return self.push(Screen::Library(Page::Screenshots));
                }
                Vec::new()
            }
            (Screen::Advanced, ids::ADV_LOGS) => {
                self.log_open = true;
                self.list_logs = true;
                self.log_files.clear();
                self.log_at = 0;
                self.game_log_lines = None;
                self.focus.replace_root(self.layer_for(Screen::Advanced));
                Vec::new()
            }
            (Screen::Advanced, ids::LOG_PREV | ids::LOG_NEXT) if self.log_open => {
                let n = self.log_files.len();
                if n > 1 {
                    self.log_at = match id {
                        ids::LOG_NEXT => (self.log_at + 1) % n,
                        _ => (self.log_at + n - 1) % n,
                    };
                    self.read_log = true;
                }
                Vec::new()
            }
            (Screen::Advanced, ids::LOG_FOLDER) if self.log_open => {
                self.open_log_folder = true;
                Vec::new()
            }
            (Screen::Advanced, ids::ADV_REPAIR) => {
                if !self.repairing {
                    self.open_modal(Modal::ConfirmRepair);
                }
                Vec::new()
            }
            (Screen::Advanced, ids::ADV_VERSION) => {
                if self.reset_offered && !self.resetting {
                    self.open_modal(Modal::ConfirmRestoreVersions);
                }
                Vec::new()
            }
            (Screen::Home, ids::JAVA) => match self.hero() {
                Hero::NoGame => {
                    self.show_home_tab(HomeTab::Library);
                    Vec::new()
                }
                Hero::SignIn => self.start_login(),
                Hero::Install | Hero::Update | Hero::Repair | Hero::Play | Hero::Crashed(_) => {
                    self.play()
                }
                // The game started: A offers to end it (asked first, the focus on "Anuluj").
                Hero::Launching | Hero::Running if self.can_stop() => {
                    self.open_modal(Modal::ConfirmStopGame);
                    Vec::new()
                }
                // Nothing known yet, or already at work.
                Hero::Checking
                | Hero::Starting
                | Hero::UpdatingJava(_)
                | Hero::Installing(_)
                | Hero::Launching
                | Hero::Running => Vec::new(),
            },
            (Screen::Settings, ids::OPEN_ACCOUNT) => self.push(Screen::Account),
            // Graj's account button and Profil's „Konta”: the same list; the way back returns to the button.
            (Screen::Home, ids::ACCOUNT) if self.home_tab == HomeTab::Play => {
                self.push(Screen::Account)
            }
            (Screen::Home, ids::PROFILE_ACCOUNTS) if self.home_tab == HomeTab::Profile => {
                self.push(Screen::Account)
            }
            (Screen::Home, ids::SETTINGS) => self.push(Screen::Settings),
            (Screen::Home, ids::OPEN_PAD) => self.push(Screen::Library(Page::PadControls)),
            (Screen::Home, ids::STEAM_HINT_HIDE) => {
                self.steam_pad_hint_hidden = true;
                vec![Cmd::SaveSettings(self.settings())]
            }
            (Screen::Home, ids::CRASH_REPORT) => {
                // One press: the report is written, and the diagnostics screen, which says
                // where it went, opens on its "Zapisz raport". B comes back to this button.
                // Once written, the button only opens the screen again: one report is enough.
                self.report = self.saved_report.is_none();
                let cmds = self.push(Screen::Diagnostics);
                self.focus.top_mut().set(ids::DIAG_REPORT);
                cmds
            }
            (Screen::Login | Screen::FirstStart, ids::LOGIN_OPEN | ids::LOGIN_COPY_CODE) => {
                if let LoginView::Code { uri, user_code, .. } = &self.login {
                    // The page opens in the system's browser (Microsoft's own device-code page: the flow is the same)
                    // and the code goes to the clipboard, ready to paste there.
                    if id == ids::LOGIN_OPEN {
                        self.open_url = browser_url(uri).map(str::to_string);
                    }
                    self.copy_text = Some(user_code.trim().to_string());
                    self.copied = Some(id);
                }
                Vec::new()
            }
            (Screen::Login | Screen::FirstStart, ids::LOGIN_STEP) => match self.login_step() {
                Some(NextStep::OpenAdvanced) => self.push(Screen::Advanced),
                // A new code, a new sign-in and "try again" are all a new sign-in here.
                Some(NextStep::Retry | NextStep::SignIn | NextStep::NewCode) => self.start_login(),
                // `login_step` never offers the way back as a step.
                Some(NextStep::Back) | None => Vec::new(),
            },
            (Screen::Account | Screen::Home, id) if id.name == ids::ACCOUNT_ACTION.name => {
                if self.accounts.is_empty() {
                    self.start_login()
                } else {
                    self.open_modal(Modal::ConfirmLogout);
                    Vec::new()
                }
            }
            (Screen::Home, id) if id.name == ids::home_tab(0).name => {
                let tab = HomeTab::ALL[(id.index as usize).min(HomeTab::ALL.len() - 1)];
                self.show_home_tab(tab);
                Vec::new()
            }
            (Screen::Home, id)
                if id.name == library::ids::slide(0).name
                    || (self.home_tab == HomeTab::Library && library::is_tile_item(id)) =>
            {
                let effect = self.library.activate(Page::Hub, id);
                self.apply(effect)
            }
            (Screen::Account, ids::ACCOUNT_ADD) => self.start_login(),
            (Screen::Home, ids::ACCOUNT_NAME) if self.home_tab == HomeTab::Profile => {
                self.open_modal(Modal::Qr(QrPage::NameChange));
                Vec::new()
            }
            // „Dodaj serwer” of a linking method: the existing game chooser, with that server to add.
            (Screen::Home, id)
                if self.home_tab == HomeTab::Profile
                    && id.name == ids::account_link_server(0).name =>
            {
                let Some(server) = crate::ui::screens::account::LINK_METHODS
                    .get(id.index as usize)
                    .and_then(|m| m.server.as_ref())
                else {
                    return Vec::new();
                };
                let name = t(self.lang, server.name);
                let effect = self.library.send_external_server(name, server.address);
                self.apply(effect)
            }
            (Screen::Home, id)
                if self.home_tab == HomeTab::Profile && id.name == ids::account_link(0).name =>
            {
                self.open_modal(Modal::Qr(QrPage::Link(id.index as usize)));
                Vec::new()
            }
            // The device-code sign-in; the account the player signs in with gets its token.
            (Screen::Account, id) if id.name == ids::account_signin(0).name => self.start_login(),
            (Screen::Account, id) if id.name == ids::account_primary(0).name => {
                match self.accounts.get(id.index as usize) {
                    Some(a) => vec![Cmd::SetPrimary {
                        uuid: a.uuid.clone(),
                    }],
                    None => Vec::new(),
                }
            }
            (Screen::Account, id) if id.name == ids::account_remove(0).name => {
                if let Some(a) = self.accounts.get(id.index as usize) {
                    self.open_modal(Modal::ConfirmRemoveAccount {
                        uuid: a.uuid.clone(),
                        name: a.name.clone(),
                    });
                }
                Vec::new()
            }
            // Konto's and Profil's „Skórka” (Graj has none: the account and the skin are Profil's).
            (Screen::Account, library::ids::OPEN_SKINS) => self.push(Screen::Library(Page::Skins)),
            (Screen::Home, library::ids::OPEN_SKINS) if self.home_tab == HomeTab::Profile => {
                self.push(Screen::Library(Page::Skins))
            }
            (Screen::Library(page), id) if self.library.field(page, id).is_some() => {
                match self.source {
                    // A physical Enter: the field's own Enter; that player never sees the keys.
                    Some(Device::Keyboard) => {
                        let effect = self.library.submit(page, id);
                        self.apply(effect)
                    }
                    // A click on a desktop only focuses the field while the keyboard was the last thing used besides
                    // the pointer (it types there); with no keyboard used (the Deck's desktop by touch), or on a
                    // second tap on the field the pointer focused, the on-screen keyboard opens (audit item 26).
                    Some(Device::Mouse)
                        if !self.gaming_mode
                            && self.last_key_or_pad == Some(Device::Keyboard)
                            && !self.tap_again =>
                    {
                        Vec::new()
                    }
                    _ => {
                        self.osk = Some((id, crate::osk::Keyboard::default()));
                        Vec::new()
                    }
                }
            }
            (Screen::Library(page), id) => {
                let effect = self.library.activate(page, id);
                self.apply(effect)
            }
            (Screen::Home, id) if self.home_tab.page().is_some() => {
                let page = self.home_tab.page().unwrap_or(Page::Servers);
                let effect = self.library.activate(page, id);
                self.apply(effect)
            }
            (Screen::Settings, id) if library::is_support_switch(id) => {
                let effect = self.library.activate(Page::Hub, id);
                self.apply(effect)
            }
            (Screen::Settings, ids::LANGUAGE) => self.switch_language(),
            (Screen::Settings, ids::OPEN_STEAM) => self.push(Screen::Steam),
            (Screen::Settings, ids::DISCORD) => {
                self.discord = !self.discord;
                vec![Cmd::SaveSettings(self.settings())]
            }
            (Screen::Steam, ids::STEAM_ADD | ids::STEAM_RETRY) => self.add_to_steam(),
            (Screen::Steam, ids::STEAM_DONE) => self.pop(),
            (Screen::Steam, ids::STEAM_DIAG) => self.push(Screen::Diagnostics),
            (Screen::Settings, ids::OPEN_ADVANCED) => self.push(Screen::Advanced),
            (Screen::Settings, ids::OPEN_DIAGNOSTICS) => self.push(Screen::Diagnostics),
            (Screen::Updates, ids::OPEN_ABOUT) => self.push(Screen::About),
            (Screen::Settings, ids::OPEN_UPDATES) => self.push(Screen::Updates),
            (Screen::Updates, ids::UPDATE_MODE) => self.step_update_mode(true),
            (Screen::Updates, ids::UPDATE_ACTION) => match self.update_action() {
                Some(UpdateAction::Check) if self.update.can_check() => {
                    vec![Cmd::Update(UpdateReq::Check { manual: true })]
                }
                Some(UpdateAction::Check) => Vec::new(),
                Some(UpdateAction::Install) => self.start_update(),
                Some(UpdateAction::Restart) => vec![Cmd::Update(UpdateReq::Restart)],
                None => Vec::new(),
            },
            (Screen::Diagnostics, ids::DIAG_GRID) => {
                self.grid = true;
                let mut layer = self.layer_for(Screen::Diagnostics);
                layer.set(ids::grid(0));
                self.focus.replace_root(layer);
                Vec::new()
            }
            (Screen::Diagnostics, ids::DIAG_HANDOVER) => {
                if self.handover {
                    return Vec::new();
                }
                self.handover = true;
                self.diag_status = Some(t(self.lang, Str::DiagHandoverRunning).to_string());
                self.report_dir = None;
                vec![Cmd::HandoverProbe]
            }
            (Screen::Diagnostics, ids::DIAG_REPORT) => {
                self.report = true;
                Vec::new()
            }
            (Screen::Diagnostics, ids::DIAG_REPORT_FOLDER) => {
                self.open_report_folder = true;
                Vec::new()
            }
            (Screen::Diagnostics, ids::DIAG_GAME_LOG) => {
                self.log_open = true;
                self.read_log = true;
                self.focus.replace_root(self.layer_for(Screen::Diagnostics));
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// The pre-flight's message about mods: its fixes arriving, a fix done (Play starts again) or failed.
    /// `None`: not about it.
    fn on_mod_fix(&mut self, event: &library::Event) -> Option<Vec<Cmd>> {
        match event {
            library::Event::ModFixes { instance, result } => {
                // A loader conflict is a line of the message, not a button.
                let (notes, mut fixes): (Vec<_>, Vec<_>) = (result.clone().unwrap_or_default())
                    .into_iter()
                    .partition(|f| matches!(f, library::ModFix::LoaderConflict(_)));
                let notes: Vec<library::Text> = (notes.into_iter())
                    .filter_map(|f| match f {
                        library::ModFix::LoaderConflict(t) => Some(t),
                        _ => None,
                    })
                    .collect();
                fixes.truncate(ids::MODAL_FIX.len());
                if let Some(Modal::Mods(b)) = &self.modal
                    && &b.instance == instance
                {
                    let mut b = b.clone();
                    b.fixes = Some(fixes);
                    b.notes = notes;
                    self.open_modal(Modal::Mods(b));
                } else if self.modal.is_none() && self.crashed.is_some() && !fixes.is_empty() {
                    // The first start after a change failed: Home proposes the way back, on the pad.
                    self.open_modal(Modal::Mods(ModsBlock {
                        instance: instance.clone(),
                        findings: Vec::new(),
                        fixes: Some(fixes),
                        notes,
                    }));
                }
                Some(Vec::new())
            }
            library::Event::Answer(library::Act::FixMods { instance, .. }, outcome) => {
                let instance = instance.clone();
                let _ = self.library.on_event(event.clone(), None, ids::MODAL_BACK);
                // Offered after an install on Mody: done, nothing starts.
                if self.fix_without_play.take().as_ref() == Some(&instance) {
                    match outcome {
                        library::Outcome::Failed(why) => {
                            self.show_toast_as(ToastKind::Error, why.clone())
                        }
                        _ => self.show_toast(t(self.lang, Str::LibVersionSet).to_string()),
                    }
                    return Some(vec![Cmd::Refresh]);
                }
                Some(match outcome {
                    library::Outcome::Failed(why) => {
                        self.show_toast_as(ToastKind::Error, why.clone());
                        Vec::new()
                    }
                    library::Outcome::Note(note) => {
                        self.show_toast(note.clone());
                        self.play_instance(instance)
                    }
                    _ => self.play_instance(instance),
                })
            }
            _ => None,
        }
    }

    /// A button of the open message was chosen.
    fn answer(&mut self, modal: &Modal, id: FocusId) -> Vec<Cmd> {
        // Whether the worlds come along switches in place, as what to keep does.
        if let Some(Modal::Library(
            library::Confirm::Duplicate { worlds, .. } | library::Confirm::Export { worlds, .. },
        )) = &mut self.modal
            && id == ids::MODAL_KEEP_WORLDS
        {
            *worlds = !*worlds;
            return Vec::new();
        }
        // What to keep switches in place: the question stays open, the focus where it is.
        if let Some(Modal::Library(library::Confirm::RemoveInstance {
            keep_worlds,
            keep_servers,
            ..
        })) = &mut self.modal
        {
            match id {
                ids::MODAL_KEEP_WORLDS => {
                    *keep_worlds = !*keep_worlds;
                    return Vec::new();
                }
                ids::MODAL_KEEP_SERVERS => {
                    *keep_servers = !*keep_servers;
                    return Vec::new();
                }
                _ => {}
            }
        }
        // The question as it stands now (the keeps switched since it opened).
        let modal = &self.modal.clone().unwrap_or_else(|| modal.clone());
        let retry = std::mem::replace(&mut self.retry, Retry::Nothing);
        self.close_modal();
        match (modal, id) {
            (Modal::Failure(f), ids::MODAL_STEP) => match i18n::failure_text(self.lang, f).1 {
                NextStep::Retry => match retry {
                    Retry::Send(Cmd::Play { instance }) => self.play_instance(instance),
                    Retry::Send(Cmd::JoinServer { instance, address }) => {
                        self.start_play(instance, Some(address))
                    }
                    Retry::Send(c @ (Cmd::PlayLan { .. } | Cmd::JoinLan { .. })) => {
                        self.play_lan(c)
                    }
                    Retry::Send(cmd) => vec![cmd],
                    Retry::Nothing => Vec::new(),
                },
                NextStep::SignIn | NextStep::NewCode => self.start_login(),
                NextStep::OpenAdvanced => {
                    if self.screen() != Screen::Advanced {
                        self.push(Screen::Advanced);
                    }
                    Vec::new()
                }
                NextStep::Back => Vec::new(),
            },
            (Modal::ConfirmLogout, ids::MODAL_YES) => vec![Cmd::Logout],
            (Modal::ConfirmRemoveAccount { uuid, .. }, ids::MODAL_YES) => {
                // Gone from the list at once (the backend's list follows), and the focus goes
                // to a safe place, never to the next card's „Usuń” that moved up under it.
                self.accounts.retain(|a| a.uuid != *uuid);
                if self.screen() == Screen::Account {
                    self.focus_root_on(
                        self.account_landing()
                            .unwrap_or_else(|| self.layer_for(Screen::Account).current()),
                    );
                }
                vec![Cmd::RemoveAccount { uuid: uuid.clone() }]
            }
            (Modal::ConfirmRepair, ids::MODAL_YES) => vec![Cmd::Repair],
            (Modal::ConfirmRestoreVersions, ids::MODAL_YES) => vec![Cmd::RestoreVersions],
            (Modal::Library(confirm), ids::MODAL_YES) => {
                self.library.confirmed(confirm);
                Vec::new()
            }
            (Modal::Library(confirm), ids::MODAL_ALT) => {
                self.library.confirmed_alt(confirm);
                Vec::new()
            }
            (Modal::VersionPick, id) if id.name == library::ids::pick_version(0).name => {
                self.library.choose_new_game_version(id.index as usize);
                Vec::new()
            }
            (Modal::Card(menu), id) if ids::MODAL_ITEM.contains(&id) => {
                let at = ids::MODAL_ITEM.iter().position(|f| *f == id).unwrap_or(0);
                match menu.items.get(at) {
                    Some(item) => {
                        let effect = self.library.card_chosen(menu, *item);
                        self.apply(effect)
                    }
                    None => Vec::new(),
                }
            }
            (Modal::OfferSteam, ids::MODAL_YES) => self.add_to_steam(),
            // „Nie pytaj ponownie”: the offer counts as answered on this device for good (kept in
            // `launcher.toml`, which updates leave alone); Ustawienia → Dodaj do Steam stays.
            (Modal::OfferSteam, ids::MODAL_ALT) => {
                self.steam_setup_done = true;
                vec![Cmd::SaveSettings(self.settings())]
            }
            (Modal::UpdateOffer, ids::MODAL_YES) => self.start_update(),
            (Modal::UpdateOffer, ids::MODAL_NO) => {
                self.update.postponed = self.update.offer.as_ref().map(|o| o.version.clone());
                Vec::new()
            }
            (Modal::UpdateReady, ids::MODAL_YES) => vec![Cmd::Update(UpdateReq::Restart)],
            (Modal::ConfirmStopGame, ids::MODAL_YES) if self.can_stop() => {
                self.stopping = true;
                vec![Cmd::StopGame]
            }
            (Modal::Mods(b), id) if ids::MODAL_FIX.contains(&id) => {
                let at = ids::MODAL_FIX.iter().position(|f| *f == id).unwrap_or(0);
                if let Some(fix) = b.fixes.as_ref().and_then(|f| f.get(at)) {
                    self.library.ask_act(library::Act::FixMods {
                        instance: b.instance.clone(),
                        fix: fix.clone(),
                    });
                    self.show_toast(t(self.lang, Str::ModsFixing).to_string());
                }
                Vec::new()
            }
            (Modal::Missing(_), ids::MODAL_COPY) | (Modal::Failure(_), ids::MODAL_COPY) => {
                self.report = true;
                self.copy_report = true;
                Vec::new()
            }
            (Modal::ConfirmSteamRestart, ids::MODAL_YES) => {
                vec![Cmd::SteamApply { restart: true }]
            }
            _ => Vec::new(),
        }
    }

    /// Aktualizacje's button: restart after an install, install an offer this copy can install, else check
    /// (`None` while it works, or where nothing can be checked).
    pub fn update_action(&self) -> Option<UpdateAction> {
        let u = &self.update;
        if u.installed.is_some() {
            return Some(UpdateAction::Restart);
        }
        if u.can_install() && u.status == UpdateStatus::Available && u.offer.is_some() {
            return Some(UpdateAction::Install);
        }
        // Kept while a check or a download runs (A does nothing then), so the focus never loses its row.
        matches!(
            u.kind,
            Some(
                pgl_update::InstallKind::Own
                    | pgl_update::InstallKind::Package
                    | pgl_update::InstallKind::Flatpak
            )
        )
        .then_some(UpdateAction::Check)
    }

    /// The mode's next (or previous) value, saved and told to the worker.
    fn step_update_mode(&mut self, forward: bool) -> Vec<Cmd> {
        use pgl_update::Mode;
        let order = [Mode::Ask, Mode::Auto, Mode::Manual];
        let at = order
            .iter()
            .position(|m| *m == self.update.mode)
            .unwrap_or(0);
        let next = if forward {
            at + 1
        } else {
            at + order.len() - 1
        } % order.len();
        self.update.mode = order[next];
        self.update_prefs()
    }

    fn update_prefs(&mut self) -> Vec<Cmd> {
        self.refocus_updates();
        vec![
            Cmd::SaveSettings(self.settings()),
            Cmd::Update(UpdateReq::Prefs {
                mode: self.update.mode,
                channel: self.update.channel,
            }),
        ]
    }

    /// The screen's rows follow its button (there, gone, another label); the focus stays where it can.
    fn refocus_updates(&mut self) {
        if self.screen() == Screen::Updates && self.modal.is_none() {
            let at = self.focus.current();
            let mut layer = self.layer_for(Screen::Updates);
            if self.rows_for(Screen::Updates).concat().contains(&at) {
                layer.set(at);
            }
            self.focus.replace_root(layer);
        }
    }

    /// „Aktualizuj”: never while a game runs or starts.
    fn start_update(&mut self) -> Vec<Cmd> {
        if self.game_running || self.starting {
            self.show_toast(t(self.lang, Str::GameBusy).to_string());
            return Vec::new();
        }
        self.update.status = UpdateStatus::Downloading(0);
        self.refocus_updates();
        vec![Cmd::Update(UpdateReq::Install)]
    }

    fn on_update(&mut self, event: crate::update::Event) -> Vec<Cmd> {
        if let Some(version) = self.update.on_event(event) {
            let text = i18n::fill(t(self.lang, Str::UpdateAutoDone), &[&version]);
            self.show_toast(text);
        }
        self.refocus_updates();
        Vec::new()
    }

    /// Opens an update's message once the moment is quiet: no other message, no game starting or running, and
    /// (for an offer or a rollback) on Home, where nothing the player is doing is interrupted.
    fn prompt_update(&mut self) {
        let Some(prompt) = self.update.prompt.clone() else {
            return;
        };
        // Nothing opens over the first start's setup: the prompt waits for its end.
        if self.modal.is_some()
            || self.game_running
            || self.starting
            || self.osk.is_some()
            || self.screen() == Screen::FirstStart
        {
            return;
        }
        let here = match prompt {
            Prompt::Ready | Prompt::PortalRefused => true,
            Prompt::Offer | Prompt::RolledBack { .. } | Prompt::SwapFailed { .. } => {
                self.screen() == Screen::Home
            }
        };
        if !here {
            return;
        }
        self.update.prompt = None;
        match prompt {
            Prompt::Offer => self.open_modal(Modal::UpdateOffer),
            Prompt::Ready => self.open_modal(Modal::UpdateReady),
            Prompt::PortalRefused => {
                let text = if self.gaming_mode {
                    Str::UpdateFailPortal
                } else {
                    Str::UpdateFailPortalDesktop
                };
                self.open_modal(Modal::Info(t(self.lang, text).to_string()))
            }
            Prompt::RolledBack { bad, restored } => {
                let text = i18n::fill(t(self.lang, Str::UpdateRolledBack), &[&bad, &restored]);
                self.open_modal(Modal::Info(text));
            }
            Prompt::SwapFailed { version } => {
                let text = i18n::fill(t(self.lang, Str::UpdateSwapFailed), &[&version]);
                self.open_modal(Modal::Info(text));
            }
        }
    }

    /// The first start's setup ([`Screen::FirstStart`]) over Home, from step `at` (the furthest one reached; the
    /// language's button of the language shown so far, the system's guess, focused there). Which steps it shows is
    /// settled once the start is known ([`AppState::settle_first_start`]); until then the language and the account.
    pub fn begin_first_start(&mut self, at: SetupStep) {
        self.setup = Some(Setup {
            at,
            reached: at,
            steam: false,
            vr: false,
            account: !self.fixed_player,
            signed_in: None,
            vr_before: None,
        });
        self.setup_ran = true;
        self.open(Screen::FirstStart);
        self.settle_first_start();
    }

    /// Which steps the setup shows, now that the app knows how it was started: Steam's where its offer would be made
    /// (a desktop start, not in gaming mode, the offer not answered), VR's where VR can run ([`Self::vr_possible`]),
    /// the account's unless the build has its own player. Called once by the app after it set the start (`steam_start`, `gaming_mode`, `fixed_player`), before
    /// anything is drawn: the count („Krok 1 z 3”) never changes under the player, but for an account already signed
    /// in that the backend names at the start (its step then goes). The setup stands on the first shown step from
    /// where it was.
    pub fn settle_first_start(&mut self) {
        let steam = self.offers_steam();
        let vr = self.vr_possible;
        let account = !self.fixed_player;
        let Some(setup) = &mut self.setup else {
            return;
        };
        setup.steam = steam;
        setup.vr = vr;
        setup.account = account;
        let reached = setup.reached;
        let steps = setup.steps();
        // The first shown from the furthest step reached, else the last shown (the language is always one).
        let shown = (steps.iter().copied())
            .find(|s| *s >= reached)
            .unwrap_or(steps[steps.len() - 1]);
        setup.at = shown;
        if self.screen() == Screen::FirstStart {
            self.focus.replace_root(self.layer_for(Screen::FirstStart));
        }
    }

    /// The setup as it stands (the step shown, its number and the count), `None` without one.
    pub fn setup(&self) -> Option<&Setup> {
        self.setup.as_ref()
    }

    /// The setup's step on screen; the language's for the screen opened without a setup (a layout test's).
    fn setup_at(&self) -> SetupStep {
        self.setup.as_ref().map_or(SetupStep::Language, |s| s.at)
    }

    /// The setup's account step is the screen on top: the sign-in runs in it, as on the sign-in screen.
    fn signs_in_on_setup(&self) -> bool {
        self.screen() == Screen::FirstStart && self.setup_at() == SetupStep::Account
    }

    /// The sign-in screen, or the setup's account step, is on top: a code, a failure or the end of a sign-in is shown
    /// there, not on a sign-in screen opened over it.
    fn signs_in_here(&self) -> bool {
        self.screen() == Screen::Login || self.signs_in_on_setup()
    }

    /// The focus rows of the setup's step on screen. „Wstecz” first where there is a step before (review item 18),
    /// then the step's answers, the recommended one first.
    fn setup_rows(&self) -> Vec<Vec<FocusId>> {
        let row = match self.setup_at() {
            SetupStep::Language => vec![ids::LANG_PL, ids::LANG_EN],
            SetupStep::Steam => vec![
                ids::BACK,
                ids::SETUP_STEAM_ADD,
                ids::SETUP_STEAM_LATER,
                ids::SETUP_STEAM_NEVER,
            ],
            // The switch on a row of its own above the answers (Ustawienia's own tile).
            SetupStep::Vr => {
                return vec![
                    vec![library::ids::VR_SUPPORT],
                    vec![ids::BACK, ids::SETUP_NEXT, ids::SETUP_VR_SKIP],
                ];
            }
            SetupStep::Account if self.setup.as_ref().is_some_and(|s| s.signed_in.is_some()) => {
                vec![ids::BACK, ids::SETUP_DONE]
            }
            SetupStep::Account => {
                let login: &[FocusId] = match &self.login {
                    LoginView::Idle => &[ids::SETUP_SIGN_IN],
                    _ if self.login_step().is_some() => &[ids::LOGIN_STEP],
                    _ if self.login_copies() => &[ids::LOGIN_OPEN, ids::LOGIN_COPY_CODE],
                    _ => &[],
                };
                std::iter::once(ids::BACK)
                    .chain(login.iter().copied())
                    .chain([ids::SETUP_SKIP])
                    .collect()
            }
        };
        // A sign-in with nothing to press: the focus rests on what is shown, above the buttons.
        if self.setup_at() == SetupStep::Account && self.login_rests() {
            return vec![vec![ids::LOGIN_REST], row];
        }
        vec![row]
    }

    /// The buttons of the setup's step on screen, in order: its last focus row (the VR step's switch and a resting
    /// sign-in's [`ids::LOGIN_REST`] stand in a row above them).
    pub fn setup_buttons(&self) -> Vec<FocusId> {
        self.setup_rows().pop().unwrap_or_default()
    }

    /// Where the setup's step starts its focus: the recommended answer (the language shown so far, „Dodaj”,
    /// „Zaloguj się”, the browser's button by a code, a failed sign-in's next step, „Gotowe – Graj”). A sign-in under
    /// way with nothing to press for it (a code in gaming mode, the wait for one) rests on what is shown
    /// ([`ids::LOGIN_REST`]): an A pressed by mistake neither calls the sign-in off nor skips it.
    fn setup_landing(&self) -> FocusId {
        let row = self.setup_buttons();
        match self.setup_at() {
            SetupStep::Language => match self.lang {
                Lang::Pl => ids::LANG_PL,
                Lang::En => ids::LANG_EN,
            },
            SetupStep::Account if self.login_rests() => ids::LOGIN_REST,
            // Never „Pomiń” by default while a sign-in is shown.
            SetupStep::Account
                if self.login != LoginView::Idle
                    && !row
                        .iter()
                        .any(|id| matches!(*id, ids::LOGIN_OPEN | ids::LOGIN_STEP)) =>
            {
                ids::BACK
            }
            _ => (row.iter().copied())
                .find(|id| *id != ids::BACK)
                .unwrap_or(ids::BACK),
        }
    }

    /// Goes to the setup's step `to` (shown at once, focused on its recommended answer). The furthest step reached is
    /// saved, so a quit resumes there.
    fn setup_go(&mut self, to: SetupStep) -> Vec<Cmd> {
        let Some(setup) = &mut self.setup else {
            return Vec::new();
        };
        setup.at = to;
        let further = to > setup.reached;
        setup.reached = setup.reached.max(to);
        if self.screen() == Screen::FirstStart {
            self.focus.replace_root(self.layer_for(Screen::FirstStart));
        }
        if further {
            vec![Cmd::SaveSettings(self.settings())]
        } else {
            Vec::new()
        }
    }

    /// The VR step's switch: Ustawienia's „Wsparcie VR” (the same setting, saved, the Library's VR section with it),
    /// and, the first start's own, the VR pack's game set at once when it goes on (installed first where it is not:
    /// set as soon as it is listed), the game set before put back when it goes off again.
    fn setup_vr(&mut self, on: bool) -> Vec<Cmd> {
        let Some(setup) = &mut self.setup else {
            return Vec::new();
        };
        if on {
            setup
                .vr_before
                .get_or_insert_with(|| self.library.favourite.clone());
            self.library.set_vr_support(true);
            let signed_in = self.fixed_player || !self.accounts.is_empty();
            self.library.set_vr_pack(signed_in);
        } else {
            let before = setup.vr_before.take();
            self.library.unset_vr_pack(before);
            self.library.set_vr_support(false);
        }
        self.apply(library::Effect::Switched)
    }

    /// Whether `id` is a support switch on the screen on top: Ustawienia's, or the first start's VR step's
    /// „Wsparcie VR” (its A says Włącz / Wyłącz as there).
    fn shows_support_switch(&self, id: FocusId) -> bool {
        match self.screen() {
            Screen::Settings => library::is_support_switch(id),
            Screen::FirstStart => id == library::ids::VR_SUPPORT,
            _ => false,
        }
    }

    /// The setup's next shown step, or its end after the last.
    fn setup_next(&mut self) -> Vec<Cmd> {
        let next = (self.setup.as_ref()).and_then(|s| s.steps().into_iter().find(|n| *n > s.at));
        match next {
            Some(next) => self.setup_go(next),
            None => self.finish_first_start(),
        }
    }

    /// B on the setup: a sign-in under way is called off (the account step's intro again), else the step before
    /// (nothing on the first).
    fn setup_back(&mut self) -> Vec<Cmd> {
        if self.signs_in_on_setup() && self.login != LoginView::Idle {
            let cmds = self.cancel_setup_login();
            self.focus.replace_root(self.layer_for(Screen::FirstStart));
            return cmds;
        }
        let before =
            (self.setup.as_ref()).and_then(|s| s.steps().into_iter().rev().find(|b| *b < s.at));
        match before {
            Some(before) => self.setup_go(before),
            None => Vec::new(),
        }
    }

    /// A sign-in under way on the account step is called off (Skip, B).
    fn cancel_setup_login(&mut self) -> Vec<Cmd> {
        if self.signs_in_on_setup() && self.login != LoginView::Idle {
            self.login = LoginView::Idle;
            self.copied = None;
            vec![Cmd::CancelLogin]
        } else {
            Vec::new()
        }
    }

    /// The setup's end („Gotowe – Graj”, „Pomiń”, the last step answered): saved as finished, never shown again, and
    /// Home's Graj under it.
    fn finish_first_start(&mut self) -> Vec<Cmd> {
        if self.setup.take().is_none() {
            return Vec::new();
        }
        let mut cmds = Vec::new();
        if self.screen() == Screen::FirstStart {
            cmds.extend(self.pop());
        }
        if self.screen() == Screen::Home && self.home_tab != HomeTab::Play {
            self.show_home_tab(HomeTab::Play);
        }
        cmds.push(Cmd::SaveSettings(self.settings()));
        cmds
    }

    /// „Polski” or „English” on the setup's language step: the whole launcher speaks it at once, and the setup goes
    /// on to its next step (saved: the language is never asked again).
    fn choose_language(&mut self, lang: Lang) -> Vec<Cmd> {
        self.lang = lang;
        let mut cmds = self.setup_next();
        // The last step: its end saved it; else the language is saved with the next step reached (or, gone back to
        // it, here).
        if !cmds.iter().any(|c| matches!(c, Cmd::SaveSettings(_))) {
            cmds.push(Cmd::SaveSettings(self.settings()));
        }
        cmds
    }

    fn switch_language(&mut self) -> Vec<Cmd> {
        self.lang = match self.lang {
            Lang::Pl => Lang::En,
            Lang::En => Lang::Pl,
        };
        vec![Cmd::SaveSettings(self.settings())]
    }

    /// Whether a Play was sent and has not started a game or failed yet.
    pub fn play_pending(&self) -> bool {
        self.starting
    }

    /// Why a write of the library must not run now (`None`: it may): the game runs or a Play is
    /// on its way (`backend_game` is the backend's own word on the game), or, for removing a game,
    /// a repair, a Java update or a versions reset of the backend works on the files it would take.
    pub fn library_write_refused(&self, act: &library::Act, backend_game: bool) -> Option<Str> {
        if !act.writes_game_files() {
            return None;
        }
        // A ready pack brought up to date is the Play's own first step (`starting` is that Play).
        let ours = matches!(act, library::Act::SyncPack { .. });
        if self.game_running || (self.starting && !ours) || backend_game {
            return Some(Str::GameBusy);
        }
        let job = self.repairing || self.java_check || self.resetting;
        // A pack's move by itself switches the game's version: never under a repair, a Java update or a reset.
        let waits = matches!(
            act,
            library::Act::RemoveInstance { .. } | library::Act::MovePack { .. }
        );
        (job && waits).then_some(Str::LibJobBusy)
    }

    /// The shell sent a write to the game's files (answered later as `Event::Answer`).
    pub fn library_write_started(&mut self) {
        self.library_writes += 1;
    }

    /// The set game (the favourite, which Graj starts) changes only by the player's own act: „Wybierz” or the star
    /// (saved where they happen), or a game the player made current (`LibraryState::made_current`: a Play of it, a
    /// game made or installed, a player's copy of the set game), saved here once it is listed, so Home's Play starts
    /// it after a restart too. A page or a row choosing a game to show it (Serwery's and Światy's rows, Edytuj's
    /// pages, „Stwórz własną grę”, the packs browser, the chooser „Gra”, a removed game's fallback) never moves it.
    fn follow_current(&mut self) -> Vec<Cmd> {
        let Some(made) = self.library.made_current.clone() else {
            return Vec::new();
        };
        // Not listed yet (a game just made): saved once it is.
        if self.library.instance_of(&made).is_none() {
            return Vec::new();
        }
        self.library.made_current = None;
        if self.library.favourite.as_deref() == Some(made.as_str()) {
            return Vec::new();
        }
        self.library.favourite = Some(made);
        vec![Cmd::SaveSettings(self.settings())]
    }

    /// Asks the backend to play what Home's tile names.
    fn play(&mut self) -> Vec<Cmd> {
        self.play_instance(self.home_target.clone())
    }

    /// Asks the backend to play `instance` (Home's tile, Moje gry's Graj, a failed Play tried
    /// again). Until it answers (it signs in first, which takes a moment on a slow network) the
    /// tile says so, and takes no second A. The tile's game follows the backend's `Target`, sent
    /// once the Play is under way: a Play refused here leaves the tile as it was.
    fn play_instance(&mut self, instance: String) -> Vec<Cmd> {
        self.start_play(instance, None)
    }

    /// [`Self::play_instance`], straight into `server` when there is one („Dołącz” on a server of Serwery): the
    /// same refusals, waits and pack sync as any Play, then [`Cmd::JoinServer`] in place of [`Cmd::Play`].
    fn start_play(&mut self, instance: String, server: Option<String>) -> Vec<Cmd> {
        // A pack moving to its newer Minecraft version by itself (the only write out): the Play waits for it, the
        // tile already starting, and goes on when it answers.
        if self.library_writes == 1
            && self.library.moving.is_some()
            && !self.starting
            && !self.game_running
        {
            self.clear_crash();
            self.starting = true;
            self.offline_play = false;
            self.play_after_move = Some((instance, server));
            return Vec::new();
        }
        // A backup or an install still changes the game's files: the game must not start on
        // them half done.
        if self.library_writes > 0 {
            self.show_toast_as(ToastKind::Warning, t(self.lang, Str::LibWritesBusy));
            return Vec::new();
        }
        // One Play at a time (a slider card's A while the tile is starting or the game runs).
        if self.starting || self.game_running {
            return Vec::new();
        }
        // A new start: what the last game did is no longer what the tile is about.
        self.clear_crash();
        self.starting = true;
        self.offline_play = false;
        // A ready pack's game is brought to the pack's tested set first (ready packs update by
        // themselves); the Play is sent once that answers (`Effect::PackSynced`).
        if self.library.sync_pack(&instance) {
            self.join_after_sync = server;
            return Vec::new();
        }
        let cmd = play_cmd(instance, server);
        self.last_play = Some(cmd.clone());
        vec![cmd]
    }

    /// A LAN Play (alpha8: `Cmd::PlayLan` „Otwórz na LAN” on a world, `Cmd::JoinLan` a LAN game on Serwery), with
    /// [`Self::play_instance`]'s refusals. No pack sync: only pre-1.3 games play on the LAN this way, and no ready pack
    /// is one.
    fn play_lan(&mut self, cmd: Cmd) -> Vec<Cmd> {
        if self.library_writes > 0 {
            self.show_toast_as(ToastKind::Warning, t(self.lang, Str::LibWritesBusy));
            return Vec::new();
        }
        if self.starting || self.game_running {
            return Vec::new();
        }
        self.clear_crash();
        self.starting = true;
        self.offline_play = false;
        self.last_play = Some(cmd.clone());
        vec![cmd]
    }

    /// Opens the sign-in screen (unless it is open) and asks for a code.
    fn start_login(&mut self) -> Vec<Cmd> {
        if self.fixed_player {
            return Vec::new();
        }
        if !self.signs_in_here() {
            self.push(Screen::Login);
        }
        self.login = LoginView::Starting;
        // The focus rests on the waiting card: a second A does nothing.
        if self.signs_in_here() {
            self.focus.replace_root(self.layer_for(self.screen()));
        }
        vec![Cmd::StartLogin]
    }

    // ---- screens and messages ----

    fn push(&mut self, screen: Screen) -> Vec<Cmd> {
        self.came_from.push(self.focus.root().current());
        self.screens.push(screen);
        let mut layer = self.layer_for(screen);
        if screen == Screen::Advanced && self.reset_offered && !self.lacks.version_reset {
            // The message that sent the player here spoke of this row.
            layer.set(ids::ADV_VERSION);
        }
        // „Ikona” opens on the colour the game wears (a picture: on the upload's row).
        if screen == Screen::Library(Page::Logo)
            && let Some(inst) = self.library.instance_of(&self.library.instance)
        {
            let worn = library::worn_colour(&inst.id, &inst.icon);
            match worn.and_then(|c| crate::theme::ICON_COLOURS.iter().position(|s| s == c)) {
                Some(at) => {
                    layer.set(library::ids::logo(at));
                }
                None => {
                    layer.set(library::ids::LOGO_UPLOAD);
                }
            }
        }
        self.focus.replace_root(layer);
        self.sync_draft();
        if let Screen::Library(page) = screen {
            self.library.open(page);
            // Serwery lists the LAN games of a pre-1.3 game (alpha8): the backend's one listener starts with it.
            if page == crate::library::Page::Servers && self.library.lan_support {
                return vec![Cmd::LanWatch];
            }
        }
        // „Java gry” offers the system's Javas: found once, when Zaawansowane first opens (not by the dev build).
        if screen == Screen::Advanced && !self.javas_asked && !self.lacks.launch_tuning {
            self.javas_asked = true;
            return vec![Cmd::FindJavas];
        }
        Vec::new()
    }

    /// Closes the top screen. Leaving Zaawansowane saves what was changed there.
    fn pop(&mut self) -> Vec<Cmd> {
        if self.screens.len() < 2 {
            return Vec::new();
        }
        let left = self.screens.pop();
        self.grid = false;
        self.close_log();
        if left == Some(Screen::Steam) {
            self.forget_steam_report();
        }
        let mut layer = self.layer_for(self.screen());
        if let Some(id) = self.came_from.pop() {
            layer.set(id);
        }
        self.focus.replace_root(layer);
        if let Screen::Library(page) = self.screen() {
            // Back on a shell page: what the page left behind changed shows.
            self.library.open(page);
        }
        if self.screen() == Screen::Home && self.home_tab == HomeTab::Library {
            // Back on Home's library: its counts follow what changed.
            self.library.open(Page::Hub);
        }
        if self.screen() == Screen::Home
            && let Some(page) = self.home_tab.page()
        {
            // Back on a page tab (from the server form): what changed shows.
            self.library.open(page);
        }
        if self.screen() == Screen::Home
            && matches!(self.home_tab, HomeTab::Play | HomeTab::Profile)
        {
            // Profil's figure shows the skin chosen meanwhile (back from Skórka).
            self.library.ask_skins();
        }
        if left == Some(Screen::Advanced) {
            self.leave_advanced()
        } else {
            Vec::new()
        }
    }

    /// The Steam screen is left: what it said about the last attempt goes; one that still
    /// runs is told as a toast when it ends.
    fn forget_steam_report(&mut self) {
        if matches!(self.steam, SteamView::Done(_)) {
            self.steam = SteamView::Idle;
        }
    }

    /// Back to Home with the Java tile focused, whatever was open. Zaawansowane, when it was
    /// open, is left like any other way: its changes are saved.
    fn go_home(&mut self) -> Vec<Cmd> {
        let saved = self.leave_advanced();
        self.forget_steam_report();
        self.screens.truncate(1);
        self.came_from.clear();
        self.grid = false;
        self.close_log();
        self.modal = None;
        self.retry = Retry::Nothing;
        self.focus.clear_modals();
        let mut layer = self.layer_for(self.screen());
        layer.set(ids::JAVA);
        self.focus.replace_root(layer);
        saved
    }

    /// The requests of the shell screens queued since the last call: the shell serves them
    /// (`library::Services::serve`) and hands the answers back as [`Msg::Library`].
    pub fn take_library_requests(&mut self) -> Vec<library::Request> {
        self.library.take_requests()
    }

    /// What a shell screen asked for.
    fn apply(&mut self, effect: library::Effect) -> Vec<Cmd> {
        use library::Effect;
        match effect {
            Effect::Nothing => Vec::new(),
            // „Pobierz ręcznie” asked again while shown (Sprawdź ponownie): its list is new, the page stays.
            Effect::Open(page) if self.screen() == Screen::Library(page) => Vec::new(),
            Effect::Open(page) => self.push(Screen::Library(page)),
            // „Opcje uruchamiania” saved: into Zaawansowane's draft (saved with it when that is left), and back there.
            Effect::LaunchOpts { jvm, env, wrapper } => {
                if let Some(tuning) = &mut self.tuning {
                    tuning.extra_jvm_args = jvm;
                    tuning.env = env;
                    tuning.wrapper = wrapper;
                }
                if self.screen() == Screen::Library(Page::LaunchOpts) {
                    return self.back();
                }
                Vec::new()
            }
            Effect::Menu(menu) => {
                self.open_modal(Modal::Card(menu));
                Vec::new()
            }
            Effect::Saved(path) => {
                let said = library_ui_fill(
                    t(self.lang, Str::LibBackupSaved),
                    &path.display().to_string(),
                );
                self.show_toast_as(ToastKind::Info, &said);
                Vec::new()
            }
            Effect::PickVersion => {
                self.open_modal(Modal::VersionPick);
                Vec::new()
            }
            Effect::Leave(page, said) => {
                self.show_toast_as(ToastKind::Info, t(self.lang, said));
                if self.screen() == Screen::Library(page) && self.modal.is_none() {
                    self.pop()
                } else {
                    Vec::new()
                }
            }
            Effect::LoaderNeeded { instance, findings } => {
                // Never over another question or a game; the fix it offers does not start the game.
                if self.modal.is_none() && !self.game_running && !self.starting {
                    self.fix_without_play = Some(instance.clone());
                    self.library.ask_fixes(instance.clone(), findings.clone());
                    self.open_modal(Modal::Mods(ModsBlock {
                        instance,
                        findings,
                        fixes: None,
                        notes: Vec::new(),
                    }));
                }
                Vec::new()
            }
            Effect::Ask(confirm) => {
                // A plan that comes late never replaces another question.
                if self.modal.is_none() {
                    self.open_modal(Modal::Library(confirm));
                }
                Vec::new()
            }
            Effect::SaveVersion {
                instance,
                version,
                fabric,
                loader,
            } => {
                self.show_toast_as(ToastKind::Info, t(self.lang, Str::LibVersionSet));
                // A NeoForge or Forge game: the loader version is that loader's, and it has no Fabric loader.
                let (fabric_loader, neoforge, forge) = match loader {
                    library::Loader::NeoForge => (None, fabric, None),
                    library::Loader::Forge => (None, None, fabric),
                    _ => (fabric, None, None),
                };
                vec![Cmd::SetVersion {
                    instance,
                    minecraft: version,
                    fabric_loader,
                    loader: loader.kind(),
                    neoforge,
                    forge,
                }]
            }
            Effect::PackMoved { moved } => {
                // A Play that waited for the move: on now (its own pack step runs first, as always).
                if let Some((waiting, server)) = self.play_after_move.take() {
                    self.starting = false;
                    return self.start_play(waiting, server);
                }
                // Home's tile reads the game again (its new version), never under a game or a Play.
                if moved && !self.game_running && !self.starting {
                    return vec![Cmd::Refresh];
                }
                Vec::new()
            }
            Effect::PackSynced { instance, failed } => {
                if failed.is_some() {
                    self.show_toast_as(ToastKind::Warning, t(self.lang, Str::LibPackSyncFailed));
                }
                let server = self.join_after_sync.take();
                // Another write slipped in meanwhile, or the Play was dropped: nothing starts.
                if !self.starting {
                    return Vec::new();
                }
                if self.library_writes > 0 {
                    self.starting = false;
                    self.show_toast_as(ToastKind::Warning, t(self.lang, Str::LibWritesBusy));
                    return Vec::new();
                }
                // On, into the server for a „Dołącz”; a failure is tried again as this start, never an earlier one.
                let cmd = play_cmd(instance, server);
                self.last_play = Some(cmd.clone());
                vec![cmd]
            }
            Effect::PlayLan { instance, world } => {
                self.home_tab = HomeTab::Play;
                let mut cmds = self.go_home();
                cmds.extend(self.play_lan(Cmd::PlayLan { instance, world }));
                cmds
            }
            Effect::JoinLan { instance, address } => {
                self.home_tab = HomeTab::Play;
                let mut cmds = self.go_home();
                cmds.extend(self.play_lan(Cmd::JoinLan { instance, address }));
                cmds
            }
            // „Dołącz” on a server: Play of the game Graj starts (the set one, whichever game's heading the server is
            // under), straight into it.
            Effect::JoinServer { instance, address } => {
                if self.library.instance_of(&instance).is_some() {
                    self.library.choose(&instance, None);
                }
                self.home_tab = HomeTab::Play;
                let mut cmds = self.go_home();
                cmds.extend(self.start_play(instance, Some(address)));
                cmds
            }
            Effect::Play(instance) => {
                // What is played becomes the current pack (saved: `follow_current`).
                if self.library.instance_of(&instance).is_some() {
                    self.library.choose(&instance, None);
                    self.library.made_current = Some(instance.clone());
                }
                // Home shows it starting: the tile is where a Play is followed.
                self.home_tab = HomeTab::Play;
                let mut cmds = self.go_home();
                cmds.extend(self.play_instance(instance));
                cmds
            }
            Effect::Favourite(favourite) => {
                let said = match favourite.as_deref().map(|f| {
                    (self.library.instance_of(f))
                        .map_or_else(|| f.to_string(), |i| i.name.get(self.lang).to_string())
                }) {
                    Some(name) => library_ui_fill(t(self.lang, Str::LibFavouriteSet), &name),
                    None => t(self.lang, Str::LibFavouriteOff).to_string(),
                };
                self.show_toast_as(ToastKind::Info, &said);
                vec![Cmd::SaveSettings(self.settings())]
            }
            Effect::FavouriteGone => vec![Cmd::SaveSettings(self.settings())],
            Effect::SplitLayout => vec![Cmd::SaveSettings(self.settings())],
            Effect::SplitNext => {
                self.split_begin();
                vec![Cmd::SaveSettings(self.settings()), Cmd::LanWatch]
            }
            Effect::Switched => {
                let mut cmds = Vec::new();
                if !self.library.split_on() {
                    // A tab hidden now is not stood on, and its setup goes (a code still open is cancelled).
                    if self.home_tab == HomeTab::Split {
                        self.show_home_tab(HomeTab::Library);
                    }
                    // Not while a start is under way: its answer still finds its cards.
                    if self.split_setup.as_ref().is_some_and(|s| !s.starting)
                        && let Some(setup) = self.split_setup.take()
                        && setup.login_card().is_some()
                    {
                        self.login = LoginView::Idle;
                        cmds.push(Cmd::CancelLogin);
                    }
                }
                cmds.push(Cmd::SaveSettings(self.settings()));
                cmds
            }
            Effect::UploadSkin { png, slim } => {
                // Without an account the choice stays saved here only, and it says so.
                if self.accounts.is_empty() {
                    self.show_toast_as(ToastKind::Info, t(self.lang, Str::LibSkinApplied));
                    return Vec::new();
                }
                self.show_toast_as(ToastKind::Info, t(self.lang, Str::LibSkinSending));
                vec![Cmd::SkinUpload { png, slim }]
            }
            // One change at a time (`LibraryState::cape_busy`, freed by the answer): Mojang limits profile changes.
            Effect::WearCape { id } => {
                self.library.cape_busy = true;
                self.show_toast_as(ToastKind::Info, t(self.lang, Str::CapeSending));
                vec![Cmd::CapeSet { id }]
            }
            Effect::ResetSkin => {
                if self.accounts.is_empty() {
                    return Vec::new();
                }
                self.show_toast_as(ToastKind::Info, t(self.lang, Str::LibSkinSending));
                vec![Cmd::SkinReset]
            }
            Effect::NewGameMade => {
                // Nowa gra gives way to the new game's Mody (Przeglądaj, our mods at the top);
                // back from there is Moje gry.
                let mut cmds = self.apply(Effect::InstancesChanged(Str::LibGameMade));
                if self.screen() == Screen::Library(Page::NewGame) && self.modal.is_none() {
                    cmds.extend(self.pop());
                    cmds.extend(self.push(Screen::Library(Page::Mods)));
                }
                cmds
            }
            Effect::InstancesSaid(said) => {
                self.show_toast_as(ToastKind::Info, &said);
                let mut cmds = vec![Cmd::SaveSettings(self.settings())];
                if !self.game_running {
                    cmds.push(Cmd::Refresh);
                }
                cmds
            }
            Effect::InstancesChanged(said) => {
                self.show_toast_as(ToastKind::Info, t(self.lang, said));
                // The current game removed: the Library falls back to another game, which is no choice of the
                // player's, so the star does not move to it (`follow_current`; its own star, if the removed game had
                // it, is gone with it). What Home's Play starts may have changed (a favourite or a last played removed);
                // never asked under a game (the backend keeps the tile on it anyway).
                let mut cmds = vec![Cmd::SaveSettings(self.settings())];
                if !self.game_running {
                    cmds.push(Cmd::Refresh);
                }
                cmds
            }
            Effect::Toast(kind, text) => {
                self.show_toast_as(kind, t(self.lang, text));
                Vec::new()
            }
            Effect::Say(kind, text) => {
                self.show_toast_as(kind, text);
                Vec::new()
            }
            Effect::ToastFill(kind, text, parts) => {
                let text = (parts.iter()).fold(t(self.lang, text).to_string(), |s, p| {
                    library_ui_fill(&s, p)
                });
                self.show_toast_as(kind, text);
                Vec::new()
            }
            Effect::Focus(id) => {
                if self.modal.is_none() {
                    self.focus_root_on(id);
                }
                Vec::new()
            }
        }
    }

    /// The screen's layer keeps its rows and focus and takes the columns as they are now.
    fn focus_root_columns(&mut self) {
        let columns = self.columns();
        self.focus.set_root_columns(columns);
    }

    /// The screen's layer built anew, focused on `id`.
    fn focus_root_on(&mut self, id: FocusId) {
        let mut layer = self.layer_for(self.screen());
        layer.set(id);
        self.focus.replace_root(layer);
    }

    /// Shows `screen` on top (the shell's start-up choice, and tests).
    pub fn open(&mut self, screen: Screen) {
        if self.screen() != screen {
            self.push(screen);
        }
    }

    /// Opens a failure message whose "try again" does `retry`.
    fn fail(&mut self, origin: Origin, failure: Failure, retry: Retry) {
        self.retry = retry;
        self.failed = origin;
        self.open_modal(Modal::Failure(failure));
    }

    /// Opens a message; one that is open is replaced. The focus starts on the safe answer:
    /// the next step of a failure, "Nie" of a question. A failure whose step is "try again"
    /// offers it only when there is something to try again.
    pub fn open_modal(&mut self, modal: Modal) {
        if matches!(modal, Modal::ConfirmStopGame) {
            self.stop_guard.reset();
            self.stop_guard
                .touch(self.frozen_now.unwrap_or_else(Instant::now));
        }
        if !matches!(modal, Modal::Failure(_)) {
            self.retry = Retry::Nothing;
        }
        // Every dialog's text starts at its top (the update's notes, any other dialog's lines).
        self.notes_step = 0;
        self.notes_top = true;
        let rows = match &modal {
            Modal::Failure(f) => {
                let mut row = match i18n::failure_text(self.lang, f).1 {
                    NextStep::Back => vec![ids::MODAL_BACK],
                    NextStep::Retry if self.retry == Retry::Nothing => vec![ids::MODAL_BACK],
                    _ => vec![ids::MODAL_STEP, ids::MODAL_BACK],
                };
                // A Play that failed with the generic message (a reason the launcher has no words
                // for): the report is the way to help, as on the missing-items message.
                if self.failed == Origin::Play && f.kind == ErrorKind::Other && f.auth.is_none() {
                    row.insert(0, ids::MODAL_COPY);
                }
                vec![row]
            }
            // A blocked install plan: only „Anuluj”; a second way (with Iris, with the
            // dependencies) beside „Tak”. Where the focus starts: `question_focus`.
            Modal::Library(c) if library::LibraryState::only_cancel(c) => vec![vec![ids::MODAL_NO]],
            // Removing a game: what to keep first (both on, drawn side by side, so one row: Left/Right
            // between them), then the answers.
            Modal::Library(c @ library::Confirm::RemoveInstance { .. }) => vec![
                vec![ids::MODAL_KEEP_WORLDS, ids::MODAL_KEEP_SERVERS],
                match library::LibraryState::has_alt(c) {
                    true => vec![ids::MODAL_NO, ids::MODAL_YES, ids::MODAL_ALT],
                    false => vec![ids::MODAL_NO, ids::MODAL_YES],
                },
            ],
            // Duplikuj: whether the worlds come along first, then the answers.
            Modal::Library(
                library::Confirm::Duplicate { .. } | library::Confirm::Export { .. },
            ) => vec![
                vec![ids::MODAL_KEEP_WORLDS],
                vec![ids::MODAL_NO, ids::MODAL_YES],
            ],
            // A card's menu: its lines as drawn (`CardMenu::lines`, one kind of thing to a line), then „Anuluj” and,
            // across from it, the item that removes the game. The pad's order follows the layout, Left and Right
            // along a line.
            Modal::Card(m) => {
                let item = |at: usize| ids::MODAL_ITEM.get(at).copied();
                let (lines, remove) = m.lines();
                let mut rows: Vec<Vec<FocusId>> = (lines.into_iter())
                    .map(|line| line.into_iter().filter_map(item).collect::<Vec<_>>())
                    .filter(|line| !line.is_empty())
                    .collect();
                rows.push(
                    std::iter::once(ids::MODAL_NO)
                        .chain(remove.and_then(item))
                        .collect(),
                );
                rows
            }
            Modal::Library(c) if library::LibraryState::has_alt(c) => {
                vec![vec![ids::MODAL_NO, ids::MODAL_YES, ids::MODAL_ALT]]
            }
            Modal::ConfirmLogout
            | Modal::ConfirmRemoveAccount { .. }
            | Modal::ConfirmRepair
            | Modal::ConfirmRestoreVersions
            | Modal::Library(_) => vec![vec![ids::MODAL_NO, ids::MODAL_YES]],
            // An offer, not a warning: "Dodaj" is the easy way on and changes nothing that
            // is not backed up, so the focus starts there. Steam's offer has a third answer last,
            // „Nie pytaj ponownie”, so Right then A is still „Później”.
            Modal::OfferSteam => vec![vec![ids::MODAL_YES, ids::MODAL_NO, ids::MODAL_ALT]],
            Modal::UpdateOffer | Modal::UpdateReady => {
                vec![vec![ids::MODAL_YES, ids::MODAL_NO]]
            }
            // The action named by its verb first, as in the offer; closing Steam interrupts
            // what runs in it, so the focus starts on "Anuluj" beside it (`question_focus`).
            Modal::ConfirmSteamRestart | Modal::ConfirmStopGame => {
                vec![vec![ids::MODAL_YES, ids::MODAL_NO]]
            }
            // The way to help first: the report, then back.
            Modal::Missing(_) => vec![vec![ids::MODAL_COPY, ids::MODAL_BACK]],
            // The fixes first (the focus on the first), „Anuluj” last; one per row, as their labels are long.
            Modal::Mods(b) => {
                let n = b
                    .fixes
                    .as_ref()
                    .map_or(0, |f| f.len().min(ids::MODAL_FIX.len()));
                (ids::MODAL_FIX[..n].iter().map(|id| vec![*id]))
                    .chain(std::iter::once(vec![ids::MODAL_NO]))
                    .collect()
            }
            Modal::Info(_) | Modal::Qr(_) => vec![vec![ids::MODAL_OK]],
            Modal::VersionPick => (0..self.library.new_game_versions().len())
                .map(|i| vec![library::ids::pick_version(i)])
                .collect(),
        };
        // A failure's focus stays on its next step (or the way back), past the report's button.
        let step_first = matches!(modal, Modal::Failure(_))
            .then(|| rows[0].iter().copied().find(|id| *id != ids::MODAL_COPY))
            .flatten();
        self.focus.clear_modals();
        let first_row = rows.first().and_then(|r| r.first()).copied();
        let mut layer = Layer::single(ids::MODAL_BACK, rows);
        if matches!(modal, Modal::Mods(_) | Modal::Card(_))
            && let Some(id) = first_row
        {
            layer.set(id);
        }
        // „Wybierz wersję” opens on the version chosen.
        if matches!(modal, Modal::VersionPick) {
            let list = self.library.new_game_versions();
            let chosen = self.library.new_game_version();
            if let Some(at) = list.iter().position(|v| Some(*v) == chosen) {
                layer.set(library::ids::pick_version(at));
            }
        }
        // One rule for every question (`question_focus`): „Anuluj” first where „Tak” loses something, the action
        // first where it only adds (past a question's switches, such as Duplikuj's worlds).
        match question_focus(&modal) {
            Some(Answer::Cancel) => {
                layer.set(ids::MODAL_NO);
            }
            Some(Answer::Action) => {
                layer.set(ids::MODAL_YES);
            }
            None => {}
        }
        if let Some(id) = step_first {
            layer.set(id);
        }
        self.focus.push(layer);
        self.modal = Some(modal);
    }

    fn close_modal(&mut self) {
        // A retry belongs to the message that offered it.
        self.retry = Retry::Nothing;
        self.modal = None;
        self.focus.clear_modals();
    }

    // ---- the backend ----

    fn on_backend(&mut self, event: BackendEvent) -> Vec<Cmd> {
        let mut cmds = Vec::new();
        match event {
            BackendEvent::Home(tile) => {
                // A fresh install's first word from the backend, its setup unfinished: `first_start` on disk now,
                // before the backend makes the default game (a quit during the setup would else leave a folder that
                // looks like an earlier launcher's, never asked).
                if self.resting.is_none() && self.setup.is_some() {
                    cmds.push(Cmd::SaveSettings(self.settings()));
                }
                if !matches!(tile, JavaTile::Ready { .. }) {
                    // Something else is the matter now (signed out, an update, a repair).
                    self.clear_crash();
                }
                self.resting = Some(tile.clone());
                self.java = Some(tile);
                self.java_progress = None;
                // `starting` stays: a refresh (a favourite saved, a game list read) is no answer to a Play on its way;
                // the Play says itself that it is over (`PlayEnded`).
                // A start by Steam refreshes its pictures at once; a desktop start's offer is never made after a
                // first start's setup (its Steam step was the offer, `setup_ran`).
                if !std::mem::replace(&mut self.steam_greeted, true) {
                    cmds.extend(self.greet_steam());
                }
            }
            BackendEvent::PlayEnded => self.starting = false,
            BackendEvent::Accounts(accounts) => {
                // The capes are the primary's: another primary (or none) forgets them until its own arrive.
                let primary = |a: &[PlayerSummary]| a.first().map(|p| p.uuid.clone());
                let before = primary(&self.accounts);
                if before.is_some() && before != primary(&accounts) {
                    self.library.capes = None;
                    self.library.cape_pick = None;
                    self.library.cape_busy = false;
                }
                self.accounts = accounts;
                cmds.extend(self.setup_accounts_known());
                if let Some(mut setup) = self.split_setup.take() {
                    let worlds = self.split_worlds_of(&setup);
                    let packs = self.split_packs();
                    setup.accounts_changed(&crate::split_setup::Choices {
                        accounts: &self.accounts,
                        worlds: &worlds,
                        packs: &packs,
                        lang: self.lang,
                    });
                    self.split_setup = Some(setup);
                }
                let working = self.game_running
                    || self.java_progress.is_some()
                    || matches!(self.java, Some(JavaTile::Installing(_) | JavaTile::Running));
                // Nobody to play as: no account, or a primary Microsoft refused (Konto keeps
                // its card; Play becomes the sign-in).
                if self.accounts.first().is_none_or(|a| a.needs_sign_in) {
                    // Nobody to play as: a Play that was asked for ends at the sign-in.
                    self.starting = false;
                    if !working {
                        self.java = Some(JavaTile::NeedsLogin);
                        self.resting = Some(JavaTile::NeedsLogin);
                    }
                }
            }
            BackendEvent::DeviceCode {
                uri,
                user_code,
                qr,
                expires_at,
            } => {
                // A code that arrives after the sign-in was left (B, or a cancel that the
                // answer overtook) belongs to no screen.
                if self.login != LoginView::Idle {
                    self.copied = None;
                    self.login = LoginView::Code {
                        uri,
                        user_code,
                        qr,
                        expires_at,
                    };
                    // The browser's and the copy button join the way back (on a desktop), the focus on the browser's.
                    if self.signs_in_here() {
                        self.focus.replace_root(self.layer_for(self.screen()));
                    }
                }
            }
            BackendEvent::LoginDone(player)
                if self
                    .split_setup
                    .as_ref()
                    .is_some_and(|s| s.login_card().is_some()) =>
            {
                // A card's „Dodaj konto”: the account is that card's; no screen to leave.
                self.login = LoginView::Idle;
                if !self.accounts.iter().any(|a| a.uuid == player.uuid) {
                    self.accounts.push(player.clone());
                }
                if let Some(setup) = &mut self.split_setup {
                    setup.login_done(&player.uuid, self.lang);
                }
            }
            BackendEvent::GuestDone(guest) => {
                // A card's „Zaloguj się jednorazowo”: the guest is that card's, and nowhere in the accounts.
                self.login = LoginView::Idle;
                if let Some(setup) = &mut self.split_setup {
                    setup.guest_done(guest, self.lang);
                }
            }
            BackendEvent::LoginDone(player) if self.signs_in_on_setup() => {
                // The setup's account step says who signed in and offers „Gotowe – Graj” (no toast: it says so).
                self.login = LoginView::Idle;
                if let Some(setup) = &mut self.setup {
                    setup.signed_in = Some(player.name.clone());
                }
                if !self.accounts.iter().any(|a| a.uuid == player.uuid) {
                    self.accounts.push(player);
                }
                self.focus.replace_root(self.layer_for(Screen::FirstStart));
            }
            BackendEvent::LoginDone(player) => {
                self.login = LoginView::Idle;
                self.show_toast(i18n::logged_in_as(self.lang, &player.name));
                // One more account beside the stored ones (the backend's `Accounts` that
                // follows says the order); never a list of one that hides the others.
                if !self.accounts.iter().any(|a| a.uuid == player.uuid) {
                    self.accounts.push(player);
                }
                if self.screen() == Screen::Login {
                    cmds.extend(self.pop());
                }
            }
            BackendEvent::LoginFailed(failure)
                if self
                    .split_setup
                    .as_ref()
                    .is_some_and(|s| s.login_card().is_some()) =>
            {
                self.login = LoginView::Idle;
                let text = i18n::failure_text(self.lang, &failure).0;
                if let Some(setup) = &mut self.split_setup {
                    setup.login_failed(text);
                }
            }
            BackendEvent::LoginFailed(failure) => {
                self.starting = false;
                self.login_failed(failure);
            }
            BackendEvent::Progress(progress) => {
                self.starting = false;
                self.java_progress = None;
                self.java = Some(JavaTile::Installing(progress));
            }
            BackendEvent::JavaProgress(progress) => {
                self.starting = false;
                self.java_progress = Some(progress);
            }
            BackendEvent::Warnings(warnings) => {
                let text: Vec<&str> = warnings
                    .into_iter()
                    .filter_map(|w| i18n::warning_text(self.lang, w))
                    .collect();
                if !text.is_empty() {
                    self.show_toast_as(ToastKind::Warning, text.join(" "));
                }
            }
            BackendEvent::Offline => {
                self.offline_play = true;
                // Seen before the game's window (a toast under the game is never seen); the tile keeps saying it.
                self.show_toast_as(ToastKind::Info, t(self.lang, Str::OfflineToast));
            }
            BackendEvent::SystemJavas(javas) => {
                self.system_javas = javas;
                let choices = self.java_choices();
                if let Some(t) = &mut self.tuning {
                    t.java_choices = choices;
                }
            }
            BackendEvent::JavaRefused | BackendEvent::OfflineNotInstalled => {
                let why = match event {
                    BackendEvent::JavaRefused => Str::JavaRefused,
                    _ => Str::OfflineNotInstalled,
                };
                // Ends the Play as a refused one does, with the plain reason.
                self.starting = false;
                self.stopping = false;
                self.game_running = false;
                self.offline_play = false;
                self.java_progress = None;
                if matches!(self.java, Some(JavaTile::Installing(_) | JavaTile::Running)) {
                    self.java = self.resting.clone();
                }
                self.retry = Retry::Nothing;
                self.failed = Origin::Play;
                self.open_modal(Modal::Info(t(self.lang, why).to_string()));
            }
            BackendEvent::GameStarted => {
                self.game_running = true;
                self.split_ended = false;
                // A stop asked for an earlier game that ended some other way is not this game's.
                self.stopping = false;
                self.missing.clear();
                self.game_window = false;
                self.starting = false;
                self.java_progress = None;
                // The game's files are there now: Skórka lists the game's skins.
                self.library.ask_skins();
                if !self.handover {
                    self.clear_crash();
                    self.java = Some(JavaTile::Running);
                    // These versions can be played after all: nothing to put back.
                    self.reset_offered = false;
                }
            }
            BackendEvent::GameWindowUp => {
                if self.game_running {
                    self.game_window = true;
                }
            }
            BackendEvent::GameExited { code, log } => {
                self.game_running = false;
                self.offline_play = false;
                self.game_window = false;
                if self.handover {
                    self.handover = false;
                    self.diag_status = Some(i18n::handover_done(self.lang, code));
                    self.report_dir = None;
                } else {
                    // Kept for Diagnostics and the report, however the game ended.
                    self.game_log = Some(log);
                    self.java = self.resting.clone();
                    cmds.extend(self.go_home());
                    let stopped = std::mem::take(&mut self.stopping);
                    match code {
                        // Ended because the player asked: however it went (SIGTERM's code, a kill), no crash.
                        _ if stopped => self.show_toast(t(self.lang, Str::GameStopped).to_string()),
                        Some(0) => self.show_toast(i18n::game_ended(self.lang, false)),
                        // The game's own failure: the tile says so (it stays, where a
                        // toast would be gone in six seconds), and the report is offered
                        // under the column, in the place a toast would take.
                        Some(code) => {
                            self.crashed = Some(code);
                            self.toast = None;
                            // After a change of mods that no game ran yet: the services offer the way back
                            // (answered as fixes; nothing is shown when there is none).
                            self.library.ask_fixes(self.home_target.clone(), Vec::new());
                        }
                        // Ended from outside (a signal): not the game's own failure.
                        None => self
                            .show_toast_as(ToastKind::Warning, i18n::game_ended(self.lang, true)),
                    }
                }
            }
            BackendEvent::LastPlayed(days) => self.last_played = days,
            BackendEvent::Target(instance) => {
                // Another instance: when it was played is said again (or never).
                if instance != self.home_target {
                    self.last_played = None;
                }
                // The tile names it: the list it is named from, when it is not there yet.
                if self.library.instance_of(&instance).is_none() {
                    self.library.ask_instances();
                }
                // The current pack follows what Play starts (one notion for Home and the Library).
                if self.library.instance != instance {
                    let page = self.library_page();
                    self.library.choose(&instance, page);
                }
                self.library.target.clone_from(&instance);
                self.home_target = instance;
            }
            BackendEvent::Instance(config, host, java) => {
                self.instance = Some((config, host, java));
                self.no_settings = None;
                // The game's Java may be known now: „Java gry” offers what fits it.
                let choices = self.java_choices();
                if let Some(t) = &mut self.tuning {
                    t.java_choices = choices;
                }
            }
            BackendEvent::NoInstance(why) => {
                self.instance = None;
                self.no_settings = Some(why);
                if why == NoSettings::Unreadable {
                    // Nothing but the reset mends a file nobody can read: offered at once,
                    // not only after a Play has failed on it.
                    self.reset_offered = true;
                }
            }
            BackendEvent::JavaUpdated(changed) => {
                self.java_progress = None;
                // Said only to whoever asked: a Play updates Java on its way without a word.
                if std::mem::take(&mut self.java_check) {
                    let how = if changed {
                        Str::JavaWasUpdated
                    } else {
                        Str::JavaCurrent
                    };
                    self.tell(ids::ADV_JAVA, how);
                }
            }
            BackendEvent::Repaired => {
                if std::mem::take(&mut self.repairing) {
                    self.tell(ids::ADV_REPAIR, Str::RepairDone);
                }
            }
            BackendEvent::VersionsRestored => {
                self.resetting = false;
                self.reset_offered = false;
                self.tell(ids::ADV_VERSION, Str::VersionsRestored);
            }
            BackendEvent::Steam(outcome) => cmds.extend(self.on_steam(outcome)),
            BackendEvent::SkinChanged => self.library.ask_skins(),
            BackendEvent::AccountFaces(faces) => self.faces = faces.into_iter().collect(),
            BackendEvent::AccountEditions(e) => {
                self.editions = e.into_iter().map(|(u, j, b)| (u, (j, b))).collect()
            }
            BackendEvent::AccountGamertags(tags) => self.gamertags = tags.into_iter().collect(),
            BackendEvent::Capes(capes) => {
                // A list that changed under a pick (a cape gone) shows what is worn again.
                if self.library.capes.as_ref().map(Vec::len) != capes.as_ref().map(Vec::len) {
                    self.library.cape_pick = None;
                }
                self.library.capes = capes;
            }
            BackendEvent::Skin(action, result) => {
                let cape = matches!(action, SkinAction::CapeSet | SkinAction::CapeHide);
                if cape {
                    self.library.cape_busy = false;
                    // Worn now: the preview and the mark follow the account again.
                    if result.is_ok() {
                        self.library.cape_pick = None;
                    }
                }
                let (kind, said) = match result {
                    Ok(()) => (
                        ToastKind::Info,
                        match action {
                            SkinAction::Upload => Str::LibSkinUploaded,
                            SkinAction::Reset => Str::LibSkinResetDone,
                            SkinAction::CapeSet => Str::CapeSetDone,
                            SkinAction::CapeHide => Str::CapeHideDone,
                        },
                    ),
                    Err(SkinFailure::TryLater) if cape => (ToastKind::Warning, Str::CapeTryLater),
                    Err(SkinFailure::TryLater) => (ToastKind::Warning, Str::LibSkinTryLater),
                    Err(SkinFailure::SignIn) if cape => (ToastKind::Warning, Str::CapeSignIn),
                    Err(SkinFailure::SignIn) => (ToastKind::Warning, Str::LibSkinSignIn),
                    Err(SkinFailure::NotASkin) => (ToastKind::Error, Str::LibSkinNotASkin),
                    Err(SkinFailure::CapeNotOwned) => (ToastKind::Warning, Str::CapeNotOwned),
                    Err(SkinFailure::Unavailable) if cape => (ToastKind::Info, Str::CapeNoAccount),
                    Err(SkinFailure::Unavailable) => (ToastKind::Info, Str::LibSkinNoAccount),
                    Err(SkinFailure::Other(_)) if cape => (ToastKind::Error, Str::CapeFailed),
                    Err(SkinFailure::Other(_)) => (ToastKind::Error, Str::LibSkinFailed),
                };
                self.show_toast_as(kind, t(self.lang, said));
                self.library.ask_skins();
            }
            BackendEvent::Failed(_, failure) if failure.kind == ErrorKind::Busy => {
                // Another launcher holds the data folder: nothing here can work.
                *self = AppState {
                    demo: self.demo,
                    gaming_mode: self.gaming_mode,
                    steam_start: self.steam_start,
                    real_start: self.real_start.clone(),
                    frozen_now: self.frozen_now,
                    // A normal run starts its clock afresh; a frozen one stays where it is.
                    now: self.frozen_now.and(self.now),
                    scenario: self.scenario.take(),
                    epoch: self.epoch,
                    // The hints still follow the pad or the keyboard in use.
                    pads: std::mem::take(&mut self.pads),
                    last_input: self.last_input,
                    ..AppState::busy(&self.settings())
                };
            }
            BackendEvent::Restarted(scenario) => {
                // As just opened: only what the launcher itself knows stays (the language,
                // the mode and how it was started, the pads, which are announced once, and a
                // frozen clock). What the scenario before this one stood in for is put back
                // first, so that this one starts from the real start.
                self.unstage();
                *self = AppState {
                    lang: self.lang,
                    demo: self.demo,
                    gaming_mode: self.gaming_mode,
                    steam_start: self.steam_start,
                    frozen_now: self.frozen_now,
                    now: self.frozen_now.and(self.now),
                    scenario: Some(scenario.to_string()),
                    epoch: self.epoch + 1,
                    pads: std::mem::take(&mut self.pads),
                    last_input: self.last_input,
                    pad_error: self.pad_error.take(),
                    ..AppState::new(&self.settings())
                };
                self.stage(scenario);
            }
            BackendEvent::Failed(origin, failure) => {
                // What "try again" repeats is what failed, never what was sent last.
                let retry = match origin {
                    // A LAN Play (alpha8) and a „Dołącz” are tried again as they were sent; any other as Home's game.
                    Origin::Play => Retry::Send(match &self.last_play {
                        Some(
                            c
                            @ (Cmd::PlayLan { .. } | Cmd::JoinLan { .. } | Cmd::JoinServer { .. }),
                        ) => c.clone(),
                        _ => Cmd::Play {
                            instance: self.home_target.clone(),
                        },
                    }),
                    Origin::UpdateJava => Retry::Send(Cmd::UpdateJava),
                    Origin::Repair => Retry::Send(Cmd::Repair),
                    Origin::RestoreVersions => Retry::Send(Cmd::RestoreVersions),
                    Origin::HandoverProbe => Retry::Send(Cmd::HandoverProbe),
                    Origin::SaveSettings => Retry::Send(Cmd::SaveSettings(self.settings())),
                    Origin::SaveInstance => match self.instance_save.clone() {
                        Some(config) => Retry::Send(Cmd::SaveInstance(config)),
                        None => Retry::Nothing,
                    },
                    Origin::Logout => Retry::Send(Cmd::Logout),
                    // Steam is asked afresh: whether it runs is found out again.
                    Origin::Steam => Retry::Send(Cmd::SteamApply { restart: false }),
                    // The backend itself has nothing to repeat.
                    Origin::Backend => Retry::Nothing,
                };
                // Only what the Play itself (or the backend as a whole) says ends "starting":
                // a save that fails meanwhile is not an answer to it.
                if matches!(origin, Origin::Play | Origin::Backend) {
                    self.starting = false;
                    self.offline_play = false;
                    // No game runs to be stopped: the next one offers "Zakończ grę" again, and its crash is one.
                    self.stopping = false;
                }
                if origin == Origin::UpdateJava {
                    // The runtime update is over; the tile says what it said before.
                    self.java_progress = None;
                }
                // The rows of Zaawansowane that waited for this answer wait no longer.
                match origin {
                    Origin::UpdateJava => self.java_check = false,
                    Origin::Repair => self.repairing = false,
                    Origin::RestoreVersions => self.resetting = false,
                    Origin::Backend => {
                        self.java_check = false;
                        self.repairing = false;
                        self.resetting = false;
                    }
                    _ => {}
                }
                // Versions that cannot be played, or settings that cannot be read: the
                // message names "Przywróć domyślne" under Zaawansowane, which is now there.
                if matches!(origin, Origin::Play | Origin::Repair)
                    && failure.auth.is_none()
                    && matches!(
                        failure.kind,
                        ErrorKind::Unsupported | ErrorKind::LocalConfig
                    )
                {
                    self.reset_offered = true;
                }
                // A job that owned the tile or the screen is over: the tile rests again and
                // the input is open. A failed save changes neither.
                if matches!(
                    origin,
                    Origin::Play | Origin::HandoverProbe | Origin::Repair | Origin::Backend
                ) {
                    self.game_running = false;
                    self.java_progress = None;
                    if matches!(self.java, Some(JavaTile::Installing(_) | JavaTile::Running)) {
                        self.java = self.resting.clone();
                    }
                }
                if matches!(origin, Origin::Steam | Origin::Backend) {
                    // The Steam screen waits no longer.
                    self.set_steam(SteamView::Idle);
                }
                if self.handover && matches!(origin, Origin::HandoverProbe | Origin::Backend) {
                    self.handover = false;
                    self.diag_status = None;
                    self.report_dir = None;
                }
                self.fail(origin, failure, retry);
            }
            BackendEvent::PlayBlocked(missing) => {
                // As a failed Play ends (the tile rests, the input is open), but with what is missing and how to
                // fix it instead of a generic text, and never the offer to restore the default versions.
                self.starting = false;
                self.offline_play = false;
                self.stopping = false;
                self.game_running = false;
                self.java_progress = None;
                if matches!(self.java, Some(JavaTile::Installing(_) | JavaTile::Running)) {
                    self.java = self.resting.clone();
                }
                self.missing = missing.clone();
                self.retry = Retry::Nothing;
                self.failed = Origin::Play;
                self.open_modal(Modal::Missing(missing));
            }
            BackendEvent::ModsBlocked { instance, findings } => {
                // Ends the Play as a refused one does; the fixes are asked for at once (the network).
                self.fix_without_play = None;
                self.starting = false;
                self.offline_play = false;
                self.stopping = false;
                self.game_running = false;
                self.java_progress = None;
                if matches!(self.java, Some(JavaTile::Installing(_) | JavaTile::Running)) {
                    self.java = self.resting.clone();
                }
                self.retry = Retry::Nothing;
                self.failed = Origin::Play;
                self.library.ask_fixes(instance.clone(), findings.clone());
                self.open_modal(Modal::Mods(ModsBlock {
                    instance,
                    findings,
                    fixes: None,
                    notes: Vec::new(),
                }));
            }
            BackendEvent::SplitFailed { player, message } => {
                self.split_running = false;
                let line = match player {
                    Some(n) => format!("Gracz {n}: {message}"),
                    None => message.clone(),
                };
                match &mut self.split_setup {
                    // The card says it; the toast only where no card is on screen.
                    Some(setup) => setup.start_failed(player, message),
                    None => {
                        self.split_summary = vec![line.clone()];
                        self.show_toast_as(ToastKind::Error, line);
                    }
                }
            }
            BackendEvent::SplitPreparing(players) => {
                if let Some(setup) = &mut self.split_setup {
                    setup.preparing(&players);
                }
            }
            BackendEvent::SplitSummary(lines) => {
                self.split_running = false;
                // The summary view takes the setup's place; „OK” goes back to the tab's first step.
                self.split_setup = None;
                self.split_summary = lines.iter().map(|l| l.get(self.lang).to_string()).collect();
                self.split_ended = true;
            }
            BackendEvent::PadHints(hints) => self.pad_hints = hints.into_iter().collect(),
            BackendEvent::SplitAccess(access, failed) => {
                if let Some(setup) = &mut self.split_setup {
                    setup.allowing = false;
                    setup.allow_failed = failed.is_some() || access.locked();
                    // Cards already joined stay as they are: several keyboards from the next join on.
                    if setup
                        .cards
                        .iter()
                        .all(|c| c.who != crate::split_setup::Who::Keyboard)
                    {
                        setup.access = access;
                    }
                }
            }
            BackendEvent::LanGames(games) => {
                self.library.lan_games = games.clone();
                self.lan_games = games;
            }
            BackendEvent::GameCrashReport(path) => {
                // HotSpot aborts the process: the exit carries no code, which reads as "ended from outside".
                // The crash file says it was the game's own failure.
                if !self.game_running {
                    self.crashed = Some(self.crashed.unwrap_or(i18n::JVM_CRASH_CODE));
                    self.toast = None;
                    if self.split_ended {
                        self.split_summary.push(i18n::jvm_crash(self.lang, &path));
                    }
                    self.crash_report = Some(path);
                }
            }
            BackendEvent::GameFailedWhy(why) => {
                if self.crashed.is_some() {
                    self.crash_why = Some(why);
                }
            }
            BackendEvent::Ignored(kind) => {
                // The probe never started: whatever runs (a Play's game, also one that started
                // just after the probe was asked for) is not the probe's, and its start is
                // taken as a Play's.
                if kind == JobKind::HandoverProbe && self.handover {
                    self.handover = false;
                    self.diag_status = None;
                    self.report_dir = None;
                    if self.game_running {
                        self.clear_crash();
                        self.java = Some(JavaTile::Running);
                        self.reset_offered = false;
                    }
                }
                match kind {
                    JobKind::Play => self.starting = false,
                    JobKind::UpdateJava => self.java_check = false,
                    JobKind::Repair => self.repairing = false,
                    JobKind::RestoreVersions => self.resetting = false,
                    JobKind::HandoverProbe => {}
                }
                self.show_toast(t(self.lang, Str::OtherJobRunning));
            }
        }
        cmds
    }

    /// The stored accounts are known: one signed in already (a setup resumed after its sign-in, or an account kept
    /// from before) takes the setup's account step away, unless it was signed in on that step. On that step, the
    /// setup ends.
    fn setup_accounts_known(&mut self) -> Vec<Cmd> {
        let usable = self.accounts.first().is_some_and(|a| !a.needs_sign_in);
        let Some(setup) = &mut self.setup else {
            return Vec::new();
        };
        if !usable || !setup.account || setup.signed_in.is_some() {
            return Vec::new();
        }
        setup.account = false;
        if setup.at == SetupStep::Account {
            let mut cmds = self.cancel_setup_login();
            cmds.extend(self.finish_first_start());
            return cmds;
        }
        if self.screen() == Screen::FirstStart {
            self.focus.replace_root(self.layer_for(Screen::FirstStart));
        }
        Vec::new()
    }

    /// A sign-in did not finish: the sign-in screen says why, wherever the user was. "Try
    /// again" after a failed sign-in is a new sign-in (`login_step`).
    fn login_failed(&mut self, failure: Failure) {
        if self.fixed_player {
            return;
        }
        if !self.signs_in_here() {
            self.push(Screen::Login);
        }
        if failure.auth == Some(AuthError::NoClientId) {
            self.login = LoginView::NotConfigured;
        } else if failure.kind == ErrorKind::AppNotApproved {
            self.login = LoginView::WaitingApproval;
        } else {
            // The screen is the message: it says why and offers the step, focused. No message
            // opens over it (one that is open for something else stays until it is answered).
            self.login = LoginView::Failed(failure);
            self.focus.replace_root(self.layer_for(self.screen()));
        }
        // The setup's account step: its buttons follow every state (the step, or „Wstecz” and „Pomiń” alone).
        if self.signs_in_on_setup() {
            self.focus.replace_root(self.layer_for(Screen::FirstStart));
        }
    }

    // ---- pads and the clock ----

    fn on_pad(&mut self, event: PadEvent) -> Vec<Cmd> {
        match event {
            // The pad thread sends nothing while a game runs; the test rig's navigation pipe is held to the same.
            PadEvent::Nav(_) | PadEvent::NavOf(..) if self.game_running => {}
            // The rig's `kb:` words (S6.8 end-to-end run): the keyboard player's Enter and arrows.
            PadEvent::NavOf(node, input) if node == crate::rig_probe::KEYBOARD_NODE => {
                if self.split_routes() {
                    return self.split_press(crate::split_setup::Who::Keyboard, input);
                }
                return self.on_nav(input);
            }
            PadEvent::NavOf(node, input) => {
                if self.split_routes() {
                    return self.split_press(crate::split_setup::Who::Pad(node), input);
                }
                return self.on_nav(input);
            }
            // One keyboard and one mouse by device (the split setup with several keyboards, `input::kbm`).
            PadEvent::KeysOf(..) | PadEvent::ClickOf(_) if self.game_running => {}
            PadEvent::KeysOf(node, input) => {
                if self.split_routes() {
                    return self.split_press(crate::split_setup::Who::Keys(node), input);
                }
            }
            PadEvent::ClickOf(node) => {
                if self.split_routes()
                    && let Some(setup) = &mut self.split_setup
                {
                    setup.click(&node);
                }
            }
            // A pad of unknown node (the rig's pipe) drives no card.
            PadEvent::Nav(_) if self.split_routes() => {}
            PadEvent::Nav(input) => return self.on_nav(input),
            PadEvent::Look(xy) => {
                if !self.game_running {
                    let now = self.frozen_now.unwrap_or_else(Instant::now);
                    self.library.skin_view.stick(xy, now);
                }
            }
            PadEvent::Connected(info, accepted) => {
                // The same pad reported again means its acceptance changed: that entry is
                // replaced. Otherwise it is a new pad, also when its twin is already listed.
                let flipped = self
                    .pads
                    .iter_mut()
                    .find(|(known, was)| *known == info && *was != accepted);
                match flipped {
                    Some(entry) => entry.1 = accepted,
                    None => self.pads.push((info, accepted)),
                }
            }
            PadEvent::Disconnected(info) => {
                // One entry per event: two pads of the same make stay two until both left.
                if let Some(i) = self.pads.iter().position(|(p, _)| *p == info) {
                    self.pads.remove(i);
                }
            }
            PadEvent::Drives(node, here) => return self.split_device(&node, here),
            // The keyboard closed before its input arrived: nothing to type into.
            PadEvent::Osk(_) => {}
            PadEvent::Unavailable(why) => self.pad_error = Some(why),
            PadEvent::Raw(text) => {
                self.raw_events.push_front(text);
                self.raw_events.truncate(RAW_EVENTS_KEPT);
            }
        }
        Vec::new()
    }

    /// The clock while a game runs and its question is open: a question left alone closes (`crate::stop_guard`).
    fn check_stop_idle(&mut self, now: Instant) {
        if !matches!(self.modal, Some(Modal::ConfirmStopGame)) || !self.game_running {
            self.stop_guard.reset();
        } else if self.stop_guard.idle(now) {
            self.close_modal();
            self.stop_guard.reset();
        }
    }

    fn on_tick(&mut self, now: Instant) {
        let now = self.frozen_now.unwrap_or(now);
        self.now = Some(now);
        if self.toast.is_none() {
            self.toast_since = None;
            return;
        }
        match self.toast_since {
            // Counted from the first tick that saw it, so it is never cut short.
            None => self.toast_since = Some(now),
            Some(since) if now.duration_since(since) >= TOAST_TIME => {
                self.toast = None;
                self.toast_since = None;
            }
            Some(_) => {}
        }
    }
}

// ---- the split setup (split_setup) ----

impl AppState {
    /// Whether presses go to the split setup's cards: its screen is the one shown, nothing over it, no game.
    pub fn split_routes(&self) -> bool {
        self.split_setup.is_some()
            && self.modal.is_none()
            && !self.game_running
            && self.split_page_shown()
    }

    /// Whether the Podzielony ekran tab (or its Library page) is on screen. Never while the Library's
    /// „Podzielony ekran” or „Wsparcie pada” is off (packs v2): the tab is hidden then.
    pub fn split_page_shown(&self) -> bool {
        if !self.library.split_on() {
            return false;
        }
        match self.screen() {
            Screen::Home => self.home_tab == HomeTab::Split,
            Screen::Library(p) => p == crate::library::Page::Split,
            _ => false,
        }
    }

    /// „Dalej” on the tab's first step: the cards, empty, wait for A.
    pub fn split_begin(&mut self) {
        let layout = if self.library.split_side_by_side && self.library.players == 2 {
            pgl_core::split::Layout::SideBySide
        } else {
            pgl_core::split::Layout::TopBottom
        };
        let keyboard = pgl_core::split::keyboard_slot_offered(&self.sys_input);
        // Several keyboards, each its own player's, where every keyboard and mouse can be read (splitall step 2).
        let access = if self.demo {
            pgl_core::split::seats::Access::OneKeyboard
        } else {
            split_access(&self.sys_input)
        };
        self.split_summary.clear();
        // Player 1 starts on the Library's game where a split can play it, else on the first game that can (a game of
        // a version module not released, or one kept out of split screen, is never the seed: `split_packs`).
        let offered = self.split_packs();
        let seed = if offered.iter().any(|p| p.id == self.library.instance) {
            self.library.instance.clone()
        } else {
            offered.first().map(|p| p.id.clone()).unwrap_or_default()
        };
        let mut setup =
            crate::split_setup::Setup::new(self.library.players, layout, keyboard, &seed);
        setup.access = access;
        self.split_setup = Some(setup);
    }

    /// The games a split card can play: every game of Moje gry but one kept out of split screen (a game of
    /// the player's own with its „Podzielony ekran” off), in Moje gry's order (the default game first). Never
    /// re-sorted by player 1's pick: an open list does not move under another card's focus. Split plays every version
    /// : a game without our pad mod (a version whose module is not released, or its pad off) is
    /// offered without pads – keyboards and mice only (`PackEntry::pad`).
    pub fn split_packs(&self) -> Vec<crate::split_setup::PackEntry> {
        (self.library.instance_list().iter())
            .filter(|i| i.split != Some(false))
            .map(|i| crate::split_setup::PackEntry {
                id: i.id.clone(),
                name: i.name.get(self.lang).to_string(),
                minecraft: i.minecraft.clone(),
                pad: i.pad == Some(true),
                heap_floor_mb: crate::library::packs::heap_floor_mb(i.pack.as_deref()),
                install: false,
            })
            .chain(self.split_catalogue_packs())
            .collect()
    }

    /// The ready packs of the catalogue with no game yet: offered in the cards' lists, installed
    /// by the start before anything runs.
    fn split_catalogue_packs(&self) -> Vec<crate::split_setup::PackEntry> {
        let made =
            |id: &str| (self.library.instance_list().iter()).any(|i| i.pack.as_deref() == Some(id));
        (self.library.packs.ready().into_iter().flatten())
            .filter(|m| !made(&m.id))
            .map(|m| crate::split_setup::PackEntry {
                id: format!("{}{}", crate::split_setup::INSTALL_PREFIX, m.id),
                name: m.title.get(self.lang).to_string(),
                minecraft: m.minecraft.clone(),
                pad: true,
                heap_floor_mb: crate::library::packs::heap_floor_mb(Some(&m.id)),
                install: true,
            })
            .collect()
    }

    /// The start with ready packs still to install: the next one's install, or, once every
    /// player's game exists, the real `Cmd::SplitStart` with the made games' ids.
    fn split_install_next(&mut self) -> Vec<Cmd> {
        use crate::split_setup::INSTALL_PREFIX;
        // The setup went (the tab hidden, the switch off, a summary): the waiting start goes with it.
        if !self.split_setup.as_ref().is_some_and(|s| s.starting) {
            self.split_installing = None;
            self.split_installing_pack = None;
            return Vec::new();
        }
        let Some(req) = &mut self.split_installing else {
            return Vec::new();
        };
        // Every pack already made gets its game's id.
        for p in &mut req.players {
            if let Some(pack) = p.instance.strip_prefix(INSTALL_PREFIX)
                && let Some(inst) =
                    (self.library.instance_list().iter()).find(|i| i.pack.as_deref() == Some(pack))
            {
                p.instance = inst.id.clone();
            }
        }
        let next = (req.players.iter())
            .find_map(|p| p.instance.strip_prefix(INSTALL_PREFIX))
            .map(str::to_string);
        match next {
            None => {
                let req = self.split_installing.take().expect("checked above");
                self.split_running = true;
                vec![Cmd::SplitStart(req)]
            }
            // Its install is under way: wait for its answer.
            Some(pack) if self.split_installing_pack.as_deref() == Some(pack.as_str()) => {
                Vec::new()
            }
            Some(pack) => {
                let found =
                    (self.library.packs.ready().into_iter().flatten()).find(|m| m.id == pack);
                match found {
                    Some(m) => {
                        self.split_installing_pack = Some(pack);
                        self.library.split_install(m.clone());
                        Vec::new()
                    }
                    None => {
                        self.split_install_failed(
                            &pack,
                            t(self.lang, Str::SplitPackGone).to_string(),
                        );
                        Vec::new()
                    }
                }
            }
        }
    }

    /// A ready pack's install for the start failed: the start stops, the cards that picked it say why.
    fn split_install_failed(&mut self, pack: &str, why: String) {
        let wanted = format!("{}{pack}", crate::split_setup::INSTALL_PREFIX);
        let players: Vec<u8> = (self.split_installing.iter())
            .flat_map(|r| r.players.iter().enumerate())
            .filter(|(_, p)| p.instance == wanted)
            .filter_map(|(i, _)| u8::try_from(i + 1).ok())
            .collect();
        self.split_installing = None;
        self.split_installing_pack = None;
        if let Some(setup) = &mut self.split_setup {
            for n in players.iter().rev() {
                setup.start_failed(Some(*n), why.clone());
            }
            if players.is_empty() {
                setup.start_failed(None, why);
            }
        }
    }

    /// The split setup's memory line: the players' games do not fit this machine's RAM (each player's heap
    /// by its pack, as the backend will give it).
    pub fn split_short_of_ram(&self, setup: &crate::split_setup::Setup) -> bool {
        let packs = self.split_packs();
        let worlds = Vec::new();
        let c = crate::split_setup::Choices {
            accounts: &self.accounts,
            worlds: &worlds,
            packs: &packs,
            lang: self.lang,
        };
        let table =
            pgl_core::split::overrides(pgl_core::split::Device::of(&self.machine), setup.slots)
                .heap_mb;
        !pgl_core::split::session_fits(
            &setup.heaps(&c, table, &self.machine),
            self.machine.total_ram_mb,
        )
    }

    /// Player 1's world list: „Menu gry”, „Nowy świat”, then player 1's worlds newest first (the Library's list for
    /// the device's primary account; another account's own folder, `players/<uuid>/saves`, read for it), then the
    /// servers, Playergency first.
    pub fn split_worlds_of(
        &self,
        setup: &crate::split_setup::Setup,
    ) -> Vec<crate::split_setup::WorldEntry> {
        use crate::split_setup::WorldEntry;
        let host = setup.cards.first().and_then(|c| c.pick.as_deref());
        let primary = self.accounts.first().map(|a| a.uuid.as_str());
        let mut out = vec![WorldEntry::Menu];
        // Different versions: only „Menu gry” and a server – no world of player 1's.
        let packs = self.split_packs();
        let apart = setup.versions_differ(&crate::split_setup::Choices {
            accounts: &self.accounts,
            worlds: &[],
            packs: &packs,
            lang: self.lang,
        });
        // „Nowy świat”: the pad mod in player 1's game opens the create-world screen, so only a
        // game with our mod (a game not listed yet is not refused, as the pack rule).
        let host_pad = (packs.iter().find(|p| p.id == setup.host_pack)).is_none_or(|p| p.pad);
        if !apart && host_pad {
            out.push(WorldEntry::NewWorld);
        }
        let own = (self.library.player_worlds.as_ref())
            .filter(|(i, u, _)| *i == setup.host_pack && Some(u.as_str()) == host)
            .and_then(|(_, _, l)| l.ready());
        let listed = if host.is_some() && host == primary {
            // The worlds the Library read are its chosen game's: player 1's once it follows player 1's pick.
            (self.library.instance == setup.host_pack)
                .then(|| self.library.worlds.ready())
                .flatten()
        } else {
            own
        };
        // A game without our pad mod (splitall): every player on his own title screen – no world of player 1's, which
        // the others could only join through our mod's LAN join.
        if !apart
            && host_pad
            && let Some(worlds) = listed
        {
            let mut w: Vec<_> = worlds.iter().filter(|w| !w.linked).collect();
            w.sort_by_key(|w| w.last_played_days.unwrap_or(u32::MAX));
            out.extend(w.into_iter().map(|w| WorldEntry::World {
                folder: w.id.clone(),
                name: w.name.clone(),
            }));
        }
        // Games opened to the LAN on other machines (alpha7), player 1's version only, before the saved servers.
        let host_mc =
            (packs.iter().find(|p| p.id == setup.host_pack)).map(|p| p.minecraft.as_str());
        out.extend(
            (self.lan_games.iter())
                .filter(|_| self.library.lan_support)
                .filter(|g| Some(g.minecraft.as_str()) == host_mc)
                .map(|g| WorldEntry::Server {
                    name: format!("LAN: {} ({})", g.host, g.address),
                    address: g.address.clone(),
                }),
        );
        if let Some(servers) = self.library.servers.ready() {
            let mut s: Vec<_> = servers.iter().collect();
            s.sort_by_key(|s| !s.pinned);
            out.extend(s.into_iter().map(|s| WorldEntry::Server {
                name: s.name.clone(),
                address: s.address.clone(),
            }));
        }
        out
    }

    /// A device of the split setup's cards went or is back ([`PadEvent::Drives`]), whatever screen is shown.
    fn split_device(&mut self, node: &str, here: bool) -> Vec<Cmd> {
        self.split_cards(|setup, choices| setup.device(node, here, choices))
    }

    /// Runs `change`, which may take cards away, on the split setup and does what follows from it.
    fn split_cards(
        &mut self,
        change: impl FnOnce(
            &mut crate::split_setup::Setup,
            &crate::split_setup::Choices,
        ) -> Vec<crate::split_setup::Action>,
    ) -> Vec<Cmd> {
        use crate::split_setup::Action;
        let Some(mut setup) = self.split_setup.take() else {
            return Vec::new();
        };
        let worlds = self.split_worlds_of(&setup);
        let packs = self.split_packs();
        let actions = change(
            &mut setup,
            &crate::split_setup::Choices {
                accounts: &self.accounts,
                worlds: &worlds,
                packs: &packs,
                lang: self.lang,
            },
        );
        let mut cmds = Vec::new();
        for a in actions {
            match a {
                Action::CancelLogin => {
                    self.login = LoginView::Idle;
                    cmds.push(Cmd::CancelLogin);
                }
                Action::HostPack(id) => {
                    self.split_follow_pack(&id);
                    self.split_follow_host(&setup);
                }
                _ => {}
            }
        }
        self.split_setup = Some(setup);
        cmds
    }

    /// The Library follows player 1's game: its worlds and servers are player 1's list. A ready pack not installed
    /// yet has no game to follow (no worlds; its servers come with the install).
    fn split_follow_pack(&mut self, id: &str) {
        if !id.starts_with(crate::split_setup::INSTALL_PREFIX) {
            self.library.split_host(id);
        }
    }

    /// Player 1 as an account that is not the device's primary: its own worlds in player 1's game are read.
    fn split_follow_host(&mut self, setup: &crate::split_setup::Setup) {
        let host = setup.cards.first().and_then(|c| c.pick.clone());
        let primary = self.accounts.first().map(|a| a.uuid.clone());
        if let Some(host) = host.filter(|h| Some(h) != primary.as_ref()) {
            let game = setup.host_pack.clone();
            self.library.split_player_worlds(&game, &host);
        }
    }

    /// A press on the setup by `who`: a pad's own card (joining with A), or the keyboard's.
    fn split_press(&mut self, who: crate::split_setup::Who, nav: NavInput) -> Vec<Cmd> {
        // The cards of pads that went while a start that failed was under way.
        let mut cmds = self.split_cards(|setup, choices| setup.drop_gone(choices));
        cmds.extend(self.split_press_card(who, nav));
        cmds
    }

    fn split_press_card(&mut self, who: crate::split_setup::Who, nav: NavInput) -> Vec<Cmd> {
        use crate::split_setup::{Action, Choices, Who};
        let Some(mut setup) = self.split_setup.take() else {
            return Vec::new();
        };
        // A pad joins only by a node that is a pad now (Steam's virtual one in gaming mode); its port (or, for Steam's
        // virtual pad, its real pad's model) is the hint.
        let (port, known) = match &who {
            Who::Pad(node) => {
                let pads = pgl_core::split::pad_nodes_in(&self.sys_input);
                let pad = pads.iter().find(|p| p.node.as_os_str() == node.as_str());
                // No pad listed at all (a sandbox without sysfs, the demo): an event node is taken as it is.
                let plain = pads.is_empty()
                    && pgl_core::split::is_pad_node(std::path::Path::new(node.as_str()));
                // Steam's virtual pad: the model of the real pad behind its slot (Steam's info file).
                let info = (pad.is_some_and(|p| p.steam_virtual))
                    .then(pgl_core::split::steam_pad_info)
                    .flatten();
                (
                    pad.and_then(|p| p.hint_key(info.as_deref())),
                    pad.is_some() || plain || self.demo,
                )
            }
            Who::Keyboard | Who::Keys(_) => (None, true),
        };
        let joining = setup.card_of(&who).is_none();
        if joining && !known && nav == NavInput::Accept {
            self.split_setup = Some(setup);
            return Vec::new();
        }
        let worlds = self.split_worlds_of(&setup);
        let packs = self.split_packs();
        let hint = port.as_ref().and_then(|p| self.pad_hints.get(p)).cloned();
        let choices = Choices {
            accounts: &self.accounts,
            worlds: &worlds,
            packs: &packs,
            lang: self.lang,
        };
        let action = setup.press(who, nav, port, hint.as_deref(), &choices);
        let cmds = match action {
            Action::None => Vec::new(),
            Action::Login(_) => {
                self.login = LoginView::Starting;
                vec![Cmd::StartLogin]
            }
            Action::GuestLogin(_) => {
                self.login = LoginView::Starting;
                vec![Cmd::StartGuestLogin]
            }
            Action::CancelLogin => {
                self.login = LoginView::Idle;
                vec![Cmd::CancelLogin]
            }
            Action::HostPack(id) => {
                self.split_follow_pack(&id);
                Vec::new()
            }
            Action::Start => match setup.request(self.split_outer(&setup)) {
                // A ready pack still to install: installed first, its cards show the progress.
                Some(req)
                    if (req.players.iter())
                        .any(|p| p.instance.starts_with(crate::split_setup::INSTALL_PREFIX)) =>
                {
                    let players: Vec<u8> = (req.players.iter().enumerate())
                        .filter(|(_, p)| p.instance.starts_with(crate::split_setup::INSTALL_PREFIX))
                        .filter_map(|(i, _)| u8::try_from(i + 1).ok())
                        .collect();
                    setup.preparing(&players);
                    self.split_installing = Some(req);
                    self.split_installing_pack = None;
                    self.split_setup = Some(setup);
                    let cmds = self.split_install_next();
                    return cmds;
                }
                Some(req) => {
                    self.split_running = true;
                    vec![Cmd::SplitStart(req)]
                }
                None => {
                    setup.starting = false;
                    Vec::new()
                }
            },
            Action::Leave => {
                // Back to „Gracze” and „Układ”; a code still open is cancelled.
                let open = setup.login_card().is_some();
                self.split_setup = None;
                return if open {
                    self.login = LoginView::Idle;
                    vec![Cmd::CancelLogin]
                } else {
                    Vec::new()
                };
            }
        };
        self.split_follow_host(&setup);
        self.split_setup = Some(setup);
        cmds
    }

    /// The mouse on the setup: „Wróć” (`split-back`), „Graj” (`split-play`), joining with the keyboard and mouse
    /// (`split-kb-join`), or a line of the keyboard player's own card (`split-entry`, its index). A pad's card is
    /// its pad's only.
    fn split_click(&mut self, id: FocusId) -> Vec<Cmd> {
        use crate::split_setup::{Phase, Who};
        let kb = Who::Keyboard;
        match id.name {
            "split-back" => {
                let Some(setup) = &self.split_setup else {
                    return Vec::new();
                };
                match setup.card_of(&kb) {
                    Some(_) => self.split_press(kb, NavInput::Back),
                    None if setup.cards.is_empty() => self.split_press(kb, NavInput::Back),
                    None => Vec::new(),
                }
            }
            "split-kb-join" => self.split_press(kb, NavInput::Accept),
            // „Zezwól”: the keyboards' rule through the system's password dialog (splitall step 2).
            "split-allow" => match &mut self.split_setup {
                Some(setup) if !setup.allowing && !self.demo => {
                    setup.allowing = true;
                    setup.allow_failed = false;
                    vec![Cmd::SplitAllowInput]
                }
                _ => Vec::new(),
            },
            // „Kopiuj” in the Flatpak: the one command that installs the rule.
            "split-allow-copy" => {
                self.copy_text = Some(pgl_core::split::seats::copy_command());
                Vec::new()
            }
            "split-play" => {
                // „Graj” by the mouse starts as player 1's Start does, once every card is ready.
                let Some(setup) = &self.split_setup else {
                    return Vec::new();
                };
                let host = setup.cards.first().map(|c| c.who.clone());
                match host {
                    Some(who) if setup.ready() => self.split_press(who, NavInput::Menu),
                    _ => Vec::new(),
                }
            }
            "split-entry" => {
                let Some(setup) = &mut self.split_setup else {
                    return Vec::new();
                };
                let Some(i) = setup.card_of(&kb) else {
                    return Vec::new();
                };
                let at = id.index as usize;
                match &mut setup.cards[i].phase {
                    Phase::Account { focus }
                    | Phase::World { focus }
                    | Phase::Ready { focus }
                    | Phase::Pack { focus } => {
                        *focus = at;
                    }
                    Phase::Login => return Vec::new(),
                }
                self.split_press(kb, NavInput::Accept)
            }
            _ => Vec::new(),
        }
    }
}

/// Whether several keyboards can each be a player's here (`pgl_core::split::seats`), by a real open of every keyboard
/// and mouse under `sys_input`'s nodes.
pub fn split_access(sys_input: &std::path::Path) -> pgl_core::split::seats::Access {
    use pgl_core::split::seats;
    seats::access(&seats::kbm_devices(sys_input), seats::readable)
}

/// The command that starts `instance`: Play, or straight into `server` („Dołącz” on a server).
fn play_cmd(instance: String, server: Option<String>) -> Cmd {
    match server {
        Some(address) => Cmd::JoinServer { instance, address },
        None => Cmd::Play { instance },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::SteamAccount;
    use pgl_core::Phase;
    use pgl_core::steam::shortcut::{UserProblem, UserReport};

    const ACCEPT: Msg = Msg::Nav(NavInput::Accept);
    const BACK: Msg = Msg::Nav(NavInput::Back);

    fn state() -> AppState {
        AppState::new(&AppSettings::default())
    }

    /// A fake `/sys/class/input`: two identical Flydigi pads on two ports, each dongle with a keyboard node.
    fn flydigi_sys() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let mk = |ev: &str, phys: &str, js: bool, ev_caps: &str, key: &str| {
            let dev = tmp.path().join(ev).join("device");
            std::fs::create_dir_all(dev.join("id")).unwrap();
            std::fs::create_dir_all(dev.join("capabilities")).unwrap();
            if js {
                std::fs::create_dir_all(dev.join("js0")).unwrap();
            }
            for (f, v) in [
                ("id/vendor", "37d7"),
                ("id/product", "2501"),
                ("name", "Flydigi Apex 5"),
            ] {
                std::fs::write(dev.join(f), v).unwrap();
            }
            std::fs::write(dev.join("uniq"), "").unwrap();
            std::fs::write(dev.join("phys"), phys).unwrap();
            std::fs::write(dev.join("capabilities/ev"), ev_caps).unwrap();
            std::fs::write(dev.join("capabilities/key"), key).unwrap();
        };
        let kbd = "fffffffffffffffe";
        mk("event5", "usb-0000:0a:00.3-2.3/input0", true, "1b", "");
        mk(
            "event6",
            "usb-0000:0a:00.3-2.3/input1",
            false,
            "120013",
            kbd,
        );
        mk("event7", "usb-0000:0a:00.3-3.3/input0", true, "1b", "");
        mk(
            "event8",
            "usb-0000:0a:00.3-3.3/input1",
            false,
            "120013",
            kbd,
        );
        tmp
    }

    /// „Wsparcie VR”: off by default, beside the three support switches on Ustawienia; A switches
    /// it and the change is saved with the settings; a saved „on” is the Library's at the next start.
    #[test]
    fn ustawienia_has_the_vr_switch_off_by_default_and_saves_it() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        assert!(!s.library.vr_support && !s.settings().vr);
        s.push(Screen::Settings);
        // In the switches' column, beside Dodaj do Steam.
        assert!(
            (s.rows_for(Screen::Settings).iter())
                .any(|r| *r == [ids::OPEN_STEAM, library::ids::VR_SUPPORT])
        );
        s.focus.top_mut().set(library::ids::VR_SUPPORT);
        assert_eq!(
            s.accept_hint(library::ids::VR_SUPPORT),
            Some(Str::LibTurnOn)
        );
        s.library.vr_probe = library::VrProbe(|| false);
        let cmds = s.activate(library::ids::VR_SUPPORT);
        assert!(matches!(cmds.last(), Some(Cmd::SaveSettings(set)) if set.vr));
        assert!(s.library.vr_support && s.library.vr_needs_runtime());
        assert_eq!(s.screen(), Screen::Settings, "A switches, it opens nothing");
        let cmds = s.activate(library::ids::VR_SUPPORT);
        assert!(matches!(cmds.last(), Some(Cmd::SaveSettings(set)) if !set.vr));
        assert!(!s.library.vr_support);
    }

    /// „Status na Discordzie”: on by default, beside Konto; A switches it (the hint says which way) and
    /// the change is saved with the settings.
    #[test]
    fn ustawienia_has_the_discord_switch_on_by_default_and_saves_it() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        assert!(s.discord && s.settings().discord);
        s.push(Screen::Settings);
        assert!(
            (s.rows_for(Screen::Settings).iter())
                .any(|r| *r == [ids::OPEN_DIAGNOSTICS, ids::DISCORD])
        );
        s.focus.top_mut().set(ids::DISCORD);
        assert_eq!(s.accept_hint(ids::DISCORD), Some(Str::LibTurnOff));
        let cmds = s.activate(ids::DISCORD);
        assert!(matches!(cmds.last(), Some(Cmd::SaveSettings(set)) if !set.discord));
        assert!(!s.discord);
        assert_eq!(s.accept_hint(ids::DISCORD), Some(Str::LibTurnOn));
        assert_eq!(s.screen(), Screen::Settings, "A switches, it opens nothing");
        let cmds = s.activate(ids::DISCORD);
        assert!(matches!(cmds.last(), Some(Cmd::SaveSettings(set)) if set.discord));
        assert!(s.discord);
    }

    /// The redesign: the three support switches are one row of Ustawienia, on by default,
    /// switched by A there (with the hint naming what A does); the split one off hides Home's split tab; the pad off
    /// makes the split one say why instead of switching; each change is saved.
    #[test]
    fn ustawienia_holds_the_support_switches() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        assert!(s.library.pad_support && s.library.split_on() && s.library.lan_support);
        s.push(Screen::Settings);
        // The switches' column (review item 12): one a line, under one another.
        let column: Vec<FocusId> = (s.rows_for(Screen::Settings).iter())
            .filter_map(|r| r.get(1).copied())
            .collect();
        assert_eq!(
            column[..3],
            [
                library::ids::PAD_SUPPORT,
                library::ids::SPLIT_SUPPORT,
                library::ids::LAN_SUPPORT,
            ]
        );
        // Not on Home's Biblioteka any more.
        s.home_tab = HomeTab::Library;
        assert!(
            !(s.rows_for(Screen::Home).concat())
                .iter()
                .any(|id| library::is_support_switch(*id))
        );
        s.home_tab = HomeTab::Play;
        s.focus.top_mut().set(library::ids::SPLIT_SUPPORT);
        assert_eq!(
            s.accept_hint(library::ids::SPLIT_SUPPORT),
            Some(Str::LibTurnOff)
        );
        let cmds = s.activate(library::ids::SPLIT_SUPPORT);
        assert!(matches!(cmds.last(), Some(Cmd::SaveSettings(_))));
        assert!(!s.library.split_on() && !s.settings().split);
        assert!(!HomeTab::shown(s.library.split_on()).contains(&HomeTab::Split));
        assert_eq!(s.screen(), Screen::Settings, "A switches, it opens nothing");
        s.activate(library::ids::SPLIT_SUPPORT);
        assert!(s.library.split_on());
        // The pad off: the split switch says why and stays as it is.
        s.activate(library::ids::PAD_SUPPORT);
        assert!(!s.library.pad_support && !s.library.split_on());
        assert_eq!(
            s.accept_hint(library::ids::SPLIT_SUPPORT),
            Some(Str::Select)
        );
        s.activate(library::ids::SPLIT_SUPPORT);
        assert!(s.library.split_support && !s.library.split_on());
        let cmds = s.activate(library::ids::LAN_SUPPORT);
        assert!(!s.library.lan_support);
        assert!(matches!(cmds.last(), Some(Cmd::SaveSettings(_))));
        // B goes back to Home's Graj.
        s.update(Msg::Nav(NavInput::Back));
        assert_eq!((s.screen(), s.home_tab), (Screen::Home, HomeTab::Play));
    }

    #[test]
    fn the_librarys_split_or_pad_switch_off_hides_the_split_setup() {
        for pad_off in [false, true] {
            let sys = flydigi_sys();
            let mut s = state();
            s.sys_input = sys.path().to_path_buf();
            s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
            s.home_tab = HomeTab::Split;
            s.apply(library::Effect::SplitNext);
            assert!(s.split_routes());
            if pad_off {
                s.library.pad_support = false;
            } else {
                s.library.split_support = false;
            }
            // Hidden at once, before the switch's effect is applied.
            assert!(!s.split_page_shown() && !s.split_routes());
            let cmds = s.apply(library::Effect::Switched);
            assert!(matches!(cmds.last(), Some(Cmd::SaveSettings(_))));
            assert_eq!(s.home_tab, HomeTab::Library);
            assert!(s.split_setup.is_none());
            assert!(!HomeTab::shown(s.library.split_on()).contains(&HomeTab::Split));
            // A pad's A no longer joins anything.
            s.update(Msg::Pad(PadEvent::NavOf(
                "/dev/input/event7".into(),
                NavInput::Accept,
            )));
            assert!(s.split_setup.is_none());
        }
    }

    /// The split setup open with 3 slots and pads on `event1`, `event2`… joined (no sysfs: event nodes as they are).
    #[cfg(unix)]
    fn joined(pads: u8) -> AppState {
        let mut s = state();
        s.sys_input = "/nonexistent-sysfs".into();
        s.update(Msg::Backend(BackendEvent::Accounts(vec![
            steve(),
            PlayerSummary {
                name: "Alex".into(),
                uuid: "2".into(),
                needs_sign_in: false,
            },
            PlayerSummary {
                name: "Kai".into(),
                uuid: "3".into(),
                needs_sign_in: false,
            },
        ])));
        s.home_tab = HomeTab::Split;
        s.library.players = pads;
        s.apply(library::Effect::SplitNext);
        for n in 1..=pads {
            s.update(pad_of(n, NavInput::Accept));
        }
        assert_eq!(cards(&s).len(), usize::from(pads));
        s
    }

    #[cfg(unix)]
    fn pad_of(n: u8, nav: NavInput) -> Msg {
        Msg::Pad(PadEvent::NavOf(format!("/dev/input/event{n}"), nav))
    }

    #[cfg(unix)]
    fn drives(n: u8, here: bool) -> Msg {
        Msg::Pad(PadEvent::Drives(format!("/dev/input/event{n}"), here))
    }

    #[cfg(unix)]
    fn cards(s: &AppState) -> &[crate::split_setup::Card] {
        &s.split_setup.as_ref().unwrap().cards
    }

    /// A pad that went leaves its slot free, player 1's too: the next player hosts and the others go on.
    #[cfg(unix)]
    #[test]
    fn a_pad_that_goes_gives_its_card_back() {
        use crate::split_setup::{Phase, Who};
        let node = |n: u8| Who::Pad(format!("/dev/input/event{n}"));
        let mut s = joined(3);
        s.update(pad_of(2, NavInput::Accept));
        s.update(drives(3, false));
        assert_eq!(cards(&s).len(), 2);
        // A device without a card changes nothing.
        s.update(drives(9, false));
        assert_eq!(cards(&s).len(), 2);
        s.update(drives(1, false));
        assert_eq!(cards(&s).len(), 1);
        assert_eq!(cards(&s)[0].who, node(2), "the next player hosts");
        assert_eq!(cards(&s)[0].pick.as_deref(), Some("2"));
        // The new player 1's pad reaches his world list: his card is player 1's now.
        s.update(pad_of(2, NavInput::Move(crate::input::Dir::Down)));
        s.update(pad_of(2, NavInput::Accept));
        assert!(matches!(cards(&s)[0].phase, Phase::World { .. }));
        // The slots are free for others.
        s.update(pad_of(5, NavInput::Accept));
        assert_eq!(cards(&s)[1].who, node(5));
    }

    /// A pad that slept and is back needs one A: its account and game are still picked.
    #[cfg(unix)]
    #[test]
    fn a_pad_that_comes_back_keeps_its_sign_in() {
        let mut s = joined(2);
        s.update(pad_of(1, NavInput::Accept));
        s.update(Msg::Backend(BackendEvent::Accounts(s.accounts.clone())));
        // Player 2 as a guest: a sign-in no list could give back.
        for _ in 0..4 {
            s.update(pad_of(2, NavInput::Move(crate::input::Dir::Down)));
        }
        let cmds = s.update(pad_of(2, NavInput::Accept));
        assert!(matches!(cmds[..], [Cmd::StartGuestLogin]), "{cmds:?}");
        s.update(Msg::Backend(BackendEvent::GuestDone(PlayerSummary {
            name: "Gosia".into(),
            uuid: "g".into(),
            needs_sign_in: false,
        })));
        assert!(s.split_setup.as_ref().unwrap().ready());
        s.update(drives(2, false));
        assert_eq!(cards(&s).len(), 1);
        s.update(drives(2, true));
        s.update(pad_of(2, NavInput::Accept));
        assert_eq!(cards(&s)[1].pick.as_deref(), Some("g"));
        assert!(s.split_setup.as_ref().unwrap().ready());
        // Player 1 slept: the guest cannot host, player 1 comes back with his account.
        s.update(drives(1, false));
        assert_eq!(cards(&s)[0].pick, None, "a guest is no player 1");
        s.update(pad_of(1, NavInput::Accept));
        assert_eq!(cards(&s)[1].pick.as_deref(), Some("1"));
        // The guest makes room and joins behind: no new code.
        s.update(pad_of(2, NavInput::Back));
        assert_eq!(cards(&s)[0].pick.as_deref(), Some("1"));
        s.update(pad_of(2, NavInput::Accept));
        assert_eq!(cards(&s)[1].pick.as_deref(), Some("g"));
        // Another player took the account meanwhile: it is his.
        let mut s = joined(3);
        s.update(pad_of(1, NavInput::Accept));
        s.update(pad_of(2, NavInput::Accept));
        s.update(drives(2, false));
        s.update(pad_of(3, NavInput::Move(crate::input::Dir::Up)));
        s.update(pad_of(3, NavInput::Accept));
        assert_eq!(cards(&s)[1].pick.as_deref(), Some("2"));
        s.update(pad_of(2, NavInput::Accept));
        assert_eq!(cards(&s)[2].pick, None);
    }

    /// A pad that goes while its card waits for a code: the code is cancelled and another card can ask for one.
    #[cfg(unix)]
    #[test]
    fn a_pad_that_goes_during_its_sign_in_cancels_the_code() {
        let mut s = joined(2);
        for _ in 0..3 {
            s.update(pad_of(2, NavInput::Move(crate::input::Dir::Down)));
        }
        s.update(pad_of(2, NavInput::Move(crate::input::Dir::Up)));
        let cmds = s.update(pad_of(2, NavInput::Accept));
        assert!(matches!(cmds[..], [Cmd::StartLogin]), "{cmds:?}");
        let cmds = s.update(drives(2, false));
        assert!(matches!(cmds[..], [Cmd::CancelLogin]), "{cmds:?}");
        assert_eq!(s.login, LoginView::Idle);
        assert_eq!(cards(&s).len(), 1);
    }

    /// Nothing moves while the session starts; a pad still gone when the start failed leaves with the next press,
    /// one that is back stays. The failed start's words stand on the right cards.
    #[cfg(unix)]
    #[test]
    fn a_pad_that_goes_during_the_start_leaves_after_it_failed() {
        let fail = |n| {
            Msg::Backend(BackendEvent::SplitFailed {
                player: Some(n),
                message: format!("nie {n}"),
            })
        };
        let start = || {
            let mut s = joined(3);
            for n in 1..=3 {
                s.update(pad_of(n, NavInput::Accept));
            }
            s.update(pad_of(1, NavInput::Menu));
            assert!(s.split_running);
            s.update(drives(1, false));
            assert_eq!(cards(&s).len(), 3, "the start goes on");
            s
        };
        let mut s = start();
        s.update(fail(2));
        s.update(fail(3));
        assert_eq!(cards(&s)[1].error.as_deref(), Some("nie 2"));
        assert_eq!(cards(&s)[2].error.as_deref(), Some("nie 3"));
        s.update(pad_of(2, NavInput::Move(crate::input::Dir::Down)));
        assert_eq!(cards(&s).len(), 2);
        assert_eq!(cards(&s)[0].pick.as_deref(), Some("2"));
        let mut s = start();
        s.update(drives(1, true));
        s.update(fail(2));
        s.update(pad_of(2, NavInput::Move(crate::input::Dir::Down)));
        assert_eq!(cards(&s).len(), 3);
    }

    // Linux's pads (sysfs, /dev/input nodes); the Windows join screen has its own test.
    #[cfg(unix)]
    #[test]
    fn player_one_picking_a_pack_moves_the_library_and_jak_gracz_1_follows_it() {
        use crate::library::{Instance, Load, Loader, Text};
        let game = |id: &str, pad: Option<bool>| Instance {
            id: id.into(),
            name: Text::new(id, id),
            minecraft: "26.3".into(),
            loader: Loader::Fabric,
            mods: 0,
            last_played: None,
            pack: None,
            own: false,
            pad,
            voice_chat: false,
            split: pad,
            retired_note: false,
            follows: None,
            neoforge_beta: false,
            moved_note: None,
            made: true,
            icon: Default::default(),
        };
        let sys = flydigi_sys();
        let mut s = state();
        s.sys_input = sys.path().to_path_buf();
        s.update(Msg::Backend(BackendEvent::Accounts(vec![
            steve(),
            PlayerSummary {
                name: "Alex".into(),
                uuid: "2".into(),
                needs_sign_in: false,
            },
        ])));
        s.library.instance = "main".into();
        s.library.instances = Load::Ready(vec![
            game("main", Some(true)),
            game("plynne", Some(true)),
            game("old", None),
            // A game of a version whose module is not released (release 1.0): offered for split without pads
            // .
            Instance {
                minecraft: "1.8.9".into(),
                ..game("beta", None)
            },
        ]);
        s.home_tab = HomeTab::Split;
        // The Library on the 1.8.9 game (a module not released): the split starts on it, keyboards only.
        s.library.instance = "beta".into();
        s.apply(library::Effect::SplitNext);
        assert_eq!(s.split_setup.as_ref().unwrap().pack_of(0), "beta");
        s.update(Msg::Pad(PadEvent::NavOf(
            "/dev/input/event7".into(),
            NavInput::Accept,
        )));
        assert!(
            s.split_setup.as_ref().unwrap().cards.is_empty(),
            "no pad joins a game without our pad mod"
        );
        s.split_setup = None;
        s.library.instance = "main".into();
        s.apply(library::Effect::SplitNext);
        let pad = |n: &str, nav| Msg::Pad(PadEvent::NavOf(format!("/dev/input/{n}"), nav));
        let down = crate::input::Dir::Down;
        for n in ["event7", "event5", "event7", "event5"] {
            s.update(pad(n, NavInput::Accept));
        }
        let packs = s.split_packs();
        assert_eq!(packs[0].id, "main", "Moje gry's order");
        assert!(!packs.iter().find(|p| p.id == "old").unwrap().pad);
        assert!(
            !packs.iter().find(|p| p.id == "beta").unwrap().pad,
            "a version not released: offered without pads"
        );
        let _ = s.library.take_requests();
        // Player 1: up to „Paczka”, A, down to Płynne, A: the Library's game is Płynne, its worlds read again.
        s.update(pad("event7", NavInput::Move(crate::input::Dir::Up)));
        s.update(pad("event7", NavInput::Accept));
        s.update(pad("event7", NavInput::Move(down)));
        s.update(pad("event7", NavInput::Accept));
        assert_eq!(s.library.instance, "plynne");
        assert!(
            s.library
                .take_requests()
                .contains(&library::Request::Worlds {
                    instance: "plynne".into()
                })
        );
        let cmds = s.update(pad("event7", NavInput::Menu));
        let Some(Cmd::SplitStart(req)) = cmds.first() else {
            panic!("no SplitStart: {cmds:?}");
        };
        assert_eq!(req.players[0].instance, "plynne");
        assert_eq!(req.players[1].instance, "plynne", "„Jak gracz 1”");
    }

    /// Windows: no sysfs; a pad joins by its XInput pin (`XInput#<slot>`, what the game's SDL3 calls it),
    /// the keyboard is offered, a name that is no XInput pin joins nothing, and the request carries the pins.
    #[cfg(windows)]
    #[test]
    fn on_windows_pads_join_by_their_xinput_slot_and_the_keyboard_is_offered() {
        use crate::split_setup::Who;
        let mut s = state();
        s.sys_input = std::path::PathBuf::from(r"C:\nonexistent-sysfs");
        s.update(Msg::Backend(BackendEvent::Accounts(vec![
            steve(),
            PlayerSummary {
                name: "Alex".into(),
                uuid: "2".into(),
                needs_sign_in: false,
            },
            PlayerSummary {
                name: "Kai".into(),
                uuid: "3".into(),
                needs_sign_in: false,
            },
        ])));
        s.home_tab = HomeTab::Split;
        s.library.players = 3;
        s.apply(library::Effect::SplitNext);
        assert!(s.split_setup.as_ref().unwrap().keyboard_offered);
        let pad = |n: &str, nav| Msg::Pad(PadEvent::NavOf(n.to_string(), nav));
        s.update(pad("/dev/input/event7", NavInput::Accept));
        s.update(pad("XInput#4", NavInput::Accept));
        assert!(s.split_setup.as_ref().unwrap().cards.is_empty());
        s.update(pad("XInput#1", NavInput::Accept));
        s.update(pad("XInput#0", NavInput::Accept));
        s.update(Msg::Nav(NavInput::Accept));
        let setup = s.split_setup.as_ref().unwrap();
        assert_eq!(setup.cards.len(), 3);
        assert_eq!(setup.cards[0].who, Who::Pad("XInput#1".into()));
        assert_eq!(setup.cards[2].who, Who::Keyboard);
        assert!(setup.cards.iter().all(|c| c.port.is_none()));
    }

    // Linux's pads (sysfs, /dev/input nodes); the Windows join screen has its own test.
    #[cfg(unix)]
    #[test]
    fn on_the_split_setup_each_pad_moves_only_its_own_card_and_the_dongles_keyboards_count_for_nothing()
     {
        use crate::split_setup::{Phase, Who};
        let sys = flydigi_sys();
        let mut s = state();
        s.sys_input = sys.path().to_path_buf();
        s.update(Msg::Backend(BackendEvent::Accounts(vec![
            steve(),
            PlayerSummary {
                name: "Alex".into(),
                uuid: "2".into(),
                needs_sign_in: false,
            },
        ])));
        s.update(Msg::Backend(BackendEvent::PadHints(vec![(
            "usb-0000:0a:00.3-3.3".into(),
            "2".into(),
        )])));
        s.home_tab = HomeTab::Split;
        s.apply(library::Effect::SplitNext);
        let setup = s.split_setup.as_ref().unwrap();
        assert!(!setup.keyboard_offered, "only the dongles' keyboard nodes");
        let pad = |n: &str, nav| Msg::Pad(PadEvent::NavOf(format!("/dev/input/{n}"), nav));
        // Enter on a keyboard, the dongle's keyboard node and a node that is no pad: no card.
        s.update(Msg::Nav(NavInput::Accept));
        s.update(pad("event6", NavInput::Accept));
        assert!(s.split_setup.as_ref().unwrap().cards.is_empty());
        s.update(pad("event7", NavInput::Accept));
        s.update(pad("event5", NavInput::Accept));
        let setup = s.split_setup.as_ref().unwrap();
        assert_eq!(setup.cards[0].who, Who::Pad("/dev/input/event7".into()));
        assert_eq!(setup.cards[0].port.as_deref(), Some("usb-0000:0a:00.3-3.3"));
        // Player 2 (pad on port 2.3, no hint) starts on the first account free.
        assert_eq!(setup.cards[1].phase, Phase::Account { focus: 1 });
        s.update(pad("event5", NavInput::Move(crate::input::Dir::Down)));
        let setup = s.split_setup.as_ref().unwrap();
        assert_eq!(setup.cards[0].phase, Phase::Account { focus: 0 });
        assert_eq!(setup.cards[1].phase, Phase::Account { focus: 2 });
        // Both pick, player 1 starts: one request with both nodes and ports, in join order.
        s.update(pad("event7", NavInput::Accept));
        s.update(pad("event5", NavInput::Move(crate::input::Dir::Up)));
        s.update(pad("event5", NavInput::Accept));
        let cmds = s.update(pad("event7", NavInput::Menu));
        let Some(Cmd::SplitStart(req)) = cmds.first() else {
            panic!("no SplitStart: {cmds:?}");
        };
        assert_eq!(
            req.players[0].pad_nodes,
            [std::path::PathBuf::from("/dev/input/event7")]
        );
        assert_eq!(req.players[0].uuid, "1");
        assert_eq!(req.players[1].uuid, "2");
        assert_eq!(
            req.players[1].pad_hint.as_deref(),
            Some("usb-0000:0a:00.3-2.3")
        );
        assert!(s.split_running);
        // The summary ends the setup; the tab's first step shows it.
        s.update(Msg::Backend(BackendEvent::SplitSummary(vec![
            crate::library::Text::new("Gracz 1: zagrane", "Player 1: played"),
        ])));
        assert!(s.split_setup.is_none() && !s.split_running);
        assert_eq!(s.split_summary, ["Gracz 1: zagrane"]);
        // The English UI shows the English line.
        let mut en = s.clone();
        en.lang = Lang::En;
        en.update(Msg::Backend(BackendEvent::SplitSummary(vec![
            crate::library::Text::new("Gracz 1: zagrane", "Player 1: played"),
        ])));
        assert_eq!(en.split_summary, ["Player 1: played"]);
    }

    fn ready() -> JavaTile {
        JavaTile::Ready {
            version: "26.3".into(),
        }
    }

    fn with_tile(tile: JavaTile) -> AppState {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        s.update(Msg::Backend(BackendEvent::Home(tile)));
        s
    }

    /// Review item 8: one rule for every question's first focus. A question whose „Tak” loses something starts on
    /// „Anuluj”; one that only adds starts on the action, so A on a pad does what the player just asked for.
    #[test]
    fn a_question_starts_on_cancel_only_where_its_answer_loses_something() {
        use library::Confirm as C;
        let plan = |problems: Vec<String>| library::ModPlan {
            token: 1,
            name: "Sodium".into(),
            kind: library::ContentKind::Mod,
            items: vec![],
            already: vec![],
            problems,
            offer: None,
        };
        let text = |s: &str| library::Text::new(s, s);
        let cases: Vec<(Modal, FocusId)> = vec![
            (Modal::ConfirmLogout, ids::MODAL_NO),
            (
                Modal::ConfirmRemoveAccount {
                    uuid: "1".into(),
                    name: "Steve".into(),
                },
                ids::MODAL_NO,
            ),
            (Modal::ConfirmStopGame, ids::MODAL_NO),
            (Modal::ConfirmSteamRestart, ids::MODAL_NO),
            (Modal::ConfirmRestoreVersions, ids::MODAL_NO),
            (Modal::ConfirmRepair, ids::MODAL_YES),
            (Modal::UpdateOffer, ids::MODAL_YES),
            (Modal::UpdateReady, ids::MODAL_YES),
            (Modal::Library(C::Install(plan(vec![]))), ids::MODAL_YES),
            // A blocked plan has only „Anuluj”.
            (
                Modal::Library(C::Install(plan(vec!["no".into()]))),
                ids::MODAL_NO,
            ),
            (
                Modal::Library(C::Duplicate {
                    id: "a".into(),
                    name: text("A"),
                    worlds: false,
                }),
                ids::MODAL_YES,
            ),
            (
                Modal::Library(C::Export {
                    id: "a".into(),
                    name: text("A"),
                    worlds: false,
                }),
                ids::MODAL_YES,
            ),
            (
                Modal::Library(C::NewPackWithWorld {
                    kept: "w".into(),
                    name: "W".into(),
                    minecraft: "26.3".into(),
                }),
                ids::MODAL_YES,
            ),
            (
                Modal::Library(C::RemoveInstance {
                    id: "a".into(),
                    name: text("A"),
                    ready: false,
                    keep_worlds: true,
                    keep_servers: true,
                }),
                ids::MODAL_NO,
            ),
            (
                Modal::Library(C::RemoveServer {
                    id: "s".into(),
                    name: "S".into(),
                }),
                ids::MODAL_NO,
            ),
            (
                Modal::Library(C::DeleteWorld {
                    id: "w".into(),
                    name: "W".into(),
                }),
                ids::MODAL_NO,
            ),
            (
                Modal::Library(C::UpgradeTarget {
                    world: "w".into(),
                    target: "b".into(),
                    from: "1.20".into(),
                    to: "26.3".into(),
                }),
                ids::MODAL_NO,
            ),
            (
                Modal::Library(C::OlderTarget {
                    world: "w".into(),
                    target: "b".into(),
                    moving: true,
                }),
                ids::MODAL_NO,
            ),
        ];
        for (modal, want) in cases {
            let mut s = with_tile(ready());
            s.open_modal(modal.clone());
            assert_eq!(s.focus.current(), want, "{modal:?}");
        }
    }

    fn steve() -> PlayerSummary {
        PlayerSummary {
            name: "Steve".into(),
            uuid: "1".into(),
            needs_sign_in: false,
        }
    }

    fn mv(d: Dir) -> Msg {
        Msg::Nav(NavInput::Move(d))
    }

    /// A failed Play.
    fn failed(kind: ErrorKind, auth: Option<AuthError>) -> Msg {
        failed_in(Origin::Play, kind, auth)
    }

    fn failed_in(origin: Origin, kind: ErrorKind, auth: Option<AuthError>) -> Msg {
        Msg::Backend(BackendEvent::Failed(
            origin,
            Failure {
                kind,
                auth,
                service: None,
            },
        ))
    }

    const NETWORK: Failure = Failure {
        kind: ErrorKind::Network,
        auth: None,
        service: None,
    };

    /// Review item 16: a pointer resting over the window as it opens (GPUI reports a hover for the item under it)
    /// leaves Home's focus, and its ring, on the tile. An item the moving pointer focused and left is not drawn
    /// focused, so A there only shows it again and names nothing in the hints.
    #[test]
    fn home_opens_on_the_tile_whatever_a_resting_pointer_hovers() {
        let skin = ids::SETTINGS;
        let hover = |id| Msg::Pointer { id, click: false };
        let mut s = with_tile(ready());
        assert_eq!(s.focus.current(), ids::JAVA);
        s.update(hover(skin));
        assert_eq!(s.focus.current(), ids::JAVA, "a resting pointer's hover");
        assert!(s.shows_focus(ids::JAVA));
        assert_eq!(s.accept_hint(ids::JAVA), Some(Str::Play));
        s.update(Msg::PointerMoved);
        s.update(hover(skin));
        assert_eq!(s.focus.current(), skin, "a moving pointer focuses");
        s.update(Msg::PointerLeft { id: skin });
        assert!(!s.shows_focus(skin));
        assert_eq!(s.update(ACCEPT), [], "A on a focus not drawn");
        assert_eq!(s.screen(), Screen::Home);
        assert!(s.shows_focus(skin), "A showed it again");
        s.update(ACCEPT);
        assert_ne!(s.screen(), Screen::Home, "and the next A opens Skórka");
    }

    #[test]
    fn a_resting_pointer_never_takes_the_keys_focus() {
        // Audit item 4: after a key, a hover (content moved under a resting pointer) leaves the focus where the keys
        // put it; a real move wakes the pointer and its hover focuses again. The pad puts it to rest the same way.
        let mut s = with_tile(ready());
        s.open(Screen::Settings);
        let rows = s.focus.top().rows().to_vec();
        let (first, other) = (rows[0][0], rows[1][0]);
        assert!(
            !s.pointer_live,
            "the pointer is at rest until it moves (review item 16)"
        );
        s.update(Msg::PointerMoved);
        s.update(Msg::Pointer {
            id: other,
            click: false,
        });
        assert_eq!(s.focus.current(), other);
        s.update(mv(Dir::Up));
        assert_eq!(s.focus.current(), first);
        assert!(s.pointer_counts(), "a move is to be told now");
        s.update(Msg::Pointer {
            id: other,
            click: false,
        });
        assert_eq!(s.focus.current(), first, "a hover at rest is ignored");
        s.update(Msg::PointerMoved);
        assert!(s.pointer_live);
        s.update(Msg::Pointer {
            id: other,
            click: false,
        });
        assert_eq!(s.focus.current(), other, "a moving pointer focuses");
        s.update(Msg::Pad(PadEvent::Nav(NavInput::Move(Dir::Up))));
        assert!(!s.pointer_live);
        assert_eq!(s.last_key_or_pad, Some(Device::Pad));
        // In gaming mode too (a trackpad), and a click always counts.
        s.gaming_mode = true;
        assert!(s.pointer_counts());
        s.update(Msg::Pointer {
            id: other,
            click: true,
        });
        assert!(s.pointer_live);
    }

    #[test]
    fn left_and_right_turn_the_skin_model_at_a_rows_end() {
        // Audit item 28: keyboard only, the model turns by a step each way.
        let mut s = with_tile(ready());
        s.open(Screen::Library(Page::Skins));
        let start = s.library.skin_view.yaw;
        // Down to a row with one item, where Left and Right have nowhere to go.
        while s.focus.top().rows()[s.focus.top().row_of_current()].len() > 1
            || s.steps(s.focus.current())
        {
            let before = s.focus.current();
            s.update(mv(Dir::Down));
            if s.focus.current() == before {
                break;
            }
        }
        let yaw = s.library.skin_view.yaw;
        s.update(mv(Dir::Right));
        let turned = s.library.skin_view.yaw;
        assert!(
            ((turned - yaw).rem_euclid(360.0) - crate::library::skin3d::KEY_TURN).abs() < 0.01,
            "{yaw} -> {turned} (start {start})"
        );
        s.update(mv(Dir::Left));
        assert!(
            (s.library.skin_view.yaw - yaw)
                .rem_euclid(360.0)
                .min((yaw - s.library.skin_view.yaw).rem_euclid(360.0))
                < 0.01
        );
    }

    #[test]
    fn back_on_home_goes_to_the_tab_bar_then_to_graj() {
        // Audit item 6: Esc / B on Home always goes somewhere and never quits.
        let mut s = with_tile(ready());
        let profile = ids::home_tab(HomeTab::Profile.index());
        s.update(Msg::Pointer {
            id: profile,
            click: true,
        });
        assert_eq!(s.home_tab, HomeTab::Profile);
        s.update(mv(Dir::Down));
        assert_ne!(s.focus.current().name, profile.name, "into the tab");
        s.update(BACK);
        assert_eq!(s.focus.current(), profile, "first to the tab bar");
        s.update(BACK);
        assert_eq!(s.home_tab, HomeTab::Play, "then to Graj");
        assert_eq!(s.focus.current(), ids::home_tab(HomeTab::Play.index()));
        s.update(BACK);
        assert_eq!((s.screen(), s.home_tab), (Screen::Home, HomeTab::Play));
        assert!(!s.take_quit());
    }

    #[test]
    fn page_keys_and_home_end_move_by_pages_where_there_are_no_tabs() {
        // Audit items 9 and 31: Page Down/Up page the list (keyboard only; the pad's LB/RB are left as they were),
        // Home/End go to the first/last row; in an open log they page and jump its lines.
        let mut s = with_tile(ready());
        s.open(Screen::Settings);
        let rows = s.focus.top().rows().to_vec();
        let last = rows.last().unwrap()[0];
        let first = rows[0][0];
        s.update(Msg::Pad(PadEvent::Nav(NavInput::NextTab)));
        assert_eq!(s.focus.current(), first, "the pad's RB does nothing here");
        s.update(Msg::Nav(NavInput::NextTab));
        let paged = s.focus.top().row_of_current();
        assert_eq!(paged, (rows.len() - 1).min(PAGE_ROWS));
        s.update(Msg::Nav(NavInput::PrevTab));
        assert_eq!(s.focus.current(), first);
        s.update(Msg::Jump { end: true });
        assert_eq!(s.focus.current(), last);
        s.update(Msg::Jump { end: false });
        assert_eq!(s.focus.current(), first);
        assert_eq!(s.screen(), Screen::Settings);
        // A log of 100 lines.
        s.log_open = true;
        s.game_log_lines = Some((0..100).map(|i| format!("line {i}")).collect());
        s.log_top = 0;
        s.update(Msg::Nav(NavInput::NextTab));
        assert_eq!(s.log_top, PAGE_ROWS);
        s.update(Msg::Jump { end: true });
        assert_eq!(s.log_top, 99);
        s.update(Msg::Nav(NavInput::PrevTab));
        assert_eq!(s.log_top, 99 - PAGE_ROWS);
        s.update(Msg::Jump { end: false });
        assert_eq!(s.log_top, 0);
    }

    #[test]
    fn esc_in_a_text_field_first_leaves_only_the_field() {
        // Audit item 20: the typed text stays; the next Esc goes back.
        let (mut s, _svc) = on_search();
        s.update(Msg::Field(FieldInput::Text("iris".into())));
        s.update(BACK);
        assert_eq!(s.screen(), Screen::Library(Page::Mods));
        assert_ne!(s.focus.current(), library::ids::SEARCH);
        assert_eq!(search_text(&s), "iris");
        s.update(BACK);
        assert_ne!(s.screen(), Screen::Library(Page::Mods));
    }

    #[test]
    fn the_wheel_at_a_search_lists_end_asks_what_the_last_hit_does() {
        // Audit item 19: the same request as the focus on the last hit.
        let svc = library::Services::fake();
        let start = || {
            let (mut s, _) = on_search();
            s.update(Msg::Field(FieldInput::Text("a".into())));
            s.update(Msg::Nav(NavInput::Accept));
            serve_library(&mut s, &svc);
            s
        };
        let mut by_focus = start();
        let last = (by_focus.focus.root().rows().iter().flatten())
            .rfind(|id| id.name == "hit")
            .copied()
            .expect("hits");
        focus(&mut by_focus, last);
        let mut by_wheel = start();
        by_wheel.update(Msg::ListEnd);
        assert_eq!(
            by_wheel.take_library_requests(),
            by_focus.take_library_requests()
        );
    }

    #[test]
    fn tab_walks_every_item_once_and_changes_nothing() {
        // Audit item 1: Tab visits every row's items in reading order and comes round; Shift+Tab walks the same way
        // back; nothing is stepped, switched or opened on the way (a choice row's value, the language, the screen).
        for screen in [
            Screen::Home,
            Screen::Settings,
            Screen::Library(Page::NewGame),
            Screen::Library(Page::Versions),
        ] {
            let mut s = with_tile(ready());
            s.open(screen);
            let start = s.focus.current();
            let rows = s.focus.top().rows().to_vec();
            let (lang, tab) = (s.lang, s.home_tab);
            let mut seen = vec![start];
            for _ in 0..200 {
                assert!(s.update(Msg::TabStep { forward: true }).is_empty());
                assert_eq!(s.screen(), screen);
                if s.focus.current() == start {
                    break;
                }
                seen.push(s.focus.current());
            }
            assert_eq!(s.focus.current(), start, "{screen:?}: Tab comes round");
            for row in &rows {
                assert!(
                    row.iter().any(|id| seen.contains(id)),
                    "{screen:?}: row {row:?} never reached by Tab ({seen:?})"
                );
            }
            let unique: std::collections::HashSet<_> = seen.iter().collect();
            assert_eq!(unique.len(), seen.len(), "{screen:?}: {seen:?}");
            let mut back = vec![start];
            for _ in 1..seen.len() {
                s.update(Msg::TabStep { forward: false });
                back.push(s.focus.current());
            }
            back[1..].reverse();
            assert_eq!(back, seen, "{screen:?}: Shift+Tab walks back the same way");
            assert_eq!((s.lang, s.home_tab), (lang, tab));
            assert_eq!(s.last_input, Some(Device::Keyboard));
        }
    }

    #[test]
    fn home_has_java_then_account_settings_and_quit() {
        let s = state();
        assert_eq!(s.screen(), Screen::Home);
        assert_eq!(
            s.layer_for(Screen::Home).rows(),
            [
                (0..HomeTab::ALL.len())
                    .map(ids::home_tab)
                    .collect::<Vec<_>>(),
                vec![ids::JAVA],
                vec![ids::ACCOUNT, ids::SETTINGS, ids::QUIT],
                vec![ids::OPEN_PAD]
            ]
        );
        assert_eq!(s.focus.current(), ids::JAVA);
        assert_eq!(s.focus.top().rows(), s.layer_for(Screen::Home).rows());
    }

    /// Konto (the accounts: switch, add, remove) opens from three places – Graj's first button under the tile,
    /// „Konta” on Profil's card and Ustawienia's row – and the way back returns to the button it was opened from,
    /// on the tab it was opened from, also after a look into Skórka or a sign-in called off. The skin stays
    /// Profil's and Konto's: Graj has no Skórka. Signed out the tile and Profil's button sign in, and Profil has no
    /// „Konta” (Konto would offer the same sign-in).
    #[test]
    fn konto_opens_from_graj_profil_and_ustawienia_and_goes_back_there() {
        let mut s = signed_out();
        let play = s.rows_for(Screen::Home);
        assert!(!play.concat().contains(&library::ids::OPEN_SKINS));
        assert_eq!(play[2], vec![ids::ACCOUNT, ids::SETTINGS, ids::QUIT]);
        // Signed out: the tile signs in.
        assert_eq!(s.hero(), Hero::SignIn);
        assert_eq!(s.update(ACCEPT), [Cmd::StartLogin]);
        s.update(BACK);
        // Graj's button opens Konto signed out too: its card signs in.
        s.update(mv(Dir::Down));
        assert_eq!(s.focus.current(), ids::ACCOUNT);
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.screen(), Screen::Account);
        s.update(BACK);
        assert_eq!(
            (s.screen(), s.focus.current()),
            (Screen::Home, ids::ACCOUNT)
        );
        // Profil signs in too, and has Skórka.
        s.home_tab = HomeTab::Profile;
        assert_eq!(
            s.rows_for(Screen::Home)[1],
            vec![ids::account_action(0), library::ids::OPEN_SKINS]
        );
        s.focus_root_on(ids::account_action(0));
        assert_eq!(s.update(ACCEPT), [Cmd::StartLogin]);

        // Signed in, from Graj: Down from the tile is the account button.
        let click = |id| Msg::Pointer { id, click: true };
        let mut s = with_tile(ready());
        s.update(click(library::ids::OPEN_SKINS));
        assert_eq!(s.screen(), Screen::Home, "Graj has no Skórka");
        s.update(click(ids::PROFILE_ACCOUNTS));
        assert_eq!(s.screen(), Screen::Home, "„Konta” is Profil's");
        s.update(mv(Dir::Down));
        assert_eq!(s.focus.current(), ids::ACCOUNT);
        s.update(ACCEPT);
        assert_eq!(s.screen(), Screen::Account);
        assert!(
            s.rows_for(Screen::Account)
                .concat()
                .contains(&ids::ACCOUNT_ADD)
        );
        // A look into Skórka and back, then back again: Graj, on the button.
        s.update(click(library::ids::OPEN_SKINS));
        assert_eq!(s.screen(), Screen::Library(Page::Skins));
        s.update(BACK);
        assert_eq!(s.screen(), Screen::Account);
        s.update(BACK);
        assert_eq!(
            (s.screen(), s.home_tab, s.focus.current()),
            (Screen::Home, HomeTab::Play, ids::ACCOUNT)
        );
        // „Dodaj konto” called off: Konto again, and from it Graj.
        s.update(ACCEPT);
        assert_eq!(s.update(click(ids::ACCOUNT_ADD)), [Cmd::StartLogin]);
        assert_eq!(s.screen(), Screen::Login);
        s.update(BACK);
        assert_eq!(s.screen(), Screen::Account);
        s.update(BACK);
        assert_eq!(
            (s.screen(), s.home_tab, s.focus.current()),
            (Screen::Home, HomeTab::Play, ids::ACCOUNT)
        );
        // The mouse on the on-screen „Wstecz” does the same.
        s.update(click(ids::ACCOUNT));
        s.update(click(ids::BACK));
        assert_eq!(
            (s.screen(), s.focus.current()),
            (Screen::Home, ids::ACCOUNT)
        );

        // While a game runs the button opens nothing, as its neighbours.
        s.update(Msg::Backend(BackendEvent::GameStarted));
        s.update(click(ids::ACCOUNT));
        s.update(ACCEPT);
        assert_eq!(s.screen(), Screen::Home, "the game has the input");
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(0),
            log: "game.log".into(),
        }));

        // From Profil: „Konta” after Wyloguj and Skórka; back on Profil, on „Konta”.
        s.update(click(ids::home_tab(HomeTab::Profile.index())));
        assert_eq!(s.home_tab, HomeTab::Profile);
        assert_eq!(
            s.rows_for(Screen::Home)[1],
            vec![
                ids::account_action(0),
                library::ids::OPEN_SKINS,
                ids::PROFILE_ACCOUNTS
            ]
        );
        s.update(click(ids::ACCOUNT));
        assert_eq!(s.screen(), Screen::Home, "Graj's button is Graj's");
        s.update(mv(Dir::Down));
        s.update(mv(Dir::Right));
        s.update(mv(Dir::Right));
        assert_eq!(s.focus.current(), ids::PROFILE_ACCOUNTS);
        s.update(ACCEPT);
        assert_eq!(s.screen(), Screen::Account);
        s.update(BACK);
        assert_eq!(
            (s.screen(), s.home_tab, s.focus.current()),
            (Screen::Home, HomeTab::Profile, ids::PROFILE_ACCOUNTS)
        );
        s.update(click(library::ids::OPEN_SKINS));
        assert_eq!(s.screen(), Screen::Library(Page::Skins));

        // From Ustawienia, as before.
        let mut s = with_tile(ready());
        s.update(mv(Dir::Down));
        s.update(mv(Dir::Right));
        assert_eq!(s.focus.current(), ids::SETTINGS);
        s.update(ACCEPT);
        assert_eq!(s.focus.current(), ids::OPEN_ACCOUNT);
        s.update(ACCEPT);
        assert_eq!(s.screen(), Screen::Account);
        s.update(BACK);
        assert_eq!(
            (s.screen(), s.focus.current()),
            (Screen::Settings, ids::OPEN_ACCOUNT)
        );
    }

    #[test]
    fn b_closes_modal_then_pops_then_stops_on_home() {
        let mut s = with_tile(ready());
        s.update(mv(Dir::Down));
        s.update(mv(Dir::Right));
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.screen(), Screen::Settings);
        s.open_modal(Modal::Info("x".into()));
        assert_eq!(s.focus.depth(), 2);

        assert_eq!(s.update(BACK), []);
        assert_eq!(s.modal(), None);
        assert_eq!(s.screen(), Screen::Settings);
        assert_eq!(s.update(BACK), []);
        assert_eq!(s.screen(), Screen::Home);
        // Back where it came from.
        assert_eq!(s.focus.current(), ids::SETTINGS);
        for _ in 0..3 {
            assert_eq!(s.update(BACK), []);
            assert_eq!(s.screen(), Screen::Home);
            assert!(!s.take_quit(), "B on Home never quits");
        }
    }

    /// The highlight the pointer made goes when the pointer leaves the item, in
    /// either order of the two hover events; a key or the pad shows the focus again, where it is. A focus the
    /// pointer did not make (a key's, a message's first answer) stays shown whatever the pointer does.
    #[test]
    fn the_pointer_highlight_goes_when_the_pointer_leaves() {
        let hover = |id| Msg::Pointer { id, click: false };
        let mut s = with_tile(ready());
        s.update(Msg::PointerMoved);
        s.update(hover(ids::SETTINGS));
        assert!(s.shows_focus(ids::SETTINGS));
        s.update(Msg::PointerLeft { id: ids::SETTINGS });
        assert_eq!(
            s.focus.current(),
            ids::SETTINGS,
            "the focus stays for the keys"
        );
        assert!(!s.shows_focus(ids::SETTINGS), "but is not drawn");
        // A key shows it again, and moves it from there.
        s.update(Msg::Nav(NavInput::Move(Dir::Up)));
        assert!(s.shows_focus(s.focus.current()));
        // From one item to the next: the new one's "in" before the old one's "out", and the other way round.
        let mut s = with_tile(ready());
        s.update(Msg::PointerMoved);
        s.update(hover(ids::SETTINGS));
        s.update(hover(ids::JAVA));
        s.update(Msg::PointerLeft { id: ids::SETTINGS });
        assert!(s.shows_focus(ids::JAVA));
        s.update(Msg::PointerLeft { id: ids::JAVA });
        s.update(hover(ids::SETTINGS));
        assert!(s.shows_focus(ids::SETTINGS) && !s.shows_focus(ids::JAVA));
        // The keyboard's focus is not the pointer's to hide.
        let mut s = with_tile(ready());
        s.update(Msg::Nav(NavInput::Move(Dir::Down)));
        let focused = s.focus.current();
        s.update(Msg::PointerLeft { id: focused });
        assert!(s.shows_focus(focused));
        // Neither is a message's first answer, opened after the pointer left an item.
        let mut s = with_tile(ready());
        s.update(Msg::PointerMoved);
        s.update(hover(ids::SETTINGS));
        s.update(Msg::PointerLeft { id: ids::SETTINGS });
        s.open_modal(Modal::Info("x".into()));
        assert!(s.shows_focus(ids::MODAL_OK));
    }

    #[test]
    fn pointer_focuses_and_click_activates() {
        let mut s = with_tile(ready());
        s.update(Msg::PointerMoved);
        assert_eq!(
            s.update(Msg::Pointer {
                id: ids::SETTINGS,
                click: false
            }),
            []
        );
        assert_eq!(s.focus.current(), ids::SETTINGS);
        assert_eq!(s.screen(), Screen::Home);
        assert_eq!(
            s.update(Msg::Pointer {
                id: ids::JAVA,
                click: true
            }),
            [Cmd::play("main")]
        );
        assert_eq!(s.focus.current(), ids::JAVA);
        // An item that is not on screen (or lies under a message) is neither focused nor run.
        s.open_modal(Modal::Info("x".into()));
        assert_eq!(
            s.update(Msg::Pointer {
                id: ids::JAVA,
                click: true
            }),
            []
        );
        assert_eq!(s.focus.current(), ids::MODAL_OK);
    }

    /// A write to the game's files on its way (a backup, an install): Play waits for its answer.
    #[test]
    fn play_waits_for_a_library_write_in_flight() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        s.update(Msg::Backend(BackendEvent::Home(ready())));
        s.library_write_started();
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.toast.as_deref(), Some(t(Lang::Pl, Str::LibWritesBusy)));
        let act = library::Act::BackUpWorld {
            instance: "main".into(),
            id: "w".into(),
        };
        s.update(Msg::Library(library::Event::Answer(
            act,
            library::Outcome::Failed("x".into()),
        )));
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        assert!(s.play_pending());
    }

    /// The dev build's fixed offline player: the sign-in screen and the account screen are never reached, and
    /// Play is still Play; the game's start, run and exit go as with core.
    #[test]
    fn a_fixed_player_never_reaches_sign_in() {
        let mut s = state();
        s.fixed_player = true;
        s.banner = Some(Banner {
            pl: "pl line",
            en: "en line",
        });
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        s.update(Msg::Backend(BackendEvent::Home(JavaTile::InstallNeeded)));
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        assert_eq!(s.java, Some(JavaTile::Running));
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(0),
            log: "game.log".into(),
        }));
        s.update(Msg::Backend(BackendEvent::Home(ready())));
        assert_eq!(s.java, Some(ready()));
        assert_eq!(s.screen(), Screen::Home);

        // Settings' account row opens Konto: the player and „Skórka”, no sign-out (it could change nothing);
        // Profil the same.
        let only_skins = vec![vec![ids::BACK, library::ids::OPEN_SKINS]];
        s.update(Msg::Pointer {
            id: ids::SETTINGS,
            click: true,
        });
        s.update(Msg::Pointer {
            id: ids::OPEN_ACCOUNT,
            click: true,
        });
        assert_eq!(s.screen(), Screen::Account);
        assert_eq!(s.rows_for(Screen::Account), only_skins);
        s.update(BACK);
        s.update(BACK);
        assert_eq!(s.screen(), Screen::Home);
        s.home_tab = HomeTab::Profile;
        assert_eq!(s.rows_for(Screen::Home)[1], vec![library::ids::OPEN_SKINS]);
        s.home_tab = HomeTab::Play;
        // A sign-in failure or a tile that asks for sign-in does not open the sign-in screen.
        s.update(Msg::Backend(BackendEvent::LoginFailed(Failure {
            kind: ErrorKind::SignInAgain,
            auth: None,
            service: None,
        })));
        assert_eq!(s.screen(), Screen::Home);
        s.update(Msg::Backend(BackendEvent::Home(JavaTile::NeedsLogin)));
        assert_eq!(
            s.update(Msg::Pointer {
                id: ids::JAVA,
                click: true
            }),
            []
        );
        assert_eq!(s.screen(), Screen::Home);
        assert_eq!(s.banner.map(|b| b.text(Lang::En)), Some("en line"));
    }

    /// What the backend does not serve is never shown: the dev build's Java update, versions reset,
    /// hand-over probe and the launch rows it does not read; core's backend shows them all.
    #[test]
    fn controls_the_backend_does_not_serve_are_not_shown() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Home(ready())));
        let mut host = pgl_core::HostInfo::from_sources(|_| None, |_| None, |_| None);
        host.gaming_mode = false;
        host.gamescope = Some("/usr/bin/gamescope".into());
        let mut cfg = InstanceConfig::new("main", "26.3");
        cfg.extra_jvm_args = vec!["-XX:+UseZGC".into()];
        s.update(Msg::Backend(BackendEvent::Instance(
            cfg,
            host,
            Some(java21()),
        )));
        let full = s.advanced_rows();
        for id in [ids::ADV_JAVA, ids::ADV_GAMEMODE, ids::ADV_JVM_ARGS] {
            assert!(full.contains(&id), "{id:?} in {full:?}");
        }
        assert!(
            s.rows_for(Screen::Diagnostics)
                .contains(&vec![ids::DIAG_HANDOVER])
        );

        s.lacks = Lacks {
            java_update: true,
            version_reset: true,
            handover: true,
            launch_tuning: true,
        };
        s.reset_offered = true;
        let rows = s.advanced_rows();
        for id in [
            ids::ADV_JAVA,
            ids::ADV_VERSION,
            ids::ADV_GAMEMODE,
            ids::ADV_JVM_ARGS,
        ] {
            assert!(!rows.contains(&id), "{id:?} in {rows:?}");
        }
        assert_eq!(
            rows,
            vec![
                ids::ADV_HEAP,
                ids::ADV_REPAIR,
                ids::ADV_LOGS,
                ids::ADV_SHOTS
            ]
        );
        // One section says why the screen rows are gone.
        s.open(Screen::Advanced);
        assert_eq!(s.screen_rows_folded(), Some(Str::OwnStartTitle));
        assert!(
            !s.rows_for(Screen::Diagnostics)
                .contains(&vec![ids::DIAG_HANDOVER])
        );
        // Settings nobody can read: no reset to offer, so only the message and the way back.
        s.instance = None;
        s.no_settings = Some(NoSettings::Unreadable);
        assert_eq!(s.advanced_rows(), Vec::<FocusId>::new());
        assert_eq!(s.advanced_message(), Some(Str::AdvSettingsUnreadableFile));
    }

    #[test]
    fn java_tile_needs_login_opens_login() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Home(JavaTile::NeedsLogin)));
        assert_eq!(s.update(ACCEPT), [Cmd::StartLogin]);
        assert_eq!(s.screen(), Screen::Login);
        assert_eq!(s.login, LoginView::Starting);
    }

    #[test]
    fn java_tile_ready_plays() {
        let mut s = with_tile(ready());
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        assert_eq!(s.screen(), Screen::Home);
        let mut s = with_tile(JavaTile::UpdateAvailable { from: None });
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
    }

    /// With no game at all (every one removed, „Moja gra” too) Home's tile is one way to
    /// Biblioteka, never a Play that cannot start: A opens the Biblioteka tab, its hint says so,
    /// and no slider card stands under it.
    #[test]
    fn with_no_game_at_all_the_tile_leads_to_biblioteka() {
        let mut s = with_tile(ready());
        s.update(Msg::Library(library::Event::Instances(Ok(Vec::new()))));
        assert_eq!(s.hero(), Hero::NoGame);
        assert!(s.accepts(ids::JAVA));
        assert_eq!(s.accept_label(ids::JAVA), Str::TabLibrary);
        assert_eq!(s.library.slider_row(), None);
        s.focus_root_on(ids::JAVA);
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!((s.screen(), s.home_tab), (Screen::Home, HomeTab::Library));
        assert!(!s.starting, "no Play on its way");
        // A game made again: the tile plays.
        s.update(Msg::Library(library::Event::Instances(Ok(
            library::fake::instances(),
        ))));
        assert_eq!(s.hero(), Hero::Play);
    }

    #[test]
    fn nothing_is_started_before_the_first_answer_or_while_at_work() {
        let mut s = state();
        assert_eq!(s.java, None);
        assert_eq!(s.update(ACCEPT), []);
        let mut s = with_tile(ready());
        let p = Progress::step(Phase::Libraries, 12, 40);
        s.update(Msg::Backend(BackendEvent::Progress(p)));
        assert_eq!(s.java, Some(JavaTile::Installing(p)));
        assert_eq!(s.update(ACCEPT), []);
        // The backend's next resting state ends the progress.
        s.update(Msg::Backend(BackendEvent::Home(ready())));
        assert_eq!(s.java, Some(ready()));
    }

    #[test]
    fn back_from_login_cancels() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Home(JavaTile::NeedsLogin)));
        s.update(ACCEPT);
        assert_eq!(s.update(BACK), [Cmd::CancelLogin]);
        assert_eq!(s.screen(), Screen::Home);
        assert_eq!(s.focus.current(), ids::JAVA);
        assert_eq!(s.login, LoginView::Idle);
    }

    #[test]
    fn focus_survives_backend_updates() {
        let mut s = with_tile(JavaTile::UpdateAvailable { from: None });
        s.update(mv(Dir::Down));
        s.update(Msg::Backend(BackendEvent::Home(ready())));
        assert_eq!(s.focus.current(), ids::ACCOUNT);
        s.update(mv(Dir::Up));
        s.update(Msg::Backend(BackendEvent::Home(
            JavaTile::UpdateAvailable { from: None },
        )));
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        assert_eq!(s.focus.current(), ids::JAVA);
        // Up/Down still remember the column they came from.
        s.update(mv(Dir::Down));
        assert_eq!(s.focus.current(), ids::ACCOUNT);
    }

    #[test]
    fn failure_modal_focuses_next_step() {
        let mut s = with_tile(ready());
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        s.update(Msg::Backend(BackendEvent::Progress(Progress::step(
            Phase::Assets,
            1,
            2,
        ))));
        assert_eq!(s.update(failed(ErrorKind::Network, None)), []);
        assert_eq!(s.modal(), Some(&Modal::Failure(NETWORK)));
        assert_eq!(s.focus.current(), ids::MODAL_STEP);
        assert_eq!(
            i18n::next_step_label(i18n::failure_text(Lang::Pl, &NETWORK).1),
            Str::Retry
        );
        assert_eq!(t(Lang::Pl, Str::Retry), "Spróbuj ponownie");
        // The tile is back at rest under the message.
        assert_eq!(s.java, Some(ready()));
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        assert_eq!(s.modal(), None);

        // "Wstecz" only closes it.
        s.update(failed(ErrorKind::Network, None));
        s.update(mv(Dir::Right));
        assert_eq!(s.focus.current(), ids::MODAL_BACK);
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.modal(), None);
        assert_eq!(s.focus.current(), ids::JAVA);
    }

    /// alpha8: „Otwórz na LAN” on a world and a LAN game on Serwery start as LAN Plays (Home follows them, one at a
    /// time), a failed one is tried again as it was sent, and Serwery starts the LAN listener.
    #[test]
    fn a_lan_play_goes_out_as_sent_and_is_tried_again_as_sent() {
        let mut s = with_tile(ready());
        s.update(Msg::Library(library::Event::Instances(Ok(
            library::fake::instances(),
        ))));
        let lan = Cmd::PlayLan {
            instance: "main".into(),
            world: "Swiat".into(),
        };
        let cmds = s.apply(library::Effect::PlayLan {
            instance: "main".into(),
            world: "Swiat".into(),
        });
        assert!(cmds.contains(&lan), "{cmds:?}");
        assert!(s.starting);
        // One Play at a time.
        assert_eq!(
            s.apply(library::Effect::JoinLan {
                instance: "main".into(),
                address: "192.168.1.5:25601".into(),
            })
            .iter()
            .filter(|c| matches!(c, Cmd::JoinLan { .. }))
            .count(),
            0
        );
        s.update(failed(ErrorKind::Network, None));
        assert_eq!(s.update(ACCEPT), [lan]);
        s.starting = false;
        let join = Cmd::JoinLan {
            instance: "main".into(),
            address: "192.168.1.5:25601".into(),
        };
        let cmds = s.apply(library::Effect::JoinLan {
            instance: "main".into(),
            address: "192.168.1.5:25601".into(),
        });
        assert!(cmds.contains(&join), "{cmds:?}");
        s.update(failed(ErrorKind::Network, None));
        assert_eq!(s.update(ACCEPT), [join]);
        // A plain Play afterwards is tried again as a plain Play.
        s.starting = false;
        s.update(failed(ErrorKind::Network, None));
        s.update(ACCEPT);
        s.starting = false;
        assert_eq!(s.play_instance("main".into()), [Cmd::play("main")]);
        s.update(failed(ErrorKind::Network, None));
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        // Serwery starts the listener; its games reach the Library.
        assert_eq!(
            s.push(Screen::Library(library::Page::Servers)),
            [Cmd::LanWatch]
        );
        let g = pgl_core::lan::Game {
            minecraft: "b1.7.3".into(),
            address: "192.168.1.5:25601".into(),
            host: "Gospodarz".into(),
        };
        s.update(Msg::Backend(BackendEvent::LanGames(vec![g.clone()])));
        assert_eq!(s.library.lan_games, [g]);
    }

    /// Home's Serwery tab after „Wybierz” on „Szybka gra” (the set game, which the backend's target follows), every
    /// game's servers read; the focus index of „Przygoda”'s first server (listed under its own heading).
    fn servers_with_a_set_game() -> (AppState, usize) {
        let svc = library::Services::fake();
        let mut s = with_tile(ready());
        s.update(Msg::Library(library::Event::Packs(library::packs::ready())));
        s.update(Msg::Library(library::Event::Instances(Ok(
            library::fake::instances(),
        ))));
        s.update(Msg::Pointer {
            id: ids::home_tab(1),
            click: true,
        });
        // „Szybka gra”: the tile after the three ready packs and „Moja gra”.
        let set = library::ids::tile_set(4);
        s.focus_root_on(set);
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::Target("optymalizacja".into())));
        assert_eq!(s.library.favourite.as_deref(), Some("optymalizacja"));
        assert_eq!(s.home_target, "optymalizacja");
        s.update(Msg::Pointer {
            id: ids::home_tab(2),
            click: true,
        });
        assert_eq!(s.library_page(), Some(Page::Servers));
        serve_library(&mut s, &svc);
        let g = (s.library.instance_list().iter())
            .position(|i| i.id == "przygoda")
            .expect("Przygoda listed");
        let k = library::game_item(g, 0);
        assert!(s.library.server_at(k).is_some(), "Przygoda's server read");
        (s, k)
    }

    /// „Wybierz” on one game, then „Dołącz” on a server listed under another game's heading: the SET
    /// game (Graj's) starts, into that server, and stays the set game (the favourite is not moved, nothing saved).
    #[test]
    fn dolacz_starts_the_set_game_not_the_game_whose_heading_the_server_is_under() {
        let (mut s, k) = servers_with_a_set_game();
        let address = s.library.server_at(k).unwrap().address.trim().to_string();
        s.focus_root_on(library::ids::server_join(k));
        let mut cmds = s.update(ACCEPT);
        cmds.extend(s.update(Msg::Tick(Instant::now())));
        assert!(
            cmds.contains(&Cmd::JoinServer {
                instance: "optymalizacja".into(),
                address,
            }),
            "{cmds:?}"
        );
        assert_eq!(s.library.favourite.as_deref(), Some("optymalizacja"));
        assert!(
            !cmds.iter().any(|c| matches!(c, Cmd::SaveSettings(_))),
            "{cmds:?}"
        );
    }

    /// Merely opening and leaving „Stwórz własną grę” or the packs browser (Dodaj grę → Modrinth) never changes the
    /// set game, here a ready pack's game set with „Wybierz” on its tile (as reported with „Najlepsza grafika”).
    #[test]
    fn opening_new_game_and_the_packs_browser_keeps_the_set_game() {
        let svc = library::Services::fake();
        let mut s = with_tile(ready());
        with_packs_installed(&mut s);
        s.update(Msg::Pointer {
            id: ids::home_tab(1),
            click: true,
        });
        let k = (0..s.library.tiles().len())
            .find(|&k| {
                matches!(s.library.tiles()[k], library::Tile::Pack(_))
                    && s.library.tile_game(k).is_some()
            })
            .expect("an installed ready pack's tile");
        let set = s.library.tile_game(k).unwrap().id.clone();
        s.focus_root_on(library::ids::tile_set(k));
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::Target(set.clone())));
        assert_eq!(s.library.favourite.as_deref(), Some(set.as_str()));
        let mut cmds = Vec::new();
        let mut step = |s: &mut AppState, msg: Msg| {
            cmds.extend(s.update(msg));
            serve_library(s, &svc);
            cmds.extend(s.update(Msg::Tick(Instant::now())));
        };
        let click = |id| Msg::Pointer { id, click: true };
        step(&mut s, click(library::ids::NEW_GAME));
        assert_eq!(s.screen(), Screen::Library(Page::NewGame));
        step(&mut s, Msg::Nav(NavInput::Back));
        step(&mut s, click(library::ids::ADD_GAME));
        assert_eq!(s.screen(), Screen::Library(Page::AddGame));
        step(&mut s, click(library::ids::ADD_MODRINTH));
        assert_eq!(s.screen(), Screen::Library(Page::Modpacks));
        step(&mut s, Msg::Nav(NavInput::Back));
        step(&mut s, Msg::Nav(NavInput::Back));
        assert_eq!(s.screen(), Screen::Home);
        assert_eq!(s.library.favourite.as_deref(), Some(set.as_str()));
        assert!(
            !cmds.iter().any(|c| matches!(c, Cmd::SaveSettings(a) if a.favourite.as_deref() != Some(set.as_str()))),
            "{cmds:?}"
        );
    }

    /// Edytuj → Mody of another game: the page is about that game, but Graj's game stays the set one.
    #[test]
    fn edytuj_mody_of_another_game_keeps_the_set_game() {
        let svc = library::Services::fake();
        let (mut s, _) = servers_with_a_set_game();
        let menu = s.library.edit_menu("przygoda").expect("Edytuj of Przygoda");
        let effect = s.library.card_chosen(&menu, library::CardItem::Mods);
        let mut cmds = s.apply(effect);
        serve_library(&mut s, &svc);
        cmds.extend(s.update(Msg::Tick(Instant::now())));
        assert_eq!(s.library.instance, "przygoda");
        assert_eq!(s.library.favourite.as_deref(), Some("optymalizacja"));
        assert!(
            !cmds.iter().any(|c| matches!(c, Cmd::SaveSettings(_))),
            "{cmds:?}"
        );
    }

    /// A row's action on another game's server (Edytuj, then the form's Zapisz) is about that game, but Graj's game stays
    /// the set one: the favourite never drifts to the row's game.
    #[test]
    fn edytuj_on_another_games_server_keeps_the_set_game() {
        let (mut s, k) = servers_with_a_set_game();
        s.focus_root_on(library::ids::server_edit(k));
        let mut cmds = s.update(ACCEPT);
        assert_eq!(s.screen(), Screen::Library(Page::ServerForm));
        assert_eq!(
            s.library.instance, "przygoda",
            "the form is about the row's game"
        );
        cmds.extend(s.update(Msg::Tick(Instant::now())));
        s.focus_root_on(library::ids::SERVER_SAVE);
        cmds.extend(s.update(ACCEPT));
        cmds.extend(s.update(Msg::Tick(Instant::now())));
        assert!(
            s.take_library_requests().iter().any(|r| matches!(r, library::Request::Act(library::Act::EditServer { instance, .. }) if instance == "przygoda")),
            "the edit goes to the row's game"
        );
        assert_eq!(s.library.favourite.as_deref(), Some("optymalizacja"));
        assert!(
            !cmds.iter().any(|c| matches!(c, Cmd::SaveSettings(_))),
            "{cmds:?}"
        );
        // Graj still starts the set game.
        s.update(Msg::Nav(NavInput::Back));
        assert_eq!(s.home_target, "optymalizacja");
        // A Play of the row's game afterwards makes it the current one, as any Play does.
        let cmds = s.apply(library::Effect::Play("przygoda".into()));
        let cmds2 = s.update(Msg::Tick(Instant::now()));
        assert!(
            cmds.iter().chain(&cmds2).any(
                |c| matches!(c, Cmd::SaveSettings(a) if a.favourite.as_deref() == Some("przygoda"))
            ),
            "{cmds:?} {cmds2:?}"
        );
    }

    /// „Dołącz” on a server: Home follows it as a Play of the server's game, the command names the server, one Play at
    /// a time (while a game starts or runs it sends nothing, as Play), a failed one is tried again as it was sent, and a
    /// game that syncs first (a pack's, or one of the player's own) joins the server once the sync answers.
    #[test]
    fn dolacz_goes_out_as_a_play_into_the_server() {
        let mut s = with_tile(ready());
        let mut games = library::fake::instances();
        games[2].own = true;
        s.update(Msg::Library(library::Event::Instances(Ok(games))));
        let join = |instance: &str, address: &str| library::Effect::JoinServer {
            instance: instance.into(),
            address: address.into(),
        };
        let sent = Cmd::JoinServer {
            instance: "optymalizacja".into(),
            address: "mc.zosia.pl:25570".into(),
        };
        let cmds = s.apply(join("optymalizacja", "mc.zosia.pl:25570"));
        assert!(cmds.contains(&sent), "{cmds:?}");
        assert!(
            !cmds.iter().any(|c| matches!(c, Cmd::Play { .. })),
            "{cmds:?}"
        );
        assert!(s.starting);
        assert_eq!(s.home_tab, HomeTab::Play);
        assert_eq!(s.library.instance, "optymalizacja");
        // One Play at a time: a second „Dołącz” and a Play while it starts send nothing.
        let none = |cmds: Vec<Cmd>| {
            !cmds
                .iter()
                .any(|c| matches!(c, Cmd::JoinServer { .. } | Cmd::Play { .. }))
        };
        assert!(none(s.apply(join("main", "play.playergency.com"))));
        assert!(none(s.play_instance("main".into())));
        // Tried again as it was sent.
        s.update(failed(ErrorKind::Network, None));
        assert_eq!(s.update(ACCEPT), std::slice::from_ref(&sent));
        // While the game runs: nothing, as Play.
        s.update(Msg::Backend(BackendEvent::GameStarted));
        assert!(none(s.apply(join("main", "play.playergency.com"))));
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(0),
            log: std::path::PathBuf::new(),
        }));
        s.starting = false;
        // A plain Play afterwards is a plain Play, tried again as one.
        assert_eq!(s.play_instance("main".into()), [Cmd::play("main")]);
        s.update(failed(ErrorKind::Network, None));
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        s.starting = false;
        // A game that syncs first: nothing yet, then the join once the sync answers (also when it failed).
        let cmds = s.apply(join("przygoda", "mc.zosia.pl"));
        assert!(none(cmds.clone()), "{cmds:?}");
        assert_eq!(
            s.apply(library::Effect::PackSynced {
                instance: "przygoda".into(),
                failed: None,
            }),
            [Cmd::JoinServer {
                instance: "przygoda".into(),
                address: "mc.zosia.pl".into(),
            }]
        );
        // The next sync's Play is a plain Play again, and so is its retry (never the earlier „Dołącz”).
        s.starting = false;
        assert!(none(s.play_instance("przygoda".into())));
        assert_eq!(
            s.apply(library::Effect::PackSynced {
                instance: "przygoda".into(),
                failed: Some("sieć".into()),
            }),
            [Cmd::play("przygoda")]
        );
        s.update(failed(ErrorKind::Network, None));
        let again = s.update(ACCEPT);
        assert!(
            !again.iter().any(|c| matches!(c, Cmd::JoinServer { .. })),
            "{again:?}"
        );
    }

    /// Narrow offline play goes on by itself (review 1.0 F1; the „Graj offline” dialog is gone): the backend's word
    /// is a short info toast, the tile says „Gra offline – …” to the game's end, and a network failure offers only
    /// try again and back.
    #[test]
    fn an_offline_play_says_so_and_a_network_failure_offers_no_offline() {
        let mut s = with_tile(ready());
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        s.update(failed(ErrorKind::Network, None));
        assert_eq!(
            s.focus.top().rows().concat(),
            [ids::MODAL_STEP, ids::MODAL_BACK]
        );
        s.update(mv(Dir::Right));
        s.update(ACCEPT);

        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        s.update(Msg::Backend(BackendEvent::Offline));
        assert!(s.offline_play);
        assert_eq!(s.toast.as_deref(), Some(t(Lang::Pl, Str::OfflineToast)));
        assert_eq!(s.toast_kind, ToastKind::Info);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        assert!(s.offline_play);
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(0),
            log: "x.log".into(),
        }));
        assert!(!s.offline_play);
    }

    /// An offline Play of a game that is not installed ends with the plain reason, not a network error.
    #[test]
    fn an_offline_play_without_the_game_installed_says_why() {
        let mut s = with_tile(ready());
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::Offline));
        s.update(Msg::Backend(BackendEvent::OfflineNotInstalled));
        assert!(!s.play_pending() && !s.offline_play);
        assert_eq!(
            s.modal(),
            Some(&Modal::Info(
                t(Lang::Pl, Str::OfflineNotInstalled).to_string()
            ))
        );
    }

    #[test]
    fn failure_steps_lead_where_they_say() {
        // Sign in again: the sign-in screen and a new code.
        let mut s = with_tile(ready());
        s.update(failed(ErrorKind::SignInAgain, None));
        assert_eq!(s.update(ACCEPT), [Cmd::StartLogin]);
        assert_eq!(s.screen(), Screen::Login);
        assert_eq!(s.login, LoginView::Starting);

        // Broken settings: Zaawansowane.
        let mut s = with_tile(ready());
        s.update(failed(ErrorKind::LocalConfig, None));
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.screen(), Screen::Advanced);

        // Nothing to do but read it: one button.
        let mut s = with_tile(ready());
        s.update(failed(ErrorKind::Other, Some(AuthError::ChildAccount)));
        assert_eq!(s.focus.top().rows(), [vec![ids::MODAL_BACK]]);
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.modal(), None);
    }

    #[test]
    fn busy_state_quits_on_b() {
        let mut s = AppState::busy(&AppSettings::default());
        assert_eq!(s.screen(), Screen::Busy);
        assert_eq!(s.update(BACK), []);
        assert!(s.take_quit());
        assert!(!s.take_quit(), "asked once");
        assert_eq!(s.update(ACCEPT), []);
        assert!(s.take_quit());
    }

    #[test]
    fn a_locked_data_folder_leaves_only_the_busy_screen() {
        let mut s = with_tile(ready());
        s.demo = true;
        s.update(mv(Dir::Down));
        s.update(ACCEPT);
        assert_eq!(s.update(failed(ErrorKind::Busy, None)), []);
        assert_eq!(s.screen(), Screen::Busy);
        assert_eq!(s.modal(), None);
        assert_eq!(s.focus.current(), ids::QUIT);
        assert!(s.demo);
        s.update(BACK);
        assert!(s.take_quit());
    }

    #[test]
    fn accounts_list_shape() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        assert_eq!(s.accounts.len(), 1);
        assert_eq!(s.java, None, "the tile waits for the backend");
        s.update(Msg::Backend(BackendEvent::Accounts(vec![])));
        assert!(s.accounts.is_empty());
        assert_eq!(s.java, Some(JavaTile::NeedsLogin));
    }

    #[test]
    fn menu_and_tab_inputs_are_ignored() {
        let mut s = with_tile(ready());
        assert_eq!(s.update(Msg::Nav(NavInput::Menu)), []);
        assert_eq!(s.update(Msg::Pad(PadEvent::Nav(NavInput::Menu))), []);
        assert_eq!(s.screen(), Screen::Home);
        assert_eq!(s.focus.current(), ids::JAVA);
        // LB and RB switch Home's tabs (library::tests); a screen without tabs ignores the pad's (the keyboard's
        // Page Up and Page Down page it, audit item 9).
        s.open(Screen::Settings);
        let at = s.focus.current();
        for input in [NavInput::PrevTab, NavInput::NextTab] {
            assert_eq!(s.update(Msg::Pad(PadEvent::Nav(input))), []);
        }
        assert_eq!((s.screen(), s.focus.current()), (Screen::Settings, at));
    }

    #[test]
    fn pad_and_keyboard_are_one_path() {
        let (mut pad, mut keys) = (with_tile(ready()), with_tile(ready()));
        for input in [
            NavInput::Move(Dir::Down),
            NavInput::Move(Dir::Right),
            NavInput::Accept,
            NavInput::Move(Dir::Down),
        ] {
            assert_eq!(
                pad.update(Msg::Pad(PadEvent::Nav(input))),
                keys.update(Msg::Nav(input))
            );
            assert_eq!(pad.screen(), keys.screen());
            assert_eq!(pad.focus.current(), keys.focus.current());
        }
        assert_eq!(pad.screen(), Screen::Settings);
        assert_eq!(pad.focus.current(), ids::LANGUAGE);
    }

    fn pad_info(name: &str) -> PadInfo {
        PadInfo {
            name: name.into(),
            vendor: Some(0x28de),
            product: Some(0x11ff),
        }
    }

    /// The hints' glyphs follow the device used last, switching at once; before any input the
    /// pad's if one is connected, the keyboard's if none is.
    #[test]
    fn hint_glyphs_follow_the_last_used_input() {
        let pad = |input| Msg::Pad(PadEvent::Nav(input));
        let mut s = with_tile(ready());
        assert_eq!(
            s.glyph_style(),
            GlyphStyle::Keys,
            "no pad: keys from the start"
        );
        s.update(Msg::Pad(PadEvent::Connected(
            pad_info("Steam Virtual Gamepad"),
            true,
        )));
        assert_eq!(s.glyph_style(), GlyphStyle::Pad, "a pad and no input yet");
        // A pad seen but not used (Steam hides the physical one) does not count.
        let mut hidden = with_tile(ready());
        hidden.update(Msg::Pad(PadEvent::Connected(pad_info("Xbox"), false)));
        assert_eq!(hidden.glyph_style(), GlyphStyle::Keys);

        s.update(mv(Dir::Down));
        assert_eq!(s.glyph_style(), GlyphStyle::Keys, "a key");
        s.update(pad(NavInput::Move(Dir::Up)));
        assert_eq!(s.glyph_style(), GlyphStyle::Pad, "the pad again");
        // A hover is no mouse use (GPUI reports one under a resting pointer); a click is.
        s.update(Msg::Pointer {
            id: ids::SETTINGS,
            click: false,
        });
        assert_eq!(s.glyph_style(), GlyphStyle::Pad, "a hover");
        assert!(s.pointer_counts());
        s.update(Msg::PointerMoved);
        assert_eq!(s.glyph_style(), GlyphStyle::Keys, "the mouse moved");
        assert!(!s.pointer_counts(), "no more moves needed");
        s.update(pad(NavInput::Back));
        assert_eq!(s.glyph_style(), GlyphStyle::Pad);
        s.update(Msg::Adjust {
            id: ids::SETTINGS,
            more: true,
        });
        assert_eq!(s.glyph_style(), GlyphStyle::Keys, "a setting's arrow");
        s.update(pad(NavInput::Accept));
        s.update(Msg::Pointer {
            id: ids::JAVA,
            click: true,
        });
        assert_eq!(s.glyph_style(), GlyphStyle::Keys, "a click");
        // Messages that are no input leave it as it is.
        s.update(pad(NavInput::Accept));
        s.update(Msg::Tick(Instant::now()));
        s.update(Msg::Pad(PadEvent::Raw("#0 South".into())));
        assert_eq!(s.glyph_style(), GlyphStyle::Pad);
        // The last pad gone: the keyboard's, until a pad is used again.
        s.update(Msg::Pad(PadEvent::Disconnected(pad_info(
            "Steam Virtual Gamepad",
        ))));
        assert_eq!(s.glyph_style(), GlyphStyle::Keys, "no pad left");
        s.update(Msg::Pad(PadEvent::Connected(
            pad_info("Steam Virtual Gamepad"),
            true,
        )));
        assert_eq!(
            s.glyph_style(),
            GlyphStyle::Pad,
            "back, and it was the last used"
        );
        s.update(mv(Dir::Up));
        s.update(Msg::Pad(PadEvent::Connected(pad_info("Second pad"), true)));
        assert_eq!(
            s.glyph_style(),
            GlyphStyle::Keys,
            "a new pad alone changes nothing"
        );
    }

    /// The right stick and a mouse drag reach the skin preview's turn through the reducer, and
    /// each counts as its device; the frame clock turns it; every visit starts afresh.
    #[test]
    fn the_skin_preview_turns_by_stick_drag_and_frames() {
        use crate::library::{Page, skin3d};
        let mut s = with_tile(ready());
        s.update(Msg::Pad(PadEvent::Connected(
            pad_info("Steam Virtual Gamepad"),
            true,
        )));
        s.update(Msg::Nav(NavInput::Accept));
        s.library.open(Page::Skins);
        s.update(Msg::Pad(PadEvent::Look([0, 0])));
        assert_eq!(
            s.glyph_style(),
            GlyphStyle::Keys,
            "a stick at rest is no input"
        );
        s.update(Msg::Pad(PadEvent::Look([20, 0])));
        assert_eq!(s.glyph_style(), GlyphStyle::Pad);
        assert_eq!(s.library.skin_view.stick, [20, 0]);
        let t0 = Instant::now();
        s.update(Msg::SkinFrame(t0));
        s.update(Msg::SkinFrame(t0 + Duration::from_millis(100)));
        assert!(s.library.skin_view.yaw > skin3d::START_YAW + 17.0);
        s.update(Msg::SkinDrag {
            dx: -50.0,
            dy: 0.0,
            dragging: true,
        });
        assert_eq!(s.glyph_style(), GlyphStyle::Keys, "a drag is the mouse");
        assert!(s.library.skin_view.dragging);
        s.library.open(Page::Skins);
        assert_eq!(s.library.skin_view, skin3d::SkinView::default());
    }

    /// In Steam's gaming mode the pointer is the Deck's touch screen or a trackpad: it never puts
    /// key caps up. A key still does (Steam's on-screen keyboard, a keyboard on the dock).
    #[test]
    fn in_gaming_mode_the_pointer_keeps_the_hints() {
        let mut s = with_tile(ready());
        s.gaming_mode = true;
        s.update(Msg::Pad(PadEvent::Connected(
            pad_info("Steam Virtual Gamepad"),
            true,
        )));
        s.update(Msg::Pad(PadEvent::Nav(NavInput::Move(Dir::Down))));
        assert!(
            s.pointer_counts(),
            "a pointer put to rest by the pad is woken by a move (audit item 4)"
        );
        s.update(Msg::PointerMoved);
        assert!(
            !s.pointer_counts(),
            "then a moving pointer changes nothing in gaming mode"
        );
        s.update(Msg::Pointer {
            id: ids::SETTINGS,
            click: true,
        });
        assert_eq!(s.glyph_style(), GlyphStyle::Pad);
        s.update(Msg::Nav(NavInput::Back));
        assert_eq!(s.glyph_style(), GlyphStyle::Keys);
    }

    /// Steam's gaming mode starts with pad glyphs, before any input and before any pad is listed (the first start
    /// showed Enter and Esc on a Deck). Only a real key changes them; a touch or the trackpad never does, and
    /// neither does the pad's list going empty. A desktop with no pad starts with keys, one with a pad with the pad's.
    #[test]
    fn gaming_mode_starts_with_pad_glyphs() {
        let mut s = with_tile(ready());
        assert_eq!(s.glyph_style(), GlyphStyle::Keys, "a desktop, no pad");
        s.gaming_mode = true;
        assert!(s.pads.is_empty() && s.last_input.is_none());
        assert_eq!(s.glyph_style(), GlyphStyle::Pad, "before any input");
        s.update(Msg::PointerMoved);
        s.update(Msg::Pointer {
            id: ids::SETTINGS,
            click: true,
        });
        assert_eq!(s.glyph_style(), GlyphStyle::Pad, "a touch");
        s.update(Msg::Nav(NavInput::Back));
        assert_eq!(s.glyph_style(), GlyphStyle::Keys, "a real key");
        s.update(Msg::Pad(PadEvent::Nav(NavInput::Move(Dir::Down))));
        assert_eq!(
            s.glyph_style(),
            GlyphStyle::Pad,
            "the pad again, still not listed"
        );

        let mut desktop = with_tile(ready());
        desktop.update(Msg::Pad(PadEvent::Connected(pad_info("Xbox pad"), true)));
        assert_eq!(desktop.glyph_style(), GlyphStyle::Pad, "a pad at the start");
        desktop.update(Msg::PointerMoved);
        assert_eq!(desktop.glyph_style(), GlyphStyle::Keys, "the mouse");
    }

    /// Serves the shell screens' requests from the sample services, as the shell does.
    fn serve_library(s: &mut AppState, svc: &library::Services) {
        for _ in 0..8 {
            let requests = s.take_library_requests();
            if requests.is_empty() {
                break;
            }
            for r in requests {
                for e in svc.serve(r) {
                    s.update(Msg::Library(e));
                }
            }
        }
    }

    /// Mody's browse tab with the focus on the search field.
    fn on_search() -> (AppState, library::Services) {
        let svc = library::Services::fake();
        let mut s = with_tile(ready());
        s.open(Screen::Library(Page::Mods));
        serve_library(&mut s, &svc);
        s.update(Msg::Pad(PadEvent::Nav(NavInput::NextTab)));
        serve_library(&mut s, &svc);
        // The pointer moves onto the field (after the pad a resting hover would not count, audit item 4).
        s.update(Msg::PointerMoved);
        s.update(Msg::Pointer {
            id: library::ids::SEARCH,
            click: false,
        });
        assert_eq!(
            s.focused_field().map(|(_, id)| id),
            Some(library::ids::SEARCH)
        );
        (s, svc)
    }

    fn osk_in(i: crate::osk::OskInput) -> Msg {
        Msg::Pad(PadEvent::Osk(i))
    }

    fn act(a: crate::osk::Action) -> Msg {
        osk_in(crate::osk::OskInput::Act(a))
    }

    fn search_text(s: &AppState) -> String {
        s.library.search.text().to_string()
    }

    #[test]
    fn a_on_a_field_opens_the_keyboard_and_the_pad_types_with_it() {
        use crate::osk::{Action, OskInput};
        let (mut s, svc) = on_search();
        assert!(!s.osk_open());
        s.update(Msg::Pad(PadEvent::Nav(NavInput::Accept)));
        assert!(s.osk_open(), "A on the field opens the keyboard");
        // On q: A types it; right twice, A: e; Y then A: a capital; RT held: Polish.
        s.update(act(Action::Press));
        s.update(osk_in(OskInput::Move(Dir::Right)));
        s.update(osk_in(OskInput::Move(Dir::Right)));
        s.update(act(Action::Press));
        s.update(act(Action::Shift));
        s.update(act(Action::Press));
        s.update(osk_in(OskInput::Move(Dir::Down)));
        s.update(osk_in(OskInput::Move(Dir::Left)));
        s.update(osk_in(OskInput::Move(Dir::Left)));
        s.update(osk_in(OskInput::Polish(true)));
        s.update(act(Action::Press));
        s.update(osk_in(OskInput::Polish(false)));
        s.update(act(Action::Space));
        assert_eq!(search_text(&s), "qeEą ");
        s.update(act(Action::Backspace));
        s.update(act(Action::CaretLeft));
        s.update(act(Action::Backspace));
        assert_eq!(search_text(&s), "qeą");
        // Menu input that came before the pad thread switched means the same buttons.
        s.update(Msg::Pad(PadEvent::Nav(NavInput::NextTab)));
        s.update(Msg::Pad(PadEvent::Nav(NavInput::Back)));
        assert_eq!(search_text(&s), "qe");
        assert_eq!(
            s.library.mods_tab,
            library::ModsTab::Browse,
            "no tab switch"
        );
        // Select hides, the text stays; A again opens it on q.
        s.update(act(Action::Hide));
        assert!(!s.osk_open());
        assert_eq!(s.focus.current(), library::ids::SEARCH);
        s.update(Msg::Pad(PadEvent::Nav(NavInput::Accept)));
        assert_eq!(
            s.osk().map(|k| k.focused().kind),
            Some(crate::osk::KeyKind::Char('q'))
        );
        // Done searches and closes.
        s.library.search.set_text("sodium");
        s.update(act(Action::Done));
        serve_library(&mut s, &svc);
        assert!(!s.osk_open());
        assert_eq!(s.library.query, "sodium");
        assert_eq!(
            s.library.hits.ready().map(|h| h[0].id.as_str()),
            Some("sodium")
        );
    }

    #[test]
    fn a_physical_keyboard_types_into_the_field_and_hides_the_keyboard_at_once() {
        let (mut s, svc) = on_search();
        // Q and E are letters in a field (Page Up/Down still switch tabs: the shell's bindings).
        s.update(Msg::Field(FieldInput::Text("q".into())));
        s.update(Msg::Field(FieldInput::Text("Ę".into())));
        s.update(Msg::Field(FieldInput::Left));
        s.update(Msg::Field(FieldInput::Backspace));
        assert_eq!(search_text(&s), "Ę");
        assert_eq!(s.last_input, Some(Device::Keyboard));
        // The physical Enter searches, and shows no on-screen keyboard.
        s.update(Msg::Nav(NavInput::Accept));
        serve_library(&mut s, &svc);
        assert!(!s.osk_open());
        assert_eq!(s.library.query, "Ę");
        // Open by the pad, then a key: the keyboard goes, the key does its work.
        s.update(Msg::Pad(PadEvent::Nav(NavInput::Accept)));
        assert!(s.osk_open());
        s.update(Msg::Field(FieldInput::End));
        assert!(!s.osk_open());
        s.update(Msg::Field(FieldInput::Text("x".into())));
        assert_eq!(search_text(&s), "Ęx");
        s.update(Msg::Pad(PadEvent::Nav(NavInput::Accept)));
        s.update(Msg::Nav(NavInput::Back));
        assert!(!s.osk_open(), "Esc hides it");
        assert_eq!(s.screen(), Screen::Library(Page::Mods), "and only that");
        s.update(Msg::Pad(PadEvent::Nav(NavInput::Accept)));
        s.update(mv(Dir::Down));
        assert!(!s.osk_open());
        assert_ne!(
            s.focus.current(),
            library::ids::SEARCH,
            "an arrow then moves on"
        );
    }

    #[test]
    fn a_desktop_click_on_a_field_opens_the_keyboard_unless_a_keyboard_was_used() {
        // Audit item 26: on a desktop a click or tap on a text field opens the on-screen
        // keyboard when no physical keyboard was the last input besides the pointer; a second tap on the field the
        // pointer focused opens it in any case; a key typed hides it at once.
        let field = library::ids::SEARCH;
        let click = Msg::Pointer {
            id: field,
            click: true,
        };
        let mut s = with_tile(ready());
        s.open(Screen::Library(Page::Mods));
        s.update(Msg::Nav(NavInput::NextTab));
        assert!(!s.gaming_mode);
        s.last_key_or_pad = None;
        s.update(click.clone());
        assert_eq!(s.focus.current(), field);
        assert!(s.osk_open(), "no keyboard used: a tap opens it");
        s.update(Msg::Field(FieldInput::Text("a".into())));
        assert!(!s.osk_open(), "a key hides it");
        s.update(Msg::PointerMoved);
        s.update(Msg::Pointer {
            id: ids::BACK,
            click: false,
        });
        s.update(click.clone());
        assert!(!s.osk_open(), "the keyboard was used: a click only focuses");
        s.update(click.clone());
        assert!(s.osk_open(), "a second tap opens it");
        // The pad last: a tap opens it too.
        s.update(Msg::Nav(NavInput::Back));
        s.update(Msg::Pad(PadEvent::Nav(NavInput::Move(Dir::Down))));
        s.update(Msg::Pad(PadEvent::Nav(NavInput::Move(Dir::Up))));
        s.update(click);
        assert_eq!(s.focus.current(), field);
        assert!(s.osk_open());
    }

    #[test]
    fn the_mouse_clicks_keys_and_a_click_elsewhere_closes_the_keyboard() {
        let (mut s, _svc) = on_search();
        // A click on a desktop focuses the field and opens nothing once a keyboard was used; in gaming mode a tap
        // opens it.
        s.last_key_or_pad = Some(Device::Keyboard);
        s.update(Msg::Pointer {
            id: library::ids::SEARCH,
            click: true,
        });
        assert!(!s.osk_open());
        s.gaming_mode = true;
        s.update(Msg::Pointer {
            id: library::ids::SEARCH,
            click: true,
        });
        assert!(s.osk_open());
        s.gaming_mode = false;
        s.update(Msg::OskKey { row: 2, col: 0 });
        s.update(Msg::OskKey { row: 4, col: 2 });
        assert_eq!(search_text(&s), "aę");
        assert!(s.osk_open(), "clicking keys keeps it open");
        assert_eq!(s.last_input, Some(Device::Mouse));
        s.update(Msg::Pointer {
            id: ids::BACK,
            click: false,
        });
        assert!(s.osk_open(), "a hover on the way to the keys moves nothing");
        assert_eq!(s.focus.current(), library::ids::SEARCH);
        s.update(Msg::Pointer {
            id: ids::BACK,
            click: true,
        });
        assert!(!s.osk_open(), "a click elsewhere closes it");
    }

    #[test]
    fn a_new_server_typed_with_the_pad_name_then_address() {
        use crate::osk::Action;
        let svc = library::Services::fake();
        let mut s = with_tile(ready());
        s.open(Screen::Library(Page::Servers));
        serve_library(&mut s, &svc);
        s.update(Msg::Pointer {
            id: library::ids::SERVER_ADD,
            click: true,
        });
        assert_eq!(s.screen(), Screen::Library(Page::ServerForm));
        assert_eq!(s.focus.current(), library::ids::SERVER_NAME);
        s.update(Msg::Pad(PadEvent::Nav(NavInput::Accept)));
        s.update(Msg::OskKey { row: 1, col: 0 });
        // The keyboard's Enter goes on to the address and stays open.
        s.update(Msg::OskKey { row: 5, col: 9 });
        assert_eq!(s.focus.current(), library::ids::SERVER_ADDRESS);
        assert!(s.osk_open());
        s.library.server_form.address.set_text("mc.example.net");
        s.update(act(Action::Done));
        assert!(!s.osk_open());
        assert_eq!(
            s.focus.current(),
            library::ids::SERVER_ADDRESS,
            "Done keeps the form"
        );
        s.update(Msg::Pointer {
            id: library::ids::SERVER_SAVE,
            click: true,
        });
        serve_library(&mut s, &svc);
        assert_eq!(s.screen(), Screen::Library(Page::Servers));
        let listed = s.library.servers.ready().unwrap();
        assert!(
            listed
                .iter()
                .any(|x| x.name == "q" && x.address == "mc.example.net")
        );
    }

    #[test]
    fn a_new_games_name_typed_with_the_pad_then_its_version() {
        let svc = library::Services::fake();
        let mut s = with_tile(ready());
        s.open(Screen::Library(Page::NewGame));
        serve_library(&mut s, &svc);
        assert_eq!(s.focus.current(), library::ids::NEW_NAME);
        s.update(Msg::Pad(PadEvent::Nav(NavInput::Accept)));
        assert!(s.osk_open());
        s.update(Msg::OskKey { row: 1, col: 0 });
        // The keyboard's Enter goes on to the version (a choice: the keyboard closes there).
        s.update(Msg::OskKey { row: 5, col: 9 });
        assert_eq!(s.focus.current(), library::ids::NEW_VERSION);
        assert!(!s.osk_open());
        assert_eq!(s.library.new_game.name.text(), "q");
    }

    #[test]
    fn a_message_or_another_screen_closes_the_keyboard() {
        let (mut s, _svc) = on_search();
        s.update(Msg::Pad(PadEvent::Nav(NavInput::Accept)));
        assert!(s.osk_open());
        s.update(Msg::Backend(BackendEvent::GameStarted));
        assert!(!s.osk_open());
        s.update(act(crate::osk::Action::Press));
        assert_eq!(search_text(&s), "", "a stale keyboard input types nothing");
    }

    /// Item E: A on the running game's tile asks "Zakończyć grę?" with the focus on
    /// „Anuluj”; „Zakończ grę” sends `StopGame` once; the game's end (Java's SIGTERM code, or no code after the
    /// forced kill) is the stop asked for, not a crash: the tile is ready again with a toast.
    #[test]
    fn the_running_game_is_ended_from_its_tile_after_a_question() {
        for code in [Some(143), None] {
            let mut s = with_tile(ready());
            s.update(ACCEPT);
            s.update(Msg::Backend(BackendEvent::GameStarted));
            s.update(Msg::Backend(BackendEvent::GameWindowUp));
            assert_eq!(s.hero(), Hero::Running);
            assert_eq!(s.accept_hint(ids::JAVA), Some(Str::StopGame));
            // Asked, and „Anuluj” is the answer A gives first.
            assert_eq!(s.update(ACCEPT), []);
            assert_eq!(s.modal(), Some(&Modal::ConfirmStopGame));
            assert_eq!(s.focus.current(), ids::MODAL_NO);
            assert_eq!(s.back_label(), Str::Cancel);
            assert_eq!(s.update(ACCEPT), []);
            assert_eq!((s.modal(), s.hero()), (None, Hero::Running));
            // Asked again, „Zakończ grę”.
            s.update(ACCEPT);
            s.update(mv(Dir::Left));
            assert_eq!(s.focus.current(), ids::MODAL_YES);
            assert_eq!(s.update(ACCEPT), [Cmd::StopGame]);
            assert!(s.stopping && !s.can_stop());
            assert_eq!(s.update(ACCEPT), [], "asked once");
            s.update(Msg::Backend(BackendEvent::GameExited {
                code,
                log: "/x/game.log".into(),
            }));
            assert_eq!(s.hero(), Hero::Play, "{code:?}");
            assert!(s.crashed.is_none() && !s.stopping);
            assert_eq!(s.toast.as_deref(), Some(t(Lang::Pl, Str::GameStopped)));
        }
        // The mouse: a click on the tile asks too.
        let mut s = with_tile(ready());
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        s.update(Msg::Pointer {
            id: ids::JAVA,
            click: true,
        });
        assert_eq!(s.modal(), Some(&Modal::ConfirmStopGame));
        s.update(Msg::Pointer {
            id: ids::MODAL_YES,
            click: true,
        });
        assert!(s.stopping);
    }

    /// Review item 13: while the game starts (no window yet) the impatient presses never end it. A asks first with
    /// „Anuluj” focused, the next A is that „Anuluj”, and so on: only Left (or a click) onto „Zakończ grę” and A end
    /// it. The pad does not reach the launcher at all while a game runs.
    #[test]
    fn impatient_presses_while_the_game_starts_never_end_it() {
        let mut s = with_tile(ready());
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        assert_eq!(s.hero(), Hero::Launching);
        for _ in 0..6 {
            assert_eq!(s.update(ACCEPT), []);
            assert_eq!(s.update(Msg::Pad(PadEvent::Nav(NavInput::Accept))), []);
        }
        assert!(!s.stopping && s.can_stop());
        assert_eq!(s.hero(), Hero::Launching);
    }

    /// A stop that ends in a failed Play or a refused one (not `GameExited`) leaves nothing behind: the next game
    /// offers "Zakończ grę" again, and its crash is shown as a crash, not as the stop asked for.
    #[test]
    fn a_stop_ended_by_a_failure_does_not_carry_over_to_the_next_game() {
        let ends: [fn() -> BackendEvent; 3] = [
            || {
                BackendEvent::Failed(
                    Origin::Play,
                    Failure {
                        kind: ErrorKind::Other,
                        auth: None,
                        service: None,
                    },
                )
            },
            || {
                BackendEvent::Failed(
                    Origin::Backend,
                    Failure {
                        kind: ErrorKind::Other,
                        auth: None,
                        service: None,
                    },
                )
            },
            || BackendEvent::PlayBlocked(vec![Component::GameFiles]),
        ];
        for end in ends {
            let mut s = with_tile(ready());
            s.update(ACCEPT);
            s.update(Msg::Backend(BackendEvent::GameStarted));
            s.update(ACCEPT);
            s.update(mv(Dir::Left));
            assert_eq!(s.update(ACCEPT), [Cmd::StopGame]);
            assert!(s.stopping);
            s.update(Msg::Backend(end()));
            assert!(!s.stopping, "{:?}", end());
            s.update(Msg::Backend(BackendEvent::GameStarted));
            assert!(s.can_stop(), "{:?}", end());
            s.update(Msg::Backend(BackendEvent::GameExited {
                code: Some(1),
                log: "/x/game.log".into(),
            }));
            assert_eq!(s.crashed, Some(1), "{:?}", end());
        }
        // A stop still pending when the next game starts (no end seen in between) is not that game's.
        let mut s = with_tile(ready());
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        s.stopping = true;
        s.update(Msg::Backend(BackendEvent::GameStarted));
        assert!(!s.stopping && s.can_stop());
    }

    /// While a game runs the keyboard reaches the launcher only when its window is the active one (the shell's gate).
    #[test]
    fn the_keyboard_reaches_the_launcher_during_a_game_only_with_its_window_active() {
        use crate::input::keys_take_input;
        assert!(keys_take_input(false, false) && keys_take_input(false, true));
        assert!(keys_take_input(true, true));
        assert!(!keys_take_input(true, false));
    }

    // ---- the stop guard ----

    const PAD_A: Msg = Msg::Pad(PadEvent::Nav(NavInput::Accept));

    fn pad_mv(d: Dir) -> Msg {
        Msg::Pad(PadEvent::Nav(NavInput::Move(d)))
    }

    fn ms(n: u64) -> std::time::Duration {
        std::time::Duration::from_millis(n)
    }

    /// A Play's game whose window is up, on a frozen clock at `t` (the launcher's window active since its start).
    fn running_at(t: Instant) -> AppState {
        let mut s = with_tile(ready());
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        s.update(Msg::Backend(BackendEvent::GameWindowUp));
        s.frozen_now = Some(t);
        s
    }

    /// Crafting sent bursts of A and D-pad presses, and the launcher's window said it
    /// was active (or flapped) all along. The pad is not the launcher's while the game runs: whatever the flag
    /// says, the pad's input during a game, through the real pad thread's state and anything that reaches the
    /// state directly (the rig's pipe), opens nothing and sends nothing; the keyboard still asks; after the game the
    /// pad acts, and nothing pressed during the game acts after it.
    #[test]
    fn a_pad_burst_during_a_game_reaches_nothing_but_the_keyboard_still_asks() {
        use crate::input::pad::{PadInput, PadState, Signal};
        use gilrs::Button;
        let t0 = Instant::now();
        let mut pad = PadState::new(vec![]);
        let input = |event| PadInput {
            id: 0,
            info: None,
            node: None,
            event,
        };
        let virt = crate::input::PadInfo {
            name: "Steam Virtual Gamepad".into(),
            vendor: Some(0x28de),
            product: Some(0x11ff),
        };
        pad.handle(
            PadInput {
                id: 0,
                info: Some(virt),
                node: None,
                event: Signal::Connected,
            },
            t0,
            false,
        );
        // 0: flaps every few presses; 1: active all along (gamescope); 2: active, then flaps fast.
        for flap in 0..3u64 {
            let mut s = running_at(t0);
            let mut sent = Vec::new();
            for i in 0..600u64 {
                let t = t0 + ms(i * 40);
                s.frozen_now = Some(t);
                let active = match flap {
                    0 => (i / 5) % 3 != 0,
                    1 => true,
                    _ => i < 200 || i % 2 == 0,
                };
                sent.extend(s.update(Msg::WindowActive { active }));
                // What the pad thread sends while paused (the game runs): nothing.
                let signal = match i % 4 {
                    0 => Signal::Pressed(Button::South),
                    1 => Signal::Released(Button::South),
                    2 => Signal::Pressed(Button::DPadLeft),
                    _ => Signal::Released(Button::DPadLeft),
                };
                for e in pad.handle(input(signal), t, s.game_running) {
                    sent.extend(s.update(Msg::Pad(e)));
                }
                // Pad navigation that reaches the state anyway is dropped too.
                let direct = match i % 3 {
                    0 => PAD_A,
                    1 => pad_mv(Dir::Left),
                    _ => pad_mv(Dir::Right),
                };
                sent.extend(s.update(direct));
                sent.extend(s.update(Msg::Tick(t)));
                assert_eq!(s.modal(), None, "flap {flap}, input {i}");
            }
            assert_eq!(sent, [], "flap {flap}");
            assert!(s.can_stop(), "flap {flap}");
        }
        // The keyboard asks as before, and the question closes when the window goes.
        let mut s = running_at(t0);
        s.update(ACCEPT);
        assert_eq!(s.modal(), Some(&Modal::ConfirmStopGame));
        s.update(Msg::WindowActive { active: false });
        assert_eq!(s.modal(), None, "nothing left open behind the game");
        // A went down during the game and comes up after it: nothing; a fresh press acts.
        pad.handle(input(Signal::Pressed(Button::South)), t0, true);
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(0),
            log: "/x/game.log".into(),
        }));
        assert!(!s.game_running);
        assert_eq!(
            pad.handle(input(Signal::Released(Button::South)), t0, false),
            []
        );
        let press = pad.handle(input(Signal::Pressed(Button::South)), t0, false);
        assert_eq!(press, [PadEvent::Nav(NavInput::Accept)]);
        let cmds = s.update(Msg::Pad(press[0].clone()));
        assert!(
            cmds.iter().any(|c| matches!(c, Cmd::Play { .. })),
            "the pad plays again: {cmds:?}"
        );
    }

    /// A question nobody answers closes by itself.
    #[test]
    fn the_stop_question_left_alone_closes_by_itself() {
        let t = Instant::now();
        let mut s = running_at(t);
        s.update(ACCEPT);
        assert_eq!(s.modal(), Some(&Modal::ConfirmStopGame));
        assert!(s.needs_tick());
        s.frozen_now = Some(t + crate::stop_guard::IDLE);
        s.update(Msg::Tick(t + crate::stop_guard::IDLE));
        assert_eq!(s.modal(), None);
        assert!(s.can_stop());
    }

    /// The keyboard's Enter and the mouse's click on „Zakończ grę” answer at once, as before the guard.
    #[test]
    fn the_keyboard_and_the_mouse_still_end_the_game_at_once() {
        let mut s = running_at(Instant::now());
        s.update(ACCEPT);
        s.update(mv(Dir::Left));
        assert_eq!(s.update(ACCEPT), [Cmd::StopGame]);
        let mut s = running_at(Instant::now());
        s.update(Msg::Pointer {
            id: ids::JAVA,
            click: true,
        });
        assert_eq!(s.modal(), Some(&Modal::ConfirmStopGame));
        let click_yes = Msg::Pointer {
            id: ids::MODAL_YES,
            click: true,
        };
        assert_eq!(s.update(click_yes), [Cmd::StopGame]);
    }

    /// While a game runs, a move, Back, or A anywhere but the tile and the quit item puts the focus on the tile:
    /// "Zakończ grę" is always reachable (a pointer may have left the focus elsewhere).
    #[test]
    fn during_a_game_the_pad_snaps_the_focus_back_to_the_tile() {
        for input in [mv(Dir::Down), mv(Dir::Right), BACK, ACCEPT] {
            let mut s = with_tile(ready());
            s.update(ACCEPT);
            s.update(Msg::Backend(BackendEvent::GameStarted));
            s.focus.top_mut().set(ids::SETTINGS);
            assert_eq!(s.focus.current(), ids::SETTINGS);
            assert_eq!(s.update(input), []);
            assert_eq!(s.focus.current(), ids::JAVA);
            assert_eq!((s.modal(), s.screen()), (None, Screen::Home));
        }
    }

    #[test]
    fn a_running_game_takes_the_input_and_gives_it_back() {
        let mut s = with_tile(ready());
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        assert!(s.game_running);
        assert_eq!(s.java, Some(JavaTile::Running));
        s.update(mv(Dir::Down));
        s.update(Msg::Pointer {
            id: ids::SETTINGS,
            click: true,
        });
        assert_eq!(s.focus.current(), ids::JAVA);
        assert_eq!(s.screen(), Screen::Home);

        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(1),
            log: "/x/game.log".into(),
        }));
        assert!(!s.game_running);
        assert_eq!(s.java, Some(ready()));
        assert_eq!(s.focus.current(), ids::JAVA);
        // A game that ended with an error is told on the tile, not in a toast.
        assert_eq!(s.toast, None);
        assert_eq!(s.hero(), Hero::Crashed(1));
        s.update(mv(Dir::Down));
        assert_eq!(s.focus.current(), ids::ACCOUNT);
    }

    /// After a game that ended with an error the tile says so until something is started;
    /// A on it plays again, and "Zapisz raport" under the column writes the report and
    /// opens the screen that says where it went.
    #[test]
    fn a_crash_stays_on_the_tile_with_both_ways_on() {
        let crashed = || {
            let mut s = with_tile(ready());
            s.update(Msg::Backend(BackendEvent::GameStarted));
            s.update(Msg::Backend(BackendEvent::GameExited {
                code: Some(1),
                log: "/x/game.log".into(),
            }));
            // What the backend says next (the tile again, the day) changes nothing.
            s.update(Msg::Backend(BackendEvent::Home(ready())));
            s.update(Msg::Backend(BackendEvent::LastPlayed(Some(0))));
            s
        };
        let mut s = crashed();
        assert_eq!(s.hero(), Hero::Crashed(1));
        assert!(s.hero().acts() && s.accepts(ids::JAVA));
        assert_eq!(s.accept_label(ids::JAVA), Str::PlayAgain);
        assert!(s.offers_report());
        assert_eq!(
            s.rows_for(Screen::Home),
            [
                (0..HomeTab::ALL.len())
                    .map(ids::home_tab)
                    .collect::<Vec<_>>(),
                vec![ids::JAVA],
                vec![ids::ACCOUNT, ids::SETTINGS, ids::QUIT],
                vec![ids::OPEN_PAD],
                vec![ids::CRASH_REPORT]
            ]
        );
        // A on the tile plays again, and the crash is no longer what the tile is about.
        assert_eq!(s.update(Msg::Nav(NavInput::Accept)), [Cmd::play("main")]);
        assert_eq!(s.hero(), Hero::Starting);
        assert!(!s.offers_report());
        s.update(failed(ErrorKind::Network, None));
        assert_eq!(s.hero(), Hero::Play);

        // The report: one press from the tile's column.
        // (Past Graj's „Sterowanie padem” on the signed-in line.)
        let mut s = crashed();
        s.update(mv(Dir::Down));
        s.update(mv(Dir::Down));
        s.update(mv(Dir::Down));
        assert_eq!(s.focus.current(), ids::CRASH_REPORT);
        assert_eq!(s.accept_label(ids::CRASH_REPORT), Str::Select);
        assert!(s.update(Msg::Nav(NavInput::Accept)).is_empty());
        assert!(s.take_report());
        assert_eq!(
            (s.screen(), s.focus.current()),
            (Screen::Diagnostics, ids::DIAG_REPORT)
        );
        // B comes back to the button: the tile still says what happened, and names the
        // report for as long as the button is there.
        s.update(Msg::Nav(NavInput::Back));
        assert_eq!(
            (s.screen(), s.focus.current()),
            (Screen::Home, ids::CRASH_REPORT)
        );
        assert!(s.offers_report());
        assert_eq!(s.hero(), Hero::Crashed(1));

        // A toast stands in the offer's place for its time: the button is gone (the focus
        // leaves it), and comes back when the toast has gone.
        let mut s = crashed();
        s.update(mv(Dir::Down));
        s.update(mv(Dir::Down));
        s.update(mv(Dir::Down));
        let t0 = Instant::now();
        s.show_toast("x");
        s.update(Msg::Tick(t0));
        assert!(!s.offers_report());
        // The tabs, the tile, the buttons and Sterowanie padem.
        assert_eq!(s.rows_for(Screen::Home).len(), 1 + 3);
        assert_eq!(s.focus.current(), ids::JAVA);
        assert_eq!(s.hero(), Hero::Crashed(1));
        s.update(Msg::Tick(t0 + TOAST_TIME));
        assert!(s.toast.is_none() && s.offers_report());
        assert_eq!(s.rows_for(Screen::Home).len(), 1 + 4);
        assert_eq!(s.focus.current(), ids::JAVA);

        // Another state of the game (an update is needed) is what the tile says then.
        let mut s = crashed();
        s.update(Msg::Backend(BackendEvent::Home(
            JavaTile::UpdateAvailable { from: None },
        )));
        assert_eq!(s.hero(), Hero::Update);
        assert!(!s.offers_report());
        // A game closed by the player, or stopped from outside, is no crash.
        for code in [Some(0), None] {
            let mut s = with_tile(ready());
            s.update(Msg::Backend(BackendEvent::GameStarted));
            s.update(Msg::Backend(BackendEvent::GameExited {
                code,
                log: "/x/game.log".into(),
            }));
            assert_eq!(s.hero(), Hero::Play, "{code:?}");
            assert!(!s.offers_report() && s.toast.is_some(), "{code:?}");
        }
    }

    /// Once the report is written, Home's offer says where and its button writes nothing
    /// more: pressed again it only opens the diagnostics screen, which shows the path.
    #[test]
    fn a_saved_report_is_said_and_never_written_twice() {
        let mut s = with_tile(ready());
        s.update(Msg::Backend(BackendEvent::GameStarted));
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(1),
            log: "/x/game.log".into(),
        }));
        s.update(mv(Dir::Down));
        s.update(mv(Dir::Down));
        s.update(mv(Dir::Down));
        s.update(Msg::Nav(NavInput::Accept));
        assert!(s.take_report());
        let path = std::path::Path::new("/home/deck/.local/share/x/logs/diagnostics-1.txt");
        s.report_written(Ok(path));
        assert_eq!(s.saved_report.as_deref(), Some("diagnostics-1.txt"));
        assert_eq!(
            s.diag_status,
            Some(i18n::report_saved(Lang::Pl, &path.display().to_string()))
        );
        s.update(Msg::Nav(NavInput::Back));
        assert_eq!(s.focus.current(), ids::CRASH_REPORT);
        // Again: the screen opens, and nothing is written.
        s.update(Msg::Nav(NavInput::Accept));
        assert_eq!(s.screen(), Screen::Diagnostics);
        assert!(!s.take_report());
        // Its own button there still writes a new one.
        s.update(Msg::Nav(NavInput::Accept));
        assert!(s.take_report());
        // A new start forgets it with the crash.
        s.update(Msg::Nav(NavInput::Back));
        s.update(mv(Dir::Up));
        s.update(mv(Dir::Up));
        s.update(mv(Dir::Up));
        s.update(Msg::Nav(NavInput::Accept));
        assert_eq!(s.saved_report, None);
        // A report that could not be written is said on the diagnostics screen and is no
        // saved report.
        let mut s = with_tile(ready());
        s.report_written(Err(()));
        assert_eq!(
            s.diag_status.as_deref(),
            Some(t(Lang::Pl, Str::DiagReportFailed))
        );
        assert_eq!(s.saved_report, None);
    }

    /// A saved report's line has „Otwórz folder” under „Zapisz raport” (the desktop only): it opens the folder the
    /// report is in, once; a failed save, the hand-over's line or a desktop that opens no folders have none.
    #[test]
    fn a_saved_report_offers_its_folder() {
        let click = |id| Msg::Pointer { id, click: true };
        let mut s = with_tile(ready());
        s.push(Screen::Diagnostics);
        assert!(
            !s.rows_for(Screen::Diagnostics)
                .concat()
                .contains(&ids::DIAG_REPORT_FOLDER)
        );
        s.update(click(ids::DIAG_REPORT));
        assert!(s.take_report());
        s.report_written(Ok(std::path::Path::new("/h/x/logs/diagnostics-1.txt")));
        let rows = s.rows_for(Screen::Diagnostics);
        let at = rows.iter().position(|r| r == &[ids::DIAG_REPORT]).unwrap();
        assert_eq!(rows[at + 1], vec![ids::DIAG_REPORT_FOLDER]);
        assert_eq!(rows[at + 2], vec![ids::BACK]);
        // The pad and the keys reach it at once: Down from „Zapisz raport” (the click left the focus there).
        assert_eq!(s.focus.current(), ids::DIAG_REPORT);
        s.update(mv(Dir::Down));
        assert_eq!(s.focus.current(), ids::DIAG_REPORT_FOLDER);
        assert_eq!(s.take_open_report_folder(), None, "nothing asked yet");
        s.update(click(ids::DIAG_REPORT_FOLDER));
        assert_eq!(
            s.take_open_report_folder().as_deref(),
            Some(std::path::Path::new("/h/x/logs"))
        );
        assert_eq!(s.take_open_report_folder(), None, "once");
        // A desktop that opens no folders (gaming mode) has no button.
        s.library.open_folders = false;
        assert!(
            !s.rows_for(Screen::Diagnostics)
                .concat()
                .contains(&ids::DIAG_REPORT_FOLDER)
        );
        s.library.open_folders = true;
        // A report that could not be saved has no folder.
        s.report_written(Err(()));
        assert_eq!(s.report_dir, None);
        // The hand-over's line replaces the report's, and its button with it.
        s.report_written(Ok(std::path::Path::new("/h/x/logs/diagnostics-2.txt")));
        s.update(click(ids::DIAG_HANDOVER));
        assert_eq!(s.report_dir, None);
        assert!(
            !s.rows_for(Screen::Diagnostics)
                .concat()
                .contains(&ids::DIAG_REPORT_FOLDER)
        );
    }

    /// Anything started from Zaawansowane (a Java update, a repair, the versions put back)
    /// is newer than the last game: the tile stops saying how that one ended.
    #[test]
    fn a_crash_is_forgotten_when_anything_else_starts() {
        let click = |id| Msg::Pointer { id, click: true };
        let crashed_in_advanced = || {
            let mut s = with_tile(ready());
            let host = pgl_core::HostInfo::from_sources(|_| None, |_| None, |_| None);
            s.update(Msg::Backend(BackendEvent::Instance(
                InstanceConfig::new("main", "26.3"),
                host,
                Some(java21()),
            )));
            s.update(Msg::Backend(BackendEvent::GameStarted));
            s.update(Msg::Backend(BackendEvent::GameExited {
                code: Some(1),
                log: "/x/game.log".into(),
            }));
            assert_eq!(s.hero(), Hero::Crashed(1));
            s.open(Screen::Advanced);
            s
        };
        let mut s = crashed_in_advanced();
        assert_eq!(s.update(click(ids::ADV_JAVA)), [Cmd::UpdateJava]);
        assert!(!matches!(s.hero(), Hero::Crashed(_)));
        assert!(!s.offers_report());
        let mut s = crashed_in_advanced();
        s.update(click(ids::ADV_REPAIR));
        assert_eq!(s.update(click(ids::MODAL_YES)), [Cmd::Repair]);
        assert!(!matches!(s.hero(), Hero::Crashed(_)));
        // The answer (the tile ready again) does not bring it back.
        s.update(Msg::Backend(BackendEvent::Repaired));
        s.update(Msg::Backend(BackendEvent::Home(ready())));
        assert_eq!(s.hero(), Hero::Play);
    }

    /// A game is never removed under a repair, a Java update or a versions reset, and none of
    /// those starts while a write of the library (a removal) runs.
    #[test]
    fn removing_a_game_and_a_backend_job_never_run_together() {
        let click = |id| Msg::Pointer { id, click: true };
        let mut s = with_tile(ready());
        let remove = library::Act::RemoveInstance {
            id: "przygoda".into(),
            keep_worlds: false,
            keep_servers: false,
        };
        let delete = library::Act::DeleteWorld {
            instance: "main".into(),
            id: "w".into(),
            keep: false,
        };
        assert_eq!(s.library_write_refused(&remove, false), None);
        assert_eq!(s.library_write_refused(&remove, true), Some(Str::GameBusy));
        for flag in 0..3 {
            let mut s = with_tile(ready());
            match flag {
                0 => s.repairing = true,
                1 => s.java_check = true,
                _ => s.resetting = true,
            }
            assert_eq!(
                s.library_write_refused(&remove, false),
                Some(Str::LibJobBusy),
                "{flag}"
            );
            assert_eq!(s.library_write_refused(&delete, false), None, "{flag}");
        }
        // The other way: a removal on its way holds the repair back, with a word.
        let host = pgl_core::HostInfo::from_sources(|_| None, |_| None, |_| None);
        s.update(Msg::Backend(BackendEvent::Instance(
            InstanceConfig::new("main", "26.3"),
            host,
            Some(java21()),
        )));
        s.open(Screen::Advanced);
        s.library_write_started();
        s.update(click(ids::ADV_REPAIR));
        assert_eq!(s.update(click(ids::MODAL_YES)), []);
        assert!(!s.repairing);
        assert_eq!(s.toast.as_deref(), Some(t(Lang::Pl, Str::LibWritesBusy)));
        assert_eq!(s.update(click(ids::ADV_JAVA)), []);
        s.library_writes = 0;
        assert_eq!(s.update(click(ids::ADV_JAVA)), [Cmd::UpdateJava]);
    }

    #[test]
    fn a_failure_after_the_game_started_reopens_the_input() {
        let mut s = with_tile(ready());
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        s.update(failed(ErrorKind::Other, None));
        assert!(!s.game_running);
        assert_eq!(s.java, Some(ready()));
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")], "try again");
    }

    #[test]
    fn quitting_is_refused_while_the_game_runs() {
        let mut s = with_tile(ready());
        s.update(Msg::CloseRequested { game_running: true });
        assert!(!s.take_quit());
        assert_eq!(s.toast.as_deref(), Some("Najpierw zamknij grę."));
        s.toast = None;
        // The state's own flag refuses too, should the two disagree for a moment.
        s.update(Msg::Backend(BackendEvent::GameStarted));
        s.update(Msg::CloseRequested {
            game_running: false,
        });
        assert!(!s.take_quit());
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(0),
            log: "/x".into(),
        }));
        s.update(Msg::CloseRequested {
            game_running: false,
        });
        assert!(s.take_quit());
    }

    #[test]
    fn a_job_that_was_not_started_gets_an_answer() {
        let mut s = with_tile(ready());
        assert_eq!(
            s.update(Msg::Backend(BackendEvent::Ignored(JobKind::Play))),
            []
        );
        assert_eq!(s.toast.as_deref(), Some("Trwa inna operacja."));
        s.lang = Lang::En;
        s.update(Msg::Backend(BackendEvent::Ignored(JobKind::Repair)));
        assert_eq!(
            s.toast.as_deref(),
            Some("Another operation is in progress.")
        );
    }

    #[test]
    fn toasts_leave_after_their_time() {
        let mut s = state();
        assert!(!s.needs_tick());
        s.show_toast("x");
        assert!(s.needs_tick());
        let t0 = Instant::now();
        s.update(Msg::Tick(t0));
        s.update(Msg::Tick(t0 + TOAST_TIME - Duration::from_millis(1)));
        assert_eq!(s.toast.as_deref(), Some("x"));
        // A newer toast starts its own time.
        s.show_toast("y");
        s.update(Msg::Tick(t0 + TOAST_TIME));
        assert_eq!(s.toast.as_deref(), Some("y"));
        s.update(Msg::Tick(t0 + TOAST_TIME * 2));
        assert_eq!(s.toast, None);
        assert!(!s.needs_tick());
    }

    #[test]
    fn login_failures_show_on_the_login_screen() {
        // During Play, from Home: the sign-in screen opens with the reason and its step.
        let mut s = with_tile(ready());
        let rejected = Failure {
            kind: ErrorKind::SignInAgain,
            auth: Some(AuthError::RefreshRejected),
            service: None,
        };
        s.update(Msg::Backend(BackendEvent::LoginFailed(rejected)));
        assert_eq!(s.screen(), Screen::Login);
        assert_eq!(s.login, LoginView::Failed(rejected));
        // The screen is the message: nothing opens over it, and its step is focused.
        assert_eq!(s.modal(), None);
        assert_eq!(s.focus.current(), ids::LOGIN_STEP);
        assert_eq!(s.update(ACCEPT), [Cmd::StartLogin]);
        assert_eq!(s.screen(), Screen::Login);
        assert_eq!(s.login, LoginView::Starting);

        // Waiting for Mojang and a build without a client id are states, not errors.
        s.update(Msg::Backend(BackendEvent::LoginFailed(Failure {
            kind: ErrorKind::AppNotApproved,
            auth: Some(AuthError::AppNotApproved),
            service: None,
        })));
        assert_eq!(s.login, LoginView::WaitingApproval);
        assert_eq!(s.modal(), None);
        assert_eq!(
            s.update(ACCEPT),
            [Cmd::CancelLogin],
            "A on Wstecz goes back"
        );
        assert_eq!(s.screen(), Screen::Home);

        s.update(Msg::Backend(BackendEvent::LoginFailed(Failure {
            kind: ErrorKind::LocalConfig,
            auth: Some(AuthError::NoClientId),
            service: None,
        })));
        assert_eq!(s.login, LoginView::NotConfigured);
        assert_eq!(s.screens, [Screen::Home, Screen::Login]);
    }

    /// A code that ran out: the screen says so and offers a new one, focused, beside the way
    /// back. No message opens over it.
    #[test]
    fn expired_code_retries_on_a() {
        let expired = Failure {
            kind: ErrorKind::SignInAgain,
            auth: Some(AuthError::CodeExpired),
            service: None,
        };
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Home(JavaTile::NeedsLogin)));
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::LoginFailed(expired)));
        assert_eq!(s.login, LoginView::Failed(expired));
        assert_eq!(s.modal(), None);
        assert_eq!(s.login_step(), Some(NextStep::NewCode));
        assert_eq!(s.focus.top().rows(), [[ids::BACK, ids::LOGIN_STEP]]);
        assert_eq!(s.focus.current(), ids::LOGIN_STEP);
        assert!(s.accepts(ids::LOGIN_STEP));
        assert_eq!(s.update(ACCEPT), [Cmd::StartLogin]);
        assert_eq!(s.login, LoginView::Starting);
        assert_eq!(s.screens, [Screen::Home, Screen::Login]);
        // While a code is asked for there is only the way back, and the focus rests on the card: a second A
        // does not call the sign-in off.
        assert_eq!(
            s.focus.top().rows(),
            [vec![ids::LOGIN_REST], vec![ids::BACK]]
        );
        assert_eq!(s.focus.current(), ids::LOGIN_REST);
        assert!(!s.accepts(ids::LOGIN_REST));
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.login, LoginView::Starting);

        // The mouse on the step does the same; B from the failed screen leaves the sign-in.
        s.update(Msg::Backend(BackendEvent::LoginFailed(expired)));
        let click = Msg::Pointer {
            id: ids::LOGIN_STEP,
            click: true,
        };
        assert_eq!(s.update(click), [Cmd::StartLogin]);
        s.update(Msg::Backend(BackendEvent::LoginFailed(expired)));
        assert_eq!(s.update(BACK), [Cmd::CancelLogin]);
        assert_eq!(s.screen(), Screen::Home);
        assert_eq!(s.login, LoginView::Idle);
    }

    /// A failure whose only way on is the way back has no step on the screen; the two
    /// states that are not errors have none either.
    #[test]
    fn the_sign_in_screen_offers_a_step_only_when_there_is_one() {
        let mut s = with_tile(ready());
        for (failure, step) in [
            (
                Failure {
                    kind: ErrorKind::Other,
                    auth: Some(AuthError::ChildAccount),
                    service: None,
                },
                None,
            ),
            (NETWORK, Some(NextStep::Retry)),
            (
                Failure {
                    kind: ErrorKind::NotOwned,
                    auth: Some(AuthError::NotOwned),
                    service: None,
                },
                Some(NextStep::SignIn),
            ),
            (
                Failure {
                    kind: ErrorKind::AppNotApproved,
                    auth: Some(AuthError::AppNotApproved),
                    service: None,
                },
                None,
            ),
            (
                Failure {
                    kind: ErrorKind::LocalConfig,
                    auth: Some(AuthError::NoClientId),
                    service: None,
                },
                None,
            ),
        ] {
            s.update(Msg::Backend(BackendEvent::LoginFailed(failure)));
            assert_eq!(s.screen(), Screen::Login, "{failure:?}");
            assert_eq!(s.modal(), None, "{failure:?}");
            assert_eq!(s.login_step(), step, "{failure:?}");
            let rows = s.focus.top().rows().concat();
            assert_eq!(
                rows.contains(&ids::LOGIN_STEP),
                step.is_some(),
                "{failure:?}"
            );
            assert!(rows.contains(&ids::BACK));
            // The focus is on the step when there is one, else on the way back.
            let focus = if step.is_some() {
                ids::LOGIN_STEP
            } else {
                ids::BACK
            };
            assert_eq!(s.focus.current(), focus, "{failure:?}");
            // A stray activation of a step that is not there does nothing.
            if step.is_none() {
                let before = s.login.clone();
                let click = Msg::Pointer {
                    id: ids::LOGIN_STEP,
                    click: true,
                };
                assert_eq!(s.update(click), []);
                assert_eq!(s.login, before);
            }
        }
        // A sign-in whose settings are wrong sends the player to Zaawansowane, and B there
        // comes back to the step.
        let bad_config = Failure {
            kind: ErrorKind::LocalConfig,
            auth: None,
            service: None,
        };
        s.update(Msg::Backend(BackendEvent::LoginFailed(bad_config)));
        assert_eq!(s.login_step(), Some(NextStep::OpenAdvanced));
        // Zaawansowane asks for the system's Javas when it first opens.
        assert_eq!(s.update(ACCEPT), [Cmd::FindJavas]);
        assert_eq!(s.screen(), Screen::Advanced);
        assert_eq!(s.update(BACK), []);
        assert_eq!(s.screen(), Screen::Login);
        assert_eq!(s.focus.current(), ids::LOGIN_STEP);
    }

    /// A message that is open for something else when a sign-in fails is not thrown away:
    /// it stays until it is answered, and the sign-in screen under it holds the failure.
    #[test]
    fn a_failed_sign_in_keeps_an_open_message() {
        let mut s = with_tile(ready());
        s.update(failed_in(Origin::SaveSettings, ErrorKind::DiskFull, None));
        let disk_full = Failure {
            kind: ErrorKind::DiskFull,
            auth: None,
            service: None,
        };
        assert_eq!(s.modal(), Some(&Modal::Failure(disk_full)));
        s.update(Msg::Backend(BackendEvent::LoginFailed(NETWORK)));
        assert_eq!(s.screen(), Screen::Login);
        assert_eq!(s.login, LoginView::Failed(NETWORK));
        assert_eq!(s.modal(), Some(&Modal::Failure(disk_full)));
        // Its own "try again" still repeats the save, not the sign-in.
        assert_eq!(s.focus.current(), ids::MODAL_STEP);
        assert_eq!(s.update(ACCEPT), [Cmd::SaveSettings(s.settings())]);
        assert_eq!(s.modal(), None);
        assert_eq!(s.focus.current(), ids::LOGIN_STEP);
        assert_eq!(s.update(ACCEPT), [Cmd::StartLogin]);
    }

    /// The time the countdown reads is the last tick's, whatever else happens in between:
    /// nothing but a tick moves it, and nothing clears it (a demo that holds its clock still
    /// sets it once and sends no tick).
    #[test]
    fn only_a_tick_moves_the_clock_time() {
        let mut s = state();
        assert_eq!(s.now, None);
        s.update(Msg::Backend(BackendEvent::Home(JavaTile::NeedsLogin)));
        let t0 = Instant::now();
        s.update(Msg::Tick(t0));
        assert!(!s.needs_tick());
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::DeviceCode {
            uri: "https://www.microsoft.com/link".into(),
            user_code: "ABCD-EFGH".into(),
            qr: pgl_core::qr_matrix("https://www.microsoft.com/link").unwrap(),
            expires_at: t0 + Duration::from_secs(1000),
        }));
        assert!(s.needs_tick());
        s.update(Msg::Nav(NavInput::Move(Dir::Down)));
        assert_eq!(s.now, Some(t0));
        let t1 = t0 + Duration::from_secs(100);
        s.update(Msg::Tick(t1));
        assert_eq!(s.now, Some(t1));
    }

    fn two_stored() -> Vec<PlayerSummary> {
        vec![
            steve(),
            PlayerSummary {
                name: "Alex".into(),
                uuid: "2".into(),
                needs_sign_in: false,
            },
        ]
    }

    #[test]
    fn konto_lists_every_account_with_its_own_buttons() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Accounts(two_stored())));
        s.open(Screen::Account);
        assert_eq!(
            s.rows_for(Screen::Account),
            vec![
                vec![ids::account_remove(0)],
                vec![ids::account_primary(1), ids::account_remove(1)],
                vec![ids::BACK, ids::ACCOUNT_ADD, library::ids::OPEN_SKINS],
            ]
        );
        // „Ustaw jako główne” on the second account sends its uuid.
        s.focus.top_mut().set(ids::account_primary(1));
        assert_eq!(s.update(ACCEPT), [Cmd::SetPrimary { uuid: "2".into() }]);
        // „Dodaj konto” starts a sign-in.
        s.focus.top_mut().set(ids::ACCOUNT_ADD);
        assert_eq!(s.update(ACCEPT), [Cmd::StartLogin]);
    }

    #[test]
    fn removing_an_account_asks_first_with_the_focus_on_cancel() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Accounts(two_stored())));
        s.open(Screen::Account);
        s.focus.top_mut().set(ids::account_remove(1));
        assert!(s.update(ACCEPT).is_empty());
        assert_eq!(
            s.modal(),
            Some(&Modal::ConfirmRemoveAccount {
                uuid: "2".into(),
                name: "Alex".into()
            })
        );
        assert_eq!(s.focus.current(), ids::MODAL_NO);
        assert_eq!(s.back_label(), Str::Cancel);
        // „Anuluj”: nothing is sent.
        assert!(s.update(ACCEPT).is_empty());
        assert_eq!(s.modal(), None);
        s.focus.top_mut().set(ids::account_remove(1));
        s.update(ACCEPT);
        s.update(Msg::Nav(NavInput::Move(Dir::Right)));
        assert_eq!(s.update(ACCEPT), [Cmd::RemoveAccount { uuid: "2".into() }]);
    }

    #[test]
    fn kontos_focus_starts_on_a_safe_button_and_returns_to_one_after_a_removal() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Accounts(two_stored())));
        s.open(Screen::Account);
        assert_eq!(s.focus.current(), ids::ACCOUNT_ADD);
        // The primary removed: the second card moves up, its „Usuń” is now `account-remove#0`;
        // the focus does not land on it.
        s.focus.top_mut().set(ids::account_remove(0));
        s.update(ACCEPT);
        s.update(Msg::Nav(NavInput::Move(Dir::Right)));
        assert_eq!(s.update(ACCEPT), [Cmd::RemoveAccount { uuid: "1".into() }]);
        assert_eq!(s.focus.current(), ids::ACCOUNT_ADD);
        s.update(Msg::Backend(BackendEvent::Accounts(vec![
            two_stored()[1].clone(),
        ])));
        assert_eq!(s.focus.current(), ids::ACCOUNT_ADD);
    }

    #[test]
    fn after_signing_in_again_the_focus_is_not_on_a_removal() {
        let mut s = state();
        let mut accounts = two_stored();
        accounts[0].needs_sign_in = true;
        s.update(Msg::Backend(BackendEvent::Accounts(accounts)));
        s.open(Screen::Account);
        assert_eq!(s.focus.current(), ids::account_signin(0));
        assert_eq!(s.update(ACCEPT), [Cmd::StartLogin]);
        assert_eq!(s.screen(), Screen::Login);
        s.update(Msg::Backend(BackendEvent::LoginDone(steve())));
        assert_eq!(s.screen(), Screen::Account);
        s.update(Msg::Backend(BackendEvent::Accounts(two_stored())));
        assert_eq!(s.focus.current(), ids::ACCOUNT_ADD);
    }

    #[test]
    fn a_primary_microsoft_refused_stays_listed_and_play_becomes_the_sign_in() {
        let mut s = state();
        let mut accounts = two_stored();
        accounts[0].needs_sign_in = true;
        s.update(Msg::Backend(BackendEvent::Home(JavaTile::Ready {
            version: "26.3".into(),
        })));
        s.update(Msg::Backend(BackendEvent::Accounts(accounts.clone())));
        assert_eq!(s.accounts, accounts, "the card is kept");
        // Home: no Play with a primary that cannot sign in; its button signs in.
        assert_eq!(s.hero(), Hero::SignIn);
        // Konto: the card says so, „Zaloguj ponownie” first and focused.
        s.open(Screen::Account);
        assert_eq!(
            s.rows_for(Screen::Account)[0],
            vec![ids::account_signin(0), ids::account_remove(0)]
        );
        assert_eq!(s.focus.current(), ids::account_signin(0));
        assert_eq!(s.update(ACCEPT), [Cmd::StartLogin]);
        // Another account refused: its row has all three, the sign-in first.
        let mut accounts = two_stored();
        accounts[1].needs_sign_in = true;
        s.update(Msg::Backend(BackendEvent::Accounts(accounts)));
        assert_eq!(
            s.rows_for(Screen::Account)[1],
            vec![
                ids::account_signin(1),
                ids::account_primary(1),
                ids::account_remove(1)
            ]
        );
    }

    #[test]
    fn profil_has_one_sign_out_for_the_primary_however_many_accounts() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Accounts(two_stored())));
        assert_eq!(s.account_actions(), 1);
        s.show_home_tab(HomeTab::Profile);
        let rows = s.rows_for(Screen::Home);
        assert_eq!(
            rows[1],
            vec![
                ids::account_action(0),
                library::ids::OPEN_SKINS,
                ids::PROFILE_ACCOUNTS
            ]
        );
        assert_eq!(rows[2], vec![ids::ACCOUNT_NAME]);
        assert_eq!(
            rows[3],
            vec![ids::account_link(0), ids::account_link_server(0)]
        );
    }

    #[test]
    fn profil_has_the_name_card_under_the_account_and_a_qr_code_opens_in_a_dialog() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        s.library.take_requests();
        s.show_home_tab(HomeTab::Profile);
        // The card's figure is the worn skin: the skins are read when the tab opens.
        assert!(
            (s.library.take_requests().iter()).any(|r| matches!(r, library::Request::Skins)),
            "Profil asks for the skins"
        );
        let rows = s.rows_for(Screen::Home);
        assert_eq!(
            &rows[1..],
            [
                vec![
                    ids::account_action(0),
                    library::ids::OPEN_SKINS,
                    ids::PROFILE_ACCOUNTS
                ],
                vec![ids::ACCOUNT_NAME],
                vec![ids::account_link(0), ids::account_link_server(0)],
            ]
        );
        // Down from the tab bar lands on the card's buttons, then the name card's button; A opens the code in a
        // dialog over the page (the page's rows stay as they are: nothing grows), A or B closes it, nothing is sent.
        s.update(mv(Dir::Down));
        assert_eq!(s.focus.current(), ids::account_action(0));
        s.update(mv(Dir::Down));
        assert_eq!(s.focus.current(), ids::ACCOUNT_NAME);
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.modal(), Some(&Modal::Qr(QrPage::NameChange)));
        assert_eq!(s.focus.current(), ids::MODAL_OK);
        assert_eq!(s.rows_for(Screen::Home), rows);
        assert_eq!(s.update(ACCEPT), []);
        assert!(s.modal().is_none());
        assert_eq!(s.focus.current(), ids::ACCOUNT_NAME);
        s.update(ACCEPT);
        s.update(Msg::Nav(NavInput::Back));
        assert!(s.modal().is_none());
        assert_eq!(s.screen(), Screen::Home);
        // The linking method below has its own code.
        s.update(mv(Dir::Down));
        assert_eq!(s.focus.current(), ids::account_link(0));
        s.update(ACCEPT);
        assert_eq!(s.modal(), Some(&Modal::Qr(QrPage::Link(0))));
        s.update(ACCEPT);
        // Konto does not carry the name card.
        s.open(Screen::Account);
        assert!(
            s.rows_for(Screen::Account)
                .iter()
                .all(|r| !r.contains(&ids::ACCOUNT_NAME))
        );
        // Signed out: none.
        s.update(Msg::Backend(BackendEvent::Accounts(vec![])));
        s.show_home_tab(HomeTab::Profile);
        assert!(
            s.rows_for(Screen::Home)
                .iter()
                .all(|r| !r.contains(&ids::ACCOUNT_NAME))
        );
    }

    /// Profil is drawn in two columns: Right at the end of a left row steps into the linking card, Left comes back
    /// to where it left; Down walks the left column and then the right one, as before; the tab bar is no column;
    /// and in a window of one column Right stays in its row.
    #[test]
    fn profils_right_column_is_reached_with_right_as_well_as_down() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        s.show_home_tab(HomeTab::Profile);
        let walk = |s: &mut AppState, dirs: &[Dir]| {
            for d in dirs {
                s.update(mv(*d));
            }
            s.focus.current()
        };
        // The tab bar's last tab has nothing to its right.
        assert_eq!(
            walk(&mut s, &[Dir::Right]),
            ids::home_tab(HomeTab::Profile.index())
        );
        assert_eq!(walk(&mut s, &[Dir::Down]), ids::account_action(0));
        assert_eq!(walk(&mut s, &[Dir::Right]), library::ids::OPEN_SKINS);
        assert_eq!(walk(&mut s, &[Dir::Right]), ids::PROFILE_ACCOUNTS);
        assert_eq!(walk(&mut s, &[Dir::Right]), ids::account_link(0));
        assert_eq!(walk(&mut s, &[Dir::Right]), ids::account_link_server(0));
        assert_eq!(walk(&mut s, &[Dir::Right]), ids::account_link_server(0));
        assert_eq!(walk(&mut s, &[Dir::Left, Dir::Left]), ids::PROFILE_ACCOUNTS);
        // From the name card too, and back to it (not to the card's buttons above).
        assert_eq!(walk(&mut s, &[Dir::Down]), ids::ACCOUNT_NAME);
        assert_eq!(walk(&mut s, &[Dir::Right]), ids::account_link(0));
        assert_eq!(walk(&mut s, &[Dir::Left]), ids::ACCOUNT_NAME);
        // Down as before: the left column, then the right one; Up back.
        assert_eq!(walk(&mut s, &[Dir::Down]), ids::account_link(0));
        assert_eq!(walk(&mut s, &[Dir::Up]), ids::ACCOUNT_NAME);
        // Live data arriving (the rows are replaced) keeps the columns.
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        assert_eq!(walk(&mut s, &[Dir::Right]), ids::account_link(0));
        // One column (a narrow window): nothing stands beside anything.
        s.set_profile_wide(false);
        assert_eq!(walk(&mut s, &[Dir::Up, Dir::Up]), ids::account_action(0));
        assert_eq!(
            walk(&mut s, &[Dir::Right, Dir::Right]),
            ids::PROFILE_ACCOUNTS
        );
        s.set_profile_wide(true);
        assert_eq!(walk(&mut s, &[Dir::Right]), ids::account_link(0));
    }

    fn owned(n: usize, worn: Option<usize>) -> Vec<crate::library::skins::OwnedCape> {
        (0..n)
            .map(|i| crate::library::skins::OwnedCape {
                id: format!("cape-{i}"),
                alias: format!("Cape {i}"),
                active: worn == Some(i),
                texture: Some(crate::library::skins::demo_cape(0x203040, 0x80c0e0)),
            })
            .collect()
    }

    /// Skórka at its „Peleryna” tab (RB from the skins) for the signed-in account with `capes`.
    fn on_capes(capes: Vec<crate::library::skins::OwnedCape>) -> AppState {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        s.update(Msg::Backend(BackendEvent::Capes(Some(capes))));
        s.show_home_tab(HomeTab::Profile);
        s.update(Msg::Pointer {
            id: library::ids::OPEN_SKINS,
            click: true,
        });
        assert_eq!(s.screen(), Screen::Library(Page::Skins));
        s.update(Msg::Nav(NavInput::NextTab));
        assert_eq!(s.library.skin_tab, library::SkinTab::Cape);
        assert_eq!(s.focus.current(), library::ids::tab(1));
        s
    }

    /// Profil has no capes any more; Skórka lists them under its second tab, „Brak peleryny” first, one to a row
    /// as the skins are, then „Zastosuj”: none until the capes were read, none for an account without capes (one
    /// line says so). LB and RB (or the tabs) switch the two lists; another primary forgets the first one's capes.
    #[test]
    fn skorka_lists_the_capes_under_its_second_tab() {
        use library::ids as lid;
        let mut s = on_capes(owned(4, Some(1)));
        assert!(
            (s.rows_for(Screen::Home).iter().flatten()).all(|id| id.name != lid::cape(0).name),
            "Profil has no cape rows"
        );
        let rows = s.rows_for(Screen::Library(Page::Skins));
        assert_eq!(
            rows,
            [
                vec![lid::tab(0), lid::tab(1)],
                vec![lid::cape(0)],
                vec![lid::cape(1)],
                vec![lid::cape(2)],
                vec![lid::cape(3)],
                vec![lid::cape(4)],
                vec![lid::CAPE_APPLY],
                vec![ids::BACK],
            ]
        );
        // The preview shows what is worn until a row is picked; A on a row picks it (nothing is sent).
        assert_eq!(s.library.shown_cape_row(), 2);
        s.update(mv(Dir::Down));
        assert_eq!(s.focus.current(), lid::cape(0));
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.library.shown_cape_row(), 0);
        assert!(s.library.shown_cape().is_none());
        // The tabs: LB back to the skins (the pick stays for the preview), a click on „Peleryna” back again.
        s.update(Msg::Nav(NavInput::PrevTab));
        assert_eq!(s.library.skin_tab, library::SkinTab::Skin);
        assert_eq!(s.focus.current(), lid::tab(0));
        assert_eq!(s.rows_for(Screen::Library(Page::Skins))[0], rows[0]);
        assert!(
            (s.rows_for(Screen::Library(Page::Skins)).iter().flatten())
                .all(|id| id.name != lid::cape(0).name)
        );
        s.update(Msg::Pointer {
            id: lid::tab(1),
            click: true,
        });
        assert_eq!(s.library.skin_tab, library::SkinTab::Cape);
        // B leaves Skórka as before; opening it again starts on the skins with nothing picked.
        s.update(Msg::Nav(NavInput::Back));
        assert_eq!(s.screen(), Screen::Home);
        s.update(Msg::Pointer {
            id: lid::OPEN_SKINS,
            click: true,
        });
        assert_eq!(s.library.skin_tab, library::SkinTab::Skin);
        assert_eq!(s.library.cape_pick, None);
        // No capes on the account, or not read yet: the tabs and the way back alone.
        for capes in [Some(vec![]), None] {
            let mut none = on_capes(vec![]);
            none.update(Msg::Backend(BackendEvent::Capes(capes)));
            assert_eq!(
                none.rows_for(Screen::Library(Page::Skins)),
                [vec![lid::tab(0), lid::tab(1)], vec![ids::BACK]]
            );
        }
        // Another primary forgets the first one's capes.
        let mut other = steve();
        other.uuid = "00000000-0000-0000-0000-0000000000ff".into();
        let mut t = on_capes(owned(1, None));
        t.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        assert!(t.library.capes.is_some());
        t.update(Msg::Backend(BackendEvent::Accounts(vec![other])));
        assert!(t.library.capes.is_none());
    }

    /// „Zastosuj” wears the cape in the preview („Brak peleryny”: none) with one command; the cape worn now sends
    /// nothing and says so; while a change is on its way a press is dropped, and the answer (done or failed) frees
    /// it with its toast. The worn mark and the preview follow the account only once the answer is cached.
    /// Skórka's switch under the focus: Left shows „Skórka”, Right „Peleryna” (the focus follows, as on Sterowanie
    /// padem's views), nothing at its ends; Down goes into the list shown.
    #[test]
    fn left_and_right_on_skorkas_switch_change_it() {
        let mut s = on_capes(owned(2, Some(0)));
        s.focus_root_on(library::ids::tab(1));
        assert_eq!(s.library.skin_tab, library::SkinTab::Cape);
        // Right at the end: nothing (the preview is not turned either).
        let yaw = s.library.skin_view.yaw;
        s.update(RIGHT);
        assert_eq!(s.library.skin_tab, library::SkinTab::Cape);
        assert_eq!(s.library.skin_view.yaw, yaw);
        s.update(mv(Dir::Left));
        assert_eq!(s.library.skin_tab, library::SkinTab::Skin);
        assert_eq!(s.focus.current(), library::ids::tab(0));
        s.update(mv(Dir::Left));
        assert_eq!(s.library.skin_tab, library::SkinTab::Skin);
        s.update(RIGHT);
        assert_eq!(s.library.skin_tab, library::SkinTab::Cape);
        assert_eq!(s.focus.current(), library::ids::tab(1));
        // Down goes into the list.
        s.update(mv(Dir::Down));
        assert_eq!(s.focus.current(), library::ids::cape(0));
    }

    #[test]
    fn zastosuj_wears_the_picked_cape_once_at_a_time() {
        use library::ids as lid;
        let mut s = on_capes(owned(2, Some(0)));
        let click = |s: &mut AppState, id| s.update(Msg::Pointer { id, click: true });
        assert_eq!(click(&mut s, lid::CAPE_APPLY), [], "the cape worn now");
        assert_eq!(s.toast.as_deref(), Some(t(Lang::Pl, Str::CapeAlreadyWorn)));
        assert_eq!(click(&mut s, lid::cape(2)), [], "a pick sends nothing");
        assert_eq!(
            click(&mut s, lid::CAPE_APPLY),
            [Cmd::CapeSet {
                id: Some("cape-1".into())
            }]
        );
        assert!(s.library.cape_busy);
        assert_eq!(s.toast.as_deref(), Some(t(Lang::Pl, Str::CapeSending)));
        assert_eq!(click(&mut s, lid::cape(0)), []);
        assert_eq!(click(&mut s, lid::CAPE_APPLY), [], "one change at a time");
        s.update(Msg::Backend(BackendEvent::Skin(
            SkinAction::CapeSet,
            Err(SkinFailure::TryLater),
        )));
        assert!(!s.library.cape_busy);
        assert_eq!(s.toast.as_deref(), Some(t(Lang::Pl, Str::CapeTryLater)));
        // A failed change keeps the pick (the player may press again); the worn mark has not moved.
        assert_eq!(s.library.cape_pick, Some(0));
        assert!(s.library.capes.as_ref().unwrap()[0].active);
        assert_eq!(click(&mut s, lid::CAPE_APPLY), [Cmd::CapeSet { id: None }]);
        s.update(Msg::Backend(BackendEvent::Capes(Some(owned(2, None)))));
        s.update(Msg::Backend(BackendEvent::Skin(
            SkinAction::CapeHide,
            Ok(()),
        )));
        assert_eq!(s.toast.as_deref(), Some(t(Lang::Pl, Str::CapeHideDone)));
        assert_eq!(
            s.library.cape_pick, None,
            "the preview follows the account again"
        );
        assert_eq!(s.library.shown_cape_row(), 0);
        // With nothing worn, „Brak peleryny” sends nothing.
        assert_eq!(click(&mut s, lid::CAPE_APPLY), []);
        assert_eq!(s.toast.as_deref(), Some(t(Lang::Pl, Str::CapeAlreadyNone)));
        // A cape no longer owned: said so (the backend reads the list again).
        click(&mut s, lid::cape(2));
        click(&mut s, lid::CAPE_APPLY);
        s.update(Msg::Backend(BackendEvent::Skin(
            SkinAction::CapeSet,
            Err(SkinFailure::CapeNotOwned),
        )));
        assert_eq!(s.toast.as_deref(), Some(t(Lang::Pl, Str::CapeNotOwned)));
        // The pad: Down from the tabs to a row, A picks it, Down to „Zastosuj”, A sends it.
        let mut p = on_capes(owned(2, None));
        for d in [Dir::Down, Dir::Down] {
            p.update(mv(d));
        }
        assert_eq!(p.focus.current(), lid::cape(1));
        assert_eq!(p.update(ACCEPT), []);
        for d in [Dir::Down, Dir::Down] {
            p.update(mv(d));
        }
        assert_eq!(p.focus.current(), lid::CAPE_APPLY);
        assert_eq!(
            p.update(ACCEPT),
            [Cmd::CapeSet {
                id: Some("cape-0".into())
            }]
        );
    }

    #[test]
    fn account_faces_are_kept_by_uuid() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::AccountFaces(vec![(
            "2".into(),
            vec![0xff00_0000; 64],
        )])));
        assert_eq!(s.faces.get("2").map(Vec::len), Some(64));
        assert!(!s.faces.contains_key("1"));
    }

    #[test]
    fn a_code_then_a_finished_login() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Home(JavaTile::NeedsLogin)));
        s.update(ACCEPT);
        let qr = pgl_core::qr_matrix("https://www.microsoft.com/link").unwrap();
        let expires_at = Instant::now() + Duration::from_secs(900);
        s.update(Msg::Backend(BackendEvent::DeviceCode {
            uri: "https://www.microsoft.com/link".into(),
            user_code: "ABCD-EFGH".into(),
            qr,
            expires_at,
        }));
        assert!(matches!(&s.login, LoginView::Code { user_code, .. } if user_code == "ABCD-EFGH"));
        assert!(s.needs_tick());
        s.update(Msg::Backend(BackendEvent::LoginDone(steve())));
        assert_eq!(s.screen(), Screen::Home);
        assert_eq!(s.accounts, [steve()]);
        assert_eq!(s.toast.as_deref(), Some("Zalogowano jako Steve"));
        assert_eq!(s.login, LoginView::Idle);
    }

    #[test]
    fn the_sign_in_page_opens_in_the_browser_and_the_code_is_copied_on_a_desktop() {
        let code = |s: &mut AppState, user_code: &str| {
            let qr = pgl_core::qr_matrix("https://www.microsoft.com/link").unwrap();
            s.update(Msg::Backend(BackendEvent::DeviceCode {
                uri: "https://www.microsoft.com/link".into(),
                user_code: user_code.into(),
                qr,
                expires_at: Instant::now() + Duration::from_secs(900),
            }));
        };
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Home(JavaTile::NeedsLogin)));
        s.update(ACCEPT);
        code(&mut s, " ABCD-EFGH ");
        // Review items 6 and 18: „Wstecz” first, then „Otwórz w przeglądarce” (focused: A opens the page) and the
        // code alone.
        assert_eq!(
            s.focus.top().rows(),
            [[ids::BACK, ids::LOGIN_OPEN, ids::LOGIN_COPY_CODE]]
        );
        assert_eq!(s.focus.current(), ids::LOGIN_OPEN);
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(
            s.take_open_url().as_deref(),
            Some("https://www.microsoft.com/link")
        );
        assert_eq!(s.take_copy_text().as_deref(), Some("ABCD-EFGH"));
        assert_eq!(s.copied, Some(ids::LOGIN_OPEN));
        assert_eq!(s.take_open_url(), None, "opened once");
        assert_eq!(s.take_copy_text(), None, "copied once");
        assert!(matches!(s.login, LoginView::Code { .. }), "the code stays");
        s.update(mv(Dir::Right));
        s.update(ACCEPT);
        assert_eq!(s.take_copy_text().as_deref(), Some("ABCD-EFGH"));
        assert_eq!(s.take_open_url(), None, "the code alone");
        assert_eq!(s.copied, Some(ids::LOGIN_COPY_CODE));
        // A new code: nothing says copied any more.
        code(&mut s, "WXYZ-1234");
        assert_eq!(s.copied, None);

        // Steam's gaming mode: no clipboard to paste from, the QR code is the way; only the way back, and the focus
        // rests on the code, which takes no A: A never calls the sign-in off, B goes back.
        let mut s = state();
        s.gaming_mode = true;
        s.update(Msg::Backend(BackendEvent::Home(JavaTile::NeedsLogin)));
        s.update(ACCEPT);
        assert_eq!(s.focus.current(), ids::LOGIN_REST);
        code(&mut s, "ABCD-EFGH");
        assert_eq!(
            s.focus.top().rows(),
            [vec![ids::LOGIN_REST], vec![ids::BACK]]
        );
        assert_eq!(s.focus.current(), ids::LOGIN_REST);
        assert!(!s.accepts(ids::LOGIN_REST) && s.accept_hint(ids::LOGIN_REST).is_none());
        assert_eq!(s.update(ACCEPT), []);
        assert!(matches!(s.login, LoginView::Code { .. }), "the code stays");
        assert_eq!(s.screen(), Screen::Login);
        s.update(Msg::Nav(NavInput::Move(Dir::Down)));
        assert_eq!(s.focus.current(), ids::BACK);
        s.update(Msg::Nav(NavInput::Move(Dir::Up)));
        s.update(Msg::Nav(NavInput::Back));
        assert_eq!(s.screen(), Screen::Home);
        assert_eq!(s.login, LoginView::Idle);
    }

    #[test]
    fn only_an_https_address_goes_to_the_browser() {
        assert_eq!(
            browser_url("https://www.microsoft.com/link"),
            Some("https://www.microsoft.com/link")
        );
        for bad in [
            "http://www.microsoft.com/link",
            "https://",
            "https://a b",
            "https://a\nb",
            "file:///etc/passwd",
            "",
        ] {
            assert_eq!(browser_url(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn logout_asks_first_and_defaults_to_no() {
        let mut s = with_tile(ready());
        s.update(mv(Dir::Down));
        s.update(ACCEPT);
        assert_eq!(s.screen(), Screen::Account);
        // Konto opens on „Dodaj konto”; the removal is the row above it (the name-change line lives on Profil).
        assert_eq!(s.focus.current(), ids::ACCOUNT_ADD);
        s.update(mv(Dir::Up));
        assert_eq!(s.focus.current(), ids::account_remove(0));
        assert_eq!(s.update(ACCEPT), []);
        assert!(matches!(
            s.modal(),
            Some(Modal::ConfirmRemoveAccount { .. })
        ));
        assert_eq!(s.focus.current(), ids::MODAL_NO);
        assert_eq!(s.update(ACCEPT), [], "an immediate A changes nothing");
        assert_eq!(s.modal(), None);
        s.update(ACCEPT);
        s.update(mv(Dir::Right));
        let uuid = s.accounts[0].uuid.clone();
        assert_eq!(s.update(ACCEPT), [Cmd::RemoveAccount { uuid }]);

        // Signed out, the screen's first button signs in.
        s.update(Msg::Backend(BackendEvent::Accounts(vec![])));
        focus(&mut s, ids::ACCOUNT_ACTION);
        assert_eq!(s.update(ACCEPT), [Cmd::StartLogin]);
        assert_eq!(s.screen(), Screen::Login);
        assert_eq!(s.update(BACK), [Cmd::CancelLogin]);
        assert_eq!(s.screen(), Screen::Account);
    }

    #[test]
    fn language_switches_at_once_and_is_saved() {
        let mut s = with_tile(ready());
        s.update(mv(Dir::Down));
        s.update(mv(Dir::Right));
        s.update(ACCEPT);
        s.update(mv(Dir::Down));
        assert_eq!(s.focus.current(), ids::LANGUAGE);
        assert!(s.steps(ids::LANGUAGE));
        assert!(!s.steps(ids::OPEN_ADVANCED));
        let english = AppSettings {
            lang: Lang::En,
            steam_setup_done: false,
            steam_added: false,
            favourite: None,
            ..Default::default()
        };
        assert_eq!(
            s.update(mv(Dir::Right)),
            [Cmd::SaveSettings(english.clone())]
        );
        assert_eq!(s.lang, Lang::En);
        assert_eq!(s.focus.current(), ids::LANGUAGE);
        assert_eq!(
            s.update(mv(Dir::Left)),
            [Cmd::SaveSettings(AppSettings::default())]
        );
        assert_eq!(s.update(ACCEPT), [Cmd::SaveSettings(english.clone())]);
        assert_eq!(s.settings(), english);
    }

    /// Sterowanie padem from Graj: Left/Right on the tabs and LB/RB show the view
    /// beside with the focus on it; up from „Wstecz” lands on the view shown; B comes back to Graj's link. With
    /// „Wsparcie pada” off Graj has no link.
    #[test]
    fn pad_controls_step_their_views_and_b_comes_back_to_graj() {
        let mut s = with_tile(ready());
        assert_eq!(s.home_tab, HomeTab::Play);
        assert!(s.rows_for(Screen::Home).contains(&vec![ids::OPEN_PAD]));
        s.update(Msg::Pointer {
            id: ids::OPEN_PAD,
            click: true,
        });
        assert_eq!(s.screen(), Screen::Library(Page::PadControls));
        let tab = library::ids::tab;
        assert_eq!((s.library.pad_view, s.focus.current()), (0, tab(0)));
        s.update(mv(Dir::Right));
        s.update(mv(Dir::Right));
        assert_eq!((s.library.pad_view, s.focus.current()), (2, tab(2)));
        s.update(Msg::Nav(NavInput::PrevTab));
        assert_eq!((s.library.pad_view, s.focus.current()), (1, tab(1)));
        s.update(Msg::Nav(NavInput::NextTab));
        s.update(Msg::Nav(NavInput::NextTab));
        s.update(Msg::Nav(NavInput::NextTab));
        assert_eq!((s.library.pad_view, s.focus.current()), (3, tab(3)));
        s.update(mv(Dir::Left));
        s.update(mv(Dir::Down));
        assert_eq!(s.focus.current(), ids::BACK);
        s.update(mv(Dir::Up));
        assert_eq!(s.focus.current(), tab(2));
        s.update(Msg::Pointer {
            id: tab(0),
            click: true,
        });
        assert_eq!(s.library.pad_view, 0);
        s.update(BACK);
        assert_eq!(s.screen(), Screen::Home);
        assert_eq!(s.focus.current(), ids::OPEN_PAD);
        s.library.pad_support = false;
        assert!(!s.rows_for(Screen::Home).concat().contains(&ids::OPEN_PAD));
    }

    #[test]
    fn settings_open_every_screen_and_b_comes_back_to_the_row() {
        for (row, screen) in [
            (ids::OPEN_ACCOUNT, Screen::Account),
            (ids::OPEN_STEAM, Screen::Steam),
            (ids::OPEN_ADVANCED, Screen::Advanced),
            (ids::OPEN_DIAGNOSTICS, Screen::Diagnostics),
            (ids::OPEN_UPDATES, Screen::Updates),
        ] {
            let mut s = with_tile(ready());
            s.open(Screen::Settings);
            s.update(Msg::Pointer {
                id: row,
                click: true,
            });
            assert_eq!(s.screen(), screen);
            s.update(BACK);
            assert_eq!(s.screen(), Screen::Settings);
            assert_eq!(s.focus.current(), row);
        }
    }

    /// B is a pad button; a mouse needs something to click.
    #[test]
    fn every_screen_has_a_way_back_for_the_mouse() {
        let s = state();
        for screen in Screen::ALL {
            let rows = s.rows_for(screen);
            let has = |id| rows.iter().flatten().any(|&i| i == id);
            match screen {
                Screen::Home => assert!(!has(ids::BACK)),
                Screen::Busy => assert!(has(ids::QUIT)),
                // Nothing to go back to: each language is a button to click.
                Screen::FirstStart => assert!(has(ids::LANG_PL) && has(ids::LANG_EN)),
                _ => assert!(has(ids::BACK), "{screen:?}"),
            }
        }
    }

    #[test]
    fn unavailable_rows_ignore_activation() {
        let mut s = with_tile(ready());
        s.gaming_mode = true;
        s.open(Screen::Settings);
        assert!(!s.is_available(ids::OPEN_STEAM));
        assert!(s.is_available(ids::OPEN_ADVANCED));
        // It can be focused (its explanation is read there), but neither A nor a click runs it.
        s.update(Msg::Pointer {
            id: ids::OPEN_STEAM,
            click: true,
        });
        assert_eq!(s.focus.current(), ids::OPEN_STEAM);
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.screen(), Screen::Settings);

        s.gaming_mode = false;
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.screen(), Screen::Steam);
    }

    /// The probe asked for just as a Play's game starts is refused: the game is the Play's,
    /// and its crash is told on the tile, not as the probe's end.
    #[test]
    fn a_refused_probe_leaves_the_games_exit_to_the_play() {
        let mut s = with_tile(ready());
        s.update(ACCEPT);
        s.open(Screen::Diagnostics);
        s.update(mv(Dir::Down));
        assert_eq!(s.update(ACCEPT), [Cmd::HandoverProbe]);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        s.update(Msg::Backend(BackendEvent::Ignored(JobKind::HandoverProbe)));
        assert!(!s.handover && s.game_running);
        assert_eq!(s.java, Some(JavaTile::Running));
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(1),
            log: "/logs/game-2.log".into(),
        }));
        assert_eq!(s.hero(), Hero::Crashed(1));
        assert!(s.game_log.is_some());
    }

    /// Final review I3: after a game the diagnostics screen offers its log; the view opens
    /// on the end, Up and Down move it line by line, B goes back to its button. The
    /// hand-over test's own log is not the game's.
    #[test]
    fn the_last_games_log_can_be_read_with_the_pad() {
        let mut s = with_tile(ready());
        s.open(Screen::Diagnostics);
        assert!(!s.focus.top().rows().concat().contains(&ids::DIAG_GAME_LOG));
        // The probe's exit keeps no log.
        s.update(mv(Dir::Down));
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(0),
            log: "/probe.log".into(),
        }));
        assert_eq!(s.game_log, None);

        let mut s = with_tile(ready());
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(1),
            log: "/logs/game-1.log".into(),
        }));
        assert_eq!(
            s.game_log.as_deref(),
            Some(std::path::Path::new("/logs/game-1.log"))
        );
        s.open(Screen::Diagnostics);
        assert_eq!(
            s.focus.top().rows(),
            [
                vec![ids::DIAG_GRID],
                vec![ids::DIAG_HANDOVER],
                vec![ids::DIAG_GAME_LOG],
                vec![ids::DIAG_REPORT],
                vec![ids::BACK],
            ]
        );
        s.update(mv(Dir::Down));
        s.update(mv(Dir::Down));
        assert_eq!(s.focus.current(), ids::DIAG_GAME_LOG);
        assert_eq!(s.update(ACCEPT), []);
        assert!(s.log_open);
        assert!(s.take_log_read() && !s.take_log_read());
        assert_eq!(s.focus.top().rows(), [vec![ids::BACK]]);
        let lines: Vec<String> = (1..=10).map(|i| format!("line {i}")).collect();
        s.game_log_read(Some(lines), 4);
        assert_eq!(s.log_top, 6, "opens on the last lines that fill the view");
        s.update(mv(Dir::Up));
        assert_eq!(s.log_top, 5);
        for _ in 0..20 {
            s.update(mv(Dir::Down));
        }
        assert_eq!(s.log_top, 9, "never past the last line");
        for _ in 0..20 {
            s.update(mv(Dir::Up));
        }
        assert_eq!(s.log_top, 0);
        assert_eq!(s.focus.current(), ids::BACK);
        s.update(BACK);
        assert!(!s.log_open && s.game_log_lines.is_none());
        assert_eq!(s.screen(), Screen::Diagnostics);
        assert_eq!(s.focus.current(), ids::DIAG_GAME_LOG);
        // A log that cannot be read opens on nothing.
        s.update(ACCEPT);
        s.game_log_read(None, 4);
        assert_eq!(s.log_top, 0);
        // Leaving the screen closes the view.
        s.update(BACK);
        s.update(BACK);
        assert_ne!(s.screen(), Screen::Diagnostics);
        assert!(!s.log_open);
    }

    #[test]
    fn diagnostics_grid_report_and_handover() {
        let mut s = with_tile(ready());
        s.open(Screen::Diagnostics);
        assert!(s.needs_tick());
        assert_eq!(s.focus.current(), ids::DIAG_GRID);

        // The grid: 200 tiles, B leaves it.
        s.update(ACCEPT);
        assert!(s.grid);
        let rows = s.focus.top().rows();
        assert_eq!(
            rows[0],
            [ids::BACK],
            "a way back for the mouse, above the tiles"
        );
        assert_eq!(rows.len(), 1 + GRID_ROWS);
        assert!(rows[1..].iter().all(|r| r.len() == GRID_COLS));
        assert_eq!(s.focus.current(), ids::grid(0));
        // A does nothing on a tile, and the shell does not promise it.
        assert!(!s.accepts(ids::grid(0)) && s.accepts(ids::BACK));
        assert_eq!(s.update(ACCEPT), []);
        assert!(s.grid);
        s.update(mv(Dir::Down));
        s.update(mv(Dir::Down));
        s.update(mv(Dir::Right));
        assert_eq!(s.focus.current(), ids::grid(21));
        s.update(BACK);
        assert!(!s.grid);
        assert_eq!(s.screen(), Screen::Diagnostics);
        assert_eq!(s.focus.current(), ids::DIAG_GRID);
        // The on-screen "Wstecz" of the grid leaves the grid, not the screen.
        s.update(ACCEPT);
        s.update(Msg::Pointer {
            id: ids::BACK,
            click: true,
        });
        assert!(!s.grid);
        assert_eq!(s.screen(), Screen::Diagnostics);
        assert_eq!(s.focus.current(), ids::DIAG_GRID);

        // The report is the shell's to write.
        s.update(mv(Dir::Down));
        s.update(mv(Dir::Down));
        assert_eq!(s.update(ACCEPT), []);
        assert!(s.take_report());
        assert!(!s.take_report());

        // The hand-over test runs like a game and comes back here, not to Home.
        s.update(mv(Dir::Up));
        assert_eq!(s.update(ACCEPT), [Cmd::HandoverProbe]);
        assert_eq!(s.update(ACCEPT), [], "one at a time");
        s.update(Msg::Backend(BackendEvent::GameStarted));
        assert!(s.game_running);
        assert_eq!(s.java, Some(ready()), "the tile is not the probe's");
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(0),
            log: "/x".into(),
        }));
        assert_eq!(s.screen(), Screen::Diagnostics);
        assert_eq!(s.focus.current(), ids::DIAG_HANDOVER);
        assert_eq!(s.diag_status, Some(i18n::handover_done(Lang::Pl, Some(0))));
        assert_eq!(s.toast, None);
        assert_eq!(s.update(ACCEPT), [Cmd::HandoverProbe]);
    }

    #[test]
    fn pads_and_raw_events_are_listed() {
        let mut s = state();
        let pad = |name: &str| PadInfo {
            name: name.into(),
            vendor: Some(0x28de),
            product: Some(0x11ff),
        };
        s.update(Msg::Pad(PadEvent::Connected(pad("Xbox"), true)));
        s.update(Msg::Pad(PadEvent::Connected(
            pad("Steam Virtual Gamepad"),
            true,
        )));
        // Its acceptance changed: the entry is replaced, not doubled.
        s.update(Msg::Pad(PadEvent::Connected(pad("Xbox"), false)));
        assert_eq!(s.pads.len(), 2);
        assert!(s.pads.contains(&(pad("Xbox"), false)));
        // Two pads of one make are two entries, and one leaving removes one.
        s.update(Msg::Pad(PadEvent::Connected(pad("Xbox"), false)));
        assert_eq!(s.pads.len(), 3);
        s.update(Msg::Pad(PadEvent::Disconnected(pad("Xbox"))));
        assert_eq!(s.pads.len(), 2);
        // Removed by what the pad is, not by its name alone.
        let other = PadInfo {
            product: Some(0x0001),
            ..pad("Xbox")
        };
        s.update(Msg::Pad(PadEvent::Disconnected(other)));
        assert_eq!(s.pads.len(), 2);
        s.update(Msg::Pad(PadEvent::Disconnected(pad("Xbox"))));
        assert_eq!(s.pads, [(pad("Steam Virtual Gamepad"), true)]);
        assert_eq!(s.pads[0].0.label(), "Steam Virtual Gamepad (28de:11ff)");

        for i in 0..RAW_EVENTS_KEPT + 5 {
            s.update(Msg::Pad(PadEvent::Raw(format!("#0 event {i}"))));
        }
        assert_eq!(s.raw_events.len(), RAW_EVENTS_KEPT);
        assert_eq!(s.raw_events[0], format!("#0 event {}", RAW_EVENTS_KEPT + 4));
        s.update(Msg::Pad(PadEvent::Unavailable("no udev".into())));
        assert_eq!(s.pad_error.as_deref(), Some("no udev"));
    }

    /// Trace A of the review: Play is installing, the language is switched (a settings save
    /// is sent), then Play fails. "Try again" plays again; it does not save the settings.
    #[test]
    fn retry_repeats_what_failed_not_what_was_sent_last() {
        let mut s = with_tile(ready());
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        s.update(Msg::Backend(BackendEvent::Progress(Progress::step(
            Phase::Assets,
            1,
            2,
        ))));
        s.update(mv(Dir::Down));
        s.update(mv(Dir::Right));
        s.update(ACCEPT);
        s.update(mv(Dir::Down));
        assert!(matches!(
            s.update(mv(Dir::Right))[..],
            [Cmd::SaveSettings(_)]
        ));
        s.update(failed(ErrorKind::Network, None));
        assert_eq!(s.focus.current(), ids::MODAL_STEP);
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);

        // And the other way round: the save fails while Play goes on. "Try again" saves the
        // settings as they are now; the install's tile and the input are left alone.
        s.update(Msg::Backend(BackendEvent::Progress(Progress::step(
            Phase::Assets,
            2,
            2,
        ))));
        let installing = s.java.clone();
        s.update(failed_in(Origin::SaveSettings, ErrorKind::DiskFull, None));
        assert_eq!(s.java, installing);
        assert_eq!(s.update(ACCEPT), [Cmd::SaveSettings(s.settings())]);
        assert_eq!(s.settings().lang, Lang::En);
        assert_eq!(s.modal(), None);

        // A failed save never ends a game that runs.
        s.update(Msg::Backend(BackendEvent::GameStarted));
        s.update(failed_in(Origin::SaveSettings, ErrorKind::DiskFull, None));
        assert!(s.game_running);
        assert_eq!(s.java, Some(JavaTile::Running));
    }

    /// Trace B of the review: a sign-in fails for a reason whose step is "try again" (the
    /// network). The button starts a new sign-in instead of doing nothing.
    #[test]
    fn retry_after_a_failed_sign_in_signs_in_again() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Home(JavaTile::NeedsLogin)));
        assert_eq!(s.update(ACCEPT), [Cmd::StartLogin]);
        s.update(Msg::Backend(BackendEvent::LoginFailed(NETWORK)));
        assert_eq!(
            i18n::failure_text(Lang::Pl, &NETWORK).1,
            NextStep::Retry,
            "the case under test"
        );
        assert_eq!(s.focus.current(), ids::LOGIN_STEP);
        assert_eq!(s.update(ACCEPT), [Cmd::StartLogin]);
        assert_eq!(s.screen(), Screen::Login);
        assert_eq!(s.login, LoginView::Starting);

        // Even with a job sent before it: the sign-in's failure repeats the sign-in.
        let mut s = with_tile(ready());
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        s.update(Msg::Backend(BackendEvent::LoginFailed(NETWORK)));
        assert_eq!(s.update(ACCEPT), [Cmd::StartLogin]);
    }

    #[test]
    fn a_failure_with_nothing_to_repeat_offers_only_back() {
        let mut s = with_tile(ready());
        // The backend itself broke (a task panicked): there is no command to send again.
        s.update(failed_in(Origin::Backend, ErrorKind::Other, None));
        assert_eq!(s.focus.top().rows(), [vec![ids::MODAL_BACK]]);
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.modal(), None);
        // Each job repeats itself.
        for (origin, cmd) in [
            (Origin::UpdateJava, Cmd::UpdateJava),
            (Origin::Repair, Cmd::Repair),
            (Origin::HandoverProbe, Cmd::HandoverProbe),
            (Origin::Logout, Cmd::Logout),
        ] {
            s.update(failed_in(origin, ErrorKind::Other, None));
            assert_eq!(s.update(ACCEPT), [cmd], "{origin:?}");
        }
        // A retry is used once: a later message that has none does not inherit it.
        s.update(failed_in(Origin::Play, ErrorKind::Network, None));
        s.update(BACK);
        s.update(failed_in(Origin::Backend, ErrorKind::Other, None));
        assert_eq!(s.update(ACCEPT), []);
    }

    /// A code that Microsoft sent just as the user pressed B belongs to no screen.
    #[test]
    fn a_code_for_a_sign_in_that_was_left_is_ignored() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Home(JavaTile::NeedsLogin)));
        s.update(ACCEPT);
        assert_eq!(s.update(BACK), [Cmd::CancelLogin]);
        s.update(Msg::Backend(BackendEvent::DeviceCode {
            uri: "https://www.microsoft.com/link".into(),
            user_code: "ABCD-EFGH".into(),
            qr: pgl_core::qr_matrix("https://www.microsoft.com/link").unwrap(),
            expires_at: Instant::now() + Duration::from_secs(900),
        }));
        assert_eq!(s.login, LoginView::Idle);
        assert_eq!(s.screen(), Screen::Home);
        assert!(!s.needs_tick(), "no countdown runs for it");
    }

    #[test]
    fn a_launcher_that_could_not_start_says_so_and_quits() {
        let mut s = AppState::broken(&AppSettings::default());
        assert_eq!(s.screen(), Screen::Busy);
        assert_eq!(s.stopped, Stopped::Broken);
        assert_eq!(
            AppState::busy(&AppSettings::default()).stopped,
            Stopped::Busy
        );
        assert_eq!(s.focus.current(), ids::QUIT);
        s.update(BACK);
        assert!(s.take_quit());
    }

    #[test]
    fn rows_change_under_a_message_without_moving_its_focus() {
        let mut s = with_tile(ready());
        s.open(Screen::Diagnostics);
        s.update(mv(Dir::Down));
        s.open_modal(Modal::ConfirmRepair);
        s.update(Msg::Backend(BackendEvent::Home(
            JavaTile::UpdateAvailable { from: None },
        )));
        assert_eq!(s.focus.current(), ids::MODAL_YES);
        assert_eq!(s.update(ACCEPT), [Cmd::Repair]);
        assert_eq!(s.focus.current(), ids::DIAG_HANDOVER);
    }

    /// One reading of the Java tile for everything: what is shown, what A does, and whether
    /// the hint bar promises "A".
    #[test]
    fn hero_follows_the_tile_and_decides_what_a_does() {
        let p = Progress::step(Phase::Libraries, 12, 40);
        let cases: [(Option<JavaTile>, Hero, &[Cmd]); 8] = [
            (
                Some(JavaTile::RepairNeeded),
                Hero::Repair,
                &[Cmd::play("main")],
            ),
            (None, Hero::Checking, &[]),
            (Some(JavaTile::NeedsLogin), Hero::SignIn, &[Cmd::StartLogin]),
            (
                Some(JavaTile::InstallNeeded),
                Hero::Install,
                &[Cmd::play("main")],
            ),
            (
                Some(JavaTile::UpdateAvailable { from: None }),
                Hero::Update,
                &[Cmd::play("main")],
            ),
            (Some(ready()), Hero::Play, &[Cmd::play("main")]),
            (Some(JavaTile::Installing(p)), Hero::Installing(p), &[]),
            (Some(JavaTile::Running), Hero::Launching, &[]),
        ];
        for (tile, hero, cmds) in cases {
            let mut s = state();
            s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
            s.java = tile.clone();
            assert_eq!(s.hero(), hero, "{tile:?}");
            assert_eq!(hero.acts(), !cmds.is_empty(), "{tile:?}");
            assert_eq!(s.accepts(ids::JAVA), hero.acts(), "{tile:?}");
            assert_eq!(s.update(ACCEPT), cmds, "{tile:?}");
        }
        // The buttons under the tile always take A.
        assert!(state().accepts(ids::SETTINGS));
    }

    /// "running" only once the game's window is up. A started game is
    /// "launching" (the travelling bar) until `GameWindowUp`; a game that ends before it goes the
    /// usual exit way (the error tile or a toast), never a bar left spinning; a late `GameWindowUp`
    /// after the exit changes nothing.
    #[test]
    fn running_waits_for_the_game_window() {
        let mut s = with_tile(ready());
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        assert_eq!(s.hero(), Hero::Launching);
        // Only to end it (a start that hangs is when that matters most); nothing starts twice.
        assert_eq!(s.accept_label(ids::JAVA), Str::StopGame);
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.modal(), Some(&Modal::ConfirmStopGame));
        s.update(BACK);
        s.update(Msg::Backend(BackendEvent::GameWindowUp));
        assert_eq!(s.hero(), Hero::Running);
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(0),
            log: "game.log".into(),
        }));
        assert_eq!(s.hero(), Hero::Play);
        // The next game starts at "launching" again.
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        assert_eq!(s.hero(), Hero::Launching);
        // Ends with an error before its window: the error tile, no bar.
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(1),
            log: "game.log".into(),
        }));
        assert_eq!(s.hero(), Hero::Crashed(1));
        s.update(Msg::Backend(BackendEvent::GameWindowUp));
        assert_eq!(s.hero(), Hero::Crashed(1));
        assert!(!s.game_window);
        // Ended from outside before its window: back to Play.
        let mut s = with_tile(ready());
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: None,
            log: "game.log".into(),
        }));
        assert_eq!(s.hero(), Hero::Play);
    }

    /// UX round 2, item 6: a Play that failed with a generic reason offers „Kopiuj diagnostykę” beside its step, the
    /// focus still on the step; other failures do not.
    #[test]
    fn a_failed_play_offers_the_diagnostics_too() {
        let mut s = with_tile(ready());
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        let failure = Failure {
            kind: ErrorKind::Other,
            auth: None,
            service: None,
        };
        s.update(Msg::Backend(BackendEvent::Failed(Origin::Play, failure)));
        let row = s.focus.top().rows()[0].clone();
        assert_eq!(row.first(), Some(&ids::MODAL_COPY));
        assert_ne!(s.focus.current(), ids::MODAL_COPY);
        s.update(Msg::Nav(NavInput::Move(Dir::Left)));
        assert_eq!(s.focus.current(), ids::MODAL_COPY);
        s.update(ACCEPT);
        assert!(s.take_report() && s.take_copy_report());
        let mut s = with_tile(ready());
        s.update(Msg::Backend(BackendEvent::Failed(Origin::Repair, failure)));
        assert!(!s.focus.top().rows().concat().contains(&ids::MODAL_COPY));
    }

    /// „Zmień Fabric na 0.20.4”: a mod needs a newer loader. The pre-flight's message offers the change as its
    /// first fix; a conflict is a line of it, never a button; the change done, Play starts again (the next install
    /// puts the new loader in). After an install on Mody the same message comes, and its fix starts nothing.
    #[test]
    fn a_mod_that_needs_a_newer_loader_gets_the_change_in_the_message() {
        use pgl_core::modcheck::{Finding, GamePart, Side};
        let finding = Finding::Game {
            by: Side {
                id: "sodium".into(),
                name: "Sodium".into(),
                version: "0.9.3".into(),
                file: Some("sodium.jar".into()),
            },
            part: GamePart::Loader,
            predicate: ">=0.20.0".into(),
            have: "0.19.5".into(),
        };
        let change = library::ModFix::ChangeLoader {
            loader: "Fabric".into(),
            to: "0.20.4".into(),
        };
        let conflict = library::ModFix::LoaderConflict(library::Text::new("X i Y", "X and Y"));
        let mut s = with_tile(ready());
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        s.update(Msg::Backend(BackendEvent::ModsBlocked {
            instance: "main".into(),
            findings: vec![finding.clone()],
        }));
        s.take_library_requests();
        assert_eq!(
            i18n::finding_line(Lang::Pl, &finding),
            "Sodium 0.9.3 wymaga Fabric Loadera >=0.20.0, a\u{a0}gra ma 0.19.5."
        );
        s.update(Msg::Library(library::Event::ModFixes {
            instance: "main".into(),
            result: Ok(vec![change.clone(), conflict]),
        }));
        let Some(Modal::Mods(b)) = s.modal() else {
            panic!("no message");
        };
        assert_eq!(b.fixes.as_deref(), Some(&[change.clone()][..]));
        assert_eq!(b.notes, [library::Text::new("X i Y", "X and Y")]);
        assert_eq!(i18n::fix_label(Lang::Pl, &change), "Zmień Fabric na 0.20.4");
        assert_eq!(s.focus.current(), ids::MODAL_FIX[0]);
        s.update(ACCEPT);
        let act = library::Act::FixMods {
            instance: "main".into(),
            fix: change.clone(),
        };
        assert_eq!(
            s.take_library_requests(),
            [library::Request::Act(act.clone())]
        );
        s.library_write_started();
        assert_eq!(
            s.update(Msg::Library(library::Event::Answer(
                act.clone(),
                library::Outcome::Done
            ))),
            [Cmd::play("main")]
        );
        // After an install on Mody: the same message; the change done, nothing starts.
        let mut s = with_tile(ready());
        s.update(Msg::Library(library::Event::LoaderCheck {
            instance: "main".into(),
            findings: vec![finding.clone()],
        }));
        assert!(matches!(s.modal(), Some(Modal::Mods(b)) if b.findings == [finding.clone()]));
        assert!(
            s.take_library_requests()
                .contains(&library::Request::ModFixes {
                    instance: "main".into(),
                    findings: vec![finding.clone()],
                })
        );
        s.update(Msg::Library(library::Event::ModFixes {
            instance: "main".into(),
            result: Ok(vec![change.clone()]),
        }));
        s.update(ACCEPT);
        s.take_library_requests();
        s.library_write_started();
        let cmds = s.update(Msg::Library(library::Event::Answer(
            act,
            library::Outcome::Done,
        )));
        assert!(
            !cmds.iter().any(|c| matches!(c, Cmd::Play { .. })),
            "{cmds:?}"
        );
        // Nothing found: no message.
        let mut s = with_tile(ready());
        s.update(Msg::Library(library::Event::LoaderCheck {
            instance: "main".into(),
            findings: Vec::new(),
        }));
        assert!(s.modal().is_none());
    }

    /// The Deck: Play refused for mods that cannot load together. The message names them, asks
    /// for the fixes at once, puts the focus on the first fix once they come, and the chosen fix goes to the
    /// services; when it is done Play starts again by itself. Never Fabric's mouse-only window.
    #[test]
    fn mods_that_cannot_load_together_get_a_pad_message_with_fixes_and_play_again() {
        use pgl_core::modcheck::{Finding, Side};
        let side = |id: &str, name: &str, v: &str| Side {
            id: id.into(),
            name: name.into(),
            version: v.into(),
            file: Some(format!("{id}-{v}.jar")),
        };
        let finding = Finding::Breaks {
            by: side("sodium", "Sodium", "0.9.3+mc26.3"),
            other: side("iris", "Iris", "1.11.7+mc26.3"),
            predicate: "<=1.12.0".into(),
        };
        let mut s = with_tile(ready());
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        s.update(Msg::Backend(BackendEvent::ModsBlocked {
            instance: "main".into(),
            findings: vec![finding.clone()],
        }));
        assert!(!s.play_pending());
        assert!(matches!(s.modal(), Some(Modal::Mods(b)) if b.fixes.is_none()));
        assert_eq!(
            s.take_library_requests(),
            [library::Request::ModFixes {
                instance: "main".into(),
                findings: vec![finding.clone()],
            }]
        );
        // Only „Anuluj” while the fixes are worked out.
        assert_eq!(s.focus.top().rows(), [vec![ids::MODAL_NO]]);
        let fix = library::ModFix::Disable {
            file: "iris-1.11.7+mc26.3.jar".into(),
            name: "Iris".into(),
        };
        s.update(Msg::Library(library::Event::ModFixes {
            instance: "main".into(),
            result: Ok(vec![fix.clone()]),
        }));
        assert_eq!(s.focus.current(), ids::MODAL_FIX[0]);
        assert_eq!(i18n::fix_label(Lang::Pl, &fix), "Wyłącz Iris");
        assert_eq!(s.update(ACCEPT), Vec::<Cmd>::new());
        assert!(s.modal().is_none());
        let act = library::Act::FixMods {
            instance: "main".into(),
            fix,
        };
        assert_eq!(
            s.take_library_requests(),
            [library::Request::Act(act.clone())]
        );
        s.library_write_started();
        assert_eq!(
            s.update(Msg::Library(library::Event::Answer(
                act,
                library::Outcome::Done
            ))),
            [Cmd::play("main")]
        );
        // A fix that failed says why and starts nothing.
        let mut s = with_tile(ready());
        s.update(Msg::Backend(BackendEvent::ModsBlocked {
            instance: "main".into(),
            findings: vec![finding],
        }));
        let act = library::Act::FixMods {
            instance: "main".into(),
            fix: library::ModFix::Install {
                project: "P7dR8mSH".into(),
                name: "Fabric API".into(),
            },
        };
        assert_eq!(
            s.update(Msg::Library(library::Event::Answer(
                act,
                library::Outcome::Failed("sieć".into())
            ))),
            Vec::<Cmd>::new()
        );
    }

    /// A first start that fails after a change of mods gets the way back proposed on the pad.
    #[test]
    fn a_failed_start_after_a_change_offers_the_state_before_it() {
        let mut s = with_tile(ready());
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        s.take_library_requests();
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(1),
            log: std::path::PathBuf::from("/x.log"),
        }));
        assert!(
            s.take_library_requests()
                .contains(&library::Request::ModFixes {
                    instance: "main".into(),
                    findings: Vec::new(),
                })
        );
        // No way back kept: nothing is shown.
        s.update(Msg::Library(library::Event::ModFixes {
            instance: "main".into(),
            result: Ok(Vec::new()),
        }));
        assert!(s.modal().is_none());
        s.update(Msg::Library(library::Event::ModFixes {
            instance: "main".into(),
            result: Ok(vec![library::ModFix::Restore]),
        }));
        assert!(matches!(s.modal(), Some(Modal::Mods(b)) if b.findings.is_empty()));
        assert_eq!(s.focus.current(), ids::MODAL_FIX[0]);
        assert_eq!(
            i18n::fix_label(Lang::Pl, &library::ModFix::Restore),
            "Przywróć stan sprzed aktualizacji"
        );
    }

    /// S6.7 finding 7: Java itself crashed (HotSpot aborts, no exit code): Home shows a crash, not "stopped from
    /// outside", and names the redacted report; a new start forgets it.
    #[test]
    fn a_jvm_crash_is_a_crash_with_its_report_named() {
        let mut s = with_tile(ready());
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: None,
            log: std::path::PathBuf::from("/x.log"),
        }));
        assert!(s.toast.is_some() && s.crashed.is_none());
        let report = std::path::PathBuf::from("/data/logs/main-jvm-crash-20261129-120000.txt");
        s.update(Msg::Backend(BackendEvent::GameCrashReport(report)));
        assert_eq!(s.crashed, Some(i18n::JVM_CRASH_CODE));
        assert!(s.toast.is_none() && s.offers_report());
        assert_eq!(
            s.crash_note().as_deref(),
            Some(
                "Gra uległa awarii (błąd Javy). Raport bez danych logowania: \
                 /data/logs/main-jvm-crash-20261129-120000.txt"
            )
        );
        s.update(ACCEPT);
        assert_eq!(s.crash_note(), None);
    }

    /// A split session whose game Java crashed: exit, summary, then the report – the summary the split tab shows
    /// names it too, and Home's tile says crash; the next start (single) forgets the split part.
    #[test]
    fn a_jvm_crash_in_split_lands_in_its_summary() {
        let mut s = with_tile(ready());
        s.update(Msg::Backend(BackendEvent::GameStarted));
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(1),
            log: std::path::PathBuf::from("/split.log"),
        }));
        s.update(Msg::Backend(BackendEvent::SplitSummary(vec![
            crate::library::Text::new("Gracz 1 (A): zagrane.", "Player 1 (A): played."),
            crate::library::Text::new(
                "Gracz 2 (B): gra się zamknęła.",
                "Player 2 (B): the game closed.",
            ),
        ])));
        let report = std::path::PathBuf::from("/data/logs/main-jvm-crash-20261129-120000.txt");
        s.update(Msg::Backend(BackendEvent::GameCrashReport(report)));
        assert_eq!(s.split_summary.len(), 3);
        assert!(s.split_summary[2].contains("main-jvm-crash-20261129-120000.txt"));
        assert_eq!(s.split_summary[0], "Gracz 1 (A): zagrane.");
        assert!(s.crash_note().is_some());
        s.update(Msg::Backend(BackendEvent::GameStarted));
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: None,
            log: std::path::PathBuf::from("/x.log"),
        }));
        s.update(Msg::Backend(BackendEvent::GameCrashReport(
            std::path::PathBuf::from("/data/logs/b.txt"),
        )));
        assert_eq!(
            s.split_summary.len(),
            3,
            "a single play's crash is not the split's"
        );
    }

    /// A game that exits on Fabric's refusal: Home says what Fabric said, not only that it failed.
    #[test]
    fn a_fabric_refusal_in_the_log_is_told_on_home() {
        let mut s = with_tile(ready());
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(1),
            log: std::path::PathBuf::from("/x.log"),
        }));
        s.update(Msg::Backend(BackendEvent::GameFailedWhy(
            "Mod 'Sodium' is incompatible".into(),
        )));
        assert_eq!(s.crash_why.as_deref(), Some("Mod 'Sodium' is incompatible"));
        s.update(ACCEPT);
        assert_eq!(s.crash_why, None);
    }

    /// Note 8 of a Play refused for what is missing says what and how to fix it (never
    /// a generic text, never "restore the default versions"); its first button copies the diagnostics, whose
    /// answer is a message with the file's path.
    #[test]
    fn a_refused_play_lists_what_is_missing_and_copies_the_diagnostics() {
        let mut s = with_tile(ready());
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        let missing = vec![Component::Sandbox, Component::Sound];
        s.update(Msg::Backend(BackendEvent::PlayBlocked(missing.clone())));
        assert_eq!(s.hero(), Hero::Play);
        assert_eq!(s.modal(), Some(&Modal::Missing(missing.clone())));
        assert_eq!(s.focus.current(), ids::MODAL_COPY);
        assert!(!s.reset_offered && !s.game_running);
        assert_eq!(s.missing, missing);
        let lines = i18n::missing_lines(Lang::Pl, &missing);
        assert!(lines[0].starts_with("Bubblewrap (bwrap): Zainstaluj pakiet bubblewrap"));
        assert!(lines[1].starts_with("Dźwięk: "));
        assert_eq!(s.update(ACCEPT), []);
        assert!(s.take_report() && s.take_copy_report());
        s.report_done(Ok(std::path::Path::new("/r/diagnostics-1.txt")), true, true);
        let said = i18n::report_copied(Lang::Pl, "/r/diagnostics-1.txt");
        assert_eq!(s.modal(), Some(&Modal::Info(said.clone())));
        assert_eq!(s.diag_status, Some(said));
        // The diagnostics screen's own button only writes the file and says so on the screen.
        let mut s = with_tile(ready());
        s.report_done(Ok(std::path::Path::new("/r/d.txt")), false, false);
        assert_eq!(s.modal(), None);
        // A game that starts afterwards clears the list the report would name.
        let mut s = with_tile(ready());
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::PlayBlocked(vec![
            Component::GpuNode,
        ])));
        s.update(Msg::Backend(BackendEvent::GameStarted));
        assert!(s.missing.is_empty());
    }

    /// Between A and the backend's first word (it signs in first) the tile says that it is
    /// starting, and a second A sends nothing.
    #[test]
    fn a_pressed_play_shows_at_once_and_is_not_sent_twice() {
        let mut s = with_tile(ready());
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        assert_eq!(s.hero(), Hero::Starting);
        assert!(!s.accepts(ids::JAVA));
        assert_eq!(s.update(ACCEPT), []);
        // Each of the backend's answers ends it.
        let p = Progress::step(Phase::Metadata, 0, 0);
        let answers = [
            (BackendEvent::Progress(p), Hero::Installing(p)),
            (BackendEvent::JavaProgress(p), Hero::UpdatingJava(p)),
            (BackendEvent::GameStarted, Hero::Launching),
            (BackendEvent::PlayEnded, Hero::Play),
            (BackendEvent::PlayBlocked(vec![]), Hero::Play),
            (BackendEvent::JavaRefused, Hero::Play),
            (BackendEvent::OfflineNotInstalled, Hero::Play),
            (
                BackendEvent::ModsBlocked {
                    instance: "main".into(),
                    findings: vec![],
                },
                Hero::Play,
            ),
            (BackendEvent::Failed(Origin::Backend, NETWORK), Hero::Play),
            (BackendEvent::LoginFailed(NETWORK), Hero::Play),
            (BackendEvent::Ignored(JobKind::Play), Hero::Play),
            (BackendEvent::Failed(Origin::Play, NETWORK), Hero::Play),
            (BackendEvent::Accounts(vec![]), Hero::SignIn),
        ];
        for (answer, hero) in answers {
            let mut s = with_tile(ready());
            s.update(ACCEPT);
            s.update(Msg::Backend(answer.clone()));
            assert_eq!(s.hero(), hero, "{answer:?}");
        }
        // What is not an answer to the Play leaves it starting: a refresh, a save that failed, a
        // job of another kind that was refused.
        for unrelated in [
            BackendEvent::Home(ready()),
            BackendEvent::Failed(Origin::SaveSettings, NETWORK),
            BackendEvent::Failed(Origin::SaveInstance, NETWORK),
            BackendEvent::Ignored(JobKind::Repair),
        ] {
            let mut s = with_tile(ready());
            s.update(ACCEPT);
            s.update(Msg::Backend(unrelated.clone()));
            assert_eq!(s.hero(), Hero::Starting, "{unrelated:?}");
        }
        // "Try again" on the failure message starts over the same way.
        let mut s = with_tile(ready());
        s.update(ACCEPT);
        s.update(failed(ErrorKind::Network, None));
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        assert_eq!(s.hero(), Hero::Starting);
        // A saved sign-in that was refused: the sign-in screen, and the tile asks to sign in.
        let mut s = with_tile(ready());
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::Accounts(vec![])));
        s.update(Msg::Backend(BackendEvent::Home(JavaTile::NeedsLogin)));
        s.update(Msg::Backend(BackendEvent::LoginFailed(Failure {
            kind: ErrorKind::SignInAgain,
            auth: Some(AuthError::RefreshRejected),
            service: None,
        })));
        assert_eq!(s.screen(), Screen::Login);
        assert_eq!(s.hero(), Hero::SignIn);
        // The sign-in screen holds that failure (no message opens over it), and what it
        // draws for it is this sentence.
        let rejected = Failure {
            kind: ErrorKind::SignInAgain,
            auth: Some(AuthError::RefreshRejected),
            service: None,
        };
        assert_eq!(s.login, LoginView::Failed(rejected));
        assert_eq!(s.modal(), None);
        assert_eq!(
            i18n::failure_text(s.lang, &rejected).0,
            "Sesja wygasła. Zaloguj się ponownie."
        );
    }

    /// A Java runtime update shows as its own state, without a step, until the install proper
    /// starts or the update ends, however it ends.
    #[test]
    fn java_update_progress_is_its_own_state_and_always_ends() {
        let runtime = Progress::step(Phase::Runtime, 3, 40);
        let update = Msg::Backend(BackendEvent::JavaProgress(runtime));
        let mut s = with_tile(ready());
        s.update(update.clone());
        assert_eq!(s.hero(), Hero::UpdatingJava(runtime));
        assert_eq!(s.update(ACCEPT), [], "nothing starts during it");
        // The account going away meanwhile does not pull the tile out from under the work:
        // when the update ends the tile says what the backend last said, not a guess.
        s.update(Msg::Backend(BackendEvent::Accounts(vec![])));
        assert_eq!(s.hero(), Hero::UpdatingJava(runtime));
        assert_eq!(s.java, Some(ready()), "the resting tile is kept");
        {
            let mut ended = s.clone();
            ended.update(Msg::Backend(BackendEvent::JavaUpdated(true)));
            assert_eq!(ended.hero(), Hero::Play);
        }
        let install = Progress::step(Phase::Metadata, 0, 0);
        s.update(Msg::Backend(BackendEvent::Progress(install)));
        assert_eq!(s.hero(), Hero::Installing(install));

        // From Zaawansowane: finished, or failed.
        for end in [
            BackendEvent::JavaUpdated(true),
            BackendEvent::JavaUpdated(false),
            BackendEvent::Failed(Origin::UpdateJava, NETWORK),
        ] {
            let mut s = with_tile(ready());
            s.update(update.clone());
            s.update(Msg::Backend(end.clone()));
            assert_eq!(s.hero(), Hero::Play, "{end:?}");
        }
    }

    #[test]
    fn warnings_shown_in_polish() {
        use pgl_core::launch::LaunchWarning;
        let mut s = with_tile(ready());
        s.update(Msg::Backend(BackendEvent::Warnings(vec![
            LaunchWarning::OptionLeftOut,
        ])));
        assert_eq!(
            s.toast.as_deref(),
            Some(
                "Jedna z\u{a0}opcji uruchamiania tej gry jest zablokowana i\u{a0}nie działa. Zobacz Zaawansowane."
            )
        );
        assert_eq!(s.toast_kind, ToastKind::Warning);
        // Nothing to say, nothing shown; two warnings are both said.
        let mut s = with_tile(ready());
        s.update(Msg::Backend(BackendEvent::Warnings(vec![])));
        assert_eq!(s.toast, None);
        // Core's gamescope warnings are never said (the launcher starts no game under gamescope).
        s.update(Msg::Backend(BackendEvent::Warnings(vec![
            LaunchWarning::NestedGamescopeSkipped,
            LaunchWarning::GamescopeMissing,
        ])));
        assert_eq!(s.toast, None);
        s.lang = Lang::En;
        s.update(Msg::Backend(BackendEvent::Warnings(vec![
            LaunchWarning::OptionLeftOut,
            LaunchWarning::WrapperMissing,
        ])));
        let toast = s.toast.unwrap();
        assert!(toast.contains("launch options is blocked") && toast.contains("Launch command"));
    }

    #[test]
    fn an_unsupported_version_offers_only_back() {
        let mut s = with_tile(ready());
        s.update(failed(ErrorKind::Unsupported, None));
        assert_eq!(s.focus.top().rows(), [vec![ids::MODAL_BACK]]);
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.modal(), None);
        assert_eq!(s.screen(), Screen::Home);
    }

    /// A toast says by its kind whether something went wrong: a game that ended with an
    /// error is not announced like a finished sign-in.
    #[test]
    fn toasts_have_a_kind() {
        // (A game that ended with an error is told on the tile, not in a toast.)
        for (code, kind) in [(Some(0), ToastKind::Info), (None, ToastKind::Warning)] {
            let mut s = with_tile(ready());
            s.update(Msg::Backend(BackendEvent::GameStarted));
            s.update(Msg::Backend(BackendEvent::GameExited {
                code,
                log: "/x".into(),
            }));
            assert_eq!(s.toast_kind, kind, "{code:?}");
        }
        // The next plain toast is plain again.
        let mut s = with_tile(ready());
        s.show_toast_as(ToastKind::Error, "x");
        s.show_toast("y");
        assert_eq!(s.toast_kind, ToastKind::Info);
    }

    #[test]
    fn last_played_and_the_kind_of_work_are_kept() {
        let mut s = with_tile(ready());
        assert_eq!((s.last_played, s.work()), (None, Work::Install));
        s.update(Msg::Backend(BackendEvent::LastPlayed(Some(3))));
        assert_eq!(s.last_played, Some(3));
        for (tile, work) in [
            (JavaTile::InstallNeeded, Work::Install),
            (JavaTile::UpdateAvailable { from: None }, Work::Update),
            (JavaTile::RepairNeeded, Work::Repair),
        ] {
            s.update(Msg::Backend(BackendEvent::Home(tile)));
            s.update(Msg::Backend(BackendEvent::Progress(Progress::step(
                Phase::Assets,
                1,
                2,
            ))));
            assert_eq!(s.work(), work, "still known while installing");
        }
    }

    /// The hint bar's rule, item by item: „Wybierz” on every button and every row that
    /// opens a screen (the label says what A does), the action's own name where the label
    /// does not (Home's tile, a tuning row), „Zmień” alone on a row that steps, and nothing
    /// for A where A does nothing.
    #[test]
    fn the_hint_bar_follows_one_rule() {
        // Home's tile: its verb in every state that takes A, nothing while it is at work.
        for (tile, verb) in [
            (JavaTile::NeedsLogin, Str::SignIn),
            (JavaTile::InstallNeeded, Str::VerbInstall),
            (JavaTile::UpdateAvailable { from: None }, Str::VerbUpdate),
            (JavaTile::RepairNeeded, Str::VerbRepair),
            (ready(), Str::Play),
        ] {
            let s = with_tile(tile.clone());
            assert_eq!(s.accept_hint(ids::JAVA), Some(verb), "{tile:?}");
        }
        let progress = Progress::step(Phase::Assets, 1, 2);
        for tile in [JavaTile::Installing(progress), JavaTile::Running] {
            assert_eq!(
                with_tile(tile.clone()).accept_hint(ids::JAVA),
                None,
                "{tile:?}"
            );
        }
        assert_eq!(state().accept_hint(ids::JAVA), None, "still checking");
        let mut crashed = with_tile(ready());
        crashed.update(Msg::Backend(BackendEvent::GameStarted));
        crashed.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(1),
            log: "/x/game.log".into(),
        }));
        crashed.update(Msg::Backend(BackendEvent::Home(ready())));
        assert_eq!(crashed.accept_hint(ids::JAVA), Some(Str::PlayAgain));
        assert_eq!(crashed.accept_hint(ids::CRASH_REPORT), Some(Str::Select));

        // Every other item of every screen that takes A: „Wybierz”, whatever its label (Wyjdź on Home, in the settings and on the screen shown when another copy runs;
        // Wyloguj; the rows that open a screen). The rows of Zaawansowane are below.
        let mut seen = 0;
        for screen in Screen::ALL {
            let mut s = advanced(main_config(), desktop());
            s.open(screen);
            for id in s.rows_for(screen).concat() {
                let own = id == ids::JAVA
                    || id == ids::LANGUAGE
                    || id == ids::ADV_VERSION
                    || ids::option(id).is_some()
                    // A choice row: Left and Right change it, the bar names no „Wybierz”.
                    || s.steps(id)
                    // A text field: „Wpisz” (the keyboard opens on it).
                    || matches!(
                        id.name,
                        "server-name" | "server-address" | "mod-search" | "new-name" | "pack-search"
                    );
                if own {
                    continue;
                }
                // „Status na Discordzie” says what A does (Włącz / Wyłącz), as the support switches.
                if screen == Screen::Settings && id == ids::DISCORD {
                    assert_eq!(
                        s.accept_hint(id),
                        Some(Str::LibTurnOff),
                        "{screen:?} {id:?}"
                    );
                    continue;
                }
                // Ustawienia's support switches say what A does to them (Włącz / Wyłącz).
                if screen == Screen::Settings && library::is_support_switch(id) {
                    let want = s.library.accept_label(Page::Hub, id);
                    assert_eq!(s.accept_hint(id), want, "{screen:?} {id:?}");
                    continue;
                }
                let want = s.accepts(id).then_some(Str::Select);
                assert_eq!(s.accept_hint(id), want, "{screen:?} {id:?}");
                seen += usize::from(want.is_some());
            }
        }
        assert!(seen > 20, "{seen}");
        let busy = AppState::busy(&AppSettings::default());
        assert_eq!(busy.accept_hint(ids::QUIT), Some(Str::Select));

        // A row that steps: „Zmień”, and A only for what it does of its own there.
        let mut s = with_tile(ready());
        s.open(Screen::Settings);
        assert!(s.steps(ids::LANGUAGE) && s.accepts(ids::LANGUAGE));
        assert_eq!(s.accept_hint(ids::LANGUAGE), None);
        let mut s = advanced(main_config(), desktop());
        assert!(s.steps(ids::ADV_HEAP));
        assert_eq!(s.accept_hint(ids::ADV_HEAP), None, "at its default");
        focus(&mut s, ids::ADV_HEAP);
        s.update(mv(Dir::Left));
        assert_eq!(s.accept_hint(ids::ADV_HEAP), Some(Str::RestoreDefault));

        // In a message: the answers are buttons; B is „Wstecz”, or the word of the button
        // it stands for.
        for (modal, back) in [
            (Modal::ConfirmLogout, Str::Cancel),
            (Modal::ConfirmRepair, Str::No),
            (Modal::ConfirmRestoreVersions, Str::No),
            (Modal::OfferSteam, Str::Later),
            (Modal::ConfirmSteamRestart, Str::Cancel),
        ] {
            let mut s = with_tile(ready());
            s.open_modal(modal.clone());
            assert_eq!(s.back_label(), back, "{modal:?}");
            for id in s.focus.top().rows().concat() {
                assert_eq!(s.accept_hint(id), Some(Str::Select), "{modal:?} {id:?}");
            }
        }
        assert_eq!(with_tile(ready()).back_label(), Str::Back);
    }

    // ---- settings, Zaawansowane, account, quitting ----

    use crate::tuning::Opt;
    use pgl_core::{GameModePref, GamescopeOpts};

    /// A desktop PC with 16 GB, gamescope and GameMode.
    fn desktop() -> HostInfo {
        HostInfo {
            total_ram_mb: 16384,
            gamescope: Some("/usr/bin/gamescope".into()),
            gamemoderun: Some("/usr/bin/gamemoderun".into()),
            mangohud: None,
            ..HostInfo::from_sources(|_| None, |_| None, |_| None)
        }
    }

    fn main_config() -> InstanceConfig {
        InstanceConfig {
            fabric_loader: Some("0.20.1".into()),
            ..InstanceConfig::new("main", "26.3")
        }
    }

    fn java21() -> JavaReq {
        JavaReq {
            component: "java-runtime-delta".into(),
            major_version: 21,
        }
    }

    fn instance(config: InstanceConfig, host: HostInfo) -> Msg {
        Msg::Backend(BackendEvent::Instance(config, host, Some(java21())))
    }

    /// Zaawansowane open on `config` and `host`, as reached through the settings.
    fn advanced(config: InstanceConfig, host: HostInfo) -> AppState {
        let mut s = with_tile(ready());
        s.update(instance(config, host));
        s.open(Screen::Settings);
        s.update(Msg::Pointer {
            id: ids::OPEN_ADVANCED,
            click: true,
        });
        assert_eq!(s.screen(), Screen::Advanced);
        s
    }

    /// Zaawansowane's rows on a desktop: all but „Rozdzielczość gry”, gaming mode's own.
    fn desktop_tuning() -> Vec<FocusId> {
        (ids::TUNING.into_iter())
            .filter(|id| *id != ids::ADV_GAME_RES)
            .collect()
    }

    fn focus(s: &mut AppState, id: FocusId) {
        // The mouse moves onto the item (a resting pointer's hover does not count after a key, audit item 4).
        s.update(Msg::PointerMoved);
        s.update(Msg::Pointer { id, click: false });
        assert_eq!(s.focus.current(), id);
    }

    const RIGHT: Msg = Msg::Nav(NavInput::Move(Dir::Right));
    const LEFT: Msg = Msg::Nav(NavInput::Move(Dir::Left));

    #[test]
    fn tuning_only_under_advanced() {
        let mut s = with_tile(ready());
        s.update(instance(main_config(), desktop()));
        for screen in Screen::ALL {
            let rows = s.rows_for(screen);
            let tuning: Vec<FocusId> = rows
                .iter()
                .flatten()
                .copied()
                .filter(|id| ids::TUNING.contains(id) || ids::option(*id).is_some())
                .collect();
            if screen == Screen::Advanced {
                // Every option has its row there, each a row of its own, then the way back;
                // the rows that only show a value are drawn but not focused.
                assert_eq!(s.advanced_rows(), desktop_tuning());
                let focusable: Vec<FocusId> = (desktop_tuning().into_iter())
                    .filter(|id| !s.read_only(*id))
                    .collect();
                assert_eq!(tuning, focusable);
                assert!(!s.read_only(ids::ADV_JVM_ARGS) && s.read_only(ids::ADV_VERSION));
                assert!(rows.iter().all(|row| row.len() == 1));
                assert_eq!(rows.last(), Some(&vec![ids::BACK]));
                for opt in Opt::ALL {
                    let rows_of = ids::TUNING
                        .iter()
                        .filter(|id| ids::option(**id) == Some(opt))
                        .count();
                    assert_eq!(rows_of, 1, "{opt:?}");
                }
            } else {
                assert_eq!(tuning, [], "{screen:?}");
            }
        }
        // Home and the settings stay the default path: nothing there tunes anything.
        assert_eq!(
            s.rows_for(Screen::Home),
            [
                (0..HomeTab::ALL.len())
                    .map(ids::home_tab)
                    .collect::<Vec<_>>(),
                vec![ids::JAVA],
                vec![ids::ACCOUNT, ids::SETTINGS, ids::QUIT],
                vec![ids::OPEN_PAD]
            ]
        );
        assert_eq!(
            s.rows_for(Screen::Settings),
            [
                vec![ids::OPEN_ACCOUNT, library::ids::PAD_SUPPORT],
                vec![ids::LANGUAGE, library::ids::SPLIT_SUPPORT],
                vec![ids::OPEN_UPDATES, library::ids::LAN_SUPPORT],
                vec![ids::OPEN_STEAM, library::ids::VR_SUPPORT],
                vec![ids::OPEN_DIAGNOSTICS, ids::DISCORD],
                vec![ids::OPEN_ADVANCED],
                vec![ids::BACK, ids::QUIT],
            ]
        );
    }

    #[test]
    fn left_and_right_change_the_focused_option() {
        let mut s = advanced(main_config(), desktop());
        assert_eq!(s.focus.current(), ids::ADV_HEAP);
        assert_eq!(s.tuning, Some(Tuning::of(&main_config())));
        assert_eq!(s.update(RIGHT), []);
        assert_eq!(s.tuning.as_ref().unwrap().java_heap_mb, Some(8704));
        assert_eq!(s.update(LEFT), []);
        assert_eq!(s.update(LEFT), []);
        assert_eq!(s.tuning.as_ref().unwrap().java_heap_mb, Some(7680));
        assert_eq!(
            s.focus.current(),
            ids::ADV_HEAP,
            "the focus never moves sideways"
        );
        // The hint bar says where Left and Right change something, and nowhere else.
        assert!(s.steps(ids::ADV_HEAP) && s.steps(ids::ADV_GAMEMODE));
        assert!(!s.steps(ids::ADV_JVM_ARGS) && !s.steps(ids::ADV_REPAIR) && !s.steps(ids::BACK));
        assert!(!s.steps(ids::LANGUAGE), "that row is on another screen");

        // The mouse on a row's arrows is the same step.
        s.update(Msg::Adjust {
            id: ids::ADV_GAMEMODE,
            more: false,
        });
        assert_eq!(s.tuning.as_ref().unwrap().gamemode, GameModePref::Off);
        // Not on a row that has no values, and not while a message is open.
        let before = s.tuning.clone();
        s.update(Msg::Adjust {
            id: ids::ADV_REPAIR,
            more: true,
        });
        s.update(Msg::Adjust {
            id: ids::BACK,
            more: true,
        });
        focus(&mut s, ids::ADV_HEAP);
        s.open_modal(Modal::Info("x".into()));
        s.update(RIGHT);
        s.update(Msg::Adjust {
            id: ids::ADV_HEAP,
            more: true,
        });
        assert_eq!(s.tuning, before);
    }

    /// The JVM arguments, the variables and the launch command are typed on „Opcje uruchamiania”: A on their row
    /// opens it on that field with the draft's values; „Zapisz” checks them (a refused one is said by name and the
    /// page stays), puts them into the draft and goes back; leaving Zaawansowane saves them.
    #[test]
    fn screenshots_open_from_zaawansowane_for_its_game() {
        let mut s = advanced(main_config(), desktop());
        assert!(s.advanced_rows().contains(&ids::ADV_SHOTS));
        focus(&mut s, ids::ADV_SHOTS);
        s.update(ACCEPT);
        assert_eq!(s.screen(), Screen::Library(Page::Screenshots));
        assert_eq!(s.library.shots_game, main_config().name);
        s.update(BACK);
        assert_eq!(s.screen(), Screen::Advanced);
    }

    #[test]
    fn the_typed_options_are_edited_on_their_page_and_saved_with_the_draft() {
        let stored = InstanceConfig {
            extra_jvm_args: vec!["-XX:+UseZGC".into()],
            ..main_config()
        };
        let mut s = advanced(stored.clone(), desktop());
        for id in [ids::ADV_JVM_ARGS, ids::ADV_ENV, ids::ADV_WRAPPER] {
            assert!(s.advanced_rows().contains(&id));
            assert!(s.accepts(id) && !s.read_only(id), "{id:?}");
            assert_eq!(s.accept_label(id), Str::Change);
        }
        focus(&mut s, ids::ADV_ENV);
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.screen(), Screen::Library(Page::LaunchOpts));
        assert_eq!(s.focus.current(), library::ids::LAUNCH_ENV);
        assert_eq!(s.library.launch_form.jvm.text(), "-XX:+UseZGC");
        // A physical keyboard types into the focused field.
        s.update(Msg::Field(FieldInput::Text("MANGOHUD=1".into())));
        assert_eq!(s.library.launch_form.env.text(), "MANGOHUD=1");
        // The pad's on-screen keyboard types into it too (its letter page has `-`, its symbol page `_ = + :`).
        s.update(Msg::Pad(PadEvent::Nav(NavInput::Accept)));
        assert!(s.osk_open());
        s.update(Msg::OskKey { row: 2, col: 9 });
        assert_eq!(s.library.launch_form.env.text(), "MANGOHUD=1-");
        s.update(Msg::OskKey { row: 5, col: 7 });
        assert_eq!(s.library.launch_form.env.text(), "MANGOHUD=1");
        s.update(Msg::Nav(NavInput::Back));
        assert!(!s.osk_open());
        // A Java agent is refused by name; nothing changes and the page stays.
        s.library
            .launch_form
            .jvm
            .set_text("-XX:+UseZGC -javaagent:x.jar");
        focus(&mut s, library::ids::LAUNCH_SAVE);
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.screen(), Screen::Library(Page::LaunchOpts));
        let toast = s.toast.clone().unwrap_or_default();
        assert!(
            toast.contains("-javaagent:x.jar") && toast.contains("agent"),
            "{toast}"
        );
        assert_eq!(s.tuning.as_ref().unwrap().extra_jvm_args, ["-XX:+UseZGC"]);
        // So is a variable that would smuggle one past the rules.
        s.library.launch_form.jvm.set_text("-XX:+UseZGC -Xss4M");
        s.library
            .launch_form
            .env
            .set_text("JAVA_TOOL_OPTIONS=-javaagent:x.jar");
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.screen(), Screen::Library(Page::LaunchOpts));
        s.library.launch_form.env.set_text("MANGOHUD=1");
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.screen(), Screen::Advanced);
        let draft = s.tuning.clone().unwrap();
        assert_eq!(draft.extra_jvm_args, ["-XX:+UseZGC", "-Xss4M"]);
        assert_eq!(draft.env.get("MANGOHUD").map(String::as_str), Some("1"));
        assert!(draft.wrapper.is_empty());
        // „Przywróć domyślne” on the page empties every field.
        focus(&mut s, ids::ADV_WRAPPER);
        s.update(ACCEPT);
        assert_eq!(s.focus.current(), library::ids::LAUNCH_WRAPPER);
        focus(&mut s, library::ids::LAUNCH_RESET);
        s.update(ACCEPT);
        assert_eq!(s.library.launch_form, library::LaunchForm::default());
        s.update(BACK);
        assert_eq!(s.screen(), Screen::Advanced);
        let saved = InstanceConfig {
            extra_jvm_args: draft.extra_jvm_args.clone(),
            env: draft.env.clone(),
            ..stored
        };
        assert_eq!(s.update(BACK), [Cmd::SaveInstance(saved)]);
    }

    #[test]
    fn a_restores_the_focused_option_and_no_other() {
        let stored = InstanceConfig {
            java_heap_mb: Some(6144),
            extra_jvm_args: vec!["-XX:+UseZGC".into()],
            gamemode: GameModePref::Off,
            gamescope: GamescopeOpts {
                enabled: true,
                width: 1920,
                height: 1080,
                refresh: 120,
                upscale: Some("fsr".into()),
            },
            game_lang: Some("de_de".into()),
            java_path: Some("/usr/lib/jvm/21/bin/java".into()),
            ..main_config()
        };
        let mut s = advanced(stored.clone(), desktop());
        // A is promised only where it does something: on a row that is not at its default (the device's
        // MangoHud is at its default here).
        for id in ids::TUNING {
            // (Nor „Rozdzielczość gry”, gaming mode's own row.)
            if ids::option(id).is_some_and(|o| !o.is_typed())
                && ![ids::ADV_MANGOHUD, ids::ADV_GAME_RES].contains(&id)
            {
                assert!(s.accepts(id), "{id:?}");
                assert_eq!(s.accept_label(id), Str::RestoreDefault);
            }
        }
        focus(&mut s, ids::ADV_HEAP);
        assert_eq!(s.update(ACCEPT), []);
        let mut expected = Tuning::of(&stored);
        expected.java_heap_mb = None;
        assert_eq!(s.tuning.as_ref(), Some(&expected));
        assert!(
            !s.accepts(ids::ADV_HEAP),
            "at its default: nothing to restore"
        );
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.tuning.as_ref(), Some(&expected));

        // A click on the row's "Przywróć domyślne" is the same A.
        s.update(Msg::Pointer {
            id: ids::ADV_GAMEMODE,
            click: true,
        });
        expected.gamemode = GameModePref::Auto;
        assert_eq!(s.tuning.as_ref(), Some(&expected));

        // What is left is saved as it stands when the screen is left.
        assert_eq!(s.update(BACK), [Cmd::SaveInstance(expected.apply(&stored))]);
        assert_eq!(s.screen(), Screen::Settings);
        assert_eq!(s.accept_label(ids::OPEN_ADVANCED), Str::Select);
    }

    /// „Dzienniki i awarie”: A lists the game's files (the shell answers), the buttons move between them and open
    /// the folder on a desktop, Up/Down and the wheel scroll, a crash file opens at its top, B goes back to the row.
    #[test]
    fn the_log_view_lists_moves_and_scrolls() {
        use pgl_core::runlogs::LogKind;
        let mut s = advanced(main_config(), desktop());
        s.library.open_folders = true;
        focus(&mut s, ids::ADV_LOGS);
        assert_eq!(s.update(ACCEPT), []);
        assert!(s.log_open && s.take_log_list());
        assert_eq!(s.rows_for(Screen::Advanced), [vec![ids::BACK]]);
        let entry = |kind, name: &str| LogEntry {
            kind,
            name: name.into(),
            path: format!("/x/{name}").into(),
            cause: None,
        };
        s.update(Msg::LogsListed(vec![
            entry(LogKind::JvmCrash, "a.txt"),
            entry(LogKind::Run, "b.log"),
        ]));
        assert!(s.take_log_read());
        assert_eq!(
            s.rows_for(Screen::Advanced),
            [vec![
                ids::BACK,
                ids::LOG_PREV,
                ids::LOG_NEXT,
                ids::LOG_FOLDER
            ]]
        );
        let lines: Vec<String> = (0..100).map(|i| format!("l{i}")).collect();
        s.update(Msg::LogLines {
            lines: Some(lines.clone()),
            shown: 10,
        });
        assert_eq!(s.log_top, 0, "a crash file opens at its top");
        s.update(mv(Dir::Down));
        s.update(Msg::LogScroll(3));
        assert_eq!(s.log_top, 4);
        s.update(Msg::LogScroll(-9));
        assert_eq!(s.log_top, 0);
        // The next file: read again, and a log opens at its end.
        s.update(Msg::Pointer {
            id: ids::LOG_NEXT,
            click: true,
        });
        assert_eq!(s.log_at, 1);
        assert!(s.take_log_read());
        s.update(Msg::LogLines {
            lines: Some(lines),
            shown: 10,
        });
        assert_eq!(s.log_top, 90);
        assert_eq!(s.shown_log().map(|e| e.name.as_str()), Some("b.log"));
        s.update(Msg::Pointer {
            id: ids::LOG_FOLDER,
            click: true,
        });
        assert!(s.take_open_log_folder());
        // B: back to the row, the view's files forgotten.
        s.update(BACK);
        assert!(!s.log_open && s.log_files.is_empty());
        assert_eq!(s.screen(), Screen::Advanced);
        assert_eq!(s.focus.current(), ids::ADV_LOGS);
        // No folder button in gaming mode (`open_folders` false) or without files.
        s.library.open_folders = false;
        s.update(ACCEPT);
        s.update(Msg::LogsListed(vec![entry(LogKind::Latest, "latest.log")]));
        assert_eq!(s.rows_for(Screen::Advanced), [vec![ids::BACK]]);
    }

    /// „Rozdzielczość gry”: a row of Steam's gaming mode only, stepped by the pad, saved by the game into launcher.toml
    /// (its instance.toml untouched) when the screen is left, and what a split session of that game gets.
    #[test]
    fn the_games_size_is_offered_in_gaming_mode_and_saved_by_the_game() {
        let mut s = advanced(main_config(), desktop());
        assert!(!s.advanced_rows().contains(&ids::ADV_GAME_RES), "desktop");
        s.update(BACK);
        s.gaming_mode = true;
        s.set_screen_px((3840, 2160));
        let open = |s: &mut AppState| {
            s.update(Msg::Pointer {
                id: ids::OPEN_ADVANCED,
                click: true,
            });
            assert_eq!(s.screen(), Screen::Advanced);
            assert_eq!(s.advanced_rows()[1], ids::ADV_GAME_RES, "under the memory");
            focus(s, ids::ADV_GAME_RES);
        };
        open(&mut s);
        assert!(s.steps(ids::ADV_GAME_RES) && !s.accepts(ids::ADV_GAME_RES));
        s.update(LEFT);
        s.update(LEFT);
        assert_eq!(s.tuning.as_ref().unwrap().game_size(), Some((2560, 1440)));
        let cmds = s.update(BACK);
        let [Cmd::SaveSettings(set)] = cmds.as_slice() else {
            panic!("{cmds:?}");
        };
        assert_eq!(
            set.game_height,
            [(main_config().name, 1440)].into(),
            "and no SaveInstance"
        );
        assert_eq!(s.settings().game_height, set.game_height);
        // The Deck in the hands: its own size, nothing to restore, the TV's choice kept.
        s.set_screen_px((1280, 800));
        open(&mut s);
        assert_eq!(s.tuning.as_ref().unwrap().game_size(), None);
        assert!(!s.accepts(ids::ADV_GAME_RES));
        assert_eq!(s.update(BACK), []);
        // Back on the TV while the row is open: A puts the screen's own size back.
        s.set_screen_px((3840, 2160));
        open(&mut s);
        assert!(s.accepts(ids::ADV_GAME_RES));
        s.update(ACCEPT);
        assert!(
            matches!(&s.update(BACK)[..], [Cmd::SaveSettings(set)] if set.game_height.is_empty())
        );
        // A game from before 1.6 opens a fixed window: the row says so and cannot be changed.
        let mut old = main_config();
        old.minecraft = "b1.7.3".into();
        s.update(instance(old, desktop()));
        open(&mut s);
        assert_eq!(
            s.why_unavailable(ids::ADV_GAME_RES),
            Some(Str::AdvGameResOld)
        );
        s.update(LEFT);
        assert_eq!(s.tuning.as_ref().unwrap().game_height, None);
    }

    /// A split session's output is the size of player 1's game, also of a ready pack still to install; the screen's
    /// on a desktop and without a choice.
    #[test]
    fn a_split_session_has_the_size_of_player_ones_game() {
        use crate::split_setup::{INSTALL_PREFIX, Setup};
        let set = AppSettings {
            game_height: [("grafika".to_string(), 1440), ("main".to_string(), 1080)].into(),
            ..AppSettings::default()
        };
        let mut s = AppState::new(&set);
        s.gaming_mode = true;
        s.set_screen_px((3840, 2160));
        let setup = |host: &str| Setup::new(2, pgl_core::split::Layout::TopBottom, true, host);
        assert_eq!(s.split_outer(&setup("grafika")), (2560, 1440));
        assert_eq!(s.split_outer(&setup("main")), (1920, 1080));
        assert_eq!(s.split_outer(&setup("lekka")), (3840, 2160));
        let install = format!("{INSTALL_PREFIX}grafika");
        assert_eq!(s.split_outer(&setup(&install)), (2560, 1440));
        s.set_screen_px((1280, 800));
        assert_eq!(s.split_outer(&setup("grafika")), (1280, 800));
        s.gaming_mode = false;
        s.set_screen_px((3840, 2160));
        assert_eq!(s.split_outer(&setup("grafika")), (3840, 2160));
    }

    /// The device's MangoHud is saved to launcher.toml, never into the game's settings; Zaawansowane asks for the
    /// system's Javas once, and „Java gry” offers only those that fit the game.
    #[test]
    fn mangohud_goes_to_the_device_and_java_choices_fit_the_game() {
        let mut host = desktop();
        host.mangohud = Some("/usr/bin/mangohud".into());
        let mut s = advanced(main_config(), host);
        assert!(s.javas_asked);
        focus(&mut s, ids::ADV_MANGOHUD);
        s.update(RIGHT);
        let cmds = s.update(BACK);
        assert!(s.mangohud);
        assert_eq!(cmds.len(), 1, "{cmds:?}");
        assert!(matches!(&cmds[0], Cmd::SaveSettings(set) if set.mangohud));
        assert!(s.update(ACCEPT).is_empty(), "the Javas are asked for once");

        let java = |major| pgl_core::java::SystemJava {
            path: format!("/usr/lib/jvm/{major}/bin/java").into(),
            major,
        };
        s.update(Msg::Backend(BackendEvent::SystemJavas(vec![
            java(25),
            java(21),
            java(17),
        ])));
        let want = s
            .instance
            .as_ref()
            .and_then(|(_, _, j)| j.as_ref())
            .map(|j| j.major_version);
        let choices = s.tuning.as_ref().unwrap().java_choices.clone();
        match want {
            Some(n) => assert!(choices.iter().all(|p| {
                let major: u32 = p
                    .to_string_lossy()
                    .split('/')
                    .nth(4)
                    .unwrap()
                    .parse()
                    .unwrap();
                pgl_core::java::fits(major, n)
            })),
            None => assert_eq!(choices.len(), 3),
        }
        assert!(s.why_unavailable(ids::ADV_MANGOHUD).is_none());
        s.gaming_mode = true;
        assert_eq!(
            s.why_unavailable(ids::ADV_MANGOHUD),
            Some(Str::MangoHudInGamingMode)
        );
    }

    #[test]
    fn leaving_advanced_saves_only_changes() {
        // Nothing touched: nothing sent.
        let mut s = advanced(main_config(), desktop());
        assert_eq!(s.update(BACK), []);
        assert_eq!(s.tuning, None);

        // Changed and put back: nothing sent.
        s.update(ACCEPT);
        assert_eq!(s.screen(), Screen::Advanced);
        s.update(RIGHT);
        s.update(ACCEPT);
        assert_eq!(s.tuning, Some(Tuning::of(&main_config())));
        assert_eq!(s.update(BACK), []);

        // Changed: one save with the whole config, and the state shows it at once.
        s.update(ACCEPT);
        s.update(RIGHT);
        let saved = InstanceConfig {
            java_heap_mb: Some(8704),
            ..main_config()
        };
        assert_eq!(s.update(BACK), [Cmd::SaveInstance(saved.clone())]);
        assert_eq!(s.instance.as_ref().map(|i| &i.0), Some(&saved));
        // Opened again without a change: nothing more is sent.
        s.update(ACCEPT);
        assert_eq!(s.tuning, Some(Tuning::of(&saved)));
        assert_eq!(s.update(BACK), []);

        // The mouse's way back saves the same.
        s.update(ACCEPT);
        s.update(LEFT);
        assert!(matches!(
            s.update(Msg::Pointer {
                id: ids::BACK,
                click: true
            })[..],
            [Cmd::SaveInstance(_)]
        ));
    }

    /// The screen can be left without B: a game that was installing starts and ends, and the
    /// launcher goes Home. What was changed is saved then too.
    #[test]
    fn a_change_is_saved_however_advanced_is_left() {
        let mut s = advanced(main_config(), desktop());
        s.update(RIGHT);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        let cmds = s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(0),
            log: "/x".into(),
        }));
        assert_eq!(s.screen(), Screen::Home);
        assert_eq!(
            cmds,
            [Cmd::SaveInstance(InstanceConfig {
                java_heap_mb: Some(8704),
                ..main_config()
            })]
        );
        assert_eq!(s.tuning, None);
    }

    /// Closing the window from Zaawansowane, or SIGTERM, saves the change before the end
    /// (final review I2); a refused close saves nothing yet.
    #[test]
    fn a_change_is_saved_when_the_launcher_is_closed_from_advanced() {
        let saved = [Cmd::SaveInstance(InstanceConfig {
            java_heap_mb: Some(8704),
            ..main_config()
        })];
        let mut s = advanced(main_config(), desktop());
        s.update(RIGHT);
        assert_eq!(s.update(Msg::CloseRequested { game_running: true }), []);
        assert!(!s.take_quit());
        assert_eq!(
            s.update(Msg::CloseRequested {
                game_running: false
            }),
            saved
        );
        assert!(s.take_quit());

        let mut s = advanced(main_config(), desktop());
        s.update(RIGHT);
        assert_eq!(s.update(Msg::Terminating), saved);
        assert!(!s.take_quit(), "the signal's own path ends the launcher");
        // Saved once: the same draft is not sent again.
        assert_eq!(s.update(Msg::Terminating), []);
        // Elsewhere nothing is sent.
        assert_eq!(with_tile(ready()).update(Msg::Terminating), []);
    }

    #[test]
    fn stored_values_off_the_lists_are_not_a_change() {
        let odd = InstanceConfig {
            java_heap_mb: Some(1024),
            gamescope: GamescopeOpts {
                width: 1600,
                height: 900,
                refresh: 75,
                ..GamescopeOpts::default()
            },
            ..main_config()
        };
        let mut s = advanced(odd.clone(), desktop());
        assert_eq!(s.tuning, Some(Tuning::of(&odd)));
        let focusable: Vec<FocusId> = (desktop_tuning().into_iter())
            .filter(|id| !s.read_only(*id))
            .collect();
        for id in focusable {
            focus(&mut s, id);
        }
        assert_eq!(s.update(BACK), [], "looking is not changing");
    }

    #[test]
    fn a_draft_never_undoes_a_versions_reset() {
        let mut s = advanced(main_config(), desktop());
        s.update(RIGHT);
        // The versions change under the open screen (a reset, a repair's report).
        let newer = InstanceConfig {
            minecraft: "26.4".into(),
            fabric_loader: Some("0.21.0".into()),
            ..main_config()
        };
        s.update(instance(newer.clone(), desktop()));
        assert_eq!(
            s.tuning.as_ref().unwrap().java_heap_mb,
            Some(8704),
            "the edit is kept"
        );
        assert_eq!(
            s.update(BACK),
            [Cmd::SaveInstance(InstanceConfig {
                java_heap_mb: Some(8704),
                ..newer
            })]
        );
    }

    #[test]
    fn without_the_instance_nothing_is_edited_or_saved() {
        // Zaawansowane opened before the backend said anything about the instance.
        let mut s = with_tile(ready());
        s.open(Screen::Settings);
        s.open(Screen::Advanced);
        assert_eq!(s.tuning, None);
        for id in ids::TUNING {
            if ids::option(id).is_some() {
                assert!(!s.is_available(id), "{id:?}");
                assert!(!s.accepts(id), "{id:?}");
            }
        }
        // The screen says why in one message and offers only the way back.
        assert_eq!(s.advanced_rows(), []);
        assert_eq!(s.advanced_message(), Some(Str::TileChecking));
        assert_eq!(s.focus.current(), ids::BACK);
        assert_eq!(s.update(RIGHT), []);
        assert_eq!(s.tuning, None);
        // It arrives while the screen is open: the rows come alive.
        s.update(instance(main_config(), desktop()));
        assert_eq!(s.tuning, Some(Tuning::of(&main_config())));
        assert!(s.is_available(ids::ADV_HEAP));
        assert_eq!(s.update(BACK), []);

        let mut s = with_tile(ready());
        s.open(Screen::Settings);
        s.open(Screen::Advanced);
        assert_eq!(s.update(BACK), []);
    }

    /// Zaawansowane without settings says which of the three it is: still finding out,
    /// none made yet, or a file nobody can read. The last offers the reset at once.
    #[test]
    fn rows_without_settings_say_why() {
        let open = |why: Option<NoSettings>| {
            let mut s = with_tile(ready());
            if let Some(why) = why {
                s.update(Msg::Backend(BackendEvent::NoInstance(why)));
            }
            s.open(Screen::Settings);
            s.update(Msg::Pointer {
                id: ids::OPEN_ADVANCED,
                click: true,
            });
            s
        };
        // Where the screen opens: on the row that mends an unreadable file, else on the way
        // back, the one thing that works (one message says why, in place of dead rows).
        let opens_on = |why: Option<NoSettings>| match why {
            Some(NoSettings::Unreadable) => ids::ADV_VERSION,
            _ => ids::BACK,
        };
        for (why, text) in [
            (None, Str::TileChecking),
            (Some(NoSettings::NotMade), Str::AdvNoSettings),
            (Some(NoSettings::Unreadable), Str::AdvSettingsUnreadable),
        ] {
            let mut s = open(why);
            assert_eq!(s.focus.current(), opens_on(why), "{why:?}");
            for id in [
                ids::ADV_HEAP,
                ids::ADV_GAMEMODE,
                ids::ADV_JVM_ARGS,
                ids::ADV_JAVA,
                ids::ADV_REPAIR,
            ] {
                assert_eq!(s.why_unavailable(id), Some(text), "{why:?} {id:?}");
            }
            // A repair that could only fail is not even on the screen; the pointer cannot
            // reach it either.
            assert!(!s.advanced_rows().contains(&ids::ADV_REPAIR), "{why:?}");
            assert_eq!(
                s.update(Msg::Pointer {
                    id: ids::ADV_REPAIR,
                    click: true
                }),
                [],
                "{why:?}"
            );
            assert_eq!(s.modal(), None, "{why:?}");
            focus(&mut s, opens_on(why));
            let unreadable = why == Some(NoSettings::Unreadable);
            assert_eq!(s.version_reset_offered(), unreadable, "{why:?}");
            assert_eq!(s.focus.current(), opens_on(why), "{why:?}");
            assert_eq!(s.update(BACK), [], "{why:?}: nothing to save");
        }
        // The reset is one A (and its question) away.
        let mut s = open(Some(NoSettings::Unreadable));
        s.update(ACCEPT);
        assert_eq!(s.modal(), Some(&Modal::ConfirmRestoreVersions));
        s.update(RIGHT);
        assert_eq!(s.update(ACCEPT), [Cmd::RestoreVersions]);
        // It worked: the settings are there, and the rows with them.
        s.update(Msg::Backend(BackendEvent::VersionsRestored));
        s.update(instance(main_config(), desktop()));
        assert_eq!(s.no_settings, None);
        assert!(s.is_available(ids::ADV_HEAP));
        assert!(!s.version_reset_offered());

        // Settings that were there and can no longer be read: what was being edited is not
        // saved over them.
        let mut s = advanced(main_config(), desktop());
        s.update(RIGHT);
        s.update(Msg::Backend(BackendEvent::NoInstance(
            NoSettings::Unreadable,
        )));
        assert_eq!(s.instance, None);
        assert!(!s.is_available(ids::ADV_HEAP));
        assert_eq!(s.update(BACK), []);
    }

    /// A game whose file still asks for gamescope (an older launcher's setting): no row shows it on any host, no
    /// section stands in its place, nothing is unavailable because of it, and leaving the screen saves nothing
    /// (the file is not rewritten); a change to another row saves the table as it was.
    #[test]
    fn a_saved_gamescope_setting_is_not_shown_and_not_changed() {
        let stored = InstanceConfig {
            gamescope: GamescopeOpts {
                enabled: true,
                refresh: 120,
                ..GamescopeOpts::default()
            },
            ..main_config()
        };
        let gaming = HostInfo {
            gaming_mode: true,
            ..desktop()
        };
        let missing = HostInfo {
            gamescope: None,
            ..desktop()
        };
        for host in [desktop(), gaming, missing] {
            let mut s = advanced(stored.clone(), host);
            assert_eq!(s.screen_rows_folded(), None);
            assert_eq!(s.advanced_rows(), desktop_tuning());
            assert!(
                (ids::TUNING.iter()).all(|id| !id.name.contains("gamescope")),
                "{:?}",
                ids::TUNING
            );
            assert_eq!(s.focus.current(), ids::ADV_HEAP);
            assert!(s.is_available(ids::ADV_HEAP) && s.is_available(ids::ADV_GAMEMODE));
            assert_eq!(s.tuning, Some(Tuning::of(&stored)));
            assert_eq!(s.update(BACK), [], "nothing changed, nothing saved");
        }
        let mut s = advanced(stored.clone(), desktop());
        s.update(RIGHT);
        let saved = s.update(BACK);
        let [Cmd::SaveInstance(cfg)] = saved.as_slice() else {
            panic!("{saved:?}");
        };
        assert_eq!(cfg.gamescope, stored.gamescope);
    }

    #[test]
    fn repair_asks_first() {
        let mut s = advanced(main_config(), desktop());
        focus(&mut s, ids::ADV_REPAIR);
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.modal(), Some(&Modal::ConfirmRepair));
        // Review item 8: a repair only downloads broken files again, so the question starts on „Tak”; B says no.
        assert_eq!(s.focus.current(), ids::MODAL_YES);
        s.update(BACK);
        assert_eq!(s.modal(), None);
        assert!(!s.repairing);
        assert_eq!(s.focus.current(), ids::ADV_REPAIR);

        s.update(ACCEPT);
        assert_eq!(s.focus.current(), ids::MODAL_YES);
        assert_eq!(s.update(ACCEPT), [Cmd::Repair]);
        assert!(s.repairing);
        // While it runs the row takes no second A.
        assert!(!s.accepts(ids::ADV_REPAIR));
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.modal(), None);
        s.update(Msg::Backend(BackendEvent::Progress(Progress::step(
            Phase::Libraries,
            1,
            2,
        ))));
        s.update(Msg::Backend(BackendEvent::Repaired));
        assert!(!s.repairing);
        assert_eq!(s.note, Some((ids::ADV_REPAIR, Str::RepairDone)));
        assert_eq!(s.toast, None);
        assert!(s.accepts(ids::ADV_REPAIR));

        // A repair that fails, or is refused because something else runs, ends too.
        for answer in [
            failed_in(Origin::Repair, ErrorKind::Network, None),
            Msg::Backend(BackendEvent::Ignored(JobKind::Repair)),
        ] {
            let mut s = advanced(main_config(), desktop());
            focus(&mut s, ids::ADV_REPAIR);
            s.update(ACCEPT);
            s.update(RIGHT);
            s.update(ACCEPT);
            s.update(answer);
            assert!(!s.repairing);
        }
    }

    #[test]
    fn a_java_update_says_how_it_ended() {
        let mut s = advanced(main_config(), desktop());
        focus(&mut s, ids::ADV_JAVA);
        assert!(s.accepts(ids::ADV_JAVA));
        assert_eq!(s.update(ACCEPT), [Cmd::UpdateJava]);
        assert!(s.java_check);
        assert!(!s.accepts(ids::ADV_JAVA));
        assert_eq!(s.update(ACCEPT), [], "one check at a time");
        s.update(Msg::Backend(BackendEvent::JavaProgress(Progress::step(
            Phase::Runtime,
            1,
            2,
        ))));
        s.update(Msg::Backend(BackendEvent::JavaUpdated(false)));
        assert!(!s.java_check);
        // On the screen the answer stands on the row itself (a toast would cover the list).
        assert_eq!(s.note, Some((ids::ADV_JAVA, Str::JavaCurrent)));
        assert_eq!(t(Lang::Pl, Str::JavaCurrent), "Java jest aktualna");
        assert_eq!(s.toast, None);
        assert_eq!(s.update(ACCEPT), [Cmd::UpdateJava]);
        assert_eq!(s.note, None, "a new check takes the old answer away");
        s.update(Msg::Backend(BackendEvent::JavaUpdated(true)));
        assert_eq!(s.note, Some((ids::ADV_JAVA, Str::JavaWasUpdated)));
        assert_eq!(t(Lang::Pl, Str::JavaWasUpdated), "Java zaktualizowana");
        assert_eq!(s.screen(), Screen::Advanced);
        // The answer goes when the screen is left.
        s.update(BACK);
        assert_eq!(s.note, None);
        s.update(ACCEPT);
        assert_eq!(s.screen(), Screen::Advanced);
        focus(&mut s, ids::ADV_JAVA);

        // Asked, then left the screen before the answer: it is told wherever the player is.
        assert_eq!(s.update(ACCEPT), [Cmd::UpdateJava]);
        s.update(BACK);
        s.update(Msg::Backend(BackendEvent::JavaUpdated(false)));
        assert_eq!(s.toast.as_deref(), Some("Java jest aktualna"));
        assert_eq!(s.note, None);
        s.toast = None;
        s.update(ACCEPT);
        focus(&mut s, ids::ADV_JAVA);

        // A failed or a refused check ends it as well.
        for answer in [
            failed_in(Origin::UpdateJava, ErrorKind::Network, None),
            Msg::Backend(BackendEvent::Ignored(JobKind::UpdateJava)),
        ] {
            assert_eq!(s.update(ACCEPT), [Cmd::UpdateJava]);
            s.update(answer);
            assert!(!s.java_check);
            if s.modal().is_some() {
                s.update(BACK);
            }
        }

        // Not installed yet: there is no Java to check, and the row says so instead.
        let mut s = with_tile(ready());
        s.update(Msg::Backend(BackendEvent::Instance(
            main_config(),
            desktop(),
            None,
        )));
        s.open(Screen::Advanced);
        assert!(!s.is_available(ids::ADV_JAVA));
        assert_eq!(s.why_unavailable(ids::ADV_JAVA), Some(Str::AdvJavaNone));
        focus(&mut s, ids::ADV_JAVA);
        assert_eq!(s.update(ACCEPT), []);
    }

    /// The Unsupported message says "go back and choose Przywróć domyślne under
    /// Zaawansowane": that is where this leads.
    #[test]
    fn a_version_that_cannot_be_played_can_be_reset() {
        let mut s = with_tile(ready());
        s.update(instance(main_config(), desktop()));
        s.open(Screen::Settings);
        s.open(Screen::Advanced);
        // Nothing wrong with the versions: the row only shows them, and the focus passes
        // it by (a pointer over it focuses nothing).
        assert!(!s.version_reset_offered());
        assert!(!s.accepts(ids::ADV_VERSION));
        assert!(s.read_only(ids::ADV_VERSION));
        let before = s.focus.current();
        s.update(Msg::Pointer {
            id: ids::ADV_VERSION,
            click: true,
        });
        assert_eq!(s.focus.current(), before);
        assert_eq!(s.modal(), None);
        s.update(BACK);
        s.update(BACK);

        for kind in [ErrorKind::Unsupported, ErrorKind::LocalConfig] {
            let mut s = with_tile(ready());
            s.update(instance(main_config(), desktop()));
            assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
            s.update(failed(kind, None));
            assert!(s.version_reset_offered(), "{kind:?}");
            s.update(BACK);
            s.open(Screen::Settings);
            s.update(Msg::Pointer {
                id: ids::OPEN_ADVANCED,
                click: true,
            });
            // The screen opens on the row the message spoke of.
            assert_eq!(s.focus.current(), ids::ADV_VERSION);
            assert!(s.accepts(ids::ADV_VERSION));
            assert_eq!(s.accept_label(ids::ADV_VERSION), Str::RestoreDefault);
            assert_eq!(s.update(ACCEPT), []);
            assert_eq!(s.modal(), Some(&Modal::ConfirmRestoreVersions));
            assert_eq!(s.focus.current(), ids::MODAL_NO);
            assert_eq!(s.update(ACCEPT), [], "an immediate A resets nothing");
            assert!(s.version_reset_offered());
            s.update(ACCEPT);
            s.update(RIGHT);
            assert_eq!(s.update(ACCEPT), [Cmd::RestoreVersions]);
            assert!(!s.accepts(ids::ADV_VERSION), "asked once");

            // It worked: said, and no longer on offer.
            let newer = InstanceConfig {
                minecraft: "26.4".into(),
                ..main_config()
            };
            s.update(Msg::Backend(BackendEvent::VersionsRestored));
            s.update(instance(newer.clone(), desktop()));
            assert_eq!(s.note, Some((ids::ADV_VERSION, Str::VersionsRestored)));
            assert_eq!(s.toast, None);
            assert!(!s.version_reset_offered());
            assert_eq!(
                s.update(BACK),
                [],
                "nothing of the old versions is saved back"
            );
            assert_eq!(s.instance.as_ref().map(|i| &i.0), Some(&newer));
        }

        // It failed: still on offer, and "try again" asks again.
        let mut s = with_tile(ready());
        s.update(ACCEPT);
        s.update(failed(ErrorKind::Unsupported, None));
        s.update(BACK);
        s.open(Screen::Advanced);
        s.update(ACCEPT);
        s.update(RIGHT);
        assert_eq!(s.update(ACCEPT), [Cmd::RestoreVersions]);
        s.update(failed_in(Origin::RestoreVersions, ErrorKind::Network, None));
        assert!(s.version_reset_offered());
        assert_eq!(s.focus.current(), ids::MODAL_STEP);
        assert_eq!(s.update(ACCEPT), [Cmd::RestoreVersions]);
    }

    /// The offer goes when a later Play gets the game started: those versions can be played
    /// after all. The hand-over probe starts no game of those versions and withdraws nothing.
    #[test]
    fn a_play_that_works_withdraws_the_reset_offer() {
        let offered = || {
            let mut s = with_tile(ready());
            s.update(instance(main_config(), desktop()));
            assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
            s.update(failed(ErrorKind::Unsupported, None));
            s.update(BACK);
            assert!(s.version_reset_offered());
            s
        };
        let mut s = offered();
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        assert!(s.version_reset_offered(), "nothing has started yet");
        s.update(Msg::Backend(BackendEvent::GameStarted));
        assert!(!s.version_reset_offered());
        assert!(!s.accepts(ids::ADV_VERSION));

        let mut s = offered();
        s.handover = true;
        s.update(Msg::Backend(BackendEvent::GameStarted));
        assert!(s.version_reset_offered(), "the probe is no game");
    }

    /// A save that failed is not shown as saved: the backend reports what is stored, and
    /// Zaawansowane shows that again.
    #[test]
    fn a_failed_save_is_not_shown_as_saved() {
        let mut s = advanced(main_config(), desktop());
        s.update(RIGHT);
        let cmds = s.update(BACK);
        assert!(matches!(cmds[..], [Cmd::SaveInstance(_)]));
        // The backend's answer to a failed save: the failure, then the settings as stored.
        s.update(failed_in(Origin::SaveInstance, ErrorKind::Other, None));
        s.update(instance(main_config(), desktop()));
        assert_eq!(s.instance.as_ref().map(|i| &i.0), Some(&main_config()));
        s.update(BACK);
        s.update(Msg::Pointer {
            id: ids::OPEN_ADVANCED,
            click: true,
        });
        assert_eq!(s.tuning, Some(Tuning::of(&main_config())));
    }

    #[test]
    fn the_quit_item_quits_from_home_and_from_the_settings() {
        let mut s = with_tile(ready());
        s.update(mv(Dir::Down));
        s.update(RIGHT);
        s.update(RIGHT);
        assert_eq!(s.focus.current(), ids::QUIT);
        // „Sterowanie padem” is drawn to the right of the row, a line lower: Right reaches it as Down does, and
        // Left comes back (`drawn_column`).
        s.update(RIGHT);
        assert_eq!(s.focus.current(), ids::OPEN_PAD);
        s.update(mv(Dir::Left));
        assert_eq!(s.focus.current(), ids::QUIT);
        assert!(s.accepts(ids::QUIT));
        assert_eq!(s.update(ACCEPT), []);
        assert!(s.take_quit());

        let mut s = with_tile(ready());
        s.open(Screen::Settings);
        s.update(Msg::Pointer {
            id: ids::QUIT,
            click: true,
        });
        assert!(s.take_quit());

        // B on Home still does nothing, wherever the focus is.
        let mut s = with_tile(ready());
        for id in [ids::JAVA, ids::ACCOUNT, ids::SETTINGS, ids::QUIT] {
            focus(&mut s, id);
            assert_eq!(s.update(BACK), []);
            assert!(!s.take_quit(), "{id:?}");
            assert_eq!(s.screen(), Screen::Home);
        }
    }

    #[test]
    fn the_quit_item_asks_to_close_the_game_first() {
        let mut s = with_tile(ready());
        focus(&mut s, ids::QUIT);
        s.update(Msg::Backend(BackendEvent::GameStarted));
        // The pad and the keyboard are the game's; a mouse can still reach the item.
        for msg in [
            ACCEPT,
            Msg::Pointer {
                id: ids::QUIT,
                click: true,
            },
        ] {
            s.toast = None;
            assert_eq!(s.update(msg), []);
            assert!(!s.take_quit());
            assert_eq!(s.toast.as_deref(), Some("Najpierw zamknij grę."));
        }
        // Nothing else is taken while the game runs.
        s.toast = None;
        s.update(Msg::Pointer {
            id: ids::SETTINGS,
            click: true,
        });
        assert_eq!(s.screen(), Screen::Home);
        assert_eq!(s.focus.current(), ids::QUIT);
        assert_eq!(s.toast, None);

        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(0),
            log: "/x".into(),
        }));
        s.update(Msg::Pointer {
            id: ids::QUIT,
            click: true,
        });
        assert!(s.take_quit());
    }

    #[test]
    fn the_account_screen_has_a_button_per_account() {
        let mut s = state();
        // Side by side under the card, as Home's buttons are.
        assert_eq!(
            s.rows_for(Screen::Account),
            [vec![
                ids::BACK,
                ids::ACCOUNT_ACTION,
                library::ids::OPEN_SKINS
            ]],
            "signed out: the one that signs in"
        );
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        assert_eq!(
            s.rows_for(Screen::Account),
            [
                vec![ids::account_remove(0)],
                vec![ids::BACK, ids::ACCOUNT_ADD, library::ids::OPEN_SKINS]
            ]
        );
        // Several accounts: each has its own row (`konto_lists_every_account_with_its_own_buttons`).
    }

    // ---- Steam ----

    /// A launcher started from the desktop, outside Steam, with the backend's first answer.
    /// Follow-up batch 1: a ready pack with no game yet is offered in the cards; a start that picked one installs it
    /// first (the library's own pack install), then sends `Cmd::SplitStart` with the made game's id.
    #[test]
    fn a_split_start_installs_a_ready_pack_first() {
        use crate::split_setup::INSTALL_PREFIX;
        let svc = library::Services::fake();
        let mut s = AppState::new(&AppSettings::default());
        let feed = |s: &mut AppState, r: library::Request| {
            let mut cmds = Vec::new();
            for e in svc.serve(r) {
                cmds.extend(s.update(Msg::Library(e)));
            }
            cmds
        };
        feed(&mut s, library::Request::Packs);
        feed(&mut s, library::Request::Instances);
        s.library.take_requests();
        let offered: Vec<_> = (s.split_packs().into_iter())
            .filter(|p| p.install)
            .collect();
        let Some(pack) = offered.first().cloned() else {
            panic!("no ready pack to install in the fake catalogue");
        };
        let pack_id = pack.id.strip_prefix(INSTALL_PREFIX).unwrap().to_string();
        let mut setup =
            crate::split_setup::Setup::new(2, pgl_core::split::Layout::TopBottom, true, &pack.id);
        setup.starting = true;
        s.split_setup = Some(setup);
        s.split_installing = Some(crate::backend::SplitRequest {
            layout: pgl_core::split::Layout::TopBottom,
            outer: (1280, 800),
            players: vec![crate::backend::SplitPlayer {
                uuid: "1".into(),
                instance: pack.id.clone(),
                pad_nodes: Vec::new(),
                keyboard_mouse: true,
                kbm_nodes: Vec::new(),
                guest: false,
                pad_hint: None,
            }],
            world: crate::backend::SplitWorld::Menu,
            lan: false,
        });
        assert!(s.split_install_next().is_empty());
        let asked = s.library.take_requests();
        let install = asked
            .iter()
            .find(|r| matches!(r, library::Request::Act(library::Act::NewPackInstance { pack }) if pack.id == pack_id))
            .cloned()
            .unwrap_or_else(|| panic!("no install asked: {asked:?}"));
        // Its answer asks for the games again; the list naming the made game starts the session with its id.
        let mut cmds = feed(&mut s, install);
        for _ in 0..3 {
            let next = s.library.take_requests();
            if next.is_empty() {
                break;
            }
            for r in next {
                cmds.extend(feed(&mut s, r));
            }
        }
        let Some(Cmd::SplitStart(req)) = cmds.iter().find(|c| matches!(c, Cmd::SplitStart(_)))
        else {
            panic!("no SplitStart: {cmds:?}");
        };
        assert!(
            !req.players[0].instance.starts_with(INSTALL_PREFIX),
            "{req:?}"
        );
        let made = s.library.instance_of(&req.players[0].instance).unwrap();
        assert_eq!(made.pack.as_deref(), Some(pack_id.as_str()));
        assert!(s.split_running && s.split_installing.is_none());
        // A setup that went while its pack installed starts nothing when the games list comes.
        let mut gone = AppState::new(&AppSettings::default());
        let mut waiting = req.clone();
        waiting.players[0].instance = format!("{INSTALL_PREFIX}{pack_id}");
        gone.split_installing = Some(waiting);
        assert!(gone.split_install_next().is_empty());
        assert!(gone.split_installing.is_none());
    }

    /// Follow-up batch 1: player 1 as an account that is not the device's primary lists its own worlds of player 1's
    /// game (read for it), the primary's never.
    #[test]
    fn split_player_one_who_is_not_the_primary_lists_its_own_worlds() {
        use crate::split_setup::{Card, Phase, Setup, Who, WorldEntry};
        let mut s = AppState::new(&AppSettings::default());
        let acc = |name: &str, uuid: &str| PlayerSummary {
            name: name.into(),
            uuid: uuid.into(),
            needs_sign_in: false,
        };
        s.accounts = vec![acc("Ola", "u-1"), acc("Kuba", "u-2")];
        let mut setup = Setup::new(2, pgl_core::split::Layout::TopBottom, true, "main");
        setup.cards.push(Card {
            who: Who::Keyboard,
            phase: Phase::Ready { focus: 0 },
            pick: Some("u-2".into()),
            port: None,
            error: None,
            pack: None,
            preparing: false,
            mouse: None,
        });
        let world = crate::library::World {
            id: "Kuby".into(),
            name: "Świat Kuby".into(),
            mode: crate::library::GameMode::Survival,
            last_played_days: Some(1),
            size_mb: 1,
            minecraft: "26.3".into(),
            linked: false,
            storage: Some(19133),
        };
        s.library.split_player_worlds("main", "u-2");
        let asked = s.library.take_requests();
        assert!(
            matches!(&asked[..], [crate::library::Request::PlayerWorlds { uuid, .. }] if uuid == "u-2"),
            "{asked:?}"
        );
        s.library.on_event(
            crate::library::Event::PlayerWorlds {
                instance: "main".into(),
                uuid: "u-2".into(),
                result: Ok(vec![world]),
            },
            None,
            ids::BACK,
        );
        let worlds = s.split_worlds_of(&setup);
        assert!(
            worlds.contains(&WorldEntry::World {
                folder: "Kuby".into(),
                name: "Świat Kuby".into()
            }),
            "{worlds:?}"
        );
        // Asked once per game and account.
        s.library.split_player_worlds("main", "u-2");
        assert!(s.library.take_requests().is_empty());
    }

    /// Follow-up batch 1: a desktop start beside a running Steam suggests a start through Steam (with whether our
    /// shortcut is there) until a pad is heard; never by Steam, in gaming mode or without Steam.
    #[test]
    fn a_desktop_start_beside_steam_suggests_steam_until_a_pad_is_heard() {
        let mut s = desktop_start(false);
        assert_eq!(s.steam_pad_hint(), None, "Steam not running");
        s.steam_desktop_running = true;
        assert_eq!(
            s.steam_pad_hint().as_deref(),
            Some(
                "Uruchom launcher przez Steam, żeby działał pad · dodaj go: Ustawienia → Dodaj do Steam"
            )
        );
        let mut added = desktop_start(true);
        added.steam_desktop_running = true;
        assert!(
            added
                .steam_pad_hint()
                .unwrap()
                .ends_with("skrót jest już w\u{a0}Steam")
        );
        let mut gaming = added.clone();
        gaming.gaming_mode = true;
        assert_eq!(gaming.steam_pad_hint(), None);
        let mut by_steam = added.clone();
        by_steam.steam_start = SteamStart::BySteam;
        assert_eq!(by_steam.steam_pad_hint(), None);
        s.update(Msg::Pad(PadEvent::Nav(NavInput::Move(Dir::Down))));
        assert_eq!(s.steam_pad_hint(), None, "a pad was heard");
    }

    /// Follow-up batch 2: „Nie pokazuj więcej” beside the Steam hint puts it away and saves that in launcher.toml;
    /// a start with that setting never shows it. While shown, the button is Home's focus row in the slider's place.
    #[test]
    fn the_steam_hint_can_be_put_away_for_good() {
        let mut s = desktop_start(true);
        s.steam_desktop_running = true;
        assert!(s.steam_hint_shown());
        let rows = s.rows_for(Screen::Home);
        assert_eq!(rows.last(), Some(&vec![ids::STEAM_HINT_HIDE]), "{rows:?}");
        for _ in 0..rows.len() {
            s.update(Msg::Nav(NavInput::Move(Dir::Down)));
        }
        assert_eq!(s.focus.current(), ids::STEAM_HINT_HIDE);
        let mut pad = s.clone();
        let cmds = s.update(Msg::Nav(NavInput::Accept));
        assert!(
            matches!(&cmds[..], [Cmd::SaveSettings(set)] if set.steam_pad_hint_hidden),
            "{cmds:?}"
        );
        assert_eq!(s.steam_pad_hint(), None);
        assert!(
            !s.rows_for(Screen::Home)
                .iter()
                .flatten()
                .any(|id| *id == ids::STEAM_HINT_HIDE)
        );
        let saved = AppSettings::parse(&s.settings().to_toml().unwrap());
        assert!(saved.steam_pad_hint_hidden);
        // The focus never stays on the button that went (by the press, or by a pad heard while on it).
        let home = |s: &AppState| s.rows_for(Screen::Home).concat();
        assert!(
            home(&s).contains(&s.focus.current()),
            "{:?}",
            s.focus.current()
        );
        pad.update(Msg::Pad(PadEvent::Nav(NavInput::Move(Dir::Left))));
        assert_eq!(pad.steam_pad_hint(), None);
        assert!(
            home(&pad).contains(&pad.focus.current()),
            "{:?}",
            pad.focus.current()
        );
        let mut again = AppState::new(&saved);
        again.steam_start = SteamStart::Desktop;
        again.steam_desktop_running = true;
        assert_eq!(again.steam_pad_hint(), None);
    }

    /// A fresh install's first start, its setup at its first step and the system's guess `guess`, started the way
    /// `steam` says (the app settles the steps once it knows).
    fn first_start_as(guess: Lang, steam: SteamStart, gaming: bool) -> AppState {
        let mut s = AppState::new(&AppSettings {
            lang: guess,
            first_start: Some(SetupStep::Language),
            ..Default::default()
        });
        s.steam_start = steam;
        s.gaming_mode = gaming;
        s.settle_first_start();
        s
    }

    /// install.sh added the launcher to Steam before its first start (`backend::steam_entry_exists`, asked by the app
    /// while the offer is open): the setup has no Steam step (Język, Konto: 1 and 2 of 2), the first save carries the
    /// offer as answered and the launcher as added, a setup saved at the Steam step resumes on the account, and a
    /// later desktop start opens no Steam offer over Home.
    #[test]
    fn a_steam_entry_from_the_installer_skips_the_steam_step_and_the_offer() {
        // A desktop start with these settings, after the app found our Steam entry.
        let found = |settings: AppSettings| {
            let mut s = AppState::new(&settings);
            s.steam_start = SteamStart::Desktop;
            assert!(s.offers_steam());
            s.steam_entry_found();
            assert!(!s.offers_steam());
            s.settle_first_start();
            s
        };
        let mut s = found(AppSettings {
            lang: Lang::Pl,
            first_start: Some(SetupStep::Language),
            ..Default::default()
        });
        assert_eq!(setup_at(&s), (SetupStep::Language, (1, 2)));
        assert_eq!(
            s.setup().unwrap().steps(),
            [SetupStep::Language, SetupStep::Account]
        );
        let cmds = s.update(Msg::Backend(BackendEvent::Home(ready())));
        assert_eq!((s.screen(), s.modal()), (Screen::FirstStart, None));
        let saved = saved_in(&cmds).expect("the unfinished setup saved");
        assert!(saved.steam_setup_done && saved.steam_added);
        s.focus_root_on(ids::LANG_PL);
        s.update(ACCEPT);
        assert_eq!(setup_at(&s), (SetupStep::Account, (2, 2)));
        // B goes back to the language, never to a Steam step.
        s.update(BACK);
        assert_eq!(setup_at(&s).0, SetupStep::Language);

        // Saved at the Steam step before install.sh ran again: resumed on the account.
        let s = found(AppSettings {
            lang: Lang::En,
            first_start: Some(SetupStep::Steam),
            ..Default::default()
        });
        assert_eq!(setup_at(&s), (SetupStep::Account, (2, 2)));

        // A later desktop start whose offer was never answered: no offer over Home.
        let mut s = found(AppSettings {
            lang: Lang::Pl,
            ..Default::default()
        });
        s.update(Msg::Backend(BackendEvent::Home(ready())));
        assert_eq!((s.screen(), s.modal()), (Screen::Home, None));
        assert!(s.settings().steam_setup_done && s.settings().steam_added);
    }

    /// A fresh install's first start from the desktop: all three steps.
    fn first_start(guess: Lang) -> AppState {
        first_start_as(guess, SteamStart::Desktop, false)
    }

    /// The last settings `cmds` save.
    fn saved_in(cmds: &[Cmd]) -> Option<AppSettings> {
        cmds.iter().rev().find_map(|c| match c {
            Cmd::SaveSettings(a) => Some(a.clone()),
            _ => None,
        })
    }

    /// Where the setup stands: its step and „Krok n z m”.
    fn setup_at(s: &AppState) -> (SetupStep, (usize, usize)) {
        let setup = s.setup().expect("the setup");
        (setup.at, setup.position())
    }

    /// The first start of a fresh install from the desktop: one setup screen of three steps before anything else.
    /// The language: its guess focused, Left and Right between the two, B going nowhere; the choice speaks at once and
    /// goes on to Steam, saved (the language never asked again). Steam: the offer's three answers, „Dodaj” focused, B
    /// back to the language (its choice changeable there). The furthest step reached is saved at each step, and from
    /// the backend's first word on, before it makes the default game. No Steam message ever opens over or after it.
    #[test]
    fn a_fresh_install_walks_the_setup_language_then_steam_then_account() {
        let mut s = first_start(Lang::En);
        assert_eq!(s.screen(), Screen::FirstStart);
        assert_eq!(setup_at(&s), (SetupStep::Language, (1, 3)));
        assert_eq!(s.lang, Lang::En);
        assert_eq!(s.focus.current(), ids::LANG_EN);
        assert_eq!(first_start(Lang::Pl).focus.current(), ids::LANG_PL);
        // The backend's first word: no Steam offer over the setup; the setup saved as unfinished at once.
        let cmds = s.update(Msg::Backend(BackendEvent::Home(ready())));
        assert_eq!((s.screen(), s.modal()), (Screen::FirstStart, None));
        let pending = saved_in(&cmds).expect("the unfinished setup saved");
        assert_eq!(pending.first_start, Some(SetupStep::Language));
        assert!(!pending.lang_chosen());
        // B does nothing on the first step; Left moves to „Polski”, A chooses it: Polish at once, on to Steam.
        assert_eq!(s.update(BACK), []);
        assert_eq!(setup_at(&s).0, SetupStep::Language);
        s.update(mv(Dir::Left));
        assert_eq!(s.focus.current(), ids::LANG_PL);
        assert_eq!(s.accept_hint(ids::LANG_PL), Some(Str::Select));
        let cmds = s.update(ACCEPT);
        assert_eq!(s.lang, Lang::Pl);
        assert_eq!((s.screen(), s.modal()), (Screen::FirstStart, None));
        assert_eq!(setup_at(&s), (SetupStep::Steam, (2, 3)));
        assert_eq!(s.focus.current(), ids::SETUP_STEAM_ADD);
        assert_eq!(
            s.setup_buttons(),
            [
                ids::BACK,
                ids::SETUP_STEAM_ADD,
                ids::SETUP_STEAM_LATER,
                ids::SETUP_STEAM_NEVER
            ]
        );
        let saved = saved_in(&cmds).expect("the language saved");
        assert_eq!(
            (saved.lang, saved.first_start),
            (Lang::Pl, Some(SetupStep::Steam))
        );
        assert!(saved.lang_chosen());
        // B: the language again, its choice focused; English chosen instead, the setup speaks it, back on Steam.
        s.update(BACK);
        assert_eq!(setup_at(&s), (SetupStep::Language, (1, 3)));
        assert_eq!(s.focus.current(), ids::LANG_PL);
        let cmds = s.update(Msg::Pointer {
            id: ids::LANG_EN,
            click: true,
        });
        assert_eq!((s.lang, setup_at(&s).0), (Lang::En, SetupStep::Steam));
        let saved = saved_in(&cmds).expect("the new language saved");
        assert_eq!(
            (saved.lang, saved.first_start),
            (Lang::En, Some(SetupStep::Steam))
        );
        // „Później”: on to the account, its sign-in focused; the offer stays unanswered (asked again at a later
        // start, as the message's own „Później”).
        s.focus_root_on(ids::SETUP_STEAM_LATER);
        let cmds = s.update(ACCEPT);
        assert_eq!(setup_at(&s), (SetupStep::Account, (3, 3)));
        assert_eq!(s.focus.current(), ids::SETUP_SIGN_IN);
        assert_eq!(
            s.setup_buttons(),
            [ids::BACK, ids::SETUP_SIGN_IN, ids::SETUP_SKIP]
        );
        let saved = saved_in(&cmds).expect("the step reached saved");
        assert_eq!(saved.first_start, Some(SetupStep::Account));
        assert!(!saved.steam_setup_done);
        // B back to Steam; „Nie pytaj ponownie” there: answered for good, on to the account; the Steam step stays
        // one of the three (B shows it again).
        s.update(BACK);
        assert_eq!(setup_at(&s), (SetupStep::Steam, (2, 3)));
        s.focus_root_on(ids::SETUP_STEAM_NEVER);
        let cmds = s.update(ACCEPT);
        assert_eq!(setup_at(&s), (SetupStep::Account, (3, 3)));
        assert!(saved_in(&cmds).is_some_and(|a| a.steam_setup_done));
        s.update(BACK);
        assert_eq!(setup_at(&s), (SetupStep::Steam, (2, 3)));
        s.update(Msg::Pointer {
            id: ids::SETUP_STEAM_LATER,
            click: true,
        });
        assert_eq!(setup_at(&s).0, SetupStep::Account);
        // „Pomiń – zaloguję się później”: Home's Graj, the setup saved as finished, no Steam message.
        let cmds = s.update(Msg::Pointer {
            id: ids::SETUP_SKIP,
            click: true,
        });
        assert_eq!((s.screen(), s.modal()), (Screen::Home, None));
        assert_eq!(s.home_tab, HomeTab::Play);
        assert!(s.setup().is_none());
        let saved = saved_in(&cmds).expect("the end saved");
        assert_eq!(saved.first_start, None);
        assert_eq!(saved.lang, Lang::En);
        // Saved: the next start never shows it; a desktop start gets today's Steam behaviour (here: answered).
        let mut next = AppState::new(&saved);
        assert_eq!(next.screen(), Screen::Home);
        next.steam_start = SteamStart::Desktop;
        next.update(Msg::Backend(BackendEvent::Home(ready())));
        assert_eq!(next.modal(), None);
    }

    /// „Później” in the setup is the message's „Później”: no message in this run, the offer made again at the next
    /// desktop start (an existing install's behaviour from then on).
    #[test]
    fn steam_later_in_the_setup_asks_again_at_the_next_start() {
        let mut s = first_start(Lang::Pl);
        s.update(Msg::Backend(BackendEvent::Home(ready())));
        s.update(ACCEPT);
        s.focus_root_on(ids::SETUP_STEAM_LATER);
        s.update(ACCEPT);
        let cmds = s.update(Msg::Pointer {
            id: ids::SETUP_SKIP,
            click: true,
        });
        assert_eq!(s.modal(), None);
        let saved = saved_in(&cmds).unwrap();
        assert!(!saved.steam_setup_done);
        let mut next = AppState::new(&saved);
        next.steam_start = SteamStart::Desktop;
        next.update(Msg::Backend(BackendEvent::Home(ready())));
        assert_eq!(next.modal(), Some(&Modal::OfferSteam));
    }

    /// „Dodaj” on the Steam step: the step is passed, Steam's screen shows the adding over the setup, and its way back
    /// lands on the account step. Where Steam is the last step (an account already signed in), the setup ends first
    /// and Steam's screen opens over Home.
    #[test]
    fn steam_add_in_the_setup_shows_the_steam_screen_then_the_next_step() {
        let mut s = first_start(Lang::Pl);
        s.update(Msg::Backend(BackendEvent::Home(ready())));
        s.update(ACCEPT);
        assert_eq!(s.focus.current(), ids::SETUP_STEAM_ADD);
        let cmds = s.update(ACCEPT);
        assert!(
            cmds.contains(&Cmd::SteamApply { restart: false }),
            "{cmds:?}"
        );
        assert_eq!(s.screens, [Screen::Home, Screen::FirstStart, Screen::Steam]);
        assert_eq!(setup_at(&s).0, SetupStep::Account);
        assert_eq!(
            saved_in(&cmds).and_then(|a| a.first_start),
            Some(SetupStep::Account)
        );
        s.update(BACK);
        assert_eq!(s.screen(), Screen::FirstStart);
        assert_eq!(setup_at(&s), (SetupStep::Account, (3, 3)));
        assert_eq!(s.focus.current(), ids::SETUP_SIGN_IN);
        assert_eq!(s.modal(), None);

        // An account already signed in (the backend says so at the start): two steps, Steam the last.
        let mut s = first_start(Lang::Pl);
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        s.update(Msg::Backend(BackendEvent::Home(ready())));
        assert_eq!(setup_at(&s), (SetupStep::Language, (1, 2)));
        s.update(ACCEPT);
        assert_eq!(setup_at(&s), (SetupStep::Steam, (2, 2)));
        let cmds = s.update(ACCEPT);
        assert!(cmds.contains(&Cmd::SteamApply { restart: false }));
        assert_eq!(s.screens, [Screen::Home, Screen::Steam]);
        assert!(s.setup().is_none());
        assert_eq!(saved_in(&cmds).unwrap().first_start, None);
        s.update(BACK);
        assert_eq!((s.screen(), s.modal()), (Screen::Home, None));
    }

    /// The account step signs in right there, with the sign-in screen's states and buttons (no sign-in screen over
    /// it): the code with the browser's and the copy button, B calling the sign-in off (the step's start again), a
    /// failure with its next step, „Pomiń” at every state. Signed in, the step says so and „Gotowe – Graj” ends the
    /// setup on Home's Graj.
    #[test]
    fn the_account_step_signs_in_in_place_and_ends_on_home() {
        let mut s = first_start(Lang::Pl);
        s.update(Msg::Backend(BackendEvent::Accounts(vec![])));
        s.update(Msg::Backend(BackendEvent::Home(JavaTile::NeedsLogin)));
        s.update(ACCEPT);
        s.focus_root_on(ids::SETUP_STEAM_LATER);
        s.update(ACCEPT);
        assert_eq!(s.focus.current(), ids::SETUP_SIGN_IN);
        let cmds = s.update(ACCEPT);
        assert_eq!(cmds, [Cmd::StartLogin]);
        assert_eq!(s.screens, [Screen::Home, Screen::FirstStart]);
        assert_eq!(s.login, LoginView::Starting);
        assert_eq!(s.setup_buttons(), [ids::BACK, ids::SETUP_SKIP]);
        // Waiting for the code: an A by mistake neither calls it off nor skips the sign-in.
        assert_eq!(s.focus.current(), ids::LOGIN_REST);
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.login, LoginView::Starting);
        s.update(Msg::Backend(code_event()));
        assert_eq!(
            s.setup_buttons(),
            [
                ids::BACK,
                ids::LOGIN_OPEN,
                ids::LOGIN_COPY_CODE,
                ids::SETUP_SKIP
            ]
        );
        assert_eq!(s.focus.current(), ids::LOGIN_OPEN);
        // The browser's button: the page and the code, as on the sign-in screen.
        s.update(ACCEPT);
        assert!(s.take_open_url().is_some());
        // B: the sign-in called off, the step's start again (still the account step).
        let cmds = s.update(BACK);
        assert_eq!(cmds, [Cmd::CancelLogin]);
        assert_eq!(s.login, LoginView::Idle);
        assert_eq!(setup_at(&s), (SetupStep::Account, (3, 3)));
        assert_eq!(s.focus.current(), ids::SETUP_SIGN_IN);
        // Again; a failure shows on the step, its next step focused; that step signs in anew.
        s.update(ACCEPT);
        s.update(Msg::Backend(BackendEvent::LoginFailed(Failure {
            kind: ErrorKind::Network,
            auth: None,
            service: Some(pgl_core::Service::SignIn),
        })));
        assert_eq!(s.screens, [Screen::Home, Screen::FirstStart]);
        assert_eq!(
            s.setup_buttons(),
            [ids::BACK, ids::LOGIN_STEP, ids::SETUP_SKIP]
        );
        assert_eq!(s.focus.current(), ids::LOGIN_STEP);
        assert_eq!(s.update(ACCEPT), [Cmd::StartLogin]);
        s.update(Msg::Backend(code_event()));
        // Signed in: no sign-in screen, no toast; the step says who, „Gotowe – Graj” focused; the backend's list
        // that follows keeps the step.
        s.update(Msg::Backend(BackendEvent::LoginDone(steve())));
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        assert_eq!(s.screens, [Screen::Home, Screen::FirstStart]);
        assert_eq!(s.toast, None);
        assert_eq!(setup_at(&s), (SetupStep::Account, (3, 3)));
        assert_eq!(
            s.setup().and_then(|x| x.signed_in.as_deref()),
            Some("Steve")
        );
        assert_eq!(s.setup_buttons(), [ids::BACK, ids::SETUP_DONE]);
        assert_eq!(s.focus.current(), ids::SETUP_DONE);
        let cmds = s.update(ACCEPT);
        assert_eq!((s.screen(), s.modal()), (Screen::Home, None));
        assert_eq!(s.home_tab, HomeTab::Play);
        assert_eq!(saved_in(&cmds).unwrap().first_start, None);

        // „Pomiń” while a code is shown: the sign-in called off with the setup's end.
        let mut s = first_start(Lang::En);
        s.update(Msg::Backend(BackendEvent::Accounts(vec![])));
        s.update(ACCEPT);
        s.focus_root_on(ids::SETUP_STEAM_LATER);
        s.update(ACCEPT);
        s.update(ACCEPT);
        s.update(Msg::Backend(code_event()));
        let cmds = s.update(Msg::Pointer {
            id: ids::SETUP_SKIP,
            click: true,
        });
        assert_eq!(cmds.first(), Some(&Cmd::CancelLogin));
        assert_eq!(s.login, LoginView::Idle);
        assert_eq!(s.screen(), Screen::Home);
        assert_eq!(saved_in(&cmds).unwrap().first_start, None);
    }

    /// A sign-in code, as the backend sends it.
    fn code_event() -> BackendEvent {
        BackendEvent::DeviceCode {
            uri: "https://www.microsoft.com/link".into(),
            user_code: "ABCD-EFGH".into(),
            qr: pgl_core::qr_matrix("https://www.microsoft.com/link").unwrap(),
            expires_at: Instant::now() + Duration::from_secs(900),
        }
    }

    /// Steps not needed are not shown, and „Krok n z m” counts only those shown: no Steam step started by Steam
    /// (its pictures refreshed at the first word, as always), in its gaming mode, without Steam (Windows), or with
    /// the offer answered; no account step for a build with its own player.
    #[test]
    fn steps_not_needed_are_not_shown_and_not_counted() {
        for (steam, gaming) in [
            (SteamStart::BySteam, false),
            (SteamStart::Desktop, true),
            (SteamStart::Unknown, false),
        ] {
            let mut s = first_start_as(Lang::Pl, steam, gaming);
            assert_eq!(setup_at(&s), (SetupStep::Language, (1, 2)), "{steam:?}");
            let cmds = s.update(Msg::Backend(BackendEvent::Home(ready())));
            assert_eq!(
                cmds.contains(&Cmd::SteamArtworkOnly),
                steam == SteamStart::BySteam,
                "{steam:?}: {cmds:?}"
            );
            s.update(ACCEPT);
            assert_eq!(setup_at(&s), (SetupStep::Account, (2, 2)), "{steam:?}");
            s.update(BACK);
            assert_eq!(setup_at(&s).0, SetupStep::Language, "{steam:?}");
        }
        let mut answered = AppState::new(&AppSettings {
            first_start: Some(SetupStep::Language),
            steam_setup_done: true,
            ..Default::default()
        });
        answered.steam_start = SteamStart::Desktop;
        answered.settle_first_start();
        assert_eq!(setup_at(&answered), (SetupStep::Language, (1, 2)));
        // The dev build's own player: the language alone, its choice the end.
        let mut fixed = AppState::new(&AppSettings {
            first_start: Some(SetupStep::Language),
            ..Default::default()
        });
        fixed.fixed_player = true;
        fixed.steam_start = SteamStart::BySteam;
        fixed.settle_first_start();
        assert_eq!(setup_at(&fixed), (SetupStep::Language, (1, 1)));
        let cmds = fixed.update(ACCEPT);
        assert_eq!(fixed.screen(), Screen::Home);
        assert_eq!(saved_in(&cmds).unwrap().first_start, None);
    }

    /// A quit during the setup resumes at the furthest step reached: the language not asked again (but there to go
    /// back to), a step this start does not show skipped to the next, an account signed in meanwhile ending it.
    #[test]
    fn a_setup_left_mid_way_resumes_at_its_first_unfinished_step() {
        let resumed = |at: SetupStep, steam: SteamStart| {
            let mut s = AppState::new(&AppSettings {
                lang: Lang::En,
                first_start: Some(at),
                ..Default::default()
            });
            s.steam_start = steam;
            s.settle_first_start();
            s
        };
        let mut s = resumed(SetupStep::Account, SteamStart::Desktop);
        assert_eq!(s.screen(), Screen::FirstStart);
        assert_eq!(setup_at(&s), (SetupStep::Account, (3, 3)));
        assert_eq!((s.lang, s.focus.current()), (Lang::En, ids::SETUP_SIGN_IN));
        s.update(BACK);
        s.update(BACK);
        assert_eq!(setup_at(&s).0, SetupStep::Language);
        // Gone back and left again: still the furthest step.
        assert_eq!(s.settings().first_start, Some(SetupStep::Account));
        let s = resumed(SetupStep::Steam, SteamStart::Desktop);
        assert_eq!(setup_at(&s), (SetupStep::Steam, (2, 3)));
        // Started by Steam this time: no Steam step, so the account.
        let s = resumed(SetupStep::Steam, SteamStart::BySteam);
        assert_eq!(setup_at(&s), (SetupStep::Account, (2, 2)));
        // Signed in before the quit: the backend's accounts end the setup on the account step.
        let mut s = resumed(SetupStep::Account, SteamStart::Desktop);
        let cmds = s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        assert_eq!(s.screen(), Screen::Home);
        assert_eq!(saved_in(&cmds).unwrap().first_start, None);
        // An account that must sign in again counts as nobody signed in.
        let mut s = resumed(SetupStep::Account, SteamStart::Desktop);
        let stale = PlayerSummary {
            needs_sign_in: true,
            ..steve()
        };
        s.update(Msg::Backend(BackendEvent::Accounts(vec![stale])));
        assert_eq!(setup_at(&s), (SetupStep::Account, (3, 3)));
    }

    /// A fresh first start where VR can run (`vr_possible`), from the desktop or in gaming mode.
    fn first_start_vr(steam: SteamStart, gaming: bool) -> AppState {
        let mut s = first_start_as(Lang::Pl, steam, gaming);
        s.vr_possible = true;
        s.settle_first_start();
        s
    }

    /// The VR step shows only where VR can run (an OpenVR runtime found: `vr_possible`), between Steam and the
    /// account, and „Krok n z m” counts it there only: a start without VR (the Deck, most PCs) keeps its steps and
    /// count. Its switch stands on a row above Wstecz / Dalej / Pomiń, Dalej focused; a quit on it resumes there,
    /// and where VR is gone since, on the account.
    #[test]
    fn the_vr_step_shows_only_where_vr_can_run_and_is_counted() {
        // No VR: today's three steps, never the VR step.
        let mut s = first_start(Lang::Pl);
        assert!(!s.vr_possible);
        assert_eq!(setup_at(&s), (SetupStep::Language, (1, 3)));
        s.update(ACCEPT);
        s.update(Msg::Pointer {
            id: ids::SETUP_STEAM_LATER,
            click: true,
        });
        assert_eq!(setup_at(&s), (SetupStep::Account, (3, 3)));
        // VR here: Język → Steam → VR → Konto.
        let mut s = first_start_vr(SteamStart::Desktop, false);
        assert_eq!(setup_at(&s), (SetupStep::Language, (1, 4)));
        s.update(ACCEPT);
        assert_eq!(setup_at(&s), (SetupStep::Steam, (2, 4)));
        let cmds = s.update(Msg::Pointer {
            id: ids::SETUP_STEAM_LATER,
            click: true,
        });
        assert_eq!(setup_at(&s), (SetupStep::Vr, (3, 4)));
        assert_eq!(saved_in(&cmds).unwrap().first_start, Some(SetupStep::Vr));
        assert_eq!(
            s.rows_for(Screen::FirstStart),
            [
                vec![library::ids::VR_SUPPORT],
                vec![ids::BACK, ids::SETUP_NEXT, ids::SETUP_VR_SKIP]
            ]
        );
        assert_eq!(
            s.setup_buttons(),
            [ids::BACK, ids::SETUP_NEXT, ids::SETUP_VR_SKIP]
        );
        assert_eq!(s.focus.current(), ids::SETUP_NEXT);
        s.update(mv(Dir::Up));
        assert_eq!(s.focus.current(), library::ids::VR_SUPPORT);
        assert_eq!(
            s.accept_hint(library::ids::VR_SUPPORT),
            Some(Str::LibTurnOn)
        );
        s.update(mv(Dir::Down));
        // Dalej with the switch untouched: VR stays off, on to the account.
        let cmds = s.update(ACCEPT);
        assert_eq!(setup_at(&s), (SetupStep::Account, (4, 4)));
        assert!(!saved_in(&cmds).unwrap().vr);
        s.update(BACK);
        assert_eq!(setup_at(&s), (SetupStep::Vr, (3, 4)));
        s.update(BACK);
        assert_eq!(setup_at(&s), (SetupStep::Steam, (2, 4)));
        // Gaming mode with VR (the Steam Frame): Język → VR → Konto.
        let mut s = first_start_vr(SteamStart::BySteam, true);
        assert_eq!(setup_at(&s), (SetupStep::Language, (1, 3)));
        s.update(ACCEPT);
        assert_eq!(setup_at(&s), (SetupStep::Vr, (2, 3)));
        // A quit on the VR step: back on it; VR gone since: the account.
        let resumed = |vr: bool| {
            let mut s = AppState::new(&AppSettings {
                first_start: Some(SetupStep::Vr),
                ..Default::default()
            });
            s.steam_start = SteamStart::Desktop;
            s.vr_possible = vr;
            s.settle_first_start();
            s
        };
        assert_eq!(setup_at(&resumed(true)), (SetupStep::Vr, (3, 4)));
        assert_eq!(setup_at(&resumed(false)), (SetupStep::Account, (3, 3)));
        assert_eq!(
            AppSettings::default().first_start.map(SetupStep::code),
            None,
            "an existing install never starts one"
        );
    }

    /// The setup at its VR step with the Library's packs and `games` listed, VR possible (the probe finds SteamVR)
    /// and `favourite` the set game.
    fn on_vr_step(games: Vec<library::Instance>, favourite: Option<&str>) -> AppState {
        let mut s = first_start_vr(SteamStart::Desktop, false);
        s.library.vr_probe = library::VrProbe(|| true);
        s.library.favourite = favourite.map(String::from);
        s.update(Msg::Library(library::Event::Packs(library::packs::ready())));
        s.update(Msg::Library(library::Event::Instances(Ok(games))));
        s.update(ACCEPT);
        s.update(Msg::Pointer {
            id: ids::SETUP_STEAM_LATER,
            click: true,
        });
        assert_eq!(setup_at(&s).0, SetupStep::Vr);
        s.take_library_requests();
        s
    }

    /// The games of the sample services plus the VR pack's installed game `vr-game`.
    fn games_with_vr() -> Vec<library::Instance> {
        let mut list = library::fake::instances();
        let mut vr = list[0].clone();
        vr.id = "vr-game".into();
        vr.pack = Some("vr".into());
        vr.follows = None;
        list.push(vr);
        list
    }

    /// Biblioteka with one VR pack under Polecamy: the games' heading stands a line lower with its buttons at the
    /// right, so Right from the VR tile's „Edytuj” reaches „Stwórz własną grę” and Left comes back. A full row
    /// above the heading (no VR section: Polecamy's three tiles) has nothing to its right.
    #[test]
    fn right_from_a_short_vr_row_reaches_the_games_heading_buttons() {
        let click = |id| Msg::Pointer { id, click: true };
        for vr in [true, false] {
            let mut s = with_tile(ready());
            s.library.vr_probe = library::VrProbe(if vr { || true } else { || false });
            s.update(click(ids::SETTINGS));
            s.update(click(library::ids::VR_SUPPORT));
            s.update(click(ids::BACK));
            s.update(click(ids::home_tab(HomeTab::Library.index())));
            s.update(Msg::Library(library::Event::Packs(library::packs::ready())));
            s.update(Msg::Library(library::Event::Instances(Ok(
                library::fake::instances(),
            ))));
            let rows = s.focus.top().rows().to_vec();
            let head = (rows.iter())
                .position(|r| r[0] == library::ids::NEW_GAME)
                .expect("the heading's row");
            let above = rows[head - 1].clone();
            let end = *above.last().unwrap();
            assert_eq!(end.name, library::ids::tile_edit(0).name);
            assert_eq!(above.len() < 2 * library::TILES_PER_ROW, vr, "{above:?}");
            assert!(s.focus.top_mut().set(end));
            s.update(mv(Dir::Right));
            if vr {
                assert_eq!(s.focus.current(), library::ids::NEW_GAME);
                s.update(mv(Dir::Left));
                assert_eq!(s.focus.current(), end);
                // Down is as before (the item under the one left), and the heading's row walks as a row.
                s.update(mv(Dir::Down));
                assert_eq!(s.focus.current(), library::ids::ADD_GAME);
                s.update(mv(Dir::Left));
                assert_eq!(s.focus.current(), library::ids::NEW_GAME);
                s.update(mv(Dir::Right));
                assert_eq!(s.focus.current(), library::ids::ADD_GAME);
            } else {
                assert_eq!(s.focus.current(), end, "a full row: nothing to its right");
                assert!(s.focus.top_mut().set(library::ids::NEW_GAME));
                s.update(mv(Dir::Left));
                assert_eq!(s.focus.current(), library::ids::NEW_GAME);
            }
        }
    }

    /// The VR step's switch is Ustawienia's „Wsparcie VR” (the same setting saved, the Library's VR section with it),
    /// and switching it on there is the player's act that sets the VR pack's game as the one Graj starts: installed,
    /// at once; off again, the game set before is back. Pomiń leaves VR as it was before the step.
    #[test]
    fn the_vr_steps_switch_is_ustawienias_and_sets_the_vr_pack_as_the_game() {
        let mut s = on_vr_step(games_with_vr(), Some("main"));
        assert!(
            s.library.instance_of("vr-game").is_none(),
            "hidden with VR off"
        );
        let cmds = s.update(Msg::Pointer {
            id: library::ids::VR_SUPPORT,
            click: true,
        });
        let saved = saved_in(&cmds).unwrap();
        assert!(saved.vr && s.library.vr_support && s.library.vr_runtime);
        assert_eq!(saved.favourite.as_deref(), Some("vr-game"));
        assert_eq!(s.library.favourite.as_deref(), Some("vr-game"));
        assert!(
            s.library.instance_of("vr-game").is_some(),
            "the VR section shows it"
        );
        assert_eq!(setup_at(&s).0, SetupStep::Vr, "a switch, it does not go on");
        assert!(s.toast.is_none(), "no toast over the setup");
        assert_eq!(
            s.accept_hint(library::ids::VR_SUPPORT),
            Some(Str::LibTurnOff)
        );
        assert!(s.take_library_requests().iter().all(|r| !matches!(
            r,
            library::Request::Act(library::Act::NewPackInstance { .. })
        )));
        // Off again: the game set before is back, saved.
        let cmds = s.update(Msg::Pointer {
            id: library::ids::VR_SUPPORT,
            click: true,
        });
        let saved = saved_in(&cmds).unwrap();
        assert!(!saved.vr && !s.library.vr_support);
        assert_eq!(saved.favourite.as_deref(), Some("main"));
        // On, then Pomiń: VR as before the step (off), the set game back, on to the account.
        s.update(Msg::Pointer {
            id: library::ids::VR_SUPPORT,
            click: true,
        });
        let cmds = s.update(Msg::Pointer {
            id: ids::SETUP_VR_SKIP,
            click: true,
        });
        assert_eq!(setup_at(&s).0, SetupStep::Account);
        let saved = saved_in(&cmds).unwrap();
        assert!(!saved.vr);
        assert_eq!(saved.favourite.as_deref(), Some("main"));
        // On, then Dalej: kept, on to the account, still the VR game at the setup's end.
        s.update(BACK);
        s.update(Msg::Pointer {
            id: library::ids::VR_SUPPORT,
            click: true,
        });
        s.update(Msg::Pointer {
            id: ids::SETUP_NEXT,
            click: true,
        });
        let cmds = s.update(Msg::Pointer {
            id: ids::SETUP_SKIP,
            click: true,
        });
        let saved = saved_in(&cmds).unwrap();
        assert_eq!(s.screen(), Screen::Home);
        assert!(saved.vr && saved.first_start.is_none());
        assert_eq!(saved.favourite.as_deref(), Some("vr-game"));
        // No game set before (a fresh install): off again leaves none.
        let mut s = on_vr_step(games_with_vr(), None);
        s.update(Msg::Pointer {
            id: library::ids::VR_SUPPORT,
            click: true,
        });
        assert_eq!(s.library.favourite.as_deref(), Some("vr-game"));
        let cmds = s.update(Msg::Pointer {
            id: library::ids::VR_SUPPORT,
            click: true,
        });
        assert_eq!(saved_in(&cmds).unwrap().favourite, None);
    }

    /// The VR pack not installed yet: switched on in the VR step, it installs (as „Ustaw” on its tile installs it)
    /// once someone is signed in – the VR step comes before the account step and nothing installs signed out – and is
    /// the set game as soon as it is listed. Switched off before that, the game set before stays and nothing installs.
    #[test]
    fn the_vr_step_installs_the_vr_pack_after_the_sign_in_and_sets_it_once_listed() {
        let installs = |s: &mut AppState| {
            (s.take_library_requests().iter())
                .filter(|r| {
                    matches!(r, library::Request::Act(library::Act::NewPackInstance { pack }) if pack.id == "vr")
                })
                .count()
        };
        let vr = |s: &mut AppState| {
            s.update(Msg::Pointer {
                id: library::ids::VR_SUPPORT,
                click: true,
            })
        };
        let mut s = on_vr_step(library::fake::instances(), Some("main"));
        vr(&mut s);
        assert_eq!(installs(&mut s), 0, "installed signed out");
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        assert_eq!(installs(&mut s), 1, "not installed at the sign-in");
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        assert_eq!(installs(&mut s), 0, "installed twice");
        assert_eq!(
            s.library.favourite.as_deref(),
            Some("main"),
            "not listed yet"
        );
        let cmds = s.update(Msg::Library(library::Event::Instances(Ok(games_with_vr()))));
        assert_eq!(s.library.favourite.as_deref(), Some("vr-game"));
        assert_eq!(
            saved_in(&cmds).unwrap().favourite.as_deref(),
            Some("vr-game")
        );
        // Already signed in (a first start resumed after a sign-in): it installs at once.
        let mut s = on_vr_step(library::fake::instances(), Some("main"));
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        s.take_library_requests();
        vr(&mut s);
        assert_eq!(installs(&mut s), 1);
        // Off again before the sign-in: nothing installs then, and the earlier game stays set.
        let mut s = on_vr_step(library::fake::instances(), Some("main"));
        vr(&mut s);
        vr(&mut s);
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        assert_eq!(installs(&mut s), 0, "installed after VR went off");
        assert_eq!(s.library.favourite.as_deref(), Some("main"));
        // Off while it installs: the earlier game stays set once the VR game is listed.
        let mut s = on_vr_step(library::fake::instances(), Some("main"));
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        s.take_library_requests();
        vr(&mut s);
        assert_eq!(installs(&mut s), 1);
        vr(&mut s);
        s.update(Msg::Library(library::Event::Instances(Ok(games_with_vr()))));
        assert_eq!(s.library.favourite.as_deref(), Some("main"));
        assert!(s.library.made_current.is_none());
    }

    /// A quit between the VR step and the sign-in does not forget the VR pack: the wait is saved, and after a
    /// restart the pack installs once at the sign-in, whichever comes first, the account or the Library's lists
    /// (never dropped while the lists are not there, never installed beside its game already listed), and the wait
    /// is saved as over. Switched off in Ustawienia before the sign-in, nothing installs.
    #[test]
    fn the_vr_packs_wait_for_the_sign_in_survives_a_restart() {
        let installs = |cmds: &[library::Request]| {
            (cmds.iter())
                .filter(|r| {
                    matches!(r, library::Request::Act(library::Act::NewPackInstance { pack }) if pack.id == "vr")
                })
                .count()
        };
        let mut s = on_vr_step(library::fake::instances(), Some("main"));
        let cmds = s.update(Msg::Pointer {
            id: library::ids::VR_SUPPORT,
            click: true,
        });
        let saved = saved_in(&cmds).unwrap();
        assert!(saved.vr && saved.vr_pack_waits, "{saved:?}");
        // Through the file, as a quit and the next start read it.
        let saved = AppSettings::parse(&saved.to_toml().unwrap());
        assert!(saved.vr_pack_waits);
        let restarted = || {
            let mut s = AppState::new(&saved);
            s.steam_start = SteamStart::Desktop;
            s.vr_possible = true;
            s.settle_first_start();
            s.library.vr_probe = library::VrProbe(|| true);
            s.library.set_vr_support(true);
            s
        };
        let accounts = || Msg::Backend(BackendEvent::Accounts(vec![steve()]));
        let packs = || Msg::Library(library::Event::Packs(library::packs::ready()));
        let games = |list| Msg::Library(library::Event::Instances(Ok(list)));
        // The account first, the lists after it.
        let mut s = restarted();
        s.update(accounts());
        s.update(packs());
        assert_eq!(installs(&s.take_library_requests()), 0, "before the games");
        let cmds = s.update(games(library::fake::instances()));
        assert_eq!(installs(&s.take_library_requests()), 1, "not installed");
        assert!(
            !saved_in(&cmds).unwrap().vr_pack_waits,
            "the wait not saved as over"
        );
        s.update(accounts());
        assert_eq!(installs(&s.take_library_requests()), 0, "installed twice");
        // The lists first, the account after them.
        let mut s = restarted();
        s.update(packs());
        s.update(games(library::fake::instances()));
        s.take_library_requests();
        s.update(accounts());
        assert_eq!(installs(&s.take_library_requests()), 1, "not installed");
        // Its game already there: set as the game, nothing installed.
        let mut s = restarted();
        s.update(packs());
        s.update(games(games_with_vr()));
        s.take_library_requests();
        s.update(accounts());
        assert_eq!(installs(&s.take_library_requests()), 0);
        assert_eq!(s.library.favourite.as_deref(), Some("vr-game"));
        // VR switched off in Ustawienia before the sign-in: the wait is gone with it.
        let mut s = restarted();
        s.update(packs());
        s.update(games(library::fake::instances()));
        s.push(Screen::Settings);
        let cmds = s.activate(library::ids::VR_SUPPORT);
        assert!(!saved_in(&cmds).unwrap().vr_pack_waits);
        s.take_library_requests();
        s.update(accounts());
        assert_eq!(installs(&s.take_library_requests()), 0);
    }

    /// Ustawienia's „Wsparcie VR” keeps what it did before the VR step: the setting and the VR section, never the
    /// set game (only the first start's VR step sets it).
    #[test]
    fn ustawienias_vr_switch_never_moves_the_set_game() {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        s.library.vr_probe = library::VrProbe(|| true);
        s.library.favourite = Some("main".into());
        s.update(Msg::Library(library::Event::Packs(library::packs::ready())));
        s.update(Msg::Library(library::Event::Instances(Ok(
            library::fake::instances(),
        ))));
        s.push(Screen::Settings);
        s.take_library_requests();
        let cmds = s.activate(library::ids::VR_SUPPORT);
        let saved = saved_in(&cmds).unwrap();
        assert!(saved.vr);
        assert_eq!(saved.favourite.as_deref(), Some("main"));
        assert!(
            s.take_library_requests()
                .iter()
                .all(|r| !matches!(r, library::Request::Act(_)))
        );
    }

    /// Every install older than the setup, the rig's PGL_LANG and a finished setup never show it; an update's message
    /// waits for the setup's end instead of opening over it.
    #[test]
    fn existing_installs_and_the_rig_never_see_the_setup() {
        assert_eq!(state().screen(), Screen::Home);
        assert!(state().setup().is_none());
        let rig = AppSettings {
            first_start: Some(SetupStep::Steam),
            ..AppSettings::default()
        }
        .with_env_lang(|k| (k == crate::settings::LANG_ENV).then(|| "en".to_string()));
        let mut s = AppState::new(&rig);
        s.steam_start = SteamStart::Desktop;
        s.settle_first_start();
        assert_eq!((s.screen(), s.lang), (Screen::Home, Lang::En));
        // The update ready to restart: held under the setup, shown on Home after it.
        let mut s = first_start(Lang::Pl);
        s.update.prompt = Some(crate::update::Prompt::Ready);
        s.update(Msg::Backend(BackendEvent::Home(ready())));
        assert_eq!((s.screen(), s.modal()), (Screen::FirstStart, None));
        s.focus_root_on(ids::LANG_PL);
        s.update(ACCEPT);
        s.update(Msg::Pointer {
            id: ids::SETUP_STEAM_NEVER,
            click: true,
        });
        s.update(Msg::Pointer {
            id: ids::SETUP_SKIP,
            click: true,
        });
        assert_eq!(
            (s.screen(), s.modal()),
            (Screen::Home, Some(&Modal::UpdateReady))
        );
    }

    fn desktop_start(setup_done: bool) -> AppState {
        let mut s = AppState::new(&AppSettings {
            lang: Lang::Pl,
            steam_setup_done: setup_done,
            steam_added: setup_done,
            favourite: None,
            ..Default::default()
        });
        s.steam_start = SteamStart::Desktop;
        s.update(Msg::Backend(BackendEvent::Home(ready())));
        s
    }

    fn steam_account(id: &str, problem: Option<UserProblem>) -> SteamAccount {
        SteamAccount {
            report: UserReport {
                user_dir: std::path::PathBuf::from("/home/x/.local/share/Steam/userdata").join(id),
                appid: problem.is_none().then_some(3_805_000_649),
                created: problem.is_none(),
                problem,
            },
            name: None,
            duplicates: 0,
        }
    }

    fn outcome(accounts: Vec<SteamAccount>, flatpak: bool) -> SteamOutcome {
        SteamOutcome::Applied {
            accounts,
            flatpak,
            restarted: false,
            exe: std::path::PathBuf::from("/home/x/.local/share/playergency-launcher/bin/x"),
        }
    }

    fn applied(accounts: Vec<SteamAccount>, flatpak: bool) -> Msg {
        Msg::Backend(BackendEvent::Steam(outcome(accounts, flatpak)))
    }

    fn steam_msg(outcome: SteamOutcome) -> Msg {
        Msg::Backend(BackendEvent::Steam(outcome))
    }

    const ADD: Cmd = Cmd::SteamApply { restart: false };

    fn done_settings(added: bool) -> AppSettings {
        AppSettings {
            lang: Lang::Pl,
            steam_setup_done: true,
            steam_added: added,
            favourite: None,
            ..Default::default()
        }
    }

    #[test]
    fn steam_offer_never_ask_again_persists() {
        assert_eq!(
            (
                t(Lang::Pl, Str::SteamOfferNever),
                t(Lang::En, Str::SteamOfferNever)
            ),
            ("Nie pytaj ponownie", "Don’t ask again")
        );
        // Right twice from Dodaj, then A: the offer closes on Home and the answer is saved.
        let mut s = desktop_start(false);
        assert_eq!(s.modal(), Some(&Modal::OfferSteam));
        s.update(mv(Dir::Right));
        s.update(mv(Dir::Right));
        assert_eq!(s.focus.current(), ids::MODAL_ALT);
        let cmds = s.update(ACCEPT);
        assert_eq!((s.modal(), s.screen()), (None, Screen::Home));
        let saved = match &cmds[..] {
            [Cmd::SaveSettings(set)] => set.clone(),
            other => panic!("one save expected, got {other:?}"),
        };
        assert!(saved.steam_setup_done, "the offer counts as answered");
        assert!(!saved.steam_added, "nothing was added");

        // A restart reads the saved file: no offer, on any later desktop start.
        let back = AppSettings::parse(&saved.to_toml().unwrap());
        assert!(back.steam_setup_done && !back.steam_added);
        let mut again = AppState::new(&back);
        again.steam_start = SteamStart::Desktop;
        assert_eq!(again.update(Msg::Backend(BackendEvent::Home(ready()))), []);
        assert_eq!(again.modal(), None);

        // Ustawienia → Dodaj do Steam still adds, and the add is remembered.
        again.open(Screen::Settings);
        focus(&mut again, ids::OPEN_STEAM);
        assert_eq!(again.update(ACCEPT), []);
        assert_eq!(again.screen(), Screen::Steam);
        assert_eq!(again.focus.current(), ids::STEAM_ADD);
        assert_eq!(again.update(ACCEPT), [ADD]);
        assert!(matches!(
            &again.update(applied(vec![steam_account("1", None)], false))[..],
            [Cmd::SaveSettings(set)] if set.steam_added && set.steam_setup_done
        ));
    }

    #[test]
    fn first_start_offers_steam_once() {
        let mut s = desktop_start(false);
        assert_eq!(s.modal(), Some(&Modal::OfferSteam));
        assert_eq!(
            t(s.lang, Str::SteamOffer),
            "Dodać Playergency Launcher do Steam?"
        );
        assert_eq!(
            (t(s.lang, Str::Add), t(s.lang, Str::Later)),
            ("Dodaj", "Później")
        );
        // Dodaj first, focused; Później beside it, „Nie pytaj ponownie” last.
        assert_eq!(
            s.focus.top().rows(),
            [vec![ids::MODAL_YES, ids::MODAL_NO, ids::MODAL_ALT]]
        );
        assert_eq!(s.focus.current(), ids::MODAL_YES);

        // Później: nothing is sent and the flag stays, so the next start asks again; this
        // run does not, whatever the backend reports later.
        s.update(mv(Dir::Right));
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.modal(), None);
        assert!(!s.settings().steam_setup_done);
        assert_eq!(s.update(Msg::Backend(BackendEvent::Home(ready()))), []);
        assert_eq!(s.modal(), None);
        // B is "Później" too.
        let mut s = desktop_start(false);
        assert_eq!(s.update(BACK), []);
        assert_eq!((s.modal(), s.screen()), (None, Screen::Home));
        assert!(!s.settings().steam_setup_done);

        // Dodaj: the command, and the Steam screen says that it is at work; only the way
        // back is offered meanwhile.
        let mut s = desktop_start(false);
        assert_eq!(s.update(ACCEPT), [ADD]);
        assert_eq!((s.modal(), s.screen()), (None, Screen::Steam));
        assert_eq!(s.steam, SteamView::Working { closing: false });
        assert_eq!(s.focus.top().rows(), [vec![ids::BACK]]);
        assert!(
            !s.settings().steam_setup_done,
            "set by the answer, not the wish"
        );

        // Added before, in gaming mode, or not known how it was started: no offer.
        assert_eq!(desktop_start(true).modal(), None);
        let mut gaming = AppState::new(&AppSettings::default());
        gaming.steam_start = SteamStart::Desktop;
        gaming.gaming_mode = true;
        assert_eq!(gaming.update(Msg::Backend(BackendEvent::Home(ready()))), []);
        assert_eq!(gaming.modal(), None);
        assert_eq!(with_tile(ready()).modal(), None);
        // A start that opens another screen has asked for that screen.
        let mut diag = AppState::new(&AppSettings::default());
        diag.steam_start = SteamStart::Desktop;
        diag.open(Screen::Diagnostics);
        diag.update(Msg::Backend(BackendEvent::Home(ready())));
        assert_eq!(diag.modal(), None);
    }

    #[test]
    fn needs_restart_asks_then_restarts() {
        let mut s = desktop_start(false);
        assert_eq!(s.update(ACCEPT), [ADD]);
        let needs = steam_msg(SteamOutcome::NeedsRestart);
        assert_eq!(s.update(needs.clone()), []);
        assert_eq!(s.modal(), Some(&Modal::ConfirmSteamRestart));
        assert_eq!(s.steam, SteamView::Idle);
        // The verb first, as in the offer, but closing Steam interrupts what runs in it:
        // the focus starts on "Anuluj".
        assert_eq!(s.focus.top().rows(), [vec![ids::MODAL_YES, ids::MODAL_NO]]);
        assert_eq!(s.focus.current(), ids::MODAL_NO);
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!((s.modal(), &s.steam), (None, &SteamView::Idle));
        assert_eq!(s.focus.current(), ids::STEAM_ADD);

        // Asked again, "Zamknij Steam i dodaj": Steam may be closed.
        assert_eq!(s.update(ACCEPT), [ADD]);
        s.update(needs);
        s.update(mv(Dir::Left));
        assert_eq!(s.focus.current(), ids::MODAL_YES);
        assert_eq!(s.update(ACCEPT), [Cmd::SteamApply { restart: true }]);
        assert_eq!(s.modal(), None);
        assert_eq!(s.steam, SteamView::Working { closing: true });
        assert_eq!(s.focus.top().rows(), [vec![ids::BACK]]);

        // Steam did not close: its own page, nothing saved, "Spróbuj ponownie" focused.
        s.update(steam_msg(SteamOutcome::ShutdownTimedOut));
        assert_eq!(s.steam, SteamView::Done(SteamOutcome::ShutdownTimedOut));
        assert_eq!(
            s.focus.top().rows(),
            [vec![ids::STEAM_DONE, ids::STEAM_RETRY]]
        );
        assert_eq!(s.focus.current(), ids::STEAM_RETRY);
        assert!(!s.settings().steam_setup_done);
        assert_eq!(s.update(ACCEPT), [ADD]);
    }

    #[test]
    fn applied_marks_done_and_reports() {
        let mut s = desktop_start(false);
        assert_eq!(s.update(ACCEPT), [ADD]);
        let accounts = vec![
            steam_account("11111111", None),
            steam_account("22222222", Some(UserProblem::CorruptVdf("bad".into()))),
            steam_account(
                "33333333",
                Some(UserProblem::Io("/secret/path: denied".into())),
            ),
        ];
        // One account without a problem is enough: done, and saved.
        assert_eq!(
            s.update(applied(accounts.clone(), false)),
            [Cmd::SaveSettings(done_settings(true))]
        );
        assert_eq!(s.settings(), done_settings(true));
        let partial = outcome(accounts, false);
        assert_eq!(s.steam, SteamView::Done(partial.clone()));
        // A partial success says so plainly, and offers to try again first.
        assert_eq!(
            i18n::steam_headline(Lang::Pl, &partial),
            "Dodano na 1\u{a0}z\u{a0}3\u{a0}kont Steam"
        );
        assert_eq!(steam_tone(&partial), ToastKind::Warning);
        assert_eq!(
            s.focus.top().rows(),
            [vec![ids::STEAM_DONE, ids::STEAM_RETRY, ids::STEAM_DIAG]]
        );
        assert_eq!(s.focus.current(), ids::STEAM_RETRY);
        // The diagnostics open over it, and B comes back to the same answer.
        focus(&mut s, ids::STEAM_DIAG);
        s.update(ACCEPT);
        assert_eq!(s.screen(), Screen::Diagnostics);
        s.update(BACK);
        assert_eq!(
            (s.screen(), &s.steam),
            (Screen::Steam, &SteamView::Done(partial))
        );

        // Saved once: adding again does not save again; all added offers only "Gotowe",
        // which goes back to where the screen was opened from.
        focus(&mut s, ids::STEAM_RETRY);
        assert_eq!(s.update(ACCEPT), [ADD]);
        assert_eq!(
            s.update(applied(vec![steam_account("11111111", None)], false)),
            []
        );
        assert_eq!(s.focus.top().rows(), [vec![ids::STEAM_DONE]]);
        assert_eq!(
            steam_tone(&outcome(vec![steam_account("11111111", None)], false)),
            ToastKind::Info
        );
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(
            (s.screen(), s.steam.clone()),
            (Screen::Home, SteamView::Idle)
        );

        // No account without a problem: not done, the next start offers again.
        for accounts in [
            vec![],
            vec![steam_account("22222222", Some(UserProblem::Io("x".into())))],
        ] {
            let mut s = desktop_start(false);
            assert_eq!(s.update(ACCEPT), [ADD]);
            assert_eq!(s.update(applied(accounts.clone(), false)), []);
            assert!(!s.settings().steam_setup_done);
            let answer = outcome(accounts.clone(), false);
            if accounts.is_empty() {
                assert_eq!(
                    i18n::steam_headline(Lang::Pl, &answer),
                    t(Lang::Pl, Str::SteamNoAccountTitle)
                );
                // The text asks to sign in, then "Sprawdź ponownie": that comes first.
                assert_eq!(
                    s.focus.top().rows(),
                    [vec![ids::STEAM_DONE, ids::STEAM_RETRY]]
                );
            } else {
                assert_eq!(
                    i18n::steam_headline(Lang::Pl, &answer),
                    t(Lang::Pl, Str::SteamNothingAdded)
                );
                assert_eq!(steam_tone(&answer), ToastKind::Error);
            }
        }

        // An answer that arrives after the screen was left is a toast, and the screen is
        // clean when it is opened again.
        let mut s = desktop_start(false);
        assert_eq!(s.update(ACCEPT), [ADD]);
        s.update(BACK);
        assert_eq!(s.screen(), Screen::Home);
        assert_eq!(s.steam, SteamView::Working { closing: false });
        s.update(applied(vec![steam_account("11111111", None)], false));
        assert_eq!(
            s.toast.as_deref(),
            Some("Dodano launcher do Steam na 1\u{a0}koncie")
        );
        assert_eq!(s.steam, SteamView::Idle);
        assert!(s.settings().steam_setup_done);
    }

    #[test]
    fn launched_by_steam_refreshes_art_silently() {
        for setup_done in [false, true] {
            let mut s = AppState::new(&AppSettings {
                lang: Lang::Pl,
                steam_setup_done: setup_done,
                steam_added: setup_done,
                favourite: None,
                ..Default::default()
            });
            s.steam_start = SteamStart::BySteam;
            s.gaming_mode = true;
            assert_eq!(
                s.update(Msg::Backend(BackendEvent::Home(ready()))),
                [Cmd::SteamArtworkOnly]
            );
            assert_eq!((s.modal(), s.screen()), (None, Screen::Home));
            assert_eq!(s.toast, None);
            // Once a run: later reports of the tile send nothing.
            assert_eq!(s.update(Msg::Backend(BackendEvent::Home(ready()))), []);
            assert_eq!(s.settings().steam_setup_done, setup_done);
        }
    }

    #[test]
    fn settings_steam_entry_reruns_flow() {
        // Added before: nothing is offered at the start, and Settings still adds again.
        let mut s = desktop_start(true);
        assert_eq!(s.modal(), None);
        s.open(Screen::Settings);
        focus(&mut s, ids::OPEN_STEAM);
        assert_eq!(s.update(ACCEPT), []);
        assert_eq!(s.screen(), Screen::Steam);
        assert_eq!(s.rows_for(Screen::Steam), [vec![ids::BACK, ids::STEAM_ADD]]);
        assert_eq!(s.focus.current(), ids::STEAM_ADD);
        assert!(s.steam_added());
        assert_eq!(s.update(ACCEPT), [ADD]);
        assert_eq!(s.steam, SteamView::Working { closing: false });
        // Already done: the answer saves nothing new.
        assert_eq!(
            s.update(applied(vec![steam_account("11111111", None)], false)),
            []
        );
        assert!(matches!(s.steam, SteamView::Done(_)));
        // Leaving the screen forgets the report; B comes back to the row.
        s.update(BACK);
        assert_eq!(
            (s.screen(), s.focus.current()),
            (Screen::Settings, ids::OPEN_STEAM)
        );
        assert_eq!(s.steam, SteamView::Idle);

        // Where adding cannot work, "Dodaj" is not offered. On the desktop only "Gotowe"; without
        // Steam the text asks to install it and choose "Sprawdź ponownie", which comes first.
        for (answer, rows) in [
            (SteamOutcome::DesktopOnly, vec![ids::STEAM_DONE]),
            (
                SteamOutcome::NoSteam,
                vec![ids::STEAM_DONE, ids::STEAM_RETRY],
            ),
        ] {
            let mut s = desktop_start(true);
            s.open(Screen::Steam);
            assert_eq!(s.update(ACCEPT), [ADD]);
            assert_eq!(s.update(steam_msg(answer.clone())), []);
            assert_eq!(s.steam, SteamView::Done(answer));
            // „Gotowe” first (review item 18), the focus on what follows it.
            assert_eq!(s.focus.current(), *rows.get(1).unwrap_or(&rows[0]));
            assert_eq!(s.focus.top().rows(), [rows]);
        }

        // A failure (the launcher could not be copied) offers the same again.
        let mut s = desktop_start(true);
        s.open(Screen::Steam);
        assert_eq!(s.update(ACCEPT), [ADD]);
        s.update(Msg::Backend(BackendEvent::Failed(
            Origin::Steam,
            Failure {
                kind: ErrorKind::Network,
                auth: None,
                service: None,
            },
        )));
        assert_eq!(s.steam, SteamView::Idle);
        assert!(matches!(s.modal(), Some(Modal::Failure(_))));
        assert_eq!(s.focus.current(), ids::MODAL_STEP);
        assert_eq!(s.update(ACCEPT), [ADD]);
    }

    /// Flatpak Steam is not supported (stage 2): alone it answers the offer, so it is not
    /// offered at every start, but the launcher does not count as added.
    #[test]
    fn flatpak_steam_is_not_supported_but_answers_the_offer() {
        let mut s = desktop_start(false);
        assert_eq!(s.update(ACCEPT), [ADD]);
        let only = SteamOutcome::FlatpakOnly {
            exe: std::path::PathBuf::from("/x/bin/playergency-launcher"),
        };
        assert_eq!(
            s.update(steam_msg(only.clone())),
            [Cmd::SaveSettings(done_settings(false))]
        );
        assert_eq!(s.steam, SteamView::Done(only.clone()));
        assert_eq!(s.focus.top().rows(), [vec![ids::STEAM_DONE]]);
        assert_eq!(steam_tone(&only), ToastKind::Warning);
        // The next start does not offer again; the Steam screen still offers to add.
        let mut next = AppState::new(&done_settings(false));
        next.steam_start = SteamStart::Desktop;
        next.update(Msg::Backend(BackendEvent::Home(ready())));
        assert_eq!(next.modal(), None);
        assert!(!next.steam_added());

        // Beside a native Steam that was done: added, and the page names the Flatpak one.
        let mut s = desktop_start(false);
        assert_eq!(s.update(ACCEPT), [ADD]);
        let beside = outcome(vec![steam_account("11111111", None)], true);
        assert_eq!(
            s.update(steam_msg(beside.clone())),
            [Cmd::SaveSettings(done_settings(true))]
        );
        assert_eq!(steam_tone(&beside), ToastKind::Warning);
    }

    /// An old entry of ours beside the exact one: added, said as something to do by hand.
    #[test]
    fn a_duplicate_entry_is_added_with_a_note() {
        let mut dup = steam_account("11111111", None);
        dup.duplicates = 1;
        let answer = outcome(vec![dup], false);
        assert_eq!(steam_tone(&answer), ToastKind::Warning);
        assert_eq!(steam_actions(&answer), [ids::STEAM_DONE]);
        assert_eq!(
            i18n::steam_headline(Lang::Pl, &answer),
            "Dodano launcher do Steam na 1\u{a0}koncie"
        );
    }

    /// A Steam scenario demo plays a start from the desktop in gaming mode's place, and the
    /// next scenario gets the real start back.
    #[test]
    fn steam_scenarios_play_a_desktop_start_and_give_the_real_one_back() {
        let mut s = AppState::new(&AppSettings::default());
        s.gaming_mode = true;
        s.steam_start = SteamStart::BySteam;
        s.begin_scenario(&Scenario::SteamOffer, Instant::now());
        assert!(!s.gaming_mode && s.is_available(ids::OPEN_STEAM));
        s.update(Msg::Backend(BackendEvent::Home(ready())));
        assert_eq!(s.modal(), Some(&Modal::OfferSteam));
        assert_eq!(s.update(ACCEPT), [ADD]);
        s.update(applied(vec![steam_account("11111111", None)], false));
        assert!(s.settings().steam_setup_done && s.steam_added());

        // A later desktop start: added already, so nothing is offered.
        s.update(Msg::Backend(BackendEvent::Restarted(Scenario::SteamNone)));
        assert!(!s.gaming_mode && s.settings().steam_setup_done);
        assert_eq!(s.update(Msg::Backend(BackendEvent::Home(ready()))), []);
        assert_eq!(s.modal(), None);

        // Any other scenario: gaming mode again, started by Steam, never added.
        s.update(Msg::Backend(BackendEvent::Restarted(Scenario::Ready)));
        assert!(s.gaming_mode && !s.is_available(ids::OPEN_STEAM));
        assert!(!s.settings().steam_setup_done);
        assert_eq!(
            s.update(Msg::Backend(BackendEvent::Home(ready()))),
            [Cmd::SteamArtworkOnly]
        );
        assert_eq!(s.modal(), None);
        // And back to a first start.
        s.update(Msg::Backend(BackendEvent::Restarted(Scenario::SteamOffer)));
        s.update(Msg::Backend(BackendEvent::Home(ready())));
        assert_eq!(s.modal(), Some(&Modal::OfferSteam));
    }

    /// A game of the player's own: the write it is counts until its answer (Play waits, then
    /// goes), and Nowa gra gives way to the new game's Mody with Moje gry under it.
    #[test]
    fn a_new_game_of_his_own_opens_its_mody_and_frees_play_after_its_answer() {
        let mut s = with_tile(ready());
        s.push(Screen::Library(Page::Instances));
        s.push(Screen::Library(Page::NewGame));
        let act = library::Act::NewOwnInstance {
            title: "Moja".into(),
            minecraft: "26.3".into(),
            loader: library::Loader::Fabric,
        };
        assert!(act.writes_game_files());
        s.library_write_started();
        s.update(Msg::Library(library::Event::OwnInstance("moja".into())));
        assert_eq!(s.library_writes, 1, "its id alone ends no write");
        let cmds = s.update(Msg::Library(library::Event::Answer(
            act,
            library::Outcome::Done,
        )));
        assert_eq!(s.library_writes, 0);
        assert!(cmds.contains(&Cmd::Refresh), "{cmds:?}");
        assert_eq!(s.screen(), Screen::Library(Page::Mods));
        assert_eq!(s.library.instance, "moja");
        assert_eq!(s.library.mods_tab, library::ModsTab::Browse);
        s.update(BACK);
        assert_eq!(s.screen(), Screen::Library(Page::Instances));
    }

    /// The sample games with the three ready packs installed as the last three (Szybka gra Najlepsza grafika's,
    /// Przygoda Płynne shadery's, Klasyka Lekka's): Graj's slider is then their three games, in that order.
    fn with_packs_installed(s: &mut AppState) {
        let mut list = library::fake::instances();
        for (i, pack) in ["shadery", "shadery-plynne", "split"]
            .into_iter()
            .enumerate()
        {
            list[i + 1].pack = Some(pack.into());
        }
        s.update(Msg::Library(library::Event::Packs(library::packs::ready())));
        s.update(Msg::Library(library::Event::Instances(Ok(list))));
    }

    /// Notes 16, 19, 20: Y on the pad, Delete on the keyboard and a right click open a slider card's
    /// menu (the hint bar offers it); its items act; Usuń asks with „Zachowaj światy” and „Zachowaj
    /// serwery” on, each switched in place by A, and „Tak” removes with what is chosen.
    #[test]
    fn a_cards_menu_opens_by_pad_keyboard_and_mouse_and_its_keeps_switch() {
        let mut s = with_tile(ready());
        with_packs_installed(&mut s);
        let card = library::ids::slide(1);
        let menu_of = |s: &AppState| match s.modal() {
            Some(Modal::Card(m)) => Some(m.instance.clone()),
            _ => None,
        };
        for open in [
            Msg::Pad(PadEvent::Nav(NavInput::Options)),
            Msg::Nav(NavInput::Options),
            Msg::PointerMenu { id: card },
        ] {
            s.update(Msg::PointerMoved);
            s.update(Msg::Pointer {
                id: card,
                click: false,
            });
            assert_eq!(s.focus.current(), card);
            assert!(s.has_card_menu(card));
            s.update(open);
            assert_eq!(menu_of(&s).as_deref(), Some("przygoda"));
            assert_eq!(s.focus.current(), ids::MODAL_ITEM[0], "the focus on Graj");
            s.update(BACK);
            assert!(s.modal().is_none());
        }
        // Not on Home's tile: Y does nothing there.
        s.update(Msg::PointerMoved);
        s.update(Msg::Pointer {
            id: ids::JAVA,
            click: false,
        });
        assert!(!s.has_card_menu(ids::JAVA));
        s.update(Msg::Nav(NavInput::Options));
        assert!(s.modal().is_none());
        // Odinstaluj (the fifth item, after Duplikuj, Eksportuj and Otwórz folder) asks; the keeps switch in place; „Tak” sends
        // the removal.
        s.update(Msg::PointerMenu { id: card });
        let cmds = s.update(Msg::Pointer {
            id: ids::MODAL_ITEM[4],
            click: true,
        });
        assert!(cmds.is_empty());
        assert!(matches!(
            s.modal(),
            Some(Modal::Library(library::Confirm::RemoveInstance {
                keep_worlds: true,
                keep_servers: true,
                ..
            }))
        ));
        assert_eq!(s.focus.current(), ids::MODAL_NO);
        // The two keeps sit side by side: Up reaches them, Right goes from one to the other.
        s.update(Msg::Nav(NavInput::Move(Dir::Up)));
        assert_eq!(s.focus.current(), ids::MODAL_KEEP_WORLDS);
        s.update(Msg::Nav(NavInput::Move(Dir::Right)));
        assert_eq!(s.focus.current(), ids::MODAL_KEEP_SERVERS);
        s.update(Msg::Nav(NavInput::Move(Dir::Left)));
        assert_eq!(s.focus.current(), ids::MODAL_KEEP_WORLDS);
        s.update(Msg::Pointer {
            id: ids::MODAL_KEEP_SERVERS,
            click: true,
        });
        assert!(matches!(
            s.modal(),
            Some(Modal::Library(library::Confirm::RemoveInstance {
                keep_worlds: true,
                keep_servers: false,
                ..
            }))
        ));
        s.update(Msg::Pointer {
            id: ids::MODAL_YES,
            click: true,
        });
        assert!(s.modal().is_none());
        let sent = s.library.take_requests();
        assert!(
            sent.contains(&library::Request::Act(library::Act::RemoveInstance {
                id: "przygoda".into(),
                keep_worlds: true,
                keep_servers: false,
            })),
            "{sent:?}"
        );
    }

    /// Home's slider: a message under the column takes its place (the focus on a card goes to the
    /// tile), and a card's A sends no second Play while one is on its way.
    #[test]
    fn home_slider_gives_way_to_a_message_and_plays_once() {
        let mut s = with_tile(ready());
        with_packs_installed(&mut s);
        let card = library::ids::slide(0);
        assert!(s.rows_for(Screen::Home).iter().any(|r| r.contains(&card)));
        s.focus_root_on(card);
        assert_eq!(s.accept_label(card), Str::Play);
        assert!(s.accepts(card));
        s.show_toast("Gra została zamknięta.".to_string());
        s.update(Msg::Tick(Instant::now()));
        assert!(!s.rows_for(Screen::Home).iter().any(|r| r.contains(&card)));
        assert_eq!(s.focus.current(), ids::JAVA);
        s.toast = None;
        s.focus_root_on(card);
        // A ready pack's game: brought to the pack's tested set first (its Play follows the answer).
        let cmds = s.update(ACCEPT);
        assert!(s.starting, "{cmds:?}");
        assert!(!s.accepts(card));
        assert!(
            !s.update(ACCEPT)
                .iter()
                .any(|c| matches!(c, Cmd::Play { .. }))
        );
    }

    /// Coming down onto Home's slider the focus lands on the card of the game Play starts, not on
    /// the card under the button left (the strip jumped when "Moja gra" came in).
    #[test]
    fn down_onto_home_slider_lands_on_the_current_game() {
        let mut s = with_tile(ready());
        with_packs_installed(&mut s);
        let slides = s.library.slides();
        let (i, gid) = slides
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, sl)| match sl {
                library::Slide::Game(g) if i > 0 => Some((i, g.clone())),
                _ => None,
            })
            .expect("a game card past the first");
        s.home_target = gid;
        let rows = s.rows_for(Screen::Home);
        let slider = rows
            .iter()
            .position(|r| r.contains(&library::ids::slide(0)))
            .expect("the slider row");
        s.focus_root_on(rows[slider - 1][0]);
        s.update(Msg::Nav(NavInput::Move(Dir::Down)));
        assert_eq!(s.focus.current(), library::ids::slide(i));
        // Within the strip Left/Right step as before.
        s.update(Msg::Nav(NavInput::Move(Dir::Left)));
        assert_eq!(s.focus.current(), library::ids::slide(i - 1));
    }

    /// One current pack. „Wybierz” on a Library tile saves its game
    /// as the one Play starts; the backend's word on what Play starts moves the Library's choice (no save: it
    /// came from the saved one); playing a game from a slider makes it current; the star taken off stays off.
    #[test]
    fn one_current_pack_for_home_and_the_library_is_saved() {
        let mut s = with_tile(ready());
        s.update(Msg::Library(library::Event::Packs(library::packs::ready())));
        s.update(Msg::Library(library::Event::Instances(Ok(
            library::fake::instances(),
        ))));
        s.update(Msg::Pointer {
            id: ids::home_tab(1),
            click: true,
        });
        // „Szybka gra”: the tile after the three ready packs and „Moja gra”.
        let set = library::ids::tile_set(4);
        s.focus_root_on(set);
        assert_eq!(s.accept_hint(set), Some(Str::LibSet));
        let cmds = s.update(ACCEPT);
        let chosen = "optymalizacja".to_string();
        assert_eq!(s.library.favourite.as_deref(), Some(chosen.as_str()));
        assert!(
            cmds.iter().any(|c| matches!(c, Cmd::SaveSettings(a) if a.favourite.as_deref() == Some(chosen.as_str()))),
            "{cmds:?}"
        );
        let cmds = s.update(Msg::Backend(BackendEvent::Target("przygoda".into())));
        assert_eq!(s.library.instance, "przygoda");
        assert!(
            !cmds.iter().any(|c| matches!(c, Cmd::SaveSettings(_))),
            "{cmds:?}"
        );
        s.update(Msg::Library(library::Event::Instances(Ok(
            library::fake::instances(),
        ))));
        let cmds = s.apply(library::Effect::Play("main".into()));
        assert_eq!(s.library.instance, "main");
        let cmds2 = s.update(Msg::Tick(Instant::now()));
        assert!(
            cmds.iter().chain(&cmds2).any(
                |c| matches!(c, Cmd::SaveSettings(a) if a.favourite.as_deref() == Some("main"))
            ),
            "{cmds:?} {cmds2:?}"
        );
        s.library.favourite = None;
        assert!(
            !s.update(Msg::Tick(Instant::now()))
                .iter()
                .any(|c| matches!(c, Cmd::SaveSettings(_)))
        );
        assert_eq!(s.library.favourite, None);
        // Removing the current game: the Library falls back to a game that exists, and the star
        // does not move (gone with the removed game when it had it, else where it was).
        for star in [Some("przygoda"), Some("optymalizacja")] {
            s.library.choose("przygoda", None);
            s.update(Msg::Tick(Instant::now()));
            s.library.favourite = star.map(String::from);
            s.update(Msg::Library(library::Event::Answer(
                library::Act::RemoveInstance {
                    id: "przygoda".into(),
                    keep_worlds: true,
                    keep_servers: true,
                },
                library::Outcome::Done,
            )));
            let left = star.filter(|f| *f != "przygoda");
            // A game that exists: the favourite while there is one, else the first listed.
            assert_eq!(s.library.instance, left.unwrap_or("main"), "{star:?}");
            assert_eq!(s.library.favourite.as_deref(), left, "{star:?}");
        }
    }

    /// A pack moving to its newer Minecraft version by itself: refused while a game runs or a
    /// Play is on its way, quietly; a Play pressed while it runs waits for it and goes on (its pack step first)
    /// instead of being refused.
    #[test]
    fn a_pack_moving_by_itself_never_runs_under_a_game_and_a_play_waits_for_it() {
        let mut s = with_tile(ready());
        let mut list = library::fake::instances();
        list.push(library::Instance {
            id: "plynne".into(),
            minecraft: "26.3".into(),
            pack: Some("shadery-plynne".into()),
            ..list[0].clone()
        });
        s.update(Msg::Library(library::Event::Packs(Ok(
            library::packs::ready().unwrap(),
        ))));
        s.update(Msg::Library(library::Event::Instances(Ok(list))));
        let next_move = |s: &mut AppState| {
            (s.take_library_requests().into_iter())
                .find_map(|r| match r {
                    library::Request::Act(a @ library::Act::MovePack { .. }) => Some(a),
                    _ => None,
                })
                .expect("no move asked")
        };
        let act = next_move(&mut s);
        // Never under a game or a Play on its way.
        s.game_running = true;
        assert_eq!(s.library_write_refused(&act, false), Some(Str::GameBusy));
        s.game_running = false;
        s.starting = true;
        assert_eq!(s.library_write_refused(&act, false), Some(Str::GameBusy));
        s.starting = false;
        assert_eq!(s.library_write_refused(&act, true), Some(Str::GameBusy));
        s.repairing = true;
        assert_eq!(s.library_write_refused(&act, false), Some(Str::LibJobBusy));
        s.repairing = false;
        assert_eq!(s.library_write_refused(&act, false), None);
        // Refused (as the shell answers it) or failed: not a word; the Library's next opening tries again.
        s.library_write_started();
        s.update(Msg::Library(library::Event::Answer(
            act,
            library::Outcome::Failed(t(Lang::Pl, Str::GameBusy).into()),
        )));
        assert_eq!(s.toast, None);
        assert_eq!(s.library_writes, 0);
        s.library.open(library::Page::Hub);
        let act = next_move(&mut s);
        s.library_write_started();
        // Play meanwhile: the tile starts, nothing is sent yet, no „wait” toast.
        assert_eq!(s.apply(library::Effect::Play("plynne".into())), []);
        assert!(s.starting);
        assert_eq!(s.toast, None);
        // The move answers: the Play goes on with its pack step.
        let cmds = s.update(Msg::Library(library::Event::Answer(
            act,
            library::Outcome::Done,
        )));
        assert!(s.starting, "{cmds:?}");
        let requests = s.take_library_requests();
        assert!(
            requests.iter().any(|r| matches!(r,
                library::Request::Act(library::Act::SyncPack { instance, .. }) if instance == "plynne")),
            "{requests:?}"
        );
    }

    /// A refresh of Home (a new favourite saved, a list read again) is no answer to the Play on its way: Graj from
    /// Moje gry on a ready pack's game that is not the set one still starts it once its sync answers.
    #[test]
    fn a_refresh_during_a_play_does_not_drop_it() {
        let mut s = with_tile(ready());
        let mut list = library::fake::instances();
        list.push(library::Instance {
            id: "shadery".into(),
            pack: Some("shadery".into()),
            ..list[0].clone()
        });
        s.update(Msg::Library(library::Event::Instances(Ok(list))));
        assert_eq!(s.apply(library::Effect::Play("shadery".into())), []);
        assert!(s.starting);
        let act = match s.take_library_requests().remove(0) {
            library::Request::Act(a) => a,
            r => panic!("{r:?}"),
        };
        s.library_write_started();
        // The backend's answer to the saved favourite: the tile's new game, and how it stands.
        s.update(Msg::Backend(BackendEvent::Target("shadery".into())));
        s.update(Msg::Backend(BackendEvent::Accounts(vec![steve()])));
        s.update(Msg::Backend(BackendEvent::Home(ready())));
        assert!(s.starting, "the Play still waits for its sync");
        assert_eq!(s.hero(), Hero::Starting);
        let cmds = s.update(Msg::Library(library::Event::Answer(
            act,
            library::Outcome::Done,
        )));
        assert!(cmds.contains(&Cmd::play("shadery")), "{cmds:?}");
    }

    /// Ready packs update by themselves before Play: Graj on a pack's game sends no Play until
    /// its sync answers (failed: a warning, and the game starts anyway); the default plays at once.
    #[test]
    fn a_ready_packs_game_is_brought_up_to_date_before_its_play() {
        let mut s = with_tile(ready());
        let mut list = library::fake::instances();
        list.push(library::Instance {
            id: "shadery".into(),
            pack: Some("shadery".into()),
            ..list[0].clone()
        });
        s.update(Msg::Library(library::Event::Instances(Ok(list))));
        assert_eq!(
            s.apply(library::Effect::Play("main".into())),
            [Cmd::play("main")]
        );
        s.starting = false;
        assert_eq!(s.apply(library::Effect::Play("shadery".into())), []);
        assert!(s.starting);
        let requests = s.take_library_requests();
        let [library::Request::Act(act)] = &requests[..] else {
            panic!("{requests:?}");
        };
        assert!(matches!(act, library::Act::SyncPack { .. }));
        // The sync is the Play's own step: not refused as a write while that Play is on its way.
        assert_eq!(s.library_write_refused(act, false), None);
        s.library_write_started();
        let cmds = s.update(Msg::Library(library::Event::Answer(
            act.clone(),
            library::Outcome::Done,
        )));
        // (Played, it is the current pack now: saved as well.)
        assert_eq!(cmds[0], Cmd::play("shadery"));
        assert_eq!(s.toast, None);
        // No network: said, and the game starts on what it has.
        s.starting = false;
        s.apply(library::Effect::Play("shadery".into()));
        let act = match s.take_library_requests().remove(0) {
            library::Request::Act(a) => a,
            r => panic!("{r:?}"),
        };
        s.library_write_started();
        let cmds = s.update(Msg::Library(library::Event::Answer(
            act,
            library::Outcome::Failed("sieć".into()),
        )));
        assert_eq!(cmds, [Cmd::play("shadery")]);
        assert_eq!(s.toast_kind, ToastKind::Warning);
    }

    /// Home's Play starts what the backend says it starts (the favourite, else the last played),
    /// its tile names it when it is not the default; Graj in Moje gry plays that one from Home.
    #[test]
    fn play_follows_the_target_and_moje_gry_plays_its_own() {
        let mut s = with_tile(ready());
        s.update(Msg::Library(library::Event::Instances(Ok(
            library::fake::instances(),
        ))));
        assert_eq!(s.target_title(), None, "the default reads as it always has");
        assert_eq!(s.update(ACCEPT), [Cmd::play("main")]);
        s.update(Msg::Backend(BackendEvent::Failed(Origin::Play, NETWORK)));
        s.close_modal();
        s.update(Msg::Backend(BackendEvent::LastPlayed(Some(3))));
        s.update(Msg::Backend(BackendEvent::Target("optymalizacja".into())));
        assert_eq!(
            s.last_played, None,
            "another game: when it was played is said again"
        );
        assert_eq!(s.target_title().as_deref(), Some("Szybka gra"));
        s.focus_root_on(ids::JAVA);
        assert_eq!(s.update(ACCEPT), [Cmd::play("optymalizacja")]);
        // Graj on a game of Moje gry: Home, and that game starting.
        let mut s = with_tile(ready());
        s.push(Screen::Library(Page::Instances));
        let cmds = s.apply(library::Effect::Play("przygoda".into()));
        assert_eq!(cmds, [Cmd::play("przygoda")]);
        assert_eq!((s.screen(), s.home_tab), (Screen::Home, HomeTab::Play));
        // The tile follows the backend's word that the Play is under way, never ahead of it.
        assert_eq!(s.home_target, "main");
        s.update(Msg::Backend(BackendEvent::Target("przygoda".into())));
        assert_eq!(s.home_target, "przygoda");
        // A Play refused here (a write still in flight) changes nothing on the tile.
        s.update(Msg::Backend(BackendEvent::Target("main".into())));
        s.starting = false;
        s.library_write_started();
        assert_eq!(s.apply(library::Effect::Play("przygoda".into())), []);
        assert_eq!(s.home_target, "main");
        s.library_writes = 0;
        // Removing a game asks first, the focus on Anuluj.
        s.apply(library::Effect::Ask(library::Confirm::RemoveInstance {
            id: "przygoda".into(),
            name: library::Text::new("Przygoda", "Adventure"),
            ready: false,
            keep_worlds: true,
            keep_servers: true,
        }));
        assert!(matches!(s.modal(), Some(Modal::Library(_))));
        assert_eq!(s.focus.current(), ids::MODAL_NO);
        s.close_modal();
        // The star is saved with the settings; a made or removed game asks the backend again.
        let cmds = s.apply(library::Effect::Favourite(Some("przygoda".into())));
        assert_eq!(
            cmds,
            [Cmd::SaveSettings(AppSettings {
                favourite: None,
                ..AppSettings::default()
            })],
            "the library holds the star; the effect only saves it"
        );
        // A favourite that is no longer listed: saved without it, no toast.
        assert_eq!(
            s.apply(library::Effect::FavouriteGone),
            [Cmd::SaveSettings(AppSettings::default())]
        );
        s.library.favourite = Some("przygoda".into());
        let cmds = s.apply(library::Effect::InstancesChanged(Str::LibInstanceRemoved));
        assert_eq!(
            cmds,
            [
                Cmd::SaveSettings(AppSettings {
                    favourite: Some("przygoda".into()),
                    ..AppSettings::default()
                }),
                Cmd::Refresh
            ]
        );
        // Wersja gry saves the version of the game it was chosen for.
        assert_eq!(
            s.apply(library::Effect::SaveVersion {
                instance: "przygoda".into(),
                version: "1.21.4".into(),
                fabric: None,
                loader: library::Loader::Vanilla,
            }),
            [Cmd::SetVersion {
                instance: "przygoda".into(),
                minecraft: "1.21.4".into(),
                fabric_loader: None,
                loader: pgl_core::instance::LoaderKind::Fabric,
                neoforge: None,
                forge: None,
            }]
        );
        // A Quilt game is saved as Quilt.
        assert_eq!(
            s.apply(library::Effect::SaveVersion {
                instance: "przygoda".into(),
                version: "26.3".into(),
                fabric: Some("0.30.2".into()),
                loader: library::Loader::Quilt,
            }),
            [Cmd::SetVersion {
                instance: "przygoda".into(),
                minecraft: "26.3".into(),
                fabric_loader: Some("0.30.2".into()),
                loader: pgl_core::instance::LoaderKind::Quilt,
                neoforge: None,
                forge: None,
            }]
        );
        // A NeoForge game is saved with its NeoForge version and no Fabric loader.
        assert_eq!(
            s.apply(library::Effect::SaveVersion {
                instance: "przygoda".into(),
                version: "26.4".into(),
                fabric: Some("26.4.0.21-beta".into()),
                loader: library::Loader::NeoForge,
            }),
            [Cmd::SetVersion {
                instance: "przygoda".into(),
                minecraft: "26.4".into(),
                fabric_loader: None,
                loader: pgl_core::instance::LoaderKind::Fabric,
                neoforge: Some("26.4.0.21-beta".into()),
                forge: None,
            }]
        );
        // A Forge game is saved with its Forge version and no Fabric loader.
        assert_eq!(
            s.apply(library::Effect::SaveVersion {
                instance: "przygoda".into(),
                version: "1.20.1".into(),
                fabric: Some("1.20.1-47.4.28".into()),
                loader: library::Loader::Forge,
            }),
            [Cmd::SetVersion {
                instance: "przygoda".into(),
                minecraft: "1.20.1".into(),
                fabric_loader: None,
                loader: pgl_core::instance::LoaderKind::Fabric,
                neoforge: None,
                forge: Some("1.20.1-47.4.28".into()),
            }]
        );
        // The settings' favourite comes back into the library at start.
        let started = AppState::new(&AppSettings {
            favourite: Some("shadery".into()),
            ..AppSettings::default()
        });
        assert_eq!(started.library.favourite.as_deref(), Some("shadery"));
    }

    // ---- signed out (before sign-in what needs an account is inactive) ----

    fn signed_out() -> AppState {
        let mut s = state();
        s.update(Msg::Backend(BackendEvent::Accounts(vec![])));
        s.update(Msg::Backend(BackendEvent::Home(JavaTile::NeedsLogin)));
        s
    }

    /// Serves what the shell screens asked for from the sample services, until nothing more is asked.
    fn serve(s: &mut AppState, svc: &library::Services) {
        for _ in 0..4 {
            for r in s.take_library_requests() {
                for e in svc.serve(r) {
                    s.update(Msg::Library(e));
                }
            }
        }
    }

    /// Signed out is the backend's word: nothing is locked before its first answer (a signed-in
    /// start never flashes muted), nor for the dev build's fixed player, nor once signed in.
    #[test]
    fn signed_out_is_the_backends_word_and_never_the_fixed_players() {
        assert!(!state().signed_out(), "before the first answer");
        assert!(!state().locked(library::ids::slide(0)));
        assert!(!with_tile(ready()).signed_out());
        let s = signed_out();
        assert!(s.signed_out());
        assert!(s.library.signed_out, "the Library follows");
        let mut fixed = state();
        fixed.fixed_player = true;
        fixed.update(Msg::Backend(BackendEvent::Accounts(vec![])));
        fixed.update(Msg::Backend(BackendEvent::Home(ready())));
        assert!(!fixed.signed_out());
        assert!(!fixed.locked(library::ids::slide(0)));
        // A sign-in unlocks at once.
        let mut s = signed_out();
        s.update(Msg::Backend(BackendEvent::LoginDone(steve())));
        assert!(!s.signed_out());
        assert!(!s.library.signed_out);
    }

    /// What stays open signed out: the tile (Zaloguj), Ustawienia, Wyjdź, the tabs, the
    /// hub and Sterowanie padem, Mody's kind and search, the language, the account's sign-in.
    /// What waits: the slider's cards and Profil's „Skórka”, each still focused, A naming and
    /// opening the sign-in.
    #[test]
    fn signed_out_locks_only_what_needs_an_account() {
        let s = signed_out();
        let lid = |name| crate::focus::FocusId::new(name);
        for id in [
            ids::JAVA,
            ids::SETTINGS,
            ids::QUIT,
            ids::home_tab(1),
            ids::LANGUAGE,
            ids::account_action(0),
            ids::OPEN_PAD,
            library::ids::KIND,
            library::ids::SEARCH,
            library::ids::PAD_CONTROLS,
            library::ids::INSTANCE,
            library::ids::world(0),
            lid("lib-tab"),
        ] {
            assert!(!s.locked(id), "{id:?}");
        }
        for id in [
            library::ids::slide(0),
            library::ids::OPEN_SKINS,
            library::ids::PLAYERS,
            library::ids::SERVER_ADD,
            library::ids::world_backup(0),
            library::ids::hit(0),
            library::ids::UPDATE_ALL,
            library::ids::NEW_GAME,
            library::ids::tile_set(0),
            library::ids::tile_edit(3),
        ] {
            assert!(s.locked(id), "{id:?}");
            assert!(s.accepts(id), "{id:?}: A signs in");
            assert_eq!(s.accept_label(id), Str::SignIn, "{id:?}");
        }
        // Profil's „Skórka”: A opens the sign-in, and Konto's does too.
        let mut s = signed_out();
        s.home_tab = HomeTab::Profile;
        s.focus_root_on(library::ids::OPEN_SKINS);
        assert_eq!(s.focus.current(), library::ids::OPEN_SKINS);
        assert_eq!(s.update(ACCEPT), [Cmd::StartLogin]);
        assert_eq!(s.screen(), Screen::Login);
        let mut s = signed_out();
        s.open(Screen::Account);
        let cmds = s.update(Msg::Pointer {
            id: library::ids::OPEN_SKINS,
            click: true,
        });
        assert_eq!(cmds, [Cmd::StartLogin]);
        assert_eq!(s.screen(), Screen::Login);
    }

    /// Signed out Home's slider lists every pack – the games and every ready pack, installed or
    /// not – each card focused in its row; A on one opens the sign-in, Y opens no menu, and the
    /// hint bar names A „Zaloguj się”. Signed in: the installed games, as before.
    #[test]
    fn signed_out_home_slider_lists_every_pack_and_signs_in() {
        let svc = library::Services::fake();
        let mut s = signed_out();
        s.library.ask_instances();
        s.library.ask_packs();
        serve(&mut s, &svc);
        let games = s.library.instance_list().len();
        // Polecamy's three; the VR pack only with „Wsparcie VR” on (off by default).
        let packs = s.library.recommended_count();
        let all = s.library.slides();
        assert!(games > 0);
        assert_eq!(
            all.len(),
            packs,
            "Graj lists the three ready packs: {all:?}"
        );
        let last = library::ids::slide(all.len() - 1);
        let rows = s.rows_for(Screen::Home);
        assert!(rows.iter().any(|r| r.contains(&last)), "{rows:?}");
        for i in 0..all.len() {
            let card = library::ids::slide(i);
            assert!(s.locked(card));
            assert_eq!(s.accept_hint(card), Some(Str::SignIn), "{i}");
            assert!(!s.has_card_menu(card), "{i}");
        }
        // Right walks the whole strip and stops at its end: never stuck, never off it.
        s.focus_root_on(library::ids::slide(0));
        for _ in 0..all.len() + 2 {
            s.update(mv(Dir::Right));
        }
        assert_eq!(s.focus.current(), last);
        s.update(Msg::Nav(NavInput::Options));
        assert!(s.modal().is_none(), "no card menu signed out");
        let cmds = s.update(ACCEPT);
        assert_eq!(cmds, [Cmd::StartLogin]);
        assert_eq!(s.screen(), Screen::Login);
        // Signed in, the same three: Zainstaluj on those not installed, Graj on an installed one's game.
        let mut s = with_tile(ready());
        s.library.ask_instances();
        s.library.ask_packs();
        serve(&mut s, &svc);
        assert_eq!(s.library.slides().len(), packs);
        assert_eq!(s.accept_label(library::ids::slide(0)), Str::VerbInstall);
        with_packs_installed(&mut s);
        assert_eq!(s.accept_label(library::ids::slide(0)), Str::Play);
    }

    /// Signed out, every item of every Home tab, every shell page and Konto, pressed (A or a
    /// click) and stepped (Left, Right): nothing starts a game, installs or writes a game's
    /// files; each locked item answers with the sign-in alone. The sweep reaches the locked
    /// items of every kind it is meant to cover.
    #[test]
    fn signed_out_nothing_plays_installs_or_writes_a_game() {
        let svc = library::Services::fake();
        let screens: Vec<(Screen, Option<HomeTab>)> = (HomeTab::ALL.into_iter())
            .map(|t| (Screen::Home, Some(t)))
            .chain(Page::ALL.into_iter().map(|p| (Screen::Library(p), None)))
            .chain([(Screen::Account, None)])
            .collect();
        let on = |screen: Screen, tab: Option<HomeTab>| {
            let mut s = signed_out();
            s.library.ask_instances();
            s.library.ask_packs();
            serve(&mut s, &svc);
            if let Some(tab) = tab {
                s.update(Msg::Pointer {
                    id: ids::home_tab(tab.index()),
                    click: true,
                });
            } else {
                s.open(screen);
            }
            serve(&mut s, &svc);
            s
        };
        let mut locked_seen = std::collections::BTreeSet::new();
        for (screen, tab) in screens {
            let ids: Vec<FocusId> = on(screen, tab)
                .rows_for(screen)
                .into_iter()
                .flatten()
                .collect();
            for id in ids {
                let what = format!("{screen:?} {tab:?} {id:?}");
                for input in [
                    Msg::Pointer { id, click: true },
                    mv(Dir::Left),
                    mv(Dir::Right),
                ] {
                    let mut s = on(screen, tab);
                    s.focus_root_on(id);
                    let locked = s.locked(id);
                    if locked {
                        locked_seen.insert(id.name);
                    }
                    let press = matches!(input, Msg::Pointer { .. });
                    let cmds = s.update(input);
                    assert!(
                        !cmds.iter().any(|c| matches!(c, Cmd::Play { .. })),
                        "{what}: {cmds:?}"
                    );
                    // (Our server's seed is the launcher's own, sent as Serwery opens and at
                    // Home's start, signed in or not: no player's act.)
                    let sent = s.take_library_requests();
                    assert!(
                        !sent.iter().any(|r| matches!(r,
                            library::Request::Act(a)
                                if a.writes_game_files()
                                    && !matches!(a, library::Act::SeedServer { .. }))),
                        "{what}: {sent:?}"
                    );
                    assert!(
                        !matches!(
                            s.modal(),
                            Some(Modal::Library(library::Confirm::InstallPack(_)))
                        ),
                        "{what}"
                    );
                    if locked && press {
                        assert_eq!(cmds, [Cmd::StartLogin], "{what}");
                    } else if locked {
                        assert!(cmds.is_empty() || s.focus.current() != id, "{what}");
                    }
                }
            }
        }
        for name in [
            "slide",
            "open-skins",
            "inst",
            "mod",
            "server-add",
            "world-send",
            "version",
            "players",
        ] {
            assert!(
                locked_seen.contains(name),
                "{name} never met: {locked_seen:?}"
            );
        }
    }

    /// A Flatpak's „Aktualizuj” the portal refused: its message at once, worded for where the launcher runs (Gaming
    /// Mode cannot ask; on a desktop the player said no).
    #[test]
    fn a_refused_portal_update_says_the_way_on_for_its_mode() {
        use crate::update::{Event, Fail};
        for gaming in [true, false] {
            let mut s = AppState::new(&AppSettings::default());
            s.gaming_mode = gaming;
            s.update(Msg::Update(Event::Kind {
                kind: pgl_update::InstallKind::Flatpak,
                channel: pgl_update::Channel::Stable,
            }));
            s.update(Msg::Update(Event::Failed {
                fail: Fail::Portal,
                manual: true,
            }));
            let want = if gaming {
                Str::UpdateFailPortal
            } else {
                Str::UpdateFailPortalDesktop
            };
            assert_eq!(
                s.modal(),
                Some(&Modal::Info(t(s.lang, want).to_string())),
                "gaming {gaming}"
            );
        }
    }

    /// The updates' offer (stage 4 A): only on Home, never while a game runs, once per version; „Aktualizuj”
    /// goes to the worker; „Uruchom ponownie” is the shell's restart.
    #[test]
    fn the_update_offer_waits_for_a_quiet_home() {
        use crate::update::{Event, Request};
        let mut s = AppState::new(&AppSettings::default());
        let own = Event::Kind {
            kind: pgl_update::InstallKind::Own,
            channel: pgl_update::Channel::Test,
        };
        let offer = Event::Available {
            version: "0.2.0".into(),
            changelog_pl: "Nowe".into(),
            changelog_en: "New".into(),
            size: 5,
        };
        s.update(Msg::Update(own));
        s.update(Msg::Backend(BackendEvent::GameStarted));
        s.update(Msg::Update(offer.clone()));
        assert_eq!(s.modal(), None, "not while the game runs");
        s.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(0),
            log: std::path::PathBuf::from("/tmp/latest.log"),
        }));
        assert_eq!(s.modal(), Some(&Modal::UpdateOffer));
        assert_eq!(s.focus.current(), ids::MODAL_YES);
        // Its notes open at their top; Up and Down are theirs (the shell scrolls them), the focus stays.
        assert!(s.notes_top);
        s.update(Msg::Nav(NavInput::Move(Dir::Down)));
        s.update(Msg::Nav(NavInput::Move(Dir::Down)));
        s.update(Msg::Nav(NavInput::Move(Dir::Up)));
        assert_eq!(s.notes_step, 1);
        assert_eq!(s.focus.current(), ids::MODAL_YES);
        s.update(Msg::Nav(NavInput::Move(Dir::Right)));
        assert_eq!(s.focus.current(), ids::MODAL_NO);
        s.update(Msg::Nav(NavInput::Move(Dir::Left)));
        // „Później”: the same version is not offered again this run.
        s.update(Msg::Nav(NavInput::Back));
        assert_eq!(s.modal(), None);
        s.update(Msg::Update(offer));
        assert_eq!(s.modal(), None);
        // Ustawienia → Aktualizacje: the button installs the offer.
        s.open(Screen::Updates);
        assert_eq!(
            s.rows_for(Screen::Updates),
            vec![
                vec![ids::UPDATE_MODE],
                vec![ids::BACK, ids::UPDATE_ACTION, ids::OPEN_ABOUT]
            ]
        );
        assert_eq!(s.update_action(), Some(UpdateAction::Install));
        let cmds = s.update(Msg::Pointer {
            id: ids::UPDATE_ACTION,
            click: true,
        });
        assert_eq!(cmds, vec![Cmd::Update(Request::Install)]);
        s.update(Msg::Update(Event::Installed {
            version: "0.2.0".into(),
            auto: false,
        }));
        assert_eq!(
            s.modal(),
            Some(&Modal::UpdateReady),
            "the asked install offers the restart anywhere"
        );
        let cmds = s.update(Msg::Nav(NavInput::Accept));
        assert_eq!(cmds, vec![Cmd::Update(Request::Restart)]);
    }

    #[test]
    fn update_mode_and_channel_are_saved_and_told() {
        use crate::update::Request;
        let mut s = AppState::new(&AppSettings::default());
        s.open(Screen::Updates);
        assert!(s.steps(ids::UPDATE_MODE));
        let cmds = s.update(Msg::Nav(NavInput::Move(Dir::Right)));
        assert_eq!(s.update.mode, pgl_update::Mode::Auto);
        // The build's identity decides the channel; Ustawienia has no row for it.
        assert_eq!(s.update.channel, crate::update::identity_channel());
        assert!(
            !s.rows_for(Screen::Updates)
                .concat()
                .iter()
                .any(|r| r.name == "update-channel")
        );
        assert!(cmds.contains(&Cmd::Update(Request::Prefs {
            mode: pgl_update::Mode::Auto,
            channel: crate::update::identity_channel()
        })));
        // No worker said anything: nothing to check, no button.
        assert_eq!(s.update_action(), None);
    }
}
