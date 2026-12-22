//! Every text the launcher shows, Polish first.
//!
//! Fixed texts are [`Str`] entries with both languages side by side, so one cannot be added
//! without the other. Texts that depend on a core type (`ErrorKind`, `AuthError`, `Phase`,
//! `LaunchWarning`) are picked by a `match` without a `_` arm: a new core variant does not build
//! until it has a text. Core's own `Display` texts (English, for the CLI) are never shown.

use pgl_core::launch::LaunchWarning;
use pgl_core::preflight::Component;
use pgl_core::{AuthError, ErrorKind, Phase, Progress};

use crate::backend::{Failure, NextStep, Origin, SteamOutcome};

/// An update's notes as the lines its dialog draws, one change to a line. The notes are written as one paragraph of
/// sentences, or as lines (a list, each line with or without a leading "- ", "* " or "• "): every line is cut after
/// a sentence's end – a full stop, "!" or "?" – that a space and a capital letter, a digit or an opening quote
/// follow, unless the word before the stop is an abbreviation (one letter, or one of `ABBREVIATIONS`). A stop inside
/// a path or a version (`./install.sh`, `1.0.0`, `~/.local/share`) has no space after it and cuts nothing. Empty
/// lines are dropped; nothing else of the text is changed, so no character of the notes is lost.
pub fn note_lines(text: &str) -> Vec<String> {
    const ABBREVIATIONS: [&str; 8] = [
        "np.", "m.in.", "tzw.", "tzn.", "e.g.", "i.e.", "etc.", "vs.",
    ];
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let line = (["- ", "* ", "• "].iter())
            .find_map(|b| line.strip_prefix(b))
            .unwrap_or(line)
            .trim();
        let mut start = 0;
        let chars: Vec<(usize, char)> = line.char_indices().collect();
        for (n, &(at, c)) in chars.iter().enumerate() {
            let (Some(&(_, space)), Some(&(next_at, next))) = (chars.get(n + 1), chars.get(n + 2))
            else {
                break;
            };
            let opens = next.is_uppercase() || next.is_ascii_digit() || "„“\"(".contains(next);
            if !matches!(c, '.' | '!' | '?') || space != ' ' || !opens {
                continue;
            }
            let end = at + c.len_utf8();
            let word = line[start..end].rsplit(' ').next().unwrap_or_default();
            let short = c == '.' && word.chars().count() <= 2;
            if short || ABBREVIATIONS.contains(&word.to_lowercase().as_str()) {
                continue;
            }
            out.push(line[start..end].trim().to_string());
            start = next_at;
        }
        out.push(line[start..].trim().to_string());
    }
    out.retain(|l| !l.is_empty());
    out
}

/// `template` with each `{}` filled by the next of `parts`, in order.
pub fn fill(template: &str, parts: &[&str]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    let mut parts = parts.iter();
    while let Some(at) = rest.find("{}") {
        out.push_str(&rest[..at]);
        out.push_str(parts.next().copied().unwrap_or(""));
        rest = &rest[at + 2..];
    }
    out.push_str(rest);
    out
}

/// „Gracz 2”: a player of the split screen.
pub fn split_player(lang: Lang, n: u8) -> String {
    fill(t(lang, Str::SplitPlayer), &[&n.to_string()])
}

/// The UI language. A setting, never taken from `$LANG`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    Pl,
    En,
}

/// Every screen title. The frame's test checks that each fits its header untruncated at every
/// screen size, in both languages: a new screen adds its title here.
pub const SCREEN_TITLES: &[Str] = &[
    Str::AppName,
    Str::LoginTitle,
    Str::LoginTitleNeutral,
    Str::Account,
    Str::Settings,
    Str::Advanced,
    Str::Steam,
    Str::Diagnostics,
    Str::About,
    Str::Updates,
    Str::LibTitle,
    Str::LibMods,
    Str::LibServers,
    Str::LibWorlds,
    Str::LibVersions,
    Str::LibNewGame,
    Str::LibAddGame,
    Str::LibModpacks,
    Str::LibModpackTitle,
    Str::LibSplit,
    Str::LibSkins,
    Str::LibSkinFile,
    Str::LibInstances,
    Str::AdvLaunchTitle,
    Str::LibShots,
    Str::LibBackups,
    Str::LibModFiles,
];

/// Mojang's required line; English in both languages.
pub const DISCLAIMER: &str =
    "NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.";

/// The same in Polish, shown under the English one (which stays as Mojang requires it).
pub const DISCLAIMER_PL: &str = "Nie jest oficjalnym produktem Minecraft. Nie jest zatwierdzony przez Mojang ani Microsoft ani z\u{a0}nimi powiązany.";

/// Install steps shown as "krok i z 5".
const STEPS: usize = 5;

macro_rules! strings {
    ($( $name:ident => $pl:literal, $en:literal; )+) => {
        /// A fixed text of the UI.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Str {
            $( $name, )+
        }

        impl Str {
            /// Every text, in declaration order.
            pub const ALL: &[Str] = &[$( Str::$name, )+];
        }

        /// The text in the given language.
        pub fn t(lang: Lang, s: Str) -> &'static str {
            match (s, lang) {
                $(
                    (Str::$name, Lang::Pl) => $pl,
                    (Str::$name, Lang::En) => $en,
                )+
            }
        }
    };
}

strings! {
    Footer => "Wykonane przez BWitek.dev", "Made by BWitek.dev";
    Play => "Graj", "Play";
    TabLibrary => "Biblioteka", "Library";
    TabProfile => "Profil", "Profile";
    LoginTitle => "Zaloguj się kontem Microsoft", "Sign in with your Microsoft account";
    LoginScan => "Zeskanuj kod QR telefonem albo otwórz stronę:",
        "Scan the QR code with your phone, or open this page:";
    LoginEnter => "i\u{a0}wpisz ten kod:", "and enter this code:";
    WaitingApproval =>
        "Czekamy, aż Mojang zatwierdzi ten launcher. Logowanie zadziała po zatwierdzeniu.",
        "Waiting for Mojang to approve this launcher. Sign-in will work once it is approved.";
    NotConfigured =>
        "Ta wersja testowa nie ma jeszcze logowania, więc gra się w\u{a0}niej nie uruchomi. Logowanie zostanie włączone w\u{a0}jednej z\u{a0}następnych wersji.",
        "This test build has no sign-in yet, so the game cannot start in it. Sign-in will be switched on in one of the next builds.";
    Advanced => "Zaawansowane", "Advanced";
    RestoreDefault => "Przywróć domyślne", "Restore default";
    GameModeAbsent => "GameMode nie jest zainstalowany – gra uruchomi się bez niego.",
        "GameMode is not installed – the game starts without it.";
    // Zaawansowane, in place of the start's own rows: one section, its heading (why) and what it stands for.
    // The dev build starts the game through the test rig's sandbox, which reads only the memory.
    OwnStartTitle => "Ta wersja uruchamia grę po swojemu",
        "This build starts the game its own way";
    ScreenRowsOwnStart =>
        "Wersja deweloperska nie używa GameMode ani argumentów JVM: ustawia je wydanie launchera.",
        "The dev build uses neither GameMode nor JVM arguments: the launcher’s release sets them.";
    SteamDesktopOnly =>
        "Aby dodać launcher do Steam, uruchom go raz w\u{a0}trybie pulpitu, poza Steam.",
        "To add the launcher to Steam, run it once in desktop mode, outside Steam.";
    Back => "Wstecz", "Back";
    // The one button of a message that only says something (a refused import).
    Close => "Zamknij", "Close";
    Select => "Wybierz", "Select";
    // What Left and Right do on a row whose value they change (the hint bar).
    Change => "Zmień", "Change";
    // What the D-pad does where A has nothing to do (Home's tile at work).
    Navigate => "Nawigacja", "Navigate";
    // Up and Down in a dialog whose text is longer than the window (the update's notes).
    Scroll => "Przewiń", "Scroll";
    // The hint bar while the game runs: no button of the launcher does anything.
    GameHasControls => "Pad steruje teraz grą", "The pad controls the game now";

    // Where a setting stands, beside its switch.
    On => "włączone", "on";
    Off => "wyłączone", "off";
    Unavailable => "niedostępne", "unavailable";

    // What failed, as the heading of the failure message.
    FailedPlay => "Gra się nie uruchomiła", "The game did not start";
    // Play refused before the start: the heading over the list of what is missing, and its button.
    // Ending the running game from Home's tile: A's word, the question (the focus on „Anuluj”) and the toast after.
    StopGame => "Zakończ grę", "End the game";
    ConfirmStopTitle => "Zakończyć grę?", "End the game?";
    ConfirmStop => "Niezapisany postęp może przepaść. Gra dostanie 5 sekund na zamknięcie, potem zostanie zamknięta siłą.",
        "Unsaved progress may be lost. The game gets 5 seconds to close, then it is closed by force.";
    GameStopped => "Gra została zakończona.", "The game was ended.";
    MissingTitle => "Grze czegoś brakuje", "The game is missing something";
    ModsBlockedTitle => "Te mody nie działają razem", "These mods do not work together";
    ModsFixSearching => "Szukam wersji, które działają razem…", "Looking for versions that work together…";
    ModsFixNone => "Nie znalazłem naprawy. Wyłącz jeden z\u{a0}tych modów w\u{a0}Mody.", "No fix found. Disable one of these mods in Mods.";
    ModsFixChoose => "Wybierz naprawę; potem gra uruchomi się sama.", "Choose a fix; the game then starts by itself.";
    ModsFixing => "Naprawiam mody…", "Fixing the mods…";
    FabricRefused => "Fabric nie uruchomił gry:", "Fabric did not start the game:";
    LibModRestored => "Przywrócono poprzednią wersję.", "The previous version is back.";
    LibRestorePrevious => "Przywróć poprzednią", "Restore the previous one";
    LibPackUp => "Wyżej", "Up";
    LibPackDown => "Niżej", "Down";
    LibMakeOwn => "Zrób z\u{a0}tego swoją grę", "Make it your own game";
    LibDuplicate => "Duplikuj", "Duplicate";
    LibDuplicateTitle => "Zduplikować tę grę?", "Duplicate this game?";
    LibDuplicateText =>
        "Powstanie „{} (kopia)”: te same ustawienia, mody i\u{a0}konfiguracja. Światy tylko, jeśli je zaznaczysz.",
        "“{} (copy)” is made: the same settings, mods and config. Worlds only if you tick them.";
    LibCopyWorlds => "Kopiuj też światy", "Copy the worlds too";
    LibDuplicated => "Kopia gry jest gotowa: znajdziesz ją w\u{a0}Moich grach.",
        "The copy of the game is ready: it is in My games.";
    LibMadeOwn => "Twoja gra jest gotowa: zmieniaj ją, jak chcesz.", "Your own game is ready: change it as you like.";
    LibReadyPackFixed => "Gotowa paczka zostaje taka, jak ją zaplanowaliśmy. Żeby coś w\u{a0}niej zmienić, zrób z\u{a0}niej swoją grę.",
        "A ready pack stays as we planned it. To change something in it, make it your own game.";
    LibRestoreSnapshot => "Przywróć stan sprzed aktualizacji", "Restore the state before the update";
    LibSnapshotRestored => "Przywrócono mody sprzed ostatniej zmiany.", "The mods are back as before the last change.";
    ModsAfterFailure => "Gra nie uruchomiła się po ostatniej zmianie modów.", "The game did not start after the last change of mods.";
    CopyDiag => "Kopiuj diagnostykę", "Copy diagnostics";
    FailedJava => "Nie udało się zaktualizować Javy", "Java could not be updated";
    FailedRepair => "Nie udało się naprawić instalacji", "The install could not be repaired";
    FailedVersions => "Nie udało się przywrócić wersji", "The versions could not be restored";
    FailedCheck => "Test się nie powiódł", "The test failed";
    FailedSave => "Nie udało się zapisać ustawień", "The settings could not be saved";
    FailedLogout => "Nie udało się wylogować", "Signing out failed";
    FailedSteam => "Nie udało się dodać launchera do Steam",
        "The launcher could not be added to Steam";
    FailedOther => "Coś poszło nie tak", "Something went wrong";

    // Next-step buttons of a failure message (`Back` is above).
    Retry => "Spróbuj ponownie", "Try again";
    SignIn => "Zaloguj się", "Sign in";
    NewCode => "Nowy kod", "New code";
    OpenAdvanced => "Otwórz Zaawansowane", "Open Advanced";

    // One per `ErrorKind` (`AppNotApproved` is `WaitingApproval`).
    // A network failure names its service (`Failure::service`): only the sign-in's speaks of Microsoft.
    ErrNetwork =>
        "Brak połączenia z\u{a0}internetem albo serwer nie odpowiada. Spróbuj za chwilę.",
        "No internet connection, or a server is not answering. Try again in a\u{a0}moment.";
    ErrNetworkSignIn =>
        "Nie można połączyć się z\u{a0}Microsoft. Gra wymaga internetu: przy każdym uruchomieniu Microsoft potwierdza konto.",
        "Cannot reach Microsoft. The game needs the internet: at every start Microsoft confirms the account.";
    ErrNetworkService =>
        "Serwer {} nie odpowiada albo nie ma połączenia z\u{a0}internetem. Spróbuj za chwilę.",
        "{} is not answering, or there is no internet connection. Try again in a\u{a0}moment.";
    ErrDiskFull => "Dysk jest pełny. Zwolnij miejsce i\u{a0}spróbuj\u{a0}ponownie.",
        "The disk is full. Free some space and try\u{a0}again.";
    ErrBadServerData =>
        "Pobrany plik nie przeszedł kontroli bezpieczeństwa i\u{a0}został odrzucony. Spróbuj ponownie później.",
        "A downloaded file failed its safety check and was discarded. Try again later.";
    ErrLocalConfig =>
        "Ustawienia gry są nieprawidłowe. Otwórz Zaawansowane i\u{a0}wybierz „Przywróć domyślne”.",
        "The game settings are invalid. Open Advanced and choose “Restore default”.";
    ErrSignInAgain => "Zaloguj się ponownie.", "Sign in again.";
    ErrNotOwned => "To konto nie ma Minecraft: Java Edition. Zaloguj się innym kontem.",
        "This account does not own Minecraft: Java Edition. Sign in with another account.";
    ErrUnsupported =>
        "Ta wersja gry nie jest obsługiwana. Wróć i\u{a0}wybierz „Przywróć domyślne” w\u{a0}Zaawansowane.",
        "This game version is not supported. Go back and choose “Restore default” under Advanced.";
    ErrBusy => "Druga kopia launchera już działa albo instaluje grę. Wyjdź z\u{a0}tej i\u{a0}wróć do tamtej.",
        "Another copy of the launcher is running already, or is installing the game. Quit this one and go back to the other.";
    ErrHalfMoved =>
        "Przejście tej gry na nowszą wersję zostało przerwane, a\u{a0}inny program blokuje jej folder. Pliki są bezpieczne. Zamknij inne programy i\u{a0}spróbuj ponownie. Do tego czasu możesz grać w\u{a0}kopię poprzedniej wersji z\u{a0}Moich gier.",
        "Moving this game to a newer version was interrupted, and another program holds its folder. The files are safe. Close other programs and try again. Until then you can play the copy of the previous version in My games.";
    ErrOther =>
        "Coś poszło nie tak. Szczegóły są w\u{a0}dzienniku: Ustawienia\u{a0}→\u{a0}Diagnostyka\u{a0}→\u{a0}Zapisz\u{a0}raport.",
        "Something went wrong. Details are in the log: Settings\u{a0}→\u{a0}Diagnostics\u{a0}→\u{a0}Save\u{a0}report.";
    CloseGameFirst => "Najpierw zamknij grę.", "Close the game first.";
    ErrCannotStart => "Coś przeszkodziło mu przy starcie. Wyjdź i\u{a0}uruchom launcher ponownie.",
        "Something stopped it as it started. Quit and start the launcher again.";

    // Sign-in reasons that say more than their kind (`XboxRefused` carries a code: see
    // `failure_text`).
    AuthDeclined => "Logowanie zostało odrzucone.", "Sign-in was declined.";
    AuthCodeExpired => "Kod wygasł. Wybierz „Nowy kod”, aby pobrać nowy.",
        "The code expired. Choose “New code” to get a new one.";
    AuthRefreshRejected => "Sesja wygasła. Zaloguj się ponownie.",
        "Your session expired. Sign in again.";
    AuthNoXboxAccount => "To konto nie ma profilu Xbox. Załóż go na xbox.com i\u{a0}spróbuj ponownie.",
        "This account has no Xbox profile. Create one at xbox.com and try again.";
    AuthChildAccount => "To konto dziecka. Dorosły musi dodać je do swojej rodziny Microsoft, potem spróbuj ponownie.",
        "This is a child account. An adult must add it to their Microsoft family, then try again.";
    AuthMultiplayerBlocked => "To konto dziecka nie może grać z\u{a0}innymi. Rodzic może na to pozwolić w\u{a0}ustawieniach prywatności Xbox tego konta.",
        "This child account may not play with others. A parent can allow it in the account’s Xbox privacy settings.";
    AuthNoProfile => "Najpierw utwórz profil gracza na minecraft.net.",
        "Create a player profile at minecraft.net first.";
    // The screen shown instead of Home when this launcher cannot run (another copy runs, or
    // it could not start): a heading and what to do.
    BusyTitle => "Launcher jest już otwarty", "The launcher is already open";
    BusyText =>
        "Druga kopia launchera już działa albo właśnie instaluje grę. Wyjdź z\u{a0}tej i\u{a0}wróć do tamtej.",
        "Another copy of the launcher is already running or installing the game. Quit this one and go back to the other.";
    BrokenTitle => "Launcher się nie uruchomił", "The launcher did not start";

    // Install phases.
    PhaseMetadata => "Sprawdzanie wersji", "Checking versions";
    PhaseLibraries => "Pobieranie bibliotek", "Downloading libraries";
    PhaseAssets => "Pobieranie zasobów gry", "Downloading assets";
    PhaseRuntime => "Pobieranie Javy", "Downloading Java";
    PhaseFinishing => "Kończenie instalacji", "Finishing the install";

    // Launch warnings: what the player gets, in plain words and in the present tense. They
    // come up as the game starts, so they must read right beside a tile that says the game
    // is ready and beside one that says it runs.
    WarnOptionLeftOut =>
        "Jedna z\u{a0}opcji uruchamiania tej gry jest zablokowana i\u{a0}nie działa. Zobacz Zaawansowane.",
        "One of this game’s launch options is blocked and does not work. See Advanced.";
    WarnWrapperMissing =>
        "Programu z\u{a0}„Polecenie startowe” nie ma w\u{a0}systemie, więc gra działa bez niego.",
        "The program of “Launch command” is not on this system, so the game runs without it.";

    // Screen titles and the items that open them (`LoginTitle` and `Advanced` are above).
    AppName => "Playergency Launcher", "Playergency Launcher";
    Account => "Konto", "Account";
    Accounts => "Konta", "Accounts";
    Settings => "Ustawienia", "Settings";
    Steam => "Steam", "Steam";
    Diagnostics => "Diagnostyka", "Diagnostics";
    About => "O\u{a0}launcherze", "About the launcher";
    DemoBadge => "TRYB DEMO", "DEMO MODE";

    // The Java tile on Home says what A does, by state (`Play` is above), or what it is
    // doing.
    CtaUpdate => "Zaktualizuj i\u{a0}graj", "Update and play";
    CtaInstall => "Zainstaluj i\u{a0}graj", "Install and play";
    CtaNoGame => "Wybierz grę w\u{a0}Bibliotece", "Choose a game in the Library";
    CtaRepair => "Napraw i\u{a0}graj", "Repair and play";
    CtaSignIn => "Zaloguj się, aby grać", "Sign in to play";
    TileChecking => "Sprawdzanie…", "Checking…";
    TileStarting => "Uruchamianie…", "Starting…";
    TileInstalling => "Instalowanie gry…", "Installing the game…";
    TileUpdating => "Aktualizowanie gry…", "Updating the game…";
    TileRepairing => "Naprawianie gry…", "Repairing the game…";
    TileUpdatingJava => "Aktualizowanie Javy…", "Updating Java…";
    TileLaunching => "Gra się uruchamia…", "The game is starting…";
    TileRunning => "Gra jest uruchomiona", "The game is running";
    TileStopping => "Kończenie gry", "Ending the game";
    // After a game that ended with an error: the tile's action (A plays again), and a
    // report is offered under the column.
    PlayAgain => "Graj ponownie", "Play again";
    // What A does on the tile, for the hint bar: the tile's action as one verb (`Play`,
    // `SignIn` and `PlayAgain` are the others).
    VerbInstall => "Zainstaluj", "Install";
    VerbUpdate => "Zaktualizuj", "Update";
    VerbRepair => "Napraw", "Repair";
    ReportOffer => "Raport pomoże znaleźć przyczynę.", "A report helps to find the cause.";

    // The line under it: the state at a glance.
    HintReady => "Gra jest gotowa.", "The game is ready.";
    HintUpdate => "Aktualizacja pobierze się przed startem gry.",
        "The update downloads before the game starts.";
    HintNoGame => "Stwórz własną grę albo zainstaluj gotową paczkę.",
        "Make your own game or install a ready pack.";
    HintInstall => "Gra pobierze się przed pierwszym uruchomieniem.",
        "The game downloads before its first start.";
    HintRepair => "Brakujące pliki pobiorą się przed startem gry.",
        "The missing files download before the game starts.";
    HintSignIn => "Potrzebne jest konto Microsoft z\u{a0}kupioną\u{a0}grą.",
        "You need a Microsoft account that owns the game.";
    HintLaunching => "Okno gry zaraz się pojawi.", "The game window will appear in a moment.";
    HintStarting => "Microsoft potwierdza konto.", "Microsoft is confirming the account.";
    HintRunning => "Wybierz kafelek, aby zakończyć grę.",
        "Select the tile to end the game.";

    // Answers of the shell.
    OtherJobRunning => "Trwa inna operacja.", "Another operation is in progress.";
    // Leaves the launcher (Home's lower row, Settings, Busy). Never "Zamknij": that is what
    // the player does to the game.
    Quit => "Wyjdź", "Quit";
    Ok => "OK", "OK";
    Yes => "Tak", "Yes";
    No => "Nie", "No";

    // Sign-in and account.
    LoginStarting => "Łączenie z\u{a0}Microsoft…", "Connecting to Microsoft…";
    LoginStartingHint => "Kod do logowania pojawi się za chwilę.",
        "The sign-in code will appear in a moment.";
    CodeExpired => "Kod wygasł.", "The code has expired.";
    // The headings of the sign-in screen's states; the sentence under each says why.
    WaitingTitle => "Logowanie jeszcze nie działa", "Sign-in does not work yet";
    NotConfiguredTitle => "Logowanie nie jest jeszcze dostępne", "Sign-in is not available yet";
    LoginFailedTitle => "Logowanie się nie udało", "Sign-in failed";
    // A code that ran out is routine, not an error: its own heading and what to do.
    CodeExpiredTitle => "Kod wygasł", "The code has expired";
    CodeExpiredStep => "Wybierz „Nowy kod”, aby pobrać nowy.",
        "Choose “New code” to get a new one.";
    // The header of the sign-in screen while it offers no sign-in (not available, waiting,
    // failed): "Zaloguj się…" above "nie można się zalogować" would contradict itself.
    // The same words as „Zaloguj się kontem Microsoft” (review 1.0 #25: two names for one screen).
    LoginTitleNeutral => "Logowanie kontem Microsoft", "Microsoft account sign-in";
    NotSignedIn => "Nie zalogowano", "Not signed in";
    SignOut => "Wyloguj", "Sign out";
    ConfirmLogoutTitle => "Wylogować to konto?", "Sign this account out?";
    ConfirmLogout =>
        "Konto zniknie z\u{a0}launchera. Aby znowu grać, zaloguj się kontem Microsoft.",
        "The account is removed from the launcher. To play again, sign in with your Microsoft account.";
    // A question over the screen has a heading (the question) and a sentence under it (what
    // happens then), as a failure has.
    ConfirmRepairTitle => "Naprawić instalację?", "Repair the install?";
    ConfirmRepair =>
        "Launcher sprawdzi wszystkie pliki gry i\u{a0}pobierze uszkodzone ponownie.",
        "The launcher checks every game file and downloads the broken ones again.";
    ConfirmRestoreVersionsTitle => "Przywrócić domyślną wersję gry?",
        "Restore the default game version?";
    ConfirmRestoreVersions =>
        "Domyślna jest najnowsza. Pobierze się przy następnym uruchomieniu gry.",
        "The default is the latest one. It downloads at the next start of the game.";

    // Settings rows.
    Language => "Język", "Language";
    LanguageName => "Polski", "English";
    LanguageChoose => "Wybierz język / Choose language", "Wybierz język / Choose language";
    LanguageLater => "Możesz go później zmienić w\u{a0}Ustawieniach. / You can change it later in Settings.",
        "Możesz go później zmienić w\u{a0}Ustawieniach. / You can change it later in Settings.";
    AddToSteam => "Dodaj do Steam", "Add to Steam";

    // The first start's setup (`Screen::FirstStart`). `{}` is filled: the step's number, then the count.
    FirstStartTitle => "Pierwsze uruchomienie", "First start";
    SetupStepOf => "Krok {} z\u{a0}{}", "Step {} of\u{a0}{}";
    SetupAccountText =>
        "Do gry potrzebne jest konto Microsoft z\u{a0}kupionym Minecraft: Java Edition. Możesz zalogować się teraz albo przy pierwszym „Graj”.",
        "Playing needs a Microsoft account that owns Minecraft: Java Edition. Sign in now, or when you first press Play.";
    SetupSkip => "Pomiń – zaloguję się później", "Skip – sign in later";
    SetupSignedInText =>
        "Wszystko gotowe. Gra pobierze się przed pierwszym uruchomieniem.",
        "All set. The game downloads before its first start.";
    SetupDone => "Gotowe – Graj", "Done – Play";
    SetupVrTitle => "Minecraft w\u{a0}VR", "Minecraft in VR";
    SetupVrText =>
        "Graj w\u{a0}Minecrafta w\u{a0}goglach VR przez SteamVR. Po włączeniu w\u{a0}Bibliotece pojawi się nasza paczka VR z\u{a0}Vivecraftem, pobierze się i\u{a0}od razu będzie ustawiona do gry.",
        "Play Minecraft in a VR headset through SteamVR. Switched on, our VR pack with Vivecraft appears in the Library, downloads and is set to play at once.";
    SetupVrSkip => "Pomiń", "Skip";

    // Ustawienia → Aktualizacje and the update messages. `{}` is filled.
    Updates => "Aktualizacje", "Updates";
    UpdateMode => "Instalowanie aktualizacji", "Installing updates";
    UpdateModeAsk => "Pytaj", "Ask";
    UpdateModeAuto => "Automatycznie", "Automatic";
    UpdateModeManual => "Tylko ręcznie", "Manual only";
    UpdateCheck => "Sprawdź aktualizacje", "Check for updates";
    UpdateInstall => "Aktualizuj do {}", "Update to {}";
    UpdateNow => "Aktualizuj", "Update";
    UpdateRestart => "Uruchom ponownie", "Restart";
    UpdateVersion => "Wersja {}", "Version {}";
    UpdateOfferTitle => "Dostępna nowa wersja {}", "New version {} available";
    UpdateReadyTitle => "Wersja {} jest gotowa", "Version {} is ready";
    UpdateReadyText =>
        "Uruchom launcher ponownie, aby z\u{a0}niej korzystać. Twoje światy i\u{a0}ustawienia zostają.",
        "Restart the launcher to use it. Your worlds and settings stay.";
    UpdateAutoDone =>
        "Zainstalowano wersję {}. Działa od następnego uruchomienia.",
        "Version {} is installed. It runs from the next start.";
    UpdateStatusIdle => "Launcher sprawdza aktualizacje sam, co kilka godzin.", "The launcher checks for updates itself, every few hours.";
    UpdateStatusManual => "Aktualizacje sprawdzisz tylko tym przyciskiem.", "Updates are checked only with this button.";
    UpdateChecking => "Sprawdzanie…", "Checking…";
    UpdateUpToDate => "Masz najnowszą wersję.", "You have the latest version.";
    UpdateAvailable => "Dostępna jest wersja {}.", "Version {} is available.";
    UpdateDownloading => "Pobieranie… {}%", "Downloading… {}%";
    UpdatePaused =>
        "Pobieranie czeka, aż gra się zakończy.",
        "The download waits until the game ends.";
    UpdateInstalled =>
        "Wersja {} jest zainstalowana. Działa od następnego uruchomienia.",
        "Version {} is installed. It runs from the next start.";
    UpdateKnownBad =>
        "Wersja {} nie uruchomiła się tu wcześniej. Poczekaj na następną.",
        "Version {} did not start here before. Wait for the next one.";
    UpdateTooOld =>
        "Wersji {} nie da się zainstalować z\u{a0}tej. Zainstaluj ją ręcznie.",
        "Version {} cannot be installed from this one. Install it by hand.";
    UpdateRolledBack =>
        "Wersja {} nie uruchomiła się. Przywrócono wersję {}.",
        "Version {} did not start. Version {} is back.";
    UpdateSwapFailed =>
        "Nie udało się zainstalować wersji {}. Zamknij wszystkie okna launchera i\u{a0}uruchom go ponownie.",
        "Version {} could not be installed. Close every launcher window and start it again.";
    UpdateFailNetwork =>
        "Nie udało się połączyć z\u{a0}serwerem aktualizacji. Spróbuję później.",
        "Could not reach the update server. I will try again later.";
    // A refused update says that nothing changed and the way on (review 1.0 #23): „Sprawdź aktualizacje” again
    // later, or the launcher from its page.
    UpdateFailSignature =>
        "Pobrana aktualizacja nie przeszła kontroli podpisu i\u{a0}została odrzucona. Nic się nie zmieniło – spróbuj później albo pobierz launcher z\u{a0}playergency.com/launcher.",
        "The downloaded update failed its signature check and was refused. Nothing changed – try again later, or get the launcher from playergency.com/launcher.";
    UpdateFailChecksum =>
        "Pobrany plik aktualizacji był uszkodzony i\u{a0}został usunięty. Nic się nie zmieniło – spróbuj ponownie.",
        "The downloaded update file was damaged and was deleted. Nothing changed – try again.";
    UpdateFailPreflight =>
        "Nowa wersja nie uruchamia się na tym urządzeniu. Zostaje obecna.",
        "The new version does not start on this device. The current one stays.";
    UpdateFailDisk =>
        "Nie udało się zapisać aktualizacji na dysku. Sprawdź, czy jest na nim wolne miejsce, i\u{a0}spróbuj ponownie.",
        "Could not write the update to disk. Check that it has free space and try again.";
    UpdateFlatpak =>
        "Aktualizacje wersji Flatpak pojawią się wkrótce.",
        "Updates of the Flatpak version are coming soon.";
    UpdateFailPortal =>
        "Aktualizacja potrzebuje raz Twojej zgody, a\u{a0}tryb gry nie umie o\u{a0}nią zapytać. Raz w\u{a0}trybie pulpitu: uruchom launcher, Aktualizuj i\u{a0}potwierdź – potem aktualizuje się też w\u{a0}trybie gry. Albo zaktualizuj go w\u{a0}sklepie (Discover, Bazaar).",
        "The update needs your OK once, and Gaming Mode cannot ask for it. Once in Desktop Mode: start the launcher, Update and confirm – after that it updates in Gaming Mode too. Or update it in the store (Discover, Bazaar).";
    UpdateFailPortalDesktop =>
        "Aktualizacja nie została dozwolona. Naciśnij Aktualizuj jeszcze raz i\u{a0}potwierdź albo zaktualizuj launcher w\u{a0}sklepie (Discover, Bazaar).",
        "The update was not allowed. Press Update again and confirm, or update the launcher in the store (Discover, Bazaar).";
    UpdatePackage =>
        "Nową wersję zainstaluje menedżer pakietów.",
        "Your package manager installs new versions.";
    UpdateUnmanaged =>
        "Ta kopia launchera nie aktualizuje się sama.",
        "This copy of the launcher does not update itself.";

    // Steam: the first start's offer, the question before Steam is closed, the Steam screen.
    SteamOffer => "Dodać Playergency Launcher do Steam?", "Add Playergency Launcher to Steam?";
    SteamPadHint => "Uruchom launcher przez Steam, żeby działał pad", "Start the launcher through Steam for the pad to work";
    SteamPadHintAdded => "skrót jest już w\u{a0}Steam", "its shortcut is in Steam";
    SteamPadHintNotAdded => "dodaj go: Ustawienia → Dodaj do Steam", "add it: Settings → Add to Steam";
    SteamPadHintHide => "Nie pokazuj więcej", "Don’t show again";
    SteamOfferNever => "Nie pytaj ponownie", "Don’t ask again";
    // Every Steam account of this device gets the shortcut.
    SteamOfferText =>
        "Launcher pojawi się w\u{a0}bibliotece Steam z\u{a0}okładką i\u{a0}ikoną, na każdym koncie Steam na tym urządzeniu, więc uruchomisz go też w\u{a0}trybie gry. Jeśli Steam działa, launcher najpierw zapyta, czy może go zamknąć.",
        "The launcher appears in the Steam library with its cover and icon, on every Steam account on this device, so you can start it in gaming mode too. If Steam is running, the launcher asks first whether it may close it.";
    Add => "Dodaj", "Add";
    Later => "Później", "Later";
    SteamRestartTitle => "Zamknąć Steam?", "Close Steam?";
    SteamRestartText =>
        "Steam działa, a\u{a0}launcher można dodać tylko przy zamkniętym Steam. Zamknięcie przerwie grę uruchomioną w\u{a0}Steam, pobieranie i\u{a0}rozmowy głosowe. Po dodaniu Steam uruchomi się ponownie.",
        "Steam is running, and the launcher can only be added while Steam is closed. Closing it stops a game running in Steam, downloads and voice chats. Steam starts again once the launcher is added.";
    CloseSteamAndAdd => "Zamknij Steam i\u{a0}dodaj", "Close Steam and add";
    Cancel => "Anuluj", "Cancel";
    SteamAddTitle => "Dodaj launcher do Steam", "Add the launcher to Steam";
    SteamIntro =>
        "Launcher doda się do biblioteki Steam jako „Playergency Launcher”, z\u{a0}okładką i\u{a0}ikoną, na każdym koncie Steam na tym urządzeniu. Potem uruchomisz go także w\u{a0}trybie gry.",
        "The launcher adds itself to the Steam library as “Playergency Launcher”, with its cover and icon, for every Steam account on this device. After that you can start it in gaming mode too.";
    SteamIntroRestart =>
        "Jeśli Steam działa, trzeba go będzie na chwilę zamknąć – launcher najpierw zapyta.",
        "If Steam is running, it has to be closed for a moment – the launcher asks first.";
    SteamAddedTitle => "Launcher jest już w\u{a0}Steam", "The launcher is in Steam already";
    SteamAddedText =>
        "Dodaj go ponownie, aby odświeżyć skrót i\u{a0}grafiki, na przykład na nowym koncie Steam.",
        "Add it again to refresh the shortcut and the artwork, for example for a new Steam account.";
    AddAgain => "Dodaj ponownie", "Add again";
    SteamWorking => "Dodawanie do Steam…", "Adding to Steam…";
    SteamWorkingText =>
        "To potrwa chwilę. Możesz wrócić: dodawanie skończy się samo.",
        "This takes a moment. You can go back: adding finishes by itself.";
    SteamClosing => "Zamykanie Steam i\u{a0}dodawanie launchera…", "Closing Steam and adding the launcher…";
    SteamClosingText =>
        "To może potrwać do\u{a0}minuty. Możesz wrócić: dodawanie skończy się samo, a\u{a0}Steam uruchomi się ponownie.",
        "This can take up to a\u{a0}minute. You can go back: adding finishes by itself, and Steam starts again.";
    SteamInLibrary =>
        "Skrót jest w\u{a0}bibliotece Steam, wśród gier spoza Steam.",
        "The shortcut is in the Steam library, among the non-Steam games.";
    SteamRestarted =>
        "Steam był zamknięty na czas dodawania i\u{a0}uruchomił się ponownie.",
        "Steam was closed while adding and has started again.";
    SteamNothingAdded =>
        "Nie udało się dodać launchera do Steam",
        "The launcher could not be added to Steam";
    SteamAccountAdded => "dodano", "added";
    SteamAccountDamaged =>
        "plik skrótów jest uszkodzony – nic nie zmieniono",
        "shortcuts file damaged – nothing changed";
    SteamAccountNotWritten => "nie udało się zapisać plików", "the files could not be written";
    SteamAccountDuplicate => "dodano, ale został też stary skrót", "added, but an old shortcut is still here";
    SteamNotWrittenNote =>
        "Raport w\u{a0}Diagnostyce wyjaśni, dlaczego nie udało się zapisać plików.",
        "The report in Diagnostics says why the files could not be written.";
    SteamDuplicateNote =>
        "Stary skrót launchera usuń ręcznie w\u{a0}bibliotece Steam, aby nie był na liście dwa razy.",
        "Remove the old launcher shortcut by hand in the Steam library, so it is not listed twice.";
    // Where a shortcuts file is damaged nothing was changed: the launcher is added there by
    // hand (Steam's own Polish menu words: „Dodaj grę”, „Dodaj grę spoza Steam”).
    SteamDamagedByHand =>
        "Na koncie z\u{a0}uszkodzonym plikiem dodaj launcher ręcznie: w\u{a0}Steam wybierz „Dodaj grę”, „Dodaj grę spoza Steam” i\u{a0}wskaż plik:",
        "On an account with a damaged file, add the launcher by hand: in Steam choose “Add a Game”, “Add a\u{a0}Non-Steam Game” and pick the file:";
    SteamFlatpakNote =>
        "Steam z\u{a0}Flatpaka nie jest obsługiwany: działa w\u{a0}piaskownicy i\u{a0}nie widzi launchera w\u{a0}katalogu domowym. Do grania używaj Steam zainstalowanego z\u{a0}pakietów systemu.",
        "Steam from Flatpak is not supported: it runs in a sandbox and cannot see the launcher in the home folder. To play, use Steam installed from the system’s packages.";
    SteamFlatpakTitle => "Steam z\u{a0}Flatpaka nie jest obsługiwany", "Steam from Flatpak is not supported";
    SteamFlatpakText =>
        "Steam z\u{a0}Flatpaka działa w\u{a0}piaskownicy i\u{a0}nie widzi launchera, który jest w\u{a0}katalogu ~/.local. Zainstaluj Steam z\u{a0}pakietów systemu (na przykład pakiet „steam” dystrybucji), uruchom go raz i\u{a0}dodaj launcher ponownie.",
        "Steam from Flatpak runs in a sandbox and cannot see the launcher, which is in ~/.local. Install Steam from the system’s packages (for example the distribution’s “steam” package), start it once and add the launcher again.";
    SteamNoAccountTitle =>
        "Steam nie ma jeszcze konta na tym urządzeniu",
        "Steam has no account on this device yet";
    SteamNoAccountText =>
        "Zaloguj się w\u{a0}Steam, potem wróć tutaj i\u{a0}wybierz „Sprawdź ponownie”.",
        "Sign in to Steam, then come back here and choose “Check again”.";
    SteamNotFoundTitle => "Nie znaleziono Steam", "Steam was not found";
    SteamNotFoundText =>
        "Zainstaluj Steam, zaloguj się i\u{a0}uruchom go raz, potem wróć tutaj i\u{a0}wybierz „Sprawdź ponownie”.",
        "Install Steam, sign in and start it once, then come back here and choose “Check again”.";
    SteamDesktopTitle => "Dodawanie działa tylko na pulpicie", "Adding works on the desktop only";
    SteamDesktopText =>
        "Launcher uruchomiono ze Steam, a\u{a0}wtedy plików Steam nie można zmieniać. Przełącz się na pulpit i\u{a0}dodaj launcher stamtąd:",
        "Steam’s files cannot be changed while Steam runs the launcher. Add it from the desktop:";
    // The way to the desktop, one step to a line (Steam's own Polish menu labels:
    // „Zasilanie”, „Przełącz na pulpit”).
    SteamDesktopStep1 => "Naciśnij przycisk Steam.", "Press the Steam button.";
    SteamDesktopStep2 => "Wybierz „Zasilanie”.", "Choose “Power”.";
    SteamDesktopStep3 => "Wybierz „Przełącz na\u{a0}pulpit”.", "Choose “Switch to Desktop”.";
    SteamDesktopStep4 =>
        "Na pulpicie uruchom launcher i\u{a0}wybierz „Dodaj do\u{a0}Steam”.",
        "On the desktop, start the launcher and choose “Add to Steam”.";
    SteamTimeoutTitle => "Steam nie zamknął się na czas", "Steam did not close in time";
    SteamTimeoutText =>
        "Nic nie zostało zmienione, a\u{a0}Steam nadal działa. Zakończ w\u{a0}nim grę i\u{a0}pobieranie, zamknij go (w\u{a0}menu Steam wybierz „Wyjdź”) i\u{a0}spróbuj ponownie.",
        "Nothing was changed, and Steam is still running. Stop any game and download in it, quit it (in the Steam menu choose “Exit”) and try again.";
    Done => "Gotowe", "Done";
    MoreBelow => "Więcej poniżej", "More below";
    CheckAgain => "Sprawdź ponownie", "Check again";

    // Zaawansowane: each row's name and its one-line explanation (`RestoreDefault`,
    // `GameModeAbsent` are above).
    AdvHeap => "Pamięć dla gry", "Memory for the game";
    AdvHeapHelp => "Ile pamięci RAM może zająć gra.", "How much RAM the game may use.";
    AdvGameRes => "Rozdzielczość gry", "Game resolution";
    AdvGameResHelp => "Gdy gra się zacina, wybierz mniejszą. Steam powiększy obraz na cały ekran.",
        "If the game stutters, pick a smaller one. Steam stretches the picture to the whole screen.";
    AdvGameResOld => "Minecraft sprzed 1.6 ma stałą wielkość okna. Mniejszą wybierzesz tylko w\u{a0}podzielonym ekranie.",
        "Minecraft before 1.6 has a fixed window size. A smaller one works only in split screen.";
    GameResNative => "Jak w\u{a0}Steamie", "Same as Steam";
    SplitGameResHelp => "Z\u{a0}gry gracza 1: {}. Mniejsza pomaga, gdy gra się zacina.",
        "From player 1’s game: {}. A smaller one helps when the game stutters.";
    SplitGameRes => "Rozdzielczość gry: {}", "Game resolution: {}";
    AdvGameLang => "Język gry", "Game language";
    AdvGameLangHelp => "Język Minecrafta w\u{a0}tej grze. Zmiana w\u{a0}grze zostaje zapamiętana.",
        "Minecraft’s language in this game. A change made in the game is kept.";
    AdvGameMode => "GameMode", "GameMode";
    GameModeFound => "GameMode wykryty – system przyspiesza grę na czas rozgrywki.",
        "GameMode detected – the system speeds the game up while it runs.";
    AdvMangoHud => "MangoHud", "MangoHud";
    MangoHudFound => "Nakładka z\u{a0}FPS i\u{a0}obciążeniem. Dla każdej gry na tym urządzeniu.",
        "An overlay with FPS and load. For every game on this device.";
    MangoHudAbsent => "MangoHud nie jest zainstalowany – gra uruchomi się bez nakładki.",
        "MangoHud is not installed – the game starts without the overlay.";
    MangoHudInGamingMode => "W\u{a0}trybie gry nakładkę daje Steam: przycisk …, Wydajność.",
        "In gaming mode Steam gives the overlay: the … button, Performance.";
    AdvJavaPath => "Java gry", "Game’s Java";
    AdvJavaPathHelp => "Automatyczna: Java z\u{a0}Mojang. Strzałkami wybierzesz Javę z\u{a0}systemu.",
        "Automatic: Java from Mojang. The arrows pick a Java of the system.";
    AdvJavaPathNone => "Automatyczna: Java z\u{a0}Mojang, dobrana do wersji gry.",
        "Automatic: Java from Mojang, matched to the game’s version.";
    JavaAuto => "Automatyczna", "Automatic";
    JavaOwn => "własna", "own";
    AdvLogs => "Dzienniki i\u{a0}awarie", "Logs and crashes";
    LogsNone => "Ta gra nie ma jeszcze dzienników ani raportów awarii.",
        "This game has no logs or crash reports yet.";
    LogCause => "Przyczyna", "Cause";
    LogPrev => "Poprzedni", "Previous";
    LogNext => "Następny", "Next";
    LogFolderFailed => "Nie udało się otworzyć folderu.", "The folder could not be opened.";
    LogKindCrash => "Raport awarii", "Crash report";
    LogKindJvm => "Awaria Javy", "Java crash";
    LogKindLatest => "Ostatni dziennik gry", "The game’s last log";
    LogKindRun => "Uruchomienie", "Run";
    LogKindLauncher => "Dziennik launchera", "Launcher log";
    AdvLogsHelp => "Ostatnie uruchomienia tej gry i\u{a0}raporty awarii, przyczyna na górze.",
        "This game’s last runs and crash reports, the cause on top.";
    AdvJava => "Sprawdź aktualizację Javy", "Check for a Java update";
    AdvJavaNone => "Java pobierze się razem z\u{a0}grą, przy pierwszym uruchomieniu.",
        "Java downloads with the game, at its first start.";
    AdvJavaChecking => "Sprawdzanie aktualizacji Javy…", "Checking for a Java update…";
    JavaCurrent => "Java jest aktualna", "Java is up to date";
    JavaWasUpdated => "Java zaktualizowana", "Java updated";
    AdvRepair => "Napraw instalację", "Repair the install";
    AdvRepairHelp => "Sprawdza wszystkie pliki gry i\u{a0}pobiera uszkodzone ponownie.",
        "Checks every game file and downloads the broken ones again.";
    AdvRepairing => "Sprawdzanie plików gry…", "Checking the game files…";
    RepairDone => "Pliki gry są sprawdzone i\u{a0}naprawione.",
        "The game files are checked and repaired.";
    AdvJvmArgs => "Argumenty JVM", "JVM arguments";
    AdvJvmArgsHelp => "Dodatkowe opcje Javy, np. -XX:+UseZGC.",
        "Extra options for Java, e.g. -XX:+UseZGC.";
    AdvEnv => "Zmienne środowiskowe", "Environment variables";
    AdvEnvHelp => "Ustawiane grze przy starcie, np. MANGOHUD=1.",
        "Set for the game at start, e.g. MANGOHUD=1.";
    AdvWrapper => "Polecenie startowe", "Launch command";
    AdvWrapperHelp => "Program uruchamiany przed Javą, np. prime-run.",
        "A program run before Java, e.g. prime-run.";
    AdvLaunchTitle => "Opcje uruchamiania", "Launch options";
    AdvLaunchJvmHelp => "Oddzielone spacją. Pamięć ustawia „Pamięć dla gry”.",
        "Separated by spaces. Memory is set by “Memory for the game”.";
    AdvLaunchEnvHelp => "NAZWA=wartość, oddzielone spacją.", "NAME=value, separated by spaces.";
    AdvLaunchWrapperHelp => "Nazwa programu z\u{a0}systemu i\u{a0}jego opcje, bez powłoki.",
        "A program’s name from the system and its options, no shell.";
    LaunchWhyTooLong => "„{}”: za długie albo za dużo pozycji.", "“{}”: too long or too many.";
    LaunchWhyNotAnOption => "„{}” nie jest opcją Javy. Każda zaczyna się od „-”.",
        "“{}” is not a Java option. Each starts with “-”.";
    LaunchWhyMemory => "„{}”: pamięć ustawia wiersz „Pamięć dla gry”.",
        "“{}”: memory is set on the “Memory for the game” row.";
    LaunchWhyAgent => "„{}”: agenty i\u{a0}debugery Javy są zablokowane, bo mogą podmienić logowanie.",
        "“{}”: Java agents and debuggers are blocked: they can replace the sign-in.";
    LaunchWhyDumps =>
        "„{}”: ta opcja zapisuje pamięć gry albo jej polecenie do pliku, a\u{a0}tam jest klucz logowania.",
        "“{}”: this option writes the game’s memory or command line to a file, and the sign-in key is there.";
    LaunchWhyClassPath => "„{}”: ścieżkę klas ustawia launcher.", "“{}”: the launcher sets the class path.";
    LaunchWhyReserved => "„{}”: tę właściwość ustawia albo chroni launcher.",
        "“{}”: the launcher sets or guards this property.";
    LaunchWhyExpansion => "„{}”: „${” nie jest tu rozwijane i\u{a0}jest zablokowane.",
        "“{}”: “${” is not expanded here and is blocked.";
    LaunchWhyEnvName => "„{}”: nazwa zmiennej to litery, cyfry i\u{a0}„_”, bez cyfry na początku.",
        "“{}”: a variable’s name is letters, digits and “_”, not starting with a digit.";
    LaunchWhyEnvReserved => "„{}”: tę zmienną ustawia albo chroni launcher.",
        "“{}”: the launcher sets or guards this variable.";
    LaunchWhyEnvValue => "„{}”: wartość nie może mieć końca linii.", "“{}”: a value cannot hold a line break.";
    LaunchWhyEnvShape => "„{}” to nie NAZWA=wartość.", "“{}” is not NAME=value.";
    LaunchWhyWrapperNotFound => "„{}”: nie ma takiego programu w\u{a0}systemie.",
        "“{}”: there is no such program on this system.";
    LaunchWhyWrapperAsRoot => "„{}”: gra nie może działać jako inny użytkownik.",
        "“{}”: the game cannot run as another user.";
    LaunchWhyWrapperNotAllowed => "„{}”: tu działa tylko prime-run, mangohud, gamemoderun, obs-gamecapture, strangle, nice, taskset i\u{a0}podobne.",
        "“{}”: only prime-run, mangohud, gamemoderun, obs-gamecapture, strangle, nice, taskset and the like work here.";
    LaunchWhyWrapperArg => "„{}”: po nazwie programu tylko jego opcje i\u{a0}liczby.",
        "“{}”: after the program’s name only its options and numbers.";
    LaunchWhyWrapperPath => "„{}”: podaj samą nazwę programu, bez ścieżki.",
        "“{}”: give the program’s name only, without a path.";
    AdvVersion => "Wersja gry", "Game version";
    AdvVersionHelp => "Wybór wersji pojawi się razem z\u{a0}paczkami modów.",
        "Choosing a version comes with mod packs.";
    AdvVersionReset => "Tej wersji nie da się uruchomić. Wybierz „Przywróć domyślne”.",
        "This version cannot be started. Choose “Restore default”.";
    // Zaawansowane without settings to show: none were made yet, or the file cannot be read.
    AdvNoSettings => "Ustawienia gry pojawią się tutaj po jej pierwszym\u{a0}uruchomieniu.",
        "The game’s settings appear here after its first start.";
    // The same state as a card of its own (nothing else is on the screen then): its heading,
    // and the card while the launcher is still finding out.
    AdvNoSettingsTitle => "Nie ma jeszcze ustawień gry", "No game settings yet";
    AdvCheckingText => "Launcher odczytuje ustawienia gry.",
        "The launcher is reading the game’s settings.";
    AdvSettingsUnreadable => "Ustawień gry nie da się odczytać. Zobacz „Wersja gry” niżej.",
        "The game settings cannot be read. See “Game version” below.";
    AdvSettingsUnreadableFile =>
        "Ustawień gry nie da się odczytać: popraw albo usuń plik instances/main/instance.toml w\u{a0}folderze launchera.",
        "The game settings cannot be read: fix or delete instances/main/instance.toml in the launcher’s folder.";
    AdvVersionUnreadable => "Ustawień gry nie da się odczytać. Wybierz „Przywróć domyślne”.",
        "The game settings cannot be read. Choose “Restore default”.";
    VersionsRestored => "Przywrócono domyślną wersję gry.",
        "The default game version is restored.";
    // Values of the rows (`On`, `Off` and `Unavailable` are above).
    Auto => "automatycznie", "automatic";
    Nothing => "brak", "none";
    Unknown => "nieznana", "unknown";
    HeapDefault => "Domyślnie", "Default";

    // Narrow offline play (it goes on by itself, no dialog): the line says why the game is offline, not a limit – there is no in-game block any more.
    OfflinePlay => "Gra offline – serwery logowania są niedostępne", "Offline – sign-in servers unreachable";
    OfflineToast => "Serwery logowania są niedostępne – grasz offline", "Sign-in servers unreachable – playing offline";
    JavaRefused =>
        "Wybrana Java nie działa albo jest za stara dla tej gry. W\u{a0}Zaawansowane, „Java gry”, wybierz inną albo „Automatyczna”.",
        "The chosen Java does not run or is too old for this game. In Advanced, “Game’s Java”, pick another or “Automatic”.";
    OfflineNotInstalled =>
        "Bez internetu tej gry nie da się zainstalować. Połącz się z\u{a0}internetem i\u{a0}spróbuj ponownie.",
        "Without the internet this game cannot be installed. Connect to the internet and try again.";

    // Account.
    AccountMicrosoft => "Konto Microsoft", "Microsoft account";
    AccountPrimary => "Główne konto · Microsoft", "Primary account · Microsoft";
    AccountAdd => "Dodaj konto", "Add account";
    AccountGamertag => "Gamertag", "Gamertag";
    AccountPrimaryExpired => "Główne konto · logowanie wygasło", "Primary account · sign-in expired";
    AccountExpired => "Microsoft · logowanie wygasło", "Microsoft · sign-in expired";
    AccountSignInAgain => "Zaloguj ponownie", "Sign in again";
    AccountMakePrimary => "Ustaw jako główne", "Make primary";
    AccountRemove => "Usuń z\u{a0}tego urządzenia", "Remove from this device";
    // The name-change line (design „Name change – information only”): the launcher only links.
    AccountNameTitle => "Nazwa gracza", "Player name";
    AccountNameRules =>
        "Nazwę gracza zmienisz na minecraft.net – raz na 30\u{a0}dni. 3–16 znaków: litery, cyfry i\u{a0}podkreślnik.",
        "Change your player name on minecraft.net – once every 30 days. 3–16 characters: letters, digits and underscore.";
    AccountNameShowQr => "Pokaż kod QR", "Show QR code";
    AccountNameScan => "Zeskanuj telefonem albo wpisz adres:", "Scan it with your phone or type the address:";
    // Owned editions (only what Microsoft's entitlements positively say) and Java–Bedrock linking.
    // Only what the entitlements positively say; Bedrock is seen only for the PC bundle, so no negative is ever said.
    OwnJava => "Posiadasz wersję Java", "You own the Java edition";
    OwnJavaBedrock => "Posiadasz wersje Java i\u{a0}Bedrock", "You own the Java and Bedrock editions";
    LinkHeading => "Sposoby łączenia kont Java i\u{a0}Bedrock", "Ways to link Java and Bedrock accounts";
    LinkGeyserName => "Geyser i\u{a0}Floodgate", "Geyser and Floodgate";
    LinkGeyserWhen =>
        "Serwery z\u{a0}Geyser, jak Playergency: jedno konto, obie edycje.",
        "Servers running Geyser, like Playergency: one account, both editions.";
    LinkGeyserServerName => "Łączenie kont (Geyser)", "Account linking (Geyser)";
    LinkStep1 => "Z\u{a0}Javy wejdź na link.geysermc.org.", "From Java, join link.geysermc.org.";
    LinkStep2 => "Wpisz /linkaccount – dostaniesz kod.", "Type /linkaccount – you get a code.";
    LinkStep3 => "Z\u{a0}Bedrocka wejdź tam i\u{a0}wpisz /linkaccount KOD.", "From Bedrock, join it and type /linkaccount CODE.";
    LinkStep4 => "Oba konta dostaną potwierdzenie.", "Both accounts get a confirmation.";
    ConfirmRemoveAccountTitle => "Usunąć to konto z\u{a0}tego urządzenia?", "Remove this account from this device?";

    // About.
    AboutAuthor => "Autor", "Author";
    AboutLicences => "Licencje", "Licences";
    AboutFont =>
        "Czcionka Bricolage Grotesque: licencja SIL Open Font License 1.1 (OFL.txt).",
        "The Bricolage Grotesque font: SIL Open Font License 1.1 (OFL.txt).";
    AboutOwnLicence =>
        "Launcher: wolne oprogramowanie na licencji GPL-3.0-or-later, kod źródłowy: playergency.com/launcher.",
        "The launcher: free software under GPL-3.0-or-later, source code: playergency.com/launcher.";
    AboutLibraries =>
        "Biblioteki open source, między innymi GPUI (Apache 2.0) i\u{a0}Tokio (MIT); pełna lista jest w\u{a0}pliku THIRD-PARTY-NOTICES.md dołączonym do programu.",
        "Open-source libraries, among them GPUI (Apache 2.0) and Tokio (MIT); the full list is in THIRD-PARTY-NOTICES.md that comes with the program.";
    AboutScan => "Strona autora:", "The author’s site:";

    // Diagnostics.
    DiagGrid => "Test 200 przycisków", "200-button test";
    DiagHandover => "Test przejścia do gry", "Game hand-over test";
    DiagReport => "Zapisz raport", "Save report";
    DiagGameLog => "Dziennik gry", "Game log";
    DiagGameLogUnreadable => "Nie udało się odczytać dziennika gry.", "The game log could not be read.";
    DiagGameLogEmpty => "Dziennik gry jest pusty.", "The game log is empty.";
    DiagGameLogScroll => "Góra i\u{a0}dół przewijają wiersze.", "Up and down scroll the lines.";
    DiagVersion => "Wersja", "Version";
    DiagDisplay => "Ekran", "Display";
    DiagFont => "Czcionka", "Font";
    DiagWindow => "Okno", "Window";
    DiagDevice => "Urządzenie", "Device";
    DiagCpu => "CPU w\u{a0}spoczynku", "Idle CPU";
    DiagFrames => "Czas klatki (mediana / 95%)", "Frame time (median / 95%)";
    DiagPads => "Pady", "Pads";
    DiagEvents => "Ostatnie zdarzenia pada", "Latest pad events";
    DiagNoPads => "brak padów", "no pads";
    DiagPadIgnored => "pominięty", "ignored";
    DiagMeasuring => "pomiar trwa (10 s)…", "measuring (10 s)…";
    DiagOpenGrid => "otwórz Siatkę 200", "open the grid of 200";
    DiagHandoverRunning => "Test przejścia do gry trwa…", "The game hand-over test is running…";
    DiagReportFailed => "Nie udało się zapisać raportu.", "The report could not be saved.";
    // Home's report button once the report is written: pressed again it opens the
    // diagnostics screen, which shows the whole path, and writes nothing more.
    ReportSaved => "Raport zapisany", "Report saved";

    // ---- the UI shells of the features to come (`library`) ----
    LibTitle => "Biblioteka gry", "Game library";
    LibMods => "Mody", "Mods";
    LibServers => "Serwery", "Servers";
    LibWorlds => "Światy", "Worlds";
    LibVersions => "Wersja gry", "Game version";
    LibSplit => "Podzielony ekran", "Split screen";
    LibSkins => "Skórka", "Skin";
    LibGameNoWorlds => "Brak światów.", "No worlds.";
    LibGameNoServers => "Brak serwerów.", "No servers.";
    LibLoading => "Wczytywanie…", "Loading…";
    LibNoMods => "Ta gra nie ma modów.", "This game has no mods.";
    LibNoHits => "Nic nie znaleziono.", "Nothing found.";
    LibNoGame => "Nie masz żadnej gry – wybierz ją w\u{a0}Bibliotece.",
        "You have no game – choose one in the Library.";
    LibInstalled => "Zainstalowane", "Installed";
    LibBrowse => "Przeglądaj", "Browse";
    LibReleases => "Wydania", "Releases";
    LibSnapshots => "Snapshoty", "Snapshots";
    LibBetas => "Beta", "Beta";
    LibAlphas => "Alpha", "Alpha";
    LibVersionKind => "Rodzaj wersji", "Kind of version";
    LibVersionKindHelp => "Wydania, snapshoty albo najstarsze: Beta i\u{a0}Alpha", "Releases, snapshots or the oldest: Beta and Alpha";
    LibPageTen => "O\u{a0}10 wersji", "10 versions";
    LibTabs => "Karty", "Tabs";
    LibTurnOn => "Włącz", "Switch on";
    LibTurnOff => "Wyłącz", "Switch off";
    LibRemove => "Usuń", "Remove";
    LibEdit => "Edytuj", "Edit";
    // The Library: Polecamy on top, the player's other games below, each tile with
    // Wybierz (it becomes the game Graj starts) and Edytuj (its menu).
    LibSet => "Wybierz", "Choose";
    LibRecommended => "Polecamy", "Recommended";
    LibYourGames => "Twoje gry", "Your games";
    LibInPlay => "wybrana", "chosen";
    LibAddServer => "Dodaj serwer", "Add a server";
    LibOpenFolder => "Otwórz folder", "Open folder";
    LibOpenLan => "Otwórz na LAN", "Open to LAN";
    LibLanGames => "Gry w\u{a0}sieci LAN", "Games on the LAN";
    LibLanJoin => "Dołącz", "Join";
    LibJoin => "Dołącz", "Join";
    LibJoinStarts => "Dołącz uruchamia grę: {}", "Join starts: {}";
    LibJoinInGame => "„{}” nie dołączy do serwera z\u{a0}launchera: wejdź w\u{a0}grze w\u{a0}Multiplayer.",
        "“{}” cannot join a server from the launcher: use Multiplayer in the game.";
    LibSend => "Kopiuj/przenieś", "Copy/move";
    LibSendTitle => "Kopiuj lub przenieś świat", "Copy or move a world";
    LibSendHelp => "{} kopiuje świat do wybranej gry, „Przenieś” go tam przenosi.",
        "{} copies the world to the chosen game, “Move” moves it there.";
    LibCopy => "Kopiuj", "Copy";
    LibMove => "Przenieś", "Move";
    LibOlder => "nieznana wersja", "unknown version";
    LibUpgrades => "zaktualizuje świat", "upgrades the world";
    LibAlreadyThere => "Już tu jest", "Already there";
    LibServerThere => "Ten serwer już jest na liście tej gry.", "That game lists this server already.";
    LibThereTitle => "Ten świat już tam jest", "This world is there already";
    LibThereText => "„{}” już jest w\u{a0}grze „{}”. Nic nie zostanie nadpisane: kopia trafi obok jako drugi świat, a\u{a0}ten, który tam jest, zostaje bez zmian.",
        "„{}” is in „{}” already. Nothing is overwritten: the copy goes beside it as a second world, and the one there stays as it is.";
    LibCopyBeside => "Kopiuj obok", "Copy beside it";
    LibMoveBeside => "Przenieś obok", "Move beside it";
    LibNoServerList => "Ta wersja gry nie ma listy serwerów (ma ją Minecraft od Beta 1.8).",
        "This game version has no server list (Minecraft has one since Beta 1.8).";
    LibUpgradeTitle => "Gra zaktualizuje świat", "The game will upgrade the world";
    LibUpgradeText => "Minecraft {} zaktualizuje „{}” przy pierwszym wczytaniu, a\u{a0}wersja {} już go potem nie otworzy. „Kopiuj” zostawia ten świat tutaj bez zmian.",
        "Minecraft {} upgrades „{}” when it first loads it, and {} will not open it after that. „Copy” keeps this world here as it is.";
    LibNoWorldTargets => "Nie ma innej gry, do której można go wysłać: świat trafia tylko do wersji co najmniej tak nowej jak ta, w\u{a0}której grano w\u{a0}nim ostatnio.",
        "There is no other game to send it to: a world goes only to a version at least as new as the one it was last played in.";
    LibNoServerTargets => "Nie ma innej gry z\u{a0}listą serwerów (ma ją Minecraft od Beta 1.8).",
        "There is no other game with a server list (Minecraft has one since Beta 1.8).";
    LibWorldCopied => "Świat skopiowany.", "World copied.";
    LibWorldMoved => "Świat przeniesiony.", "World moved.";
    LibOlderTitle => "Nieznana wersja gry", "An unknown game version";
    LibOlderText => "Nie da się ustalić, czy ta wersja jest nowsza od świata. Starsza mogłaby go uszkodzić – skopiuj, żeby bezpiecznie sprawdzić.",
        "It cannot be told whether this version is newer than the world. An older one could break it – copy it to check safely.";
    LibSearch => "Szukaj modów", "Search mods";
    LibSearchShaders => "Szukaj shaderów", "Search shaders";
    LibSearchResourcePacks => "Szukaj paczek zasobów", "Search resource packs";
    LibSearchHelp => "Bez wpisu pokażą się najpopularniejsze.", "With nothing typed, the most popular show.";
    LibEditServer => "Edytuj serwer", "Edit the server";
    // Biblioteka's „Edytuj” menu: its title names the game.
    LibEditTitle => "Edytuj: {}", "Edit: {}";
    LibServerName => "Nazwa", "Name";
    LibServerNameHelp => "Pusta – adres zamiast nazwy.", "Empty – the address stands for it.";
    LibServerAddress => "Adres", "Address";
    LibServerAddressHelp => "Na przykład play.playergency.com albo 192.168.1.20:25565.",
        "For example play.playergency.com or 192.168.1.20:25565.";
    LibSave => "Zapisz", "Save";
    LibServerSaved => "Serwer zapisany.", "Server saved.";
    LibServerCopied => "Serwer skopiowany.", "Server copied.";
    LibServerMoved => "Serwer przeniesiony.", "Server moved.";
    LibServerThereAlready => "Ta gra ma już serwer o\u{a0}tym adresie – nic nie zmieniono.",
        "That game lists a server with this address already – nothing was changed.";
    LibServerGone => "Tego serwera nie ma już na liście.", "This server is no longer on the list.";
    LibSendServerTitle => "Kopiuj lub przenieś serwer", "Copy or move a server";
    LibSendServerHelp => "{} kopiuje serwer na listę wybranej gry, „Przenieś” go tam przenosi.",
        "{} copies the server to the chosen game’s list, “Move” moves it there.";
    LibServerNeedsAddress => "Podaj adres serwera.", "Enter the server’s address.";
    OskType => "Wpisz", "Type";
    OskBackspace => "Usuń", "Delete";
    OskSpace => "Spacja", "Space";
    OskShift => "Wielkie", "Shift";
    OskCaret => "Kursor", "Caret";
    OskSymbols => "Symbole", "Symbols";
    OskLetters => "Litery", "Letters";
    OskPolish => "Polskie", "Polish";
    OskDone => "Gotowe", "Done";
    OskHide => "Ukryj", "Hide";
    OskKeysHint => "Pisz na klawiaturze albo klikaj klawisze.", "Type on the keyboard or click the keys.";
    LibPreview => "Podgląd", "Preview";
    LibLoadFile => "Wczytaj z\u{a0}pliku", "Load from file";
    LibApply => "Zastosuj", "Apply";
    LibLoader => "Loader modów", "Mod loader";
    LibLoaderHelp => "Fabric, Quilt, NeoForge, Forge, a\u{a0}na starszych wersjach Legacy Fabric i\u{a0}Babric uruchamiają mody; Vanilla to czysta gra.", "Fabric, Quilt, NeoForge, Forge and, on older versions, Legacy Fabric and Babric run mods; Vanilla is the plain game.";
    LibCurrent => "obecna", "current";
    LibLoaderVersions => "Wersja loadera", "Loader version";
    LibLoaderVersionsHelp => "Każda wersja loadera tej gry, z\u{a0}tym, czy pasuje do jej modów. Światy, mody i\u{a0}ustawienia zostają.", "Every version of this game’s loader, and whether it fits its mods. Worlds, mods and settings stay.";
    LibLoaderListHelp => "Wybierz wersję {} dla tej gry. Zainstaluje się przy następnym Graj; światy, mody i\u{a0}ustawienia zostają.", "Choose the {} version for this game. It installs at the next Play; worlds, mods and settings stay.";
    LibLoaderBest => "Najnowsza wersja pasująca do wszystkich modów: {} {}.", "The newest version that fits every mod: {} {}.";
    LibLoaderStable => "stabilna", "stable";
    LibLoaderBeta => "beta", "beta";
    LibLoaderFits => "pasuje do modów", "fits the mods";
    LibLoaderRefused => "nie pasuje do {}", "does not fit {}";
    LibLoaderNoPad => "bez sterowania padem", "no pad controls";
    LibLoaderPack => "wymagana przez paczkę", "required by the pack";
    LibLoaderNewestFit => "najnowsza pasująca", "newest that fits";
    LibLoaderPickTitle => "Zmienić wersję loadera?", "Change the loader version?";
    LibLoaderChange => "Zmień", "Change";
    LibLoaderWarnPack => "Paczka tej gry wymaga {} {}. Na innej wersji może nie działać, a\u{a0}jej aktualizacja wróci do wersji paczki.", "This game’s pack requires {} {}. It may not work on another version, and its update goes back to the pack’s version.";
    LibLoaderWarnMods => "{} nie działa z\u{a0}{} {}: gra może się nie uruchomić.", "{} does not work with {} {}: the game may not start.";
    LibLoaderWarnPad => "Nasz mod do pada nie działa na {} {}: gra uruchomi się bez sterowania padem.", "Our pad mod does not run on {} {}: the game starts without pad controls.";
    LibPlayers => "Gracze", "Players";
    LibPlayersHelp => "Każdy gracz ma własne konto, pad i\u{a0}okno gry.",
        "Every player has their own account, pad and game window.";
    LibPlayer => "Gracz", "Player";
    LibModel => "Model postaci", "Character model";
    LibModelHelp => "Smukły ma ręce o\u{a0}piksel węższe.", "Slim has arms one pixel narrower.";
    LibClassic => "Klasyczny (Steve)", "Classic (Steve)";
    LibSlim => "Smukły (Alex)", "Slim (Alex)";
    LibTurnPad => "Prawa gałka obraca postać", "The right stick turns the model";
    SplitNoKeyboard => "Klawiatura dołącza tylko osobna, nie z\u{a0}odbiornika pada – dołącz padem", "Only a keyboard of its own can join, not a pad’s receiver – join with a pad";
    LibTurnMouse => "Przeciągnij myszą albo naciśnij ← →, by obrócić", "Drag with the mouse or press ← → to turn";
    LibNeverPlayed => "jeszcze nie grano", "never played";
    LibNoAnswer => "brak odpowiedzi", "no answer";
    ModeSurvival => "Przetrwanie", "Survival";
    ModeCreative => "Kreatywny", "Creative";
    ModeAdventure => "Przygoda", "Adventure";
    ModeHardcore => "Hardcore", "Hardcore";
    ModeSpectator => "Obserwator", "Spectator";
    LibInstalledAlready => "Ten mod jest już zainstalowany.", "This mod is installed already.";
    LibModRemoved => "Mod usunięty.", "Mod removed.";
    LibModInstalled => "Mod zainstalowany.", "Mod installed.";
    LibServerRemoved => "Serwer usunięty z\u{a0}listy.", "Server removed from the list.";
    LibWorldDeleted => "Świat usunięty.", "World deleted.";
    LibWorldRenamed => "Nazwa świata zmieniona.", "World renamed.";
    LibPickVersion => "Wybierz wersję", "Choose the version";
    LibShaderInUse => "w\u{a0}użyciu", "in use";
    LibPackInUse => "w\u{a0}użyciu (nr\u{a0}{})", "in use (no.\u{a0}{})";
    LoginCopyCode => "Kopiuj kod", "Copy the code";
    LoginCopied => "Skopiowano", "Copied";
    LoginOpenBrowser => "Otwórz w\u{a0}przeglądarce", "Open in the browser";
    LoginOpened => "Kod w\u{a0}schowku", "Code copied";
    LibRenameWorld => "Edytuj świat", "Edit the world";
    LibWorldNameHelp => "Nazwa na liście światów; folder świata zostaje bez zmian.", "The name in the worlds list; the world’s folder stays as it is.";
    LibWorldNeedsName => "Podaj nazwę świata.", "Enter the world’s name.";
    LibVersionSet => "Wersja zmieniona. Graj pobierze, co trzeba. Mody dla innej wersji sprawdź w\u{a0}Mody (Aktualizuj).", "Version changed. Play downloads what it needs. Check mods made for another version in Mods (Update).";
    LibUpdate => "Aktualizuj", "Update";
    LibUpdateAll => "Aktualizuj wszystko", "Update all";
    LibModsUpdated => "Zaktualizowano.", "Updated.";
    LibKind => "Rodzaj", "Kind";
    LibKindMods => "Mody", "Mods";
    LibKindShaders => "Shadery", "Shaders";
    LibKindPacks => "Paczki zasobów", "Resource packs";
    LibKindHelp => "W\u{a0}lewo i\u{a0}w\u{a0}prawo zmieniają rodzaj.", "Left and Right change the kind.";
    LibNoShaders => "Ta gra nie ma shaderów.", "This game has no shader packs.";
    LibNoResourcePacks => "Ta gra nie ma paczek zasobów.", "This game has no resource packs.";
    LibLocal => "Własny plik", "Own file";
    LibAddModFile => "Dodaj plik moda", "Add a mod file";
    LibAddModFileHelp => "Plik .jar z\u{a0}tego komputera. Bez aktualizacji.",
        "A .jar file from this computer. No updates.";
    LibModFiles => "Plik moda", "Mod file";
    LibModFilesHelp => "Pliki .jar z\u{a0}folderu Pobrane. Wybierz plik, aby dodać go do gry.",
        "The .jar files in the Downloads folder. Choose one to add it to the game.";
    LibNoModFiles => "W\u{a0}folderze Pobrane nie ma plików .jar. Zapisz tam plik moda.",
        "There are no .jar files in the Downloads folder. Save a mod file there.";
    LibModFileAdded => "Plik moda dodany. Jest na liście jako „Własny plik”.",
        "The mod file is added. It is listed as “Own file”.";
    LibOtherVersion => "dla innej wersji gry – Aktualizuj albo usuń", "for another game version – Update or remove";
    LibOtherVersionNoUpdate => "dla innej wersji gry – usuń albo poczekaj na aktualizację", "for another game version – remove it or wait for an update";
    LibMoreLoading => "Wczytywanie kolejnych…", "Loading more…";
    LibPreparing => "Przygotowanie…", "Preparing…";
    LibInstalling => "Pobieranie {} z\u{a0}{}…", "Downloading {} of {}…";
    LibPlanTitle => "Zainstalować?", "Install?";
    LibPlanAdds => "Zostanie zainstalowane:", "Will be installed:";
    LibPlanDependency => "zależność", "dependency";
    LibPlanAlready => "Już jest:", "There already:";
    LibPlanBlocked => "Nie da się zainstalować:", "Cannot be installed:";
    LibPlanIris => "Shadery potrzebują Iris. „Zainstaluj z\u{a0}Iris” doda też:", "Shaders need Iris. “Install with Iris” also adds:";
    LibInstallWithIris => "Zainstaluj z\u{a0}Iris", "Install with Iris";
    LibRemoveWithDeps => "Usuń z\u{a0}zależnościami", "Remove with dependencies";
    LibRemoveNeededBy => "Potrzebują go:", "Needed by:";
    LibRemoveOrphans => "Nic innego nie potrzebuje już:", "Nothing else needs any more:";
    LibPackTitle => "Zainstalować paczkę?", "Install the pack?";
    LibPackText => "„{}” zostanie zainstalowana jako nowa, osobna gra – z\u{a0}własnymi modami i\u{a0}światami. Twoje ustawienia i\u{a0}lista serwerów zostaną do niej skopiowane, obecna gra się nie zmieni. Paczka zawiera:",
        "“{}” is installed as a new, separate game – with its own mods and worlds. Your settings and server list are copied into it; your current game stays as it is. The pack has:";
    LibPackAdd => "Zainstaluj", "Install";
    LibPackSyncFailed => "Nie udało się zaktualizować paczki – gra rusza z\u{a0}tym, co ma.", "The pack could not be updated – the game starts with what it has.";
    LibPackInstalled => "Paczka zainstalowana jako nowa gra – wybrana w\u{a0}Bibliotece.",
        "The pack is installed as a new game – chosen in the Library.";
    LibInstances => "Moje gry", "My games";
    LibInstance => "Gra", "Game";
    LibNoInstances => "Nie ma jeszcze żadnej gry.", "There is no game yet.";
    LibFavourite => "Ustaw jako ulubioną", "Set as favourite";
    LibUnfavourite => "Ulubiona", "Favourite";
    LibFavouriteMark => "ulubiona – Graj ją uruchamia", "favourite – Play starts it";
    LibFavouriteSet => "Graj uruchomi teraz „{}”.", "Play now starts “{}”.";
    LibFavouriteOff => "Bez ulubionej: Graj uruchamia ostatnio graną.", "No favourite: Play starts the one played last.";
    LibUninstall => "Odinstaluj", "Uninstall";
    LibUninstallTitle => "Odinstalować tę paczkę?", "Uninstall this pack?";
    LibUninstallText => "„{}” zostanie odinstalowana, a\u{a0}z\u{a0}nią jej światy, chyba że je zachowasz. Możesz też zrobić z\u{a0}niej swoją grę: zostanie u\u{a0}Ciebie ze wszystkim.",
        "“{}” will be uninstalled, and its worlds with it unless you keep them. Or make it your own game: it stays with everything in it.";
    LibKeepWorlds => "Zachowaj światy", "Keep the worlds";
    LibKeepServers => "Zachowaj serwery", "Keep the servers";
    Options => "Opcje", "Options";
    LibKeptWorlds => "Zachowane światy", "Kept worlds";
    LibKeptRestore => "Przywróć tutaj", "Restore here";
    LibKeptForget => "Usuń zachowany", "Remove the kept one";
    LibKeptRestored => "Świat przywrócony.", "The world is back.";
    LibKeptForgotten => "Zachowany świat usunięty.", "The kept world was removed.";
    LibKeptChooseGame => "Ten świat potrzebuje gry na Minecraft {} lub nowszym: wybierz ją w\u{a0}„Gra”.", "This world needs a game on Minecraft {} or newer: choose it under “Game”.";
    LibKeptChooseExact => "Ten świat potrzebuje gry dokładnie na Minecraft {}: wybierz ją w\u{a0}„Gra”.", "This world needs a game on exactly Minecraft {}: choose it under “Game”.";
    LibKeptNoVersion => "Nie wiadomo, na jakiej wersji Minecrafta jest ten świat: żadna gra go nie przyjmie. Jego folder jest w\u{a0}„kept-worlds”.", "It is not known which Minecraft this world is on: no game takes it. Its folder is in “kept-worlds”.";
    LibKeptInstallFirst => "Minecrafta {} nie ma na liście wersji: ten świat potrzebuje najpierw gry na swojej wersji.", "Minecraft {} is not on the version list: this world needs a game on its version installed first.";
    LibKeptNewPackTitle => "Nowa gra z\u{a0}tym światem?", "A new game with this world?";
    LibKeptNewPackText => "Żadna gra nie ma Minecrafta {} lub nowszego. Utworzę Twoją grę „{}” na {} z\u{a0}tym światem.", "No game has Minecraft {} or newer. Your own game “{}” on {} is made with this world.";
    LibKeptNewPack => "Nowa gra z\u{a0}tym światem", "A new game with this world";
    LibKeptNewPackMade => "Zrobiono nową grę ze światem.", "A new game with the world was made.";
    LibKeptServers => "Dodaj z\u{a0}zachowanych", "Add from the kept ones";
    LibKeptServersAdded => "Dodano zachowane serwery.", "The kept servers were added.";
    LibInstanceRemoveTitle => "Usunąć tę grę?", "Remove this game?";
    LibInstanceRemoveText => "„{}” zostanie usunięta razem z\u{a0}jej światami, modami i\u{a0}ustawieniami. Tego nie da się cofnąć.",
        "“{}” is removed with its worlds, mods and settings. This cannot be undone.";
    LibInstanceRemoved => "Gra usunięta.", "The game is removed.";
    LibNotMade => "powstanie przy pierwszym uruchomieniu", "made when it first starts";
    LibNewGame => "Nowa gra", "New game";
    LibNewGameOpen => "Stwórz własną grę", "Make your own game";
    LibAddGame => "Dodaj grę", "Add a game";
    LibAddGameRow => "Dodaj grę: paczki modów albo import", "Add a game: modpacks or import";
    LibAddGameHelp => "Paczki modów albo gra z\u{a0}pliku lub innego launchera – jako nowa, osobna gra. Nasze gotowe paczki są na stronie głównej.",
        "Modpacks, or a game from a file or another launcher – as a new, separate game. Our ready packs are on Home.";
    LibAddModrinth => "Paczki z\u{a0}Modrinth", "Modrinth packs";
    // Which packs of a source install: the test `pack_help_names_the_loaders_that_install` holds each to core.
    LibAddModrinthHelp => "Tysiące paczek modów – działają te z\u{a0}Fabric, Quilt, NeoForge i\u{a0}Forge", "Thousands of modpacks – those for Fabric, Quilt, NeoForge and Forge work";
    LibAddFile => "Importuj plik", "Import a file";
    LibAddFileHelp => ".mrpack, paczka CurseForge albo .zip z\u{a0}grą", ".mrpack, a CurseForge pack or a .zip of a game";
    LibAddFolder => "Importuj folder", "Import a folder";
    LibAddFolderHelp => "Prism, MultiMC albo .minecraft", "Prism, MultiMC or .minecraft";
    LibFoundTitle => "Znalezione w\u{a0}innych launcherach", "Found in other launchers";
    LibFoundNone => "Nie znaleziono instancji Prism Launcher ani MultiMC na tym urządzeniu.",
        "No Prism Launcher or MultiMC instances were found on this device.";
    LibPick => "Wybierz", "Choose";
    LibImport => "Importuj", "Import";
    LibShow => "Pokaż", "Show";
    LibModpacks => "Paczki z\u{a0}Modrinth", "Modrinth packs";
    LibModpackTitle => "Paczka z\u{a0}Modrinth", "Modrinth pack";
    LibAddCurseForge => "Paczki z\u{a0}CurseForge", "CurseForge packs";
    LibAddCurseForgeHelp => "Największy zbiór paczek – działają te z\u{a0}Fabric, Quilt, NeoForge i\u{a0}Forge",
        "The largest collection of packs – those for Fabric, Quilt, NeoForge and Forge work";
    LibAddAtLauncher => "Paczki z\u{a0}ATLaunchera", "ATLauncher packs";
    LibAddAtLauncherHelp => "Paczki zespołu ATLauncher, sprawdzane plik po pliku", "Packs by the ATLauncher team, checked file by file";
    LibModpacksCf => "Paczki z\u{a0}CurseForge", "CurseForge packs";
    LibModpacksAtl => "Paczki z\u{a0}ATLaunchera", "ATLauncher packs";
    LibModpackTitleCf => "Paczka z\u{a0}CurseForge", "CurseForge pack";
    LibModpackTitleAtl => "Paczka z\u{a0}ATLaunchera", "ATLauncher pack";
    LibPackBy => "Autor: {}", "By {}";
    LibPackSourcePage => "Strona paczki: {}", "The pack’s page: {}";
    LibManualTitle => "Pobierz ręcznie", "Download by hand";
    LibManualIntro => "Autorzy tych plików nie pozwalają pobierać ich przez aplikacje. Pobierz każdy ze strony (zeskanuj kod telefonem albo otwórz link na komputerze) do folderu Pobrane – launcher znajdzie go sam i\u{a0}sprawdzi, czy to ten sam plik.",
        "The authors of these files allow no app downloads. Download each from its page (scan the code with a phone or open the link on a computer) into the Downloads folder – the launcher finds it and checks it is the same file.";
    LibManualFound => "jest w\u{a0}Pobranych", "in Downloads";
    LibManualMissing => "do pobrania", "to download";
    LibManualRetry => "Sprawdź Pobrane i\u{a0}zainstaluj", "Check Downloads and install";
    LibManualRetryHelp => "{} z\u{a0}{} plików jest już w\u{a0}Pobranych", "{} of {} files are in Downloads already";
    LibSearchPacks => "Szukaj paczek", "Search packs";
    LibPackMinecraft => "Wersja Minecrafta", "Minecraft version";
    LibPackAnyVersion => "każda wersja", "any version";
    LibPackLoader => "Loader modów", "Mod loader";
    // The list's loader filter: the packs that install here (each source has its own loaders), or every one.
    LibPackFabricOnly => "obsługiwane", "supported";
    LibPackAllLoaders => "wszystkie", "all";
    LibPackUnsupported => "nieobsługiwana: {}", "not supported: {}";
    LibPackNotFabric => "Ta paczka jest dla loadera, którego launcher nie obsługuje – wybierz inną.",
        "This pack is for a loader the launcher does not support – pick another.";
    LibPackNoHits => "Nic nie znaleziono – zmień wersję albo szukaj inaczej.", "Nothing found – change the version or search differently.";
    LibPackVersions => "Wersje · {} instaluje wybraną jako nową grę", "Versions · {} installs the one chosen as a new game";
    LibPackInstallTitle => "Zainstalować paczkę?", "Install the pack?";
    LibPackInstallText => "„{}” {} (Minecraft {}) zostanie nową, osobną grą. Pliki pochodzą z\u{a0}{} i\u{a0}są sprawdzane. Gdy Wsparcie pada jest włączone, dodamy Playergency Pad, a\u{a0}inne mody do pada w\u{a0}paczce wyłączymy.",
        "“{}” {} (Minecraft {}) becomes a new, separate game. Its files come from {} and are checked. With Gamepad support on we add Playergency Pad and turn off other controller mods in the pack.";
    LibModpackInstalled => "Paczka zainstalowana jako nowa gra – wybrana w\u{a0}Bibliotece.", "The pack is installed as a new game – chosen in the Library.";
    LibImportTitle => "Zaimportować?", "Import?";
    // A refused import says so instead of asking, and its one button closes it (review 1.0 #24).
    LibImportRefusedTitle => "Tej gry nie da się zaimportować", "This game cannot be imported";
    LibImportText => "{}: „{}” (Minecraft {}, {}) – jako nowa, osobna gra. Oryginał zostanie nietknięty.",
        "{}: “{}” (Minecraft {}, {}) – as a new, separate game. The original is left untouched.";
    // The refused one names what was found and why, never the import's promise.
    LibImportRefusedText => "{}: „{}” (Minecraft {}, {}).", "{}: “{}” (Minecraft {}, {}).";
    LibImportUnknownVersion => "najnowszy", "newest";
    LibImported => "Gra zaimportowana – wybrana w\u{a0}Bibliotece.", "The game is imported – chosen in the Library.";
    LibUpdatePack => "Aktualizuj paczkę", "Update the pack";
    LibUpdatePackTitle => "Zaktualizować paczkę?", "Update the pack?";
    LibUpdatePackText => "„{}” przejdzie na wersję {}. Światy, Twoje ustawienia i\u{a0}pliki, które zmieniłeś, zostaną; mody paczki zostaną wymienione (stan sprzed aktualizacji da się przywrócić w\u{a0}Mody).",
        "“{}” moves to version {}. Worlds, your options and the files you changed stay; the pack’s mods are replaced (the state before the update can be restored in Mods).";
    LibUpdatePackTo => "Aktualizuj paczkę do {}", "Update the pack to {}";
    LibUpdatePackToMoving => "Aktualizuj paczkę do {} (Minecraft {} → {})", "Update the pack to {} (Minecraft {} → {})";
    LibPackUpdateMark => "Aktualizacja", "Update";
    LibUpdatePackMoveTitle => "Zaktualizować paczkę i\u{a0}Minecrafta?", "Update the pack and Minecraft?";
    LibUpdatePackMoveText => "„{}” przejdzie na wersję {}, a\u{a0}gra z\u{a0}Minecraft {} na {}. Światy zostaną przekonwertowane i\u{a0}nie otworzą się już w\u{a0}Minecraft {}, dlatego launcher najpierw zapisze kopię każdego świata. Powrót: w\u{a0}Mody „Przywróć stan sprzed aktualizacji” (gra wraca na {}), potem Światy → Kopie → Przywróć. Twoje ustawienia i\u{a0}zmienione pliki zostaną.",
        "“{}” moves to version {}, and the game from Minecraft {} to {}. The worlds are converted and will not open in Minecraft {} again, so the launcher first saves a copy of every world. The way back: “Restore the state before the update” in Mods (the game returns to {}), then Worlds → Backups → Restore. Your options and the files you changed stay.";
    LibUpdatePackStayText => "Jest też wersja {} dla Minecraft {}: „Bez zmiany Minecrafta” zainstaluje tylko ją.",
        "There is also version {} for Minecraft {}: “Keep this Minecraft” installs only that one.";
    LibUpdatePackStay => "Bez zmiany Minecrafta", "Keep this Minecraft";
    LibModpackUpdated => "Paczka zaktualizowana.", "The pack is updated.";
    LibExport => "Eksportuj (.mrpack)", "Export (.mrpack)";
    LibIcon => "Ikona", "Icon";
    LibInPack => "W\u{a0}paczce", "In the pack";
    LibNotInstalledYet => "jeszcze nie zainstalowane", "not installed yet";
    LibPreviewPack =>
        "Ta paczka nie jest jeszcze zainstalowana: lista pokazuje, co się w\u{a0}niej znajdzie.",
        "This pack is not installed yet: the list shows what it will hold.";
    LibIconChanged => "Ikona zmieniona", "Icon changed";
    LibIconUpload => "Wgraj własną ikonę", "Upload your own icon";
    LibIconUploadHelp => "PNG, JPG albo WebP; przytniemy je do kwadratu", "PNG, JPG or WebP; we crop it to a square";
    LibIconModrinth => "Ikona z\u{a0}Modrintha", "Modrinth icon";
    LibIconModrinthHelp => "Ikona tej paczki na Modrinth", "This pack’s own icon on Modrinth";
    LibColourRed => "Czerwony", "Red";
    LibColourOrange => "Pomarańczowy", "Orange";
    LibColourAmber => "Bursztynowy", "Amber";
    LibColourGreen => "Zielony", "Green";
    LibColourTeal => "Morski", "Teal";
    LibColourBlue => "Niebieski", "Blue";
    LibColourIndigo => "Indygo", "Indigo";
    LibColourViolet => "Fioletowy", "Violet";
    LibColourPink => "Różowy", "Pink";
    LibColourSlate => "Grafitowy", "Slate";
    LibExportVerb => "Eksportuj", "Export";
    LibExportTitle => "Wyeksportować grę?", "Export the game?";
    LibExportText => "„{}” jako plik .mrpack w\u{a0}Pobranych: mody z\u{a0}Modrinth jako odnośniki, reszta w\u{a0}pliku. Nigdy konta, tokeny ani logi.",
        "“{}” as an .mrpack file in Downloads: Modrinth’s mods as links, the rest in the file. Never accounts, tokens or logs.";
    LibExportWorlds => "Ze światami", "With worlds";
    LibExported => "Zapisano: {}", "Saved: {}";
    LibNewGameHelp => "Nowa, osobna gra – z\u{a0}własnymi modami i\u{a0}światami. Twoje ustawienia i\u{a0}lista serwerów zostaną do niej skopiowane, obecna gra się nie zmieni.",
        "A new, separate game – with its own mods and worlds. Your settings and server list are copied into it; your current game stays as it is.";
    LibGameName => "Nazwa", "Name";
    LibGameNameHelp => "Jak ma się nazywać Twoja gra", "What your game is called";
    LibGameVersion => "Wersja gry", "Game version";
    // In the order the icons are drawn (`widgets::Marks`: pad, split, LAN).
    LibGameVersionHelp => "Ikony: pad, podzielony ekran i\u{a0}LAN na tej wersji", "Icons: the gamepad, split screen and LAN on this version";
    LibGameVersionFault => "Ta wersja gry sama nie otwiera świata (błąd Mojangu)",
        "This game version cannot open a world itself (Mojang’s bug)";
    LibPadGameFault => "Bez pada: ta wersja gry sama nie otwiera świata (błąd Mojangu)",
        "No pad: this game version cannot open a world itself (Mojang’s bug)";
    LibCreate => "Utwórz", "Create";
    LibCreating => "Tworzę grę…", "Making the game…";
    LibGameNeedsName => "Podaj nazwę gry.", "Give the game a name.";
    LibGameMade => "Gra utworzona – dodaj do niej mody.", "The game is made – add mods to it.";
    LibFromUs => "Od Playergency", "From Playergency";
    LibFromUsShort => "od Playergency", "from Playergency";
    LibPadFixed => "Przy włączonym Wsparciu pada nasz mod pada jest w\u{a0}każdej grze. Wyłączysz go przełącznikiem w\u{a0}Bibliotece.", "While Pad support is on, our pad mod is in every game. The Library’s switch takes it out.";
    LibRamCard => "Zalecane 16\u{a0}GB RAM", "16\u{a0}GB RAM recommended";
    LibLatest => "Najnowsza", "Latest";
    LibRamAsk => "Zalecane 16\u{a0}GB RAM – na tym komputerze lepiej sprawdzą się Płynne shadery.",
        "16\u{a0}GB RAM recommended – Smooth shaders will run better on this computer.";
    LibFromModrinth => "Z\u{a0}Modrinth", "From Modrinth";
    LibPadHelp => "Gra na padzie jak na konsoli: kamera, menu, ekwipunek i\u{a0}klawiatura ekranowa.",
        "Play on a gamepad as on a console: camera, menus, inventory and an on-screen keyboard.";
    LibPadOnlyOn => "tylko {}", "only {}";
    LibPadOtherVersion => "Playergency Pad działa na Minecraft {} z\u{a0}Fabric, ta gra jest na {}.", "Playergency Pad runs on Minecraft {} with Fabric; this game is on {}.";
    LibPadOn => "Playergency Pad włączony w\u{a0}tej grze.", "Playergency Pad is on in this game.";
    LibPadOff => "Playergency Pad wyłączony w\u{a0}tej grze.", "Playergency Pad is off in this game.";
    PadControls => "Sterowanie padem", "Pad controls";
    PadControlsOpen => "Sterowanie", "Controls";
    LibSplitSlotHelp => "Kilku graczy na jednym ekranie, każdy na swoim padzie: ta gra w\u{a0}sesji podzielonego ekranu.",
        "Several players on one screen, each on their own pad: this game in a split-screen session.";
    LibPadSupport => "Wsparcie pada", "Pad support";
    LibPadSupportHelp => "Nasz mod pada w\u{a0}każdej grze.", "Our pad mod in every game.";
    LibSplitSupport => "Podzielony ekran", "Split screen";
    LibSplitSupportHelp => "Kilku graczy na jednym ekranie.", "Several players on one screen.";
    LibLanSupport => "Gra w\u{a0}sieci LAN", "LAN play";
    LibVrSupport => "Wsparcie VR", "VR support";
    LibVrSupportHelp => "Gry w\u{a0}goglach VR przez SteamVR.", "Games in a VR headset through SteamVR.";
    DiscordStatus => "Status na Discordzie", "Discord status";
    // Ustawienia's „Dodaj do Steam” in gaming mode, at half the width.
    SteamDesktopOnlyShort => "Tylko w\u{a0}trybie pulpitu, poza Steam.", "Desktop mode only, outside Steam.";
    // What the player's Discord profile shows (crate::discord): others read it, in the launcher's language.
    DiscordInLauncher => "W\u{a0}launcherze", "In the launcher";
    DiscordSplit => "Podzielony ekran", "Split screen";
    DiscordPad => "Gra na padzie", "Playing with a gamepad";
    DiscordVr => "Gra w\u{a0}VR", "Playing in VR";
    DiscordLan => "Gra w\u{a0}sieci LAN", "LAN game";
    DiscordButton => "Pobierz launcher", "Get the launcher";
    DiscordOurServer => "Zagraj na Playergency", "Play on Playergency";
    LibVrSection => "Wirtualna rzeczywistość (VR)", "Virtual reality (VR)";
    LibVrNeedsRuntime => "Potrzebny SteamVR: zainstaluj go i\u{a0}uruchom raz, potem otwórz Bibliotekę ponownie.",
        "SteamVR needed: install it and start it once, then open the Library again.";
    LibVrPackNote => "Bez Playergency Pad i\u{a0}podzielonego ekranu: Vivecraft obsługuje kontrolery VR. Minecraft 26.3, bo Vivecraft nie ma jeszcze wersji na 26.4. Załóż gogle i\u{a0}uruchom SteamVR przed Graj.",
        "Without Playergency Pad and split screen: Vivecraft handles the VR controllers. Minecraft 26.3, as Vivecraft has no 26.4 version yet. Put the headset on and start SteamVR before Play.";
    LibLanSupportHelp => "Nasz mod w\u{a0}sieci LAN, też bez pada.", "Our mod for LAN play, also without a pad.";
    LibSplitNeedsPad => "Podzielony ekran potrzebuje wsparcia pada – włącz je najpierw.",
        "Split screen needs pad support – switch it on first.";
    LibPadSupportOff => "Wsparcie pada jest wyłączone w\u{a0}Bibliotece.", "Pad support is off in the Library.";
    LibSplitSupportOff => "Podzielony ekran jest wyłączony w\u{a0}Bibliotece.", "Split screen is off in the Library.";
    LibRetiredPack => "Ta paczka nie jest już rozwijana – gra została zachowana jako Twoja.",
        "This pack is no longer developed – the game was kept as yours.";
    LibSkinApplied => "Skórka zapisana w\u{a0}launcherze. Zaloguj się kontem Microsoft, by wysłać ją na konto.",
        "Skin saved in the launcher. Sign in with Microsoft to upload it to your account.";
    LibSkinSending => "Wysyłanie skórki na Twoje konto…", "Uploading the skin to your account…";
    LibSkinUploaded => "Skórka ustawiona na Twoim koncie.", "The skin is set on your account.";
    LibSkinResetDone => "Przywrócono domyślną skórkę.", "The default skin is back.";
    LibSkinReset => "Przywróć domyślną", "Restore default";
    // Skórka's second tab: the account's capes, in the skin list's words (a state in lower case, as „wybrana”).
    CapeTab => "Peleryna", "Cape";
    CapeNone => "Brak peleryny", "No cape";
    CapeWorn => "założona", "worn";
    CapeOwned => "na koncie", "on your account";
    CapeNoneOwned => "Na tym koncie nie ma żadnej peleryny.", "This account has no capes.";
    CapeLoading => "Wczytywanie peleryn z\u{a0}Twojego konta…", "Reading the capes of your account…";
    CapeAlreadyWorn => "Tę pelerynę masz już założoną.", "You already wear this cape.";
    CapeAlreadyNone => "Nie masz założonej peleryny.", "You wear no cape.";
    CapeSending => "Zmiana peleryny na Twoim koncie…", "Changing the cape on your account…";
    CapeSetDone => "Peleryna ustawiona. Gra pokaże ją po restarcie lub ponownym wejściu na serwer.",
        "The cape is set. The game shows it after a restart or when you rejoin a server.";
    CapeHideDone => "Peleryna zdjęta. Gra pokaże to po restarcie lub ponownym wejściu na serwer.",
        "The cape is off. The game shows it after a restart or when you rejoin a server.";
    CapeTryLater => "Mojang przyjmuje zmiany peleryny co jakiś czas. Spróbuj za chwilę.",
        "Mojang takes cape changes only so often. Try again in a moment.";
    CapeSignIn => "Zaloguj się ponownie, by zmienić pelerynę.", "Sign in again to change the cape.";
    CapeNotOwned => "Tej peleryny nie ma już na Twoim koncie – lista została odświeżona.",
        "That cape is no longer on your account – the list was read again.";
    // Only the demo and the dev build answer so: they have no account to change.
    CapeNoAccount => "Wersja demo i\u{a0}deweloperska nie zmieniają peleryny na koncie.",
        "The demo and dev builds do not change the cape on an account.";
    CapeFailed => "Nie udało się zmienić peleryny. Sprawdź połączenie i\u{a0}spróbuj ponownie.",
        "The cape could not be changed. Check the connection and try again.";
    LibAccountSkin => "Na koncie", "On your account";
    LibSkinTryLater => "Mojang przyjmuje zmiany skórki co jakiś czas. Spróbuj za chwilę.",
        "Mojang takes skin changes only so often. Try again in a moment.";
    // Only the demo and the dev build answer so (`SkinFailure::Unavailable`): they have no account to change.
    LibSkinNoAccount => "Skórka zapisana tylko w\u{a0}launcherze: wersja demo i\u{a0}deweloperska nie zmieniają skórki na koncie.",
        "The skin is saved in the launcher only: the demo and dev builds do not change it on an account.";
    LibSkinSignIn => "Zaloguj się ponownie, by zmienić skórkę.", "Sign in again to change the skin.";
    LibSkinNotASkin => "To nie jest plik skórki (PNG 64×64 lub 64×32).", "This is not a skin file (a 64×64 or 64×32 PNG).";
    LibSkinFailed => "Nie udało się zmienić skórki. Sprawdź połączenie i\u{a0}spróbuj ponownie.",
        "The skin could not be changed. Check the connection and try again.";
    LibSkinLoaded => "Plik wczytany – wybierz model i\u{a0}„Zastosuj”.", "File loaded – pick the model and “Apply”.";
    LibSkinFile => "Wczytaj z\u{a0}pliku", "Load from a file";
    LibSkinFileHelp => "Pliki PNG skórki (64×64 lub 64×32) z\u{a0}tych folderów:",
        "Skin PNG files (64×64 or 64×32) from these folders:";
    LibNoSkinFiles => "Nie ma tu jeszcze plików skórek. Zapisz plik PNG w\u{a0}jednym z\u{a0}tych folderów, a\u{a0}pojawi się tutaj.",
        "No skin files here yet. Save a PNG file in one of these folders and it shows here.";
    // One sentence for Skórka's both lists (the skins and the capes): the line stays as it is when the list changes.
    LibSkinUpload => "„Zastosuj” zapisuje wybór na Twoim koncie Microsoft – gra pokaże go wszędzie, także na serwerach.",
        "“Apply” saves the choice to your Microsoft account – the game shows it everywhere, servers too.";
    LibSkinNoGame => "Gra nie jest jeszcze zainstalowana: głowy i\u{a0}podgląd jej domyślnych skórek pojawią się po instalacji. Na razie możesz wczytać plik.",
        "The game is not installed yet: the heads and preview of its default skins show after the install. For now you can load a file.";
    LibGameSkin => "z\u{a0}gry", "from the game";
    LibSkinAfterInstall => "po\u{a0}instalacji gry", "after the install";
    LibFileSkin => "z\u{a0}pliku", "from a file";
    LibChosen => "wybrana", "chosen";
    LibBackupSaved => "Kopia zapasowa zapisana: {}", "Backup saved: {}";
    LibPinging => "sprawdzanie…", "checking…";
    SplitLayout => "Układ", "Layout";
    SplitLayoutHelp => "Dla dwóch graczy; zapamiętany na tym urządzeniu.", "For two players; kept on this device.";
    SplitTopBottom => "Góra i\u{a0}dół", "Top and bottom";
    SplitSideBySide => "Obok siebie", "Side by side";
    SplitNext => "Dalej", "Next";
    SplitPressA => "Naciśnij A\u{a0}na swoim padzie", "Press A on your pad";
    SplitPressEnter => "albo Enter na klawiaturze", "or Enter on the keyboard";
    SplitKeyboard => "Klawiatura i\u{a0}mysz", "Keyboard and mouse";
    SplitPad => "Pad", "Controller";
    SplitAddAccount => "Dodaj konto", "Add account";
    SplitGuest => "Zaloguj się jednorazowo", "Sign in just this once";
    // Beside a one-time account's name: nothing of it stays on this device.
    SplitGuestNote => "jednorazowo", "just this once";
    SplitPlaysAs => "gra jako Gracz {}", "plays as Player {}";
    SplitAccountTaken => "To konto gra już jako Gracz {}.", "This account already plays as Player {}.";
    SplitGuestHost => "Gracz 1 musi grać na zapisanym koncie, nie jednorazowo.", "Player 1 must play on a saved account, not just this once.";
    SplitPlayer => "Gracz {}", "Player {}";
    // The pick screen on the tile of a player who left his game (`split_pick`).
    SplitPickLeft => "Wyszedłeś z\u{a0}gry. Zagrasz jeszcze raz?", "You left the game. Play again?";
    SplitPickPlay => "Graj dalej", "Keep playing";
    SplitPickPlayNote => "Ta sama paczka i\u{a0}konto – dołączysz do tej samej gry", "Same pack and account – you join the same game";
    SplitPickKeyboard => "Enter albo kliknięcie – wybierz", "Enter or a click – choose";
    SplitPickPad => "A\u{a0}– wybierz", "A\u{a0}– choose";
    SplitExpired => "logowanie wygasło – dodaj ponownie", "sign-in expired – add it again";
    SplitOwnPhone => "Zaloguj się SWOIM kontem na swoim telefonie:", "Sign in with YOUR account on your phone:";
    SplitAskingCode => "Pobieranie kodu…", "Getting a code…";
    SplitReady => "Gotowy", "Ready";
    SplitWorld => "Świat", "World";
    SplitMenu => "Menu gry", "Game menu";
    SplitNewWorld => "Nowy świat", "New world";
    SplitLanClosed => "LAN: zamknięty – w\u{a0}lewo lub w\u{a0}prawo otwiera", "LAN: closed – left or right opens";
    SplitLanOpen => "LAN: otwarty dla innych w\u{a0}sieci", "LAN: open to others on the network";
    LanWindowsFirewall => "Windows zapyta raz o\u{a0}zaporę – wybierz „Zezwól” dla sieci prywatnych, by inne komputery w\u{a0}sieci widziały grę.",
        "Windows will ask once about its firewall – choose “Allow” for private networks so other computers on the network see the game.";
    SplitPackGone => "Tej paczki nie ma już w\u{a0}katalogu.", "That pack is no longer in the catalogue.";
    SplitPackToInstall => "zainstaluje się przed startem", "installs before the start";
    SplitPackInstalling => "Instalowanie paczki", "Installing the pack";
    SplitPlay => "Graj", "Play";
    SplitWaitAll => "Czekamy, aż wszyscy będą gotowi.", "Waiting until everyone is ready.";
    SplitHostStarts => "Gracz 1 uruchamia: Start albo „Graj”.", "Player 1 starts: Start or “Play”.";
    SplitStarting => "Uruchamianie – konta logują się po kolei…", "Starting – the accounts sign in one by one…";
    SplitLeaveHint => "B\u{a0}na padzie gracza – gracz rezygnuje", "B on a player’s pad – that player leaves";
    SplitJoinKeyboard => "Dołącz z\u{a0}klawiaturą", "Join with the keyboard";
    SplitSeatsReady => "Każda klawiatura gra osobno: Enter na niej dołącza, kliknięcie myszą daje graczowi jego mysz.",
        "Each keyboard plays on its own: Enter on it joins, a mouse click gives the player his mouse.";
    // The „Zezwól” sentences say the accepted risk (SECURITY-CHECKLIST, splitall) in as few words as hold it.
    SplitSeatsMissing => "Klawiatura dla każdego: „Zezwól” da programom tego konta dostęp do klawiatur i\u{a0}myszy (jak na SteamOS). Na razie gra jedna klawiatura.",
        "A keyboard for each player: “Allow” gives this account’s programs access to keyboards and mice (as on SteamOS). For now one keyboard plays.";
    SplitSeatsAllow => "Zezwól", "Allow";
    SplitSeatsFlatpak => "Klawiatura dla każdego: wpisz raz w\u{a0}terminalu to polecenie (da programom tego konta dostęp do klawiatur i\u{a0}myszy, jak na SteamOS). Na razie gra jedna klawiatura.",
        "A keyboard for each player: run this command once in a terminal (it gives this account’s programs access to keyboards and mice, as on SteamOS). For now one keyboard plays.";
    SplitSeatsCopy => "Kopiuj", "Copy";
    SplitSecondKeyboard => "Drugi gracz potrzebuje drugiej klawiatury: podłącz ją i\u{a0}naciśnij „Zezwól” (da programom tego konta dostęp do klawiatur i\u{a0}myszy).",
        "The second player needs a second keyboard: plug it in and press “Allow” (it gives this account’s programs access to keyboards and mice).";
    SplitSecondKeyboardFlatpak => "Drugi gracz potrzebuje drugiej klawiatury: podłącz ją i\u{a0}wpisz raz w\u{a0}terminalu to polecenie (da programom tego konta dostęp do klawiatur i\u{a0}myszy).",
        "The second player needs a second keyboard: plug it in and run this command once in a terminal (it gives this account’s programs access to keyboards and mice).";
    SplitSeatsFailed => "Nie zezwolono – gra jedna klawiatura.", "Not allowed – one keyboard plays.";
    SplitClickMouse => "Kliknij swoją myszą", "Click with your mouse";
    SplitNoPadVersion => "Ta wersja Minecrafta nie obsługuje padów – grają klawiatury i\u{a0}myszy.",
        "This Minecraft version does not support controllers – keyboards and mice play.";
    SplitPressEnterKeys => "Naciśnij Enter na swojej klawiaturze", "Press Enter on your keyboard";
    SplitSummary => "Ostatnia sesja", "Last session";
    SplitOneWorld => "Każdy świat gracza to osobny serwer w\u{a0}grze – więcej pamięci.", "Each player’s own world runs its own server – more memory.";
    SplitPack => "Paczka", "Pack";
    SplitSameAsP1 => "Jak gracz 1", "Same as player 1";
    SplitNoPad => "bez obsługi pada", "no controller support";
    SplitPackNoPad => "Ta paczka nie obsługuje pada – wybierz inną.", "This pack has no controller support – pick another.";
    SplitVersionsDiffer => "Różne wersje – wspólna gra tylko na serwerze, który obsługuje obie.", "Different versions – you can play together only on a server that takes both.";
    SplitShortOfRam => "Za mało pamięci na te paczki naraz – wybierz lżejszą paczkę albo mniej graczy.", "Not enough memory for these packs at once – pick a lighter pack or fewer players.";
    SplitPreparing => "Przygotowanie paczki…", "Preparing the pack…";
    GameBusy => "Zamknij najpierw grę – zmienia te same pliki.", "Close the game first – it changes the same files.";
    LibJobBusy => "Poczekaj, aż launcher skończy naprawę lub aktualizację – zmienia te same pliki.", "Wait until the launcher finishes the repair or update – it changes the same files.";
    LibWritesBusy => "Poczekaj chwilę: launcher kończy zmieniać pliki gry.", "Wait a moment: the launcher is still changing the game’s files.";
    LibDone => "Kopia zapasowa zapisana.", "Backup saved.";
    // Questions before an action; `{}` is filled in order (`library_confirm`).
    LibRemoveModTitle => "Usunąć mod?", "Remove the mod?";
    LibRemoveModText => "„{}” zniknie z\u{a0}tej gry. Można go potem dodać ponownie.",
        "“{}” leaves this game. It can be added again later.";
    LibRemoveServerTitle => "Usunąć serwer?", "Remove the server?";
    LibRemoveServerText => "„{}” zniknie z\u{a0}listy w\u{a0}każdej wersji gry.",
        "“{}” leaves the list in every game version.";
    LibShots => "Zrzuty ekranu", "Screenshots";
    LibShotsHelp => "Zrzuty z\u{a0}gry (F2). Wybierz zrzut, aby zobaczyć go w\u{a0}dużym rozmiarze.",
        "Shots taken in the game (F2). Choose one to see it large.";
    LibNoShots => "Ta gra nie ma jeszcze zrzutów ekranu. W\u{a0}grze robi je klawisz F2.",
        "This game has no screenshots yet. In the game, F2 takes one.";
    LibShotShow => "Pokaż", "Show";
    LibShotDeleted => "Zrzut usunięty.", "The screenshot is removed.";
    LibDeleteShotTitle => "Usunąć zrzut ekranu?", "Remove the screenshot?";
    LibDeleteShotText => "„{}” zostanie usunięty z\u{a0}dysku.", "“{}” is removed from the disk.";
    AdvShots => "Zrzuty ekranu", "Screenshots";
    AdvShotsHelp => "Zrzuty z\u{a0}tej gry: podgląd, usuwanie, folder.",
        "This game’s screenshots: view, remove, the folder.";
    LibBackups => "Kopie zapasowe świata", "World backups";
    LibBackupsRow => "Kopie zapasowe", "Backups";
    LibBackupsHelp => "Kopia zapasowa to plik .zip w\u{a0}folderze launchera. Przywrócona staje się nowym światem obok obecnego, który zostaje bez zmian.",
        "A backup is a .zip file in the launcher’s folder. Restored, it becomes a new world beside the current one, which stays as it is.";
    LibBackupMake => "Zrób kopię zapasową", "Back up";
    LibNoBackups => "Ten świat nie ma jeszcze kopii zapasowych.", "This world has no backups yet.";
    LibBackupRestore => "Przywróć jako nowy świat", "Restore as a new world";
    LibBackupRestored => "Kopia zapasowa przywrócona jako nowy świat.", "The backup is restored as a new world.";
    LibBackupDeleted => "Kopia zapasowa usunięta.", "The backup is removed.";
    LibDeleteBackupTitle => "Usunąć kopię zapasową?", "Remove the backup?";
    LibDeleteBackupText => "Kopia zapasowa „{}” zostanie usunięta z\u{a0}dysku. Świat zostaje.",
        "The backup “{}” is removed from the disk. The world stays.";
    LibDeleteWorldTitle => "Usunąć świat na zawsze?", "Delete the world for good?";
    LibDeleteWorldText => "„{}” zostanie usunięty z\u{a0}dysku. Tego nie da się cofnąć. „Zachowaj i\u{a0}usuń” zostawi go w\u{a0}Zachowanych światach, skąd wróci do każdej gry.",
        "“{}” is deleted from the disk. This cannot be undone. “Keep and delete” leaves it in Kept worlds, from where it goes back into any game.";
    // The delete question's second way: the world kept first, then deleted here (a copy that fails deletes nothing).
    LibKeepAndDelete => "Zachowaj i\u{a0}usuń", "Keep and delete";
    LibWorldKeptDeleted => "Świat usunięty z\u{a0}gry – jest w\u{a0}Zachowanych światach.", "The world is deleted from the game – it is in Kept worlds.";
    // The Windows installer and uninstaller (`setup`); `{}` filled in order.
    SetupWindowTitle => "Instalator Playergency Launcher", "Playergency Launcher Setup";
    UninstWindowTitle => "Odinstalowywanie Playergency Launcher", "Uninstall Playergency Launcher";
    SetupStep => "Krok {} z\u{a0}{}", "Step {} of {}";
    SetupWelcomeTitle => "Witaj w\u{a0}Playergency Launcher", "Welcome to Playergency Launcher";
    SetupWelcomeText =>
        "Launcher do Minecrafta z\u{a0}grą na padzie, podzielonym ekranem i\u{a0}serwerami Playergency. Instaluje się tylko dla Ciebie, bez uprawnień administratora.",
        "A Minecraft launcher with gamepad play, split screen and the Playergency servers. It installs for you only, with no administrator rights.";
    SetupVersion => "Wersja {}", "Version {}";
    SetupUpgradeTitle => "Aktualizacja Playergency Launcher", "Update Playergency Launcher";
    SetupUpgradeText =>
        "Zainstalowana jest wersja {}. Instalator zastąpi ją wersją {} w\u{a0}tym samym miejscu. Twoje gry, światy i\u{a0}konta zostaną.",
        "Version {} is installed. Setup replaces it with version {} in the same place. Your games, worlds and accounts stay.";
    SetupRepairTitle => "Naprawa Playergency Launcher", "Repair Playergency Launcher";
    SetupRepairText =>
        "Ta wersja ({}) jest już zainstalowana. Instalator zapisze jej pliki i\u{a0}skróty jeszcze raz. Twoje gry, światy i\u{a0}konta zostaną.",
        "This version ({}) is already installed. Setup writes its files and shortcuts again. Your games, worlds and accounts stay.";
    SetupNewerTitle => "Zainstalowana jest nowsza wersja", "A newer version is installed";
    SetupNewerText =>
        "Na tym komputerze jest już wersja {}, nowsza niż ta ({}). Launcher aktualizuje się sam, więc ten instalator nie jest potrzebny.",
        "Version {} is already on this computer, newer than this one ({}). The launcher updates itself, so this setup is not needed.";
    SetupLicence =>
        "Wolne oprogramowanie na licencji GPL-3.0-or-later. Nazwa i\u{a0}logo Playergency nie są objęte licencją.",
        "Free software under the GPL-3.0-or-later licence. The Playergency name and logo are not covered by it.";
    SetupNext => "Dalej", "Next";
    SetupBack => "Wstecz", "Back";
    SetupCancel => "Anuluj", "Cancel";
    SetupInstall => "Zainstaluj", "Install";
    SetupUpdate => "Aktualizuj", "Update";
    SetupRepair => "Napraw", "Repair";
    SetupClose => "Zamknij", "Close";
    SetupLaunch => "Uruchom", "Launch";
    SetupRetry => "Spróbuj ponownie", "Try again";
    SetupWhereTitle => "Gdzie zainstalować?", "Where to install?";
    SetupWhereText =>
        "Launcher zajmie około {}. Gry i\u{a0}światy mają osobny folder danych, niezależny od tego miejsca.",
        "The launcher takes about {}. Games and worlds have their own data folder, whatever this place is.";
    SetupChange => "Zmień…", "Change…";
    SetupDefaultPlace => "Domyślne miejsce", "Default place";
    SetupDesktop => "Skrót na pulpicie", "Desktop shortcut";
    SetupDesktopHelp => "Menu Start dostaje skrót zawsze.", "The Start menu always gets one.";
    SetupPickFolder => "Wybierz folder dla Playergency Launcher", "Choose a folder for Playergency Launcher";
    SetupInstalling => "Instalowanie…", "Installing…";
    SetupUpdating => "Aktualizowanie…", "Updating…";
    SetupStepFiles => "Kopiowanie plików", "Copying files";
    SetupStepShortcuts => "Tworzenie skrótów", "Creating shortcuts";
    SetupStepRegister => "Rejestrowanie w\u{a0}systemie Windows", "Registering with Windows";
    SetupDoneTitle => "Gotowe", "All set";
    SetupDoneText =>
        "Playergency Launcher jest zainstalowany. Znajdziesz go w\u{a0}menu Start.",
        "Playergency Launcher is installed. You will find it in the Start menu.";
    SetupUpdatedText =>
        "Playergency Launcher ma teraz wersję {}. Twoje gry i\u{a0}światy są na miejscu.",
        "Playergency Launcher is now at version {}. Your games and worlds are where they were.";
    SetupFailedTitle => "Instalacja się nie udała", "Setup did not finish";
    SetupRunningTitle => "Najpierw zamknij launcher", "Close the launcher first";
    SetupRunning =>
        "Playergency Launcher jest uruchomiony. Instalator może go zamknąć za Ciebie.",
        "Playergency Launcher is running. Setup can close it for you.";
    SetupCloseLauncher => "Zamknij launcher i\u{a0}kontynuuj", "Close the launcher and continue";
    SetupClosing => "Zamykanie launchera…", "Closing the launcher…";
    SetupCloseRefused =>
        "Launcher się nie zamknął – pewnie trwa gra. Zakończ ją i\u{a0}spróbuj ponownie.",
        "The launcher did not close – a game is probably running. End it and try again.";
    SetupDetails => "Szczegóły: {}", "Details: {}";
    SetupFailDenied =>
        "Windows nie dał dostępu do plików launchera. Sprawdź, czy antywirus nie blokuje instalatora, i\u{a0}spróbuj ponownie.",
        "Windows refused access to the launcher’s files. Check that an antivirus is not blocking the setup, then try again.";
    SetupFailInUse =>
        "Plik launchera jest używany przez inny program. Zamknij launcher i\u{a0}spróbuj ponownie.",
        "A launcher file is in use by another program. Close the launcher and try again.";
    SetupFailDiskFull =>
        "Na dysku zabrakło miejsca. Zwolnij trochę miejsca i\u{a0}spróbuj ponownie.",
        "The disk is full. Free some space and try again.";
    SetupFailOther =>
        "Coś przerwało pracę. Spróbuj ponownie, a\u{a0}jeśli to się powtórzy, uruchom ponownie komputer.",
        "Something stopped the work. Try again; if it happens again, restart the computer.";
    SetupFailOldTest =>
        "Na tym komputerze jest starsza wersja testowa w\u{a0}miejscu Playergency Launcher. Uruchom ją raz: zaktualizuje się i\u{a0}przeniesie do własnego folderu. Potem uruchom instalator ponownie.",
        "An older test version sits in Playergency Launcher’s place on this computer. Start it once: it updates and moves to its own folder. Then run setup again.";
    SetupOtherFolder => "Inny folder", "Another folder";
    UninstTitle => "Odinstalować Playergency Launcher?", "Uninstall Playergency Launcher?";
    UninstText =>
        "Program i\u{a0}jego skróty zostaną usunięte z\u{a0}tego komputera.",
        "The program and its shortcuts are removed from this computer.";
    UninstKeep => "Zachowaj gry, światy i\u{a0}konta", "Keep games, worlds and accounts";
    UninstKeepHelp =>
        "Zostaną w\u{a0}folderze danych, gotowe na ponowną instalację.",
        "They stay in the data folder, ready for a reinstall.";
    UninstRemoveWarn =>
        "Gry, światy, zrzuty ekranu i\u{a0}zapisane logowania zostaną usunięte na zawsze.",
        "Games, worlds, screenshots and saved sign-ins are deleted for good.";
    UninstButton => "Odinstaluj", "Uninstall";
    UninstWorking => "Odinstalowywanie…", "Uninstalling…";
    UninstStepFiles => "Usuwanie programu", "Removing the program";
    UninstStepData => "Usuwanie gier i\u{a0}światów", "Deleting games and worlds";
    UninstDoneTitle => "Odinstalowano", "Uninstalled";
    UninstDoneKept =>
        "Playergency Launcher został usunięty. Twoje gry i\u{a0}światy zostały w\u{a0}folderze danych.",
        "Playergency Launcher was removed. Your games and worlds stayed in the data folder.";
    UninstDoneAll =>
        "Playergency Launcher i\u{a0}jego dane zostały usunięte.",
        "Playergency Launcher and its data were removed.";
    UninstFailedTitle => "Odinstalowanie się nie udało", "Uninstall did not finish";
}

/// Where a player changes his name (design „Name change – information only”): Konto's QR code holds it and nothing else;
/// the launcher never changes the name itself.
pub const NAME_CHANGE_URL: &str = "https://www.minecraft.net/pl-pl/msaprofile/mygames";

/// Who made the launcher, on the About screen: the same in every language.
pub const AUTHOR: &str = "Bogusław Witek · bwitek.dev";
/// The author's site: what the About screen's QR code holds, and nothing else.
pub const AUTHOR_URL: &str = "https://bwitek.dev";

/// An amount of memory: `6144 MB`, never broken across lines.
pub fn megabytes(mb: u32) -> String {
    format!("{mb}{NBSP}MB")
}

/// The memory row's value: the amount, or, while none is stored, `Domyślnie (8192 MB)` with
/// what the launcher picks on this machine.
pub fn heap_value(lang: Lang, stored: Option<u32>, recommended: u32) -> String {
    match stored {
        Some(mb) => megabytes(mb),
        None => format!(
            "{}{NBSP}({})",
            t(lang, Str::HeapDefault),
            megabytes(recommended)
        ),
    }
}

/// „Rozdzielczość gry”'s value: „Jak w Steamie” (the screen's own size), or the smaller size the game is drawn at.
pub fn game_size_value(lang: Lang, size: Option<(u32, u32)>) -> String {
    match size {
        None => t(lang, Str::GameResNative).to_string(),
        Some((w, h)) => format!("{w}×{h}"),
    }
}

/// The Java runtime in use, under "Sprawdź aktualizację Javy": Mojang's name for it and the
/// Java version.
pub fn java_in_use(lang: Lang, component: &str, major: u32) -> String {
    match lang {
        Lang::Pl => format!("Zainstalowana: Java{NBSP}{major} ({component})."),
        Lang::En => format!("Installed: Java{NBSP}{major} ({component})."),
    }
}

/// When the game last ran, for the tile's line once it is installed: `days` whole days ago.
pub fn last_played(lang: Lang, days: u32) -> String {
    match (lang, days) {
        (Lang::Pl, 0) => "Ostatnia gra: dziś.".to_string(),
        (Lang::Pl, 1) => "Ostatnia gra: wczoraj.".to_string(),
        (Lang::Pl, n) => format!("Ostatnia gra: {n}{NBSP}dni temu."),
        (Lang::En, 0) => "Last played: today.".to_string(),
        (Lang::En, 1) => "Last played: yesterday.".to_string(),
        (Lang::En, n) => format!("Last played: {n}{NBSP}days ago."),
    }
}

/// What Play starts, on the Java tile: `Minecraft 26.3 · Fabric 0.20.1`, or the game alone
/// when the instance has no mod loader. The same in both languages (names and numbers). Each
/// name stays with its number when the line breaks.
pub fn game_summary(minecraft: &str, fabric_loader: Option<&str>) -> String {
    game_summary_as(minecraft, "Fabric", fabric_loader)
}

/// [`game_summary`] with the loader's own name (`Quilt`).
pub fn game_summary_as(minecraft: &str, loader_name: &str, version: Option<&str>) -> String {
    match version {
        Some(loader) => format!("Minecraft{NBSP}{minecraft} · {loader_name}{NBSP}{loader}"),
        None => format!("Minecraft{NBSP}{minecraft}"),
    }
}

/// The line of the tile that waits to update: what the update is, when the install on disk
/// says what it is for. `from` and `to` are the game's version and the mod loader's. A new
/// game version is named alone (the loader follows it); with the game unchanged, the loader's.
/// In words, „z 26.2 do 26.3”, never an arrow (the font's is a hairline that reads as a dash
/// from a sofa), and with no full stop after a version. Only a newer version is an update: one
/// that is not ([`is_newer`]) is a plain „Zmiana wersji”. Anything else (a loader added or
/// dropped, or nothing known) gets the plain sentence. The versions never break apart from
/// their words.
pub fn update_hint(
    lang: Lang,
    from: Option<(&str, Option<&str>)>,
    to: (&str, Option<&str>),
) -> String {
    update_hint_as(lang, "Fabric", from, to)
}

/// [`update_hint`] with the loader's own name (`Quilt`); the caller passes no loader versions when the loader itself
/// changed (Fabric to Quilt is no update of either).
pub fn update_hint_as(
    lang: Lang,
    loader_name: &str,
    from: Option<(&str, Option<&str>)>,
    to: (&str, Option<&str>),
) -> String {
    let words = |game: bool, was: &str, now: &str| match (lang, game, is_newer(now, was)) {
        (Lang::Pl, _, false) => "Zmiana wersji".to_string(),
        (Lang::En, _, false) => "Version change".to_string(),
        (Lang::Pl, true, true) => format!("Aktualizacja z{NBSP}{was} do{NBSP}{now}"),
        (Lang::En, true, true) => format!("Update from{NBSP}{was} to{NBSP}{now}"),
        (Lang::Pl, false, true) => {
            format!("Aktualizacja {loader_name} z{NBSP}{was} do{NBSP}{now}")
        }
        (Lang::En, false, true) => format!("{loader_name} update from{NBSP}{was} to{NBSP}{now}"),
    };
    match (from, to) {
        (Some((was, _)), (now, _)) if was != now => words(true, was, now),
        (Some((_, Some(was))), (_, Some(now))) if was != now => words(false, was, now),
        _ => t(lang, Str::HintUpdate).to_string(),
    }
}

/// Whether version `a` comes after `b`. The release (what stands before the first `-`) is
/// compared first, number by number (`26.10` after `26.9`), the first that differs deciding;
/// with every number equal, the longer one (`26.3.1` after `26.3`). Of two versions of one
/// release, the release itself comes after each of its pre-releases (`26.3` after
/// `26.3-pre1`), and two pre-releases compare by their own numbers (`26.3-snapshot-13` after
/// `26.3-snapshot-12`; `26.3-pre1` and `26.3-rc1`, with the same numbers, are not newer
/// either way). Build metadata after a `+` is not part of the version.
pub fn is_newer(a: &str, b: &str) -> bool {
    use std::cmp::Ordering;
    let numbers = |v: &str| -> Vec<u64> {
        v.split(|c: char| !c.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .map(|part| part.parse().unwrap_or(u64::MAX))
            .collect()
    };
    let parts = |v: &str| {
        let version = v.split('+').next().unwrap_or(v);
        match version.split_once('-') {
            Some((release, pre)) => (numbers(release), Some(numbers(pre))),
            None => (numbers(version), None),
        }
    };
    let ((release_a, pre_a), (release_b, pre_b)) = (parts(a), parts(b));
    match release_a.cmp(&release_b) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => match (pre_a, pre_b) {
            (None, Some(_)) => true,
            (Some(pre_a), Some(pre_b)) => pre_a > pre_b,
            _ => false,
        },
    }
}

/// The line at the foot (`below`) or the top of a list that shows only part of its rows –
/// What a file of „Dzienniki i awarie” is, as its caption names it.
pub fn log_kind(kind: pgl_core::runlogs::LogKind) -> Str {
    use pgl_core::runlogs::LogKind as K;
    match kind {
        K::CrashReport => Str::LogKindCrash,
        K::JvmCrash => Str::LogKindJvm,
        K::Latest => Str::LogKindLatest,
        K::Run => Str::LogKindRun,
        K::Launcher => Str::LogKindLauncher,
    }
}

/// Zaawansowane's rows, the diagnostics grid – saying how many `rows` are left out there.
pub fn more_rows(lang: Lang, rows: usize, below: bool) -> String {
    match (lang, below) {
        (Lang::Pl, true) => format!("Jeszcze{NBSP}{rows} poniżej"),
        (Lang::Pl, false) => format!("Jeszcze{NBSP}{rows} powyżej"),
        (Lang::En, true) => format!("{rows}{NBSP}more below"),
        (Lang::En, false) => format!("{rows}{NBSP}more above"),
    }
}

/// Where the game log's view stands: its first line on screen and how many there are.
pub fn game_log_position(lang: Lang, line: usize, lines: usize) -> String {
    match lang {
        Lang::Pl => format!("Wiersz{NBSP}{line} z{NBSP}{lines}"),
        Lang::En => format!("Line{NBSP}{line} of{NBSP}{lines}"),
    }
}

/// Where the diagnostics report went, when it is on the clipboard too.
pub fn report_copied(lang: Lang, path: &str) -> String {
    match lang {
        Lang::Pl => format!("Raport skopiowany do schowka i\u{a0}zapisany: {path}"),
        Lang::En => format!("Report copied to the clipboard and saved: {path}"),
    }
}

/// What a Play needs, by name, and the one line that says how to fix it when it is missing. No `_` arm: a new
/// component does not build without both.
pub fn component(lang: Lang, c: Component) -> (&'static str, &'static str) {
    match (lang, c) {
        (Lang::Pl, Component::Window) => (
            "Okno gry",
            "Ten komputer nie pozwala grze otworzyć okna albo nie ma ekranu. Uruchom launcher z\u{a0}pulpitu lub \
             w\u{a0}trybie gry Steam na komputerze, na którym gra ma okno.",
        ),
        (Lang::En, Component::Window) => (
            "Game window",
            "This computer does not let the game open a window, or has no screen. Start the launcher from the \
             desktop or in Steam’s gaming mode on a computer where the game has a window.",
        ),
        (Lang::Pl, Component::Sandbox) => (
            "Bubblewrap (bwrap)",
            "Zainstaluj pakiet bubblewrap (np. sudo pacman -S bubblewrap lub sudo apt install bubblewrap).",
        ),
        (Lang::En, Component::Sandbox) => (
            "Bubblewrap (bwrap)",
            "Install the bubblewrap package (e.g. sudo pacman -S bubblewrap or sudo apt install bubblewrap).",
        ),
        (Lang::Pl, Component::GpuNode) => (
            "Karta graficzna",
            "Nie widać węzła /dev/dri/renderD* karty. Sprawdź sterownik grafiki i\u{a0}uruchom komputer ponownie.",
        ),
        (Lang::En, Component::GpuNode) => (
            "Graphics card",
            "The card’s /dev/dri/renderD* node is not there. Check the graphics driver and restart the computer.",
        ),
        (Lang::Pl, Component::Sound) => (
            "Dźwięk",
            "Nie działa serwer dźwięku (PipeWire lub PulseAudio). Uruchom go albo zaloguj się ponownie.",
        ),
        (Lang::En, Component::Sound) => (
            "Sound",
            "No sound server is running (PipeWire or PulseAudio). Start it, or sign in to the desktop again.",
        ),
        (Lang::Pl, Component::JavaRuntime) => (
            "Java",
            "Brakuje Javy gry. Ustawienia → Zaawansowane → Napraw instalację pobierze ją ponownie.",
        ),
        (Lang::En, Component::JavaRuntime) => (
            "Java",
            "The game’s Java is missing. Settings → Advanced → Repair the install downloads it again.",
        ),
        (Lang::Pl, Component::GameFiles) => (
            "Pliki gry",
            "Instalacja gry jest niepełna. Ustawienia → Zaawansowane → Napraw instalację.",
        ),
        (Lang::En, Component::GameFiles) => (
            "Game files",
            "The game’s install is incomplete. Settings → Advanced → Repair the install.",
        ),
        (Lang::Pl, Component::PadMod) => (
            "Mod pada",
            "Nie udało się umieścić modu pada w\u{a0}folderze gry. Sprawdź wolne miejsce na dysku i\u{a0}spróbuj ponownie.",
        ),
        (Lang::En, Component::PadMod) => (
            "Gamepad mod",
            "The gamepad mod could not be put into the game folder. Check the free disk space and try again.",
        ),
        (Lang::Pl, Component::DataFolder) => (
            "Folder danych",
            "Nie da się zapisać w\u{a0}~/.local/share/playergency-launcher. Sprawdź wolne miejsce i\u{a0}uprawnienia.",
        ),
        (Lang::En, Component::DataFolder) => (
            "Data folder",
            "~/.local/share/playergency-launcher cannot be written. Check the free space and the permissions.",
        ),
    }
}

/// The message's lines when Play was refused: one per missing component, its name and its fix.
pub fn missing_lines(lang: Lang, missing: &[Component]) -> Vec<String> {
    missing
        .iter()
        .map(|&c| {
            let (name, fix) = component(lang, c);
            format!("{name}: {fix}")
        })
        .collect()
}

/// A Modrinth version number as short as a button needs: `mc26.3-0.9.2-fabric` and `1.11.7+26.3-fabric` are
/// 0.9.2 and 1.11.7.
pub fn short_version(v: &str) -> String {
    let mut s = v;
    if let Some(rest) = s.strip_prefix("mc")
        && let Some((game, rest)) = rest.split_once('-')
        && game.chars().all(|c| c.is_ascii_digit() || c == '.')
    {
        s = rest;
    }
    let s = s.strip_suffix("-fabric").unwrap_or(s);
    s.split('+').next().unwrap_or(s).to_string()
}

/// The sentence that names a mod check's finding.
pub fn finding_line(lang: Lang, f: &pgl_core::modcheck::Finding) -> String {
    use pgl_core::modcheck::{Finding, GamePart};
    let pl = lang == Lang::Pl;
    match f {
        Finding::Breaks { by, other, .. } => match pl {
            true => format!(
                "{} {} nie działa z\u{a0}{} {}.",
                by.name, by.version, other.name, other.version
            ),
            false => format!(
                "{} {} does not work with {} {}.",
                by.name, by.version, other.name, other.version
            ),
        },
        Finding::Game {
            by,
            part,
            predicate,
            have,
        } => {
            let what = match (part, pl) {
                (GamePart::Minecraft, true) => "Minecrafta".to_string(),
                (GamePart::Loader, true) => "Fabric Loadera".to_string(),
                (GamePart::Java, true) => "Javy".to_string(),
                (GamePart::LoaderOf(name), true) => format!("loadera {name}"),
                (GamePart::Minecraft, false) => "Minecraft".to_string(),
                (GamePart::Loader, false) => "Fabric Loader".to_string(),
                (GamePart::Java, false) => "Java".to_string(),
                (GamePart::LoaderOf(name), false) => name.to_string(),
            };
            // A Forge mod's version is often only filled in by its loader: then its name alone.
            let who = format!("{} {}", by.name, by.version);
            let who = who.trim_end();
            match pl {
                true => format!("{who} wymaga {what} {predicate}, a\u{a0}gra ma {have}."),
                false => format!("{who} needs {what} {predicate}; the game has {have}."),
            }
        }
        Finding::Needs {
            by,
            id,
            predicate,
            have: None,
        } => match pl {
            true => format!(
                "{} {} potrzebuje moda {id} ({predicate}), którego nie ma.",
                by.name, by.version
            ),
            false => format!(
                "{} {} needs the mod {id} ({predicate}), which is not there.",
                by.name, by.version
            ),
        },
        Finding::Needs {
            by,
            id,
            predicate,
            have: Some(h),
        } => match pl {
            true => format!(
                "{} {} potrzebuje {id} {predicate}, a\u{a0}jest {} {}.",
                by.name, by.version, h.name, h.version
            ),
            false => format!(
                "{} {} needs {id} {predicate}; {} {} is there.",
                by.name, by.version, h.name, h.version
            ),
        },
    }
}

/// A fix's button: „Cofnij Sodium do 0.9.2”, „Wyłącz Iris”, „Zainstaluj Fabric API”.
pub fn fix_label(lang: Lang, fix: &crate::library::ModFix) -> String {
    use crate::library::ModFix;
    let pl = lang == Lang::Pl;
    match fix {
        ModFix::StepBack(f) => {
            let mut parts: Vec<String> = Vec::new();
            for (i, st) in f.steps.iter().enumerate() {
                let v = short_version(&st.to);
                parts.push(match (pl, i) {
                    (true, 0) => format!("Cofnij {} do {v}", st.title),
                    (false, 0) => format!("Step {} back to {v}", st.title),
                    _ => format!("{} {v}", st.title),
                });
            }
            for (_, name) in &f.disables {
                parts.push(match pl {
                    true => format!("wyłącz {name}"),
                    false => format!("disable {name}"),
                });
            }
            parts.join(", ")
        }
        ModFix::Disable { name, .. } => match pl {
            true => format!("Wyłącz {name}"),
            false => format!("Disable {name}"),
        },
        ModFix::Install { name, .. } => match pl {
            true => format!("Zainstaluj {name}"),
            false => format!("Install {name}"),
        },
        ModFix::Restore => t(lang, Str::LibRestoreSnapshot).to_string(),
        ModFix::ChangeLoader { loader, to } => match pl {
            true => format!("Zmień {loader} na {to}"),
            false => format!("Change {loader} to {to}"),
        },
        ModFix::LoaderConflict(text) => match pl {
            true => text.pl.clone(),
            false => text.en.clone(),
        },
    }
}

/// Where the diagnostics report went.
pub fn report_saved(lang: Lang, path: &str) -> String {
    match lang {
        Lang::Pl => format!("Raport zapisany: {path}"),
        Lang::En => format!("Report saved: {path}"),
    }
}

/// How the hand-over test ended (`None`: ended by a signal).
pub fn handover_done(lang: Lang, code: Option<i32>) -> String {
    match (lang, code) {
        (Lang::Pl, Some(code)) => format!("Test przejścia do gry zakończony (kod{NBSP}{code})."),
        (Lang::En, Some(code)) => format!("The hand-over test finished (code{NBSP}{code})."),
        (Lang::Pl, None) => "Test przejścia do gry przerwany.".to_string(),
        (Lang::En, None) => "The hand-over test was stopped.".to_string(),
    }
}

/// Where the focus is in the 200-tile grid.
pub fn grid_position(lang: Lang, row: usize, rows: usize, col: usize, cols: usize) -> String {
    match lang {
        Lang::Pl => format!("wiersz{NBSP}{row}/{rows}, kolumna{NBSP}{col}/{cols}"),
        Lang::En => format!("row{NBSP}{row}/{rows}, column{NBSP}{col}/{cols}"),
    }
}

/// gilrs could not start; `why` is its own (English) reason, shown on the diagnostics screen
/// only.
pub fn pads_unavailable(lang: Lang, why: &str) -> String {
    match lang {
        Lang::Pl => format!("pady niedostępne: {why}"),
        Lang::En => format!("pads unavailable: {why}"),
    }
}

/// Whether the embedded font is really in use, for the diagnostics screen (the report keeps
/// its own Polish line, `FontStatus::text`).
pub fn font_line(lang: Lang, font: &crate::theme::FontStatus) -> String {
    let state = match (lang, font.loaded) {
        (Lang::Pl, true) => "załadowana: tak",
        (Lang::Pl, false) => "załadowana: nie",
        (Lang::En, true) => "loaded: yes",
        (Lang::En, false) => "loaded: no",
    };
    format!("{} – {state}", font.family)
}

/// What the launcher detected about the machine, for the diagnostics screen.
pub fn host_line(lang: Lang, h: &pgl_core::HostInfo) -> String {
    let yes_no = |b: bool| match (lang, b) {
        (Lang::Pl, true) => "tak",
        (Lang::Pl, false) => "nie",
        (Lang::En, true) => "yes",
        (Lang::En, false) => "no",
    };
    let none = match lang {
        Lang::Pl => "brak",
        Lang::En => "none",
    };
    let path = |p: &Option<std::path::PathBuf>| {
        p.as_ref()
            .map_or_else(|| none.to_string(), |p| p.display().to_string())
    };
    let mode = match lang {
        Lang::Pl => "tryb gry Steam",
        Lang::En => "Steam gaming mode",
    };
    format!(
        "{mode}: {}, Steam Deck: {}, gamemoderun: {}, gamescope: {}, RAM: {}{NBSP}MB",
        yes_no(h.gaming_mode),
        yes_no(h.is_steam_deck),
        path(&h.gamemoderun),
        path(&h.gamescope),
        h.total_ram_mb
    )
}

/// The text and next step of an `ErrorKind` alone.
fn kind_text(kind: ErrorKind) -> (Str, NextStep) {
    match kind {
        ErrorKind::Network => (Str::ErrNetwork, NextStep::Retry),
        ErrorKind::DiskFull => (Str::ErrDiskFull, NextStep::Retry),
        ErrorKind::BadServerData => (Str::ErrBadServerData, NextStep::Retry),
        ErrorKind::LocalConfig => (Str::ErrLocalConfig, NextStep::OpenAdvanced),
        ErrorKind::SignInAgain => (Str::ErrSignInAgain, NextStep::SignIn),
        ErrorKind::NotOwned => (Str::ErrNotOwned, NextStep::SignIn),
        ErrorKind::AppNotApproved => (Str::WaitingApproval, NextStep::Back),
        ErrorKind::Unsupported => (Str::ErrUnsupported, NextStep::Back),
        ErrorKind::Busy => (Str::ErrBusy, NextStep::Back),
        ErrorKind::HalfMoved => (Str::ErrHalfMoved, NextStep::Retry),
        ErrorKind::Other => (Str::ErrOther, NextStep::Retry),
    }
}

/// What to tell the user and which button to offer. A sign-in reason wins over the kind.
pub fn failure_text(lang: Lang, f: &Failure) -> (String, NextStep) {
    if f.kind == ErrorKind::Network && f.auth.is_none() {
        use pgl_core::Service;
        let text = match f.service {
            Some(Service::SignIn) => t(lang, Str::ErrNetworkSignIn).to_string(),
            Some(s) => fill(t(lang, Str::ErrNetworkService), &[s.name()]),
            None => t(lang, Str::ErrNetwork).to_string(),
        };
        return (text, NextStep::Retry);
    }
    let (text, step) = match f.auth {
        None => kind_text(f.kind),
        Some(auth) => match auth {
            AuthError::NoClientId => (Str::NotConfigured, NextStep::Back),
            AuthError::NotSignedIn | AuthError::SessionExpired => kind_text(ErrorKind::SignInAgain),
            AuthError::Declined => (Str::AuthDeclined, NextStep::NewCode),
            AuthError::CodeExpired => (Str::AuthCodeExpired, NextStep::NewCode),
            AuthError::RefreshRejected => (Str::AuthRefreshRejected, NextStep::SignIn),
            AuthError::NoXboxAccount => (Str::AuthNoXboxAccount, NextStep::SignIn),
            AuthError::ChildAccount => (Str::AuthChildAccount, NextStep::Back),
            AuthError::XboxRefused(code) => {
                let text = match lang {
                    Lang::Pl => format!(
                        "Xbox Live odmówił logowania (kod {code}). Jeśli to konto dziecka, \
                         rodzic może to zmienić w\u{a0}ustawieniach rodziny Microsoft."
                    ),
                    Lang::En => format!(
                        "Xbox Live refused the sign-in (code {code}). If this is a child \
                         account, a parent can change this in Microsoft Family settings."
                    ),
                };
                return (text, NextStep::Back);
            }
            AuthError::AppNotApproved => kind_text(ErrorKind::AppNotApproved),
            AuthError::NotOwned => kind_text(ErrorKind::NotOwned),
            AuthError::NoProfile => (Str::AuthNoProfile, NextStep::SignIn),
            AuthError::MultiplayerBlocked => (Str::AuthMultiplayerBlocked, NextStep::Back),
        },
    };
    (t(lang, text).to_string(), step)
}

/// The heading of a failure message: what it was that failed. The text under it says why and
/// what to do.
pub fn failure_title(origin: Origin) -> Str {
    match origin {
        Origin::Play => Str::FailedPlay,
        Origin::UpdateJava => Str::FailedJava,
        Origin::Repair => Str::FailedRepair,
        Origin::RestoreVersions => Str::FailedVersions,
        Origin::HandoverProbe => Str::FailedCheck,
        Origin::SaveInstance | Origin::SaveSettings => Str::FailedSave,
        Origin::Logout => Str::FailedLogout,
        Origin::Steam => Str::FailedSteam,
        Origin::Backend => Str::FailedOther,
    }
}

/// The label of a failure message's main button.
pub fn next_step_label(step: NextStep) -> Str {
    match step {
        NextStep::Retry => Str::Retry,
        NextStep::SignIn => Str::SignIn,
        NextStep::NewCode => Str::NewCode,
        NextStep::OpenAdvanced => Str::OpenAdvanced,
        NextStep::Back => Str::Back,
    }
}

/// Position (from 0) and label of an install phase, in the order the phases run.
fn phase(phase: Phase) -> (usize, Str) {
    match phase {
        Phase::Metadata => (0, Str::PhaseMetadata),
        Phase::Libraries => (1, Str::PhaseLibraries),
        Phase::Assets => (2, Str::PhaseAssets),
        Phase::Runtime => (3, Str::PhaseRuntime),
        Phase::Finishing => (4, Str::PhaseFinishing),
    }
}

/// A non-breaking space: keeps a count or a step together, and keeps a Polish one-letter word
/// (z, w, i) off the end of a line.
pub const NBSP: char = '\u{a0}';

/// The files a phase has fetched and has to fetch, for the phases that fetch files (libraries,
/// assets, the Java runtime). Checking the versions and recording the install are one step
/// each: core counts them "0 of 1", which is no number to show.
pub fn progress_files(p: &Progress) -> Option<(usize, usize)> {
    let files = matches!(p.phase, Phase::Libraries | Phase::Assets | Phase::Runtime);
    (files && p.total > 0).then_some((p.done.min(p.total), p.total))
}

/// `Pobieranie zasobów gry – 3 z 10 plików`; just the label for a phase without files. The
/// count and its unit never break across lines.
pub fn progress_line_label_only(lang: Lang, p: &Progress) -> String {
    let label = t(lang, phase(p.phase).1);
    let Some((done, total)) = progress_files(p) else {
        return label.to_string();
    };
    let (of, files) = match (lang, total) {
        (Lang::Pl, 1) => ("z", "pliku"),
        (Lang::Pl, _) => ("z", "plików"),
        (Lang::En, 1) => ("of", "file"),
        (Lang::En, _) => ("of", "files"),
    };
    format!("{label} – {done}{NBSP}{of}{NBSP}{total}{NBSP}{files}")
}

/// `krok 3 z 5`, never broken across lines. Shown as its own part beside the label.
pub fn progress_step(lang: Lang, p: &Progress) -> String {
    step_of(lang, phase(p.phase).0 + 1, STEPS)
}

/// The step's place (from 0) and the number of steps, for a bar with one part per step.
pub fn progress_steps(p: &Progress) -> (usize, usize) {
    (phase(p.phase).0, STEPS)
}

fn step_of(lang: Lang, step: usize, steps: usize) -> String {
    match lang {
        Lang::Pl => format!("krok{NBSP}{step}{NBSP}z{NBSP}{steps}"),
        Lang::En => format!("step{NBSP}{step}{NBSP}of{NBSP}{steps}"),
    }
}

/// `Pobieranie zasobów gry – 3 z 10 plików (krok 3 z 5)` as one text (a log line, a spoken
/// label). On screen the label and the step are separate parts: see `widgets::progress_line`.
pub fn progress_line(lang: Lang, p: &Progress) -> String {
    format!(
        "{} ({})",
        progress_line_label_only(lang, p),
        progress_step(lang, p)
    )
}

/// How full the bar is: the share of this phase's files that are there, the same two numbers
/// the line beside it shows. `None` while there is nothing to measure yet (a phase without
/// files, or before its first file): the bar then shows that work goes on, not an empty track.
pub fn progress_fraction(p: &Progress) -> Option<f32> {
    match progress_files(p) {
        Some((done, total)) if done > 0 => Some(done as f32 / total as f32),
        _ => None,
    }
}

/// What the launch left out of the instance's settings. `None` for core's two gamescope warnings: the launcher
/// starts no game under gamescope (`PlanOpts::no_gamescope`), so its starts never give them and nothing is said.
pub fn warning_text(lang: Lang, w: LaunchWarning) -> Option<&'static str> {
    let text = match w {
        LaunchWarning::NestedGamescopeSkipped | LaunchWarning::GamescopeMissing => return None,
        LaunchWarning::OptionLeftOut => Str::WarnOptionLeftOut,
        LaunchWarning::WrapperMissing => Str::WarnWrapperMissing,
    };
    Some(t(lang, text))
}

/// Why a launch option was refused: a text with one `{}` for the refused item.
pub fn launch_why(why: pgl_core::launchopts::Why) -> Str {
    use pgl_core::launchopts::Why;
    match why {
        Why::TooLong => Str::LaunchWhyTooLong,
        Why::NotAnOption => Str::LaunchWhyNotAnOption,
        Why::Memory => Str::LaunchWhyMemory,
        Why::Agent => Str::LaunchWhyAgent,
        Why::Dumps => Str::LaunchWhyDumps,
        Why::ClassPath => Str::LaunchWhyClassPath,
        Why::Reserved => Str::LaunchWhyReserved,
        Why::Expansion => Str::LaunchWhyExpansion,
        Why::EnvName => Str::LaunchWhyEnvName,
        Why::EnvReserved => Str::LaunchWhyEnvReserved,
        Why::EnvValue => Str::LaunchWhyEnvValue,
        Why::WrapperNotFound => Str::LaunchWhyWrapperNotFound,
        Why::WrapperAsRoot => Str::LaunchWhyWrapperAsRoot,
        Why::WrapperNotAllowed => Str::LaunchWhyWrapperNotAllowed,
        Why::WrapperArg => Str::LaunchWhyWrapperArg,
        Why::WrapperPath => Str::LaunchWhyWrapperPath,
    }
}

/// How long the sign-in code still works, as minutes and seconds (`14:59`); the last second
/// begun counts, so `0:00` is shown only once the time is up.
pub fn clock(left: std::time::Duration) -> String {
    let secs = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// The line under the sign-in code: how long it still works, or that it no longer does. The
/// time never leaves its sentence for a line of its own.
pub fn code_valid_for(lang: Lang, left: std::time::Duration) -> String {
    if left.is_zero() {
        return t(lang, Str::CodeExpired).to_string();
    }
    let clock = clock(left);
    match lang {
        Lang::Pl => format!("Kod jest ważny jeszcze\u{a0}{clock}"),
        Lang::En => format!("The code is valid for\u{a0}{clock}"),
    }
}

/// The toast after a finished sign-in.
pub fn logged_in_as(lang: Lang, name: &str) -> String {
    match lang {
        Lang::Pl => format!("Zalogowano jako {name}"),
        Lang::En => format!("Signed in as {name}"),
    }
}

/// The toast after a game that ended without an error of its own: closed by the player, or
/// (`stopped`) ended from outside by a signal, which says where the details are, with the same
/// next step as `ErrOther` (the report holds the game's log), never a file path. A game that
/// ended with an error is not a toast: Home's tile says so ([`crash_hint`]).
pub fn game_ended(lang: Lang, stopped: bool) -> String {
    match (lang, stopped) {
        (Lang::Pl, false) => "Gra została zamknięta.".to_string(),
        (Lang::En, false) => "The game was closed.".to_string(),
        (Lang::Pl, true) => {
            "Gra została przerwana. Szczegóły:\u{a0}Ustawienia\u{a0}→\u{a0}Diagnostyka\u{a0}→\u{a0}Zapisz\u{a0}raport."
                .to_string()
        }
        (Lang::En, true) => {
            "The game was stopped. Details:\u{a0}Settings\u{a0}→\u{a0}Diagnostics\u{a0}→\u{a0}Save\u{a0}report.".to_string()
        }
    }
}

/// The exit code shown for a game Java itself crashed (HotSpot aborts: 128 + SIGABRT).
pub const JVM_CRASH_CODE: i32 = 134;

/// The line after a crash inside Java: where its report is (the token taken out). The home folder as `~`.
pub fn jvm_crash(lang: Lang, report: &std::path::Path) -> String {
    let shown = report.display().to_string();
    let shown = match std::env::var("HOME") {
        Ok(h) if !h.is_empty() && shown.starts_with(&format!("{h}/")) => {
            format!("~{}", &shown[h.len()..])
        }
        _ => shown,
    };
    match lang {
        Lang::Pl => format!("Gra uległa awarii (błąd Javy). Raport bez danych logowania: {shown}"),
        Lang::En => {
            format!("The game crashed (a Java error). The report, without sign-in data: {shown}")
        }
    }
}

/// „Język gry”'s value: „Jak w launcherze”, a language by its own name, or the code of one the launcher does not
/// name (picked in game).
pub fn game_lang_value(lang: Lang, code: Option<&str>) -> String {
    match (code, lang) {
        (None, Lang::Pl) => "Jak w launcherze".into(),
        (None, Lang::En) => "Same as the launcher".into(),
        (Some("pl_pl"), _) => "Polski".into(),
        (Some("en_us"), _) => "English".into(),
        (Some(other), _) => other.to_string(),
    }
}

/// The line on Home's tile after the game ended with an error: what happened, with its exit
/// code at the end, in brackets (a code before a full stop and a capital read as a numbered
/// list). The tile's title is what A does (`Str::PlayAgain`); the report has its own offer
/// under the column, which says why it is worth saving.
pub fn crash_hint(lang: Lang, code: i32) -> String {
    match lang {
        Lang::Pl => format!("Ostatnia gra zakończyła się błędem (kod{NBSP}{code})."),
        Lang::En => format!("The last game stopped with an error (code{NBSP}{code})."),
    }
}

/// The offer under Home's column once its report is written: where it is, the launcher's logs folder, and the file's
/// name (the diagnostics screen shows the whole path); two lines at most under the column.
pub fn report_saved_as(lang: Lang, file: &str) -> String {
    match lang {
        Lang::Pl => format!("W\u{a0}folderze logs: {file}"),
        Lang::En => format!("In the logs folder: {file}"),
    }
}

/// A Steam account as its line names it: its Steam name, else that it has none (never the
/// number of its folder, which says nothing to a player).
pub fn steam_account_name(lang: Lang, name: Option<&str>) -> String {
    match (name, lang) {
        (Some(name), _) => name.to_string(),
        (None, Lang::Pl) => "Konto bez nazwy".to_string(),
        (None, Lang::En) => "Unnamed account".to_string(),
    }
}

/// The headline when the launcher was added on some accounts but not all (`total` ≥ 2).
pub fn added_on_some(lang: Lang, added: usize, total: usize) -> String {
    match lang {
        Lang::Pl => format!("Dodano na {added}{NBSP}z{NBSP}{total}{NBSP}kont Steam"),
        Lang::En => format!("Added for {added} of {total}{NBSP}Steam accounts"),
    }
}

/// The line under a list cut short: `more` accounts are not listed.
pub fn more_accounts(lang: Lang, more: usize) -> String {
    match lang {
        Lang::Pl => {
            // 1 konto, 2–4 konta (not 12–14), else kont.
            let word = match (more % 10, more % 100) {
                _ if more == 1 => "konto",
                (2..=4, d) if !(12..=14).contains(&d) => "konta",
                _ => "kont",
            };
            format!("…i{NBSP}{more} {word} więcej")
        }
        Lang::En if more == 1 => "…and 1 more account".to_string(),
        Lang::En => format!("…and {more} more accounts"),
    }
}

/// How adding the launcher to Steam ended, in one line (the Steam screen's headline, and the
/// toast when the screen was left meanwhile).
pub fn steam_headline(lang: Lang, outcome: &SteamOutcome) -> String {
    let title = |s| t(lang, s).to_string();
    match outcome {
        SteamOutcome::Applied { accounts, .. } => {
            let added = accounts
                .iter()
                .filter(|a| a.report.problem.is_none())
                .count();
            if accounts.is_empty() {
                title(Str::SteamNoAccountTitle)
            } else if added == 0 {
                title(Str::SteamNothingAdded)
            } else if added < accounts.len() {
                added_on_some(lang, added, accounts.len())
            } else {
                // A headline, not a sentence: without the toast's full stop.
                added_to_steam(lang, added)
                    .trim_end_matches('.')
                    .to_string()
            }
        }
        SteamOutcome::FlatpakOnly { .. } => title(Str::SteamFlatpakTitle),
        SteamOutcome::NeedsRestart => title(Str::SteamRestartTitle),
        SteamOutcome::DesktopOnly => title(Str::SteamDesktopTitle),
        SteamOutcome::NoSteam => title(Str::SteamNotFoundTitle),
        SteamOutcome::ShutdownTimedOut => title(Str::SteamTimeoutTitle),
    }
}

/// The message after the Steam shortcut was written for `accounts` Steam accounts.
pub fn added_to_steam(lang: Lang, accounts: usize) -> String {
    match (lang, accounts) {
        (Lang::Pl, 0) => "Nie dodano launchera do Steam: nie znaleziono konta Steam.".to_string(),
        (Lang::En, 0) => {
            "The launcher was not added to Steam: no Steam account was found.".to_string()
        }
        // The number and its noun never part at a line end.
        (Lang::Pl, 1) => format!("Dodano launcher do Steam na 1{NBSP}koncie."),
        (Lang::Pl, n) => format!("Dodano launcher do Steam na {n}{NBSP}kontach."),
        (Lang::En, 1) => format!("Added the launcher to Steam for 1{NBSP}account."),
        (Lang::En, n) => format!("Added the launcher to Steam for {n}{NBSP}accounts."),
    }
}

#[cfg(test)]
mod tests {
    /// An update's notes become one line a change: a paragraph is cut at its sentences' ends and nowhere else (not
    /// inside `./install.sh`, a version, a path, after an abbreviation or a one-letter word), a list keeps its lines
    /// and loses its marks, and no character of the text is lost.
    #[test]
    fn update_notes_are_cut_into_one_line_a_change() {
        for notes in [
            crate::ui::screens::settings::LONG_NOTES_PL,
            crate::ui::screens::settings::LONG_NOTES_EN,
        ] {
            let lines = note_lines(notes);
            assert_eq!(lines.len(), 13, "{lines:#?}");
            assert_eq!(lines.join(" "), notes, "nothing lost");
            assert!(lines[1].starts_with("Linux: ./install.sh"), "{}", lines[1]);
            assert!(lines[12].contains("~/.local/share/playergency-launcher-test, Windows"));
            assert!(lines.iter().all(|l| l.ends_with('.')), "{lines:#?}");
        }
        assert_eq!(note_lines("Nowe."), ["Nowe."]);
        assert_eq!(note_lines(""), Vec::<String>::new());
        assert_eq!(
            note_lines(
                "Wersja 1.0.0 jest gotowa. Np. Steam Deck działa, m.in. Pad A działa. 3 nowe paczki! „Graj” jest szybsze? Tak."
            ),
            [
                "Wersja 1.0.0 jest gotowa.",
                "Np. Steam Deck działa, m.in. Pad A działa.",
                "3 nowe paczki!",
                "„Graj” jest szybsze?",
                "Tak.",
            ]
        );
        assert_eq!(
            note_lines("- First thing. Second thing.\n\n* Third\n• Fourth\nplain"),
            ["First thing.", "Second thing.", "Third", "Fourth", "plain"]
        );
    }

    use super::*;

    /// The split screens outside the launcher's window speak its language too: no text of theirs is written in their
    /// own file (their code without comments and tests), where it could only be Polish.
    #[test]
    fn the_split_screens_have_no_texts_of_their_own() {
        for (file, text) in [
            ("split_pick.rs", include_str!("split_pick.rs")),
            ("split_setup.rs", include_str!("split_setup.rs")),
            ("split_agent.rs", include_str!("split_agent.rs")),
        ] {
            let code = text.split("#[cfg(test)]\nmod tests").next().unwrap();
            for (n, line) in code.lines().enumerate() {
                let line = line.split("//").next().unwrap();
                let said =
                    line.contains("Gracz ") || line.contains(|c| "ąćęłńóśźżĄĆĘŁŃÓŚŹŻ".contains(c));
                assert!(!said, "{file}:{}: {line}", n + 1);
            }
        }
    }

    const KINDS: [ErrorKind; 11] = [
        ErrorKind::Network,
        ErrorKind::DiskFull,
        ErrorKind::BadServerData,
        ErrorKind::LocalConfig,
        ErrorKind::SignInAgain,
        ErrorKind::NotOwned,
        ErrorKind::AppNotApproved,
        ErrorKind::Unsupported,
        ErrorKind::Busy,
        ErrorKind::HalfMoved,
        ErrorKind::Other,
    ];
    const AUTHS: [AuthError; 13] = [
        AuthError::NoClientId,
        AuthError::NotSignedIn,
        AuthError::SessionExpired,
        AuthError::Declined,
        AuthError::CodeExpired,
        AuthError::RefreshRejected,
        AuthError::NoXboxAccount,
        AuthError::ChildAccount,
        AuthError::XboxRefused(2_148_916_238),
        AuthError::AppNotApproved,
        AuthError::NotOwned,
        AuthError::NoProfile,
        AuthError::MultiplayerBlocked,
    ];
    const LANGS: [Lang; 2] = [Lang::Pl, Lang::En];

    fn plain(kind: ErrorKind) -> Failure {
        Failure {
            kind,
            auth: None,
            service: None,
        }
    }

    fn with_auth(kind: ErrorKind, auth: AuthError) -> Failure {
        Failure {
            kind,
            auth: Some(auth),
            service: None,
        }
    }

    #[test]
    fn footer_is_verbatim() {
        assert_eq!(t(Lang::Pl, Str::Footer), "Wykonane przez BWitek.dev");
        assert_eq!(t(Lang::En, Str::Footer), "Made by BWitek.dev");
    }

    #[test]
    fn every_string_has_both_languages() {
        const SAME_IN_BOTH: [Str; 12] = [
            // The first start's language screen speaks both until the choice.
            Str::LanguageChoose,
            Str::LanguageLater,
            Str::AccountGamertag,
            Str::AppName,
            Str::Steam,
            Str::Ok,
            Str::AdvGameMode,
            Str::AdvMangoHud,
            Str::ModeHardcore,
            // Mojang's own names of the eras.
            Str::LibBetas,
            Str::LibAlphas,
            // The loaders' names.
            Str::LibLoaderBeta,
        ];
        assert!(Str::ALL.len() > 30);
        for &s in Str::ALL {
            let (pl, en) = (t(Lang::Pl, s), t(Lang::En, s));
            assert!(!pl.is_empty() && !en.is_empty(), "{s:?}");
            assert_eq!(pl == en, SAME_IN_BOTH.contains(&s), "{s:?}");
        }
    }

    /// Review 1.0 #5: the help lines of Dodaj grę name exactly the loaders whose packs core installs from that source
    /// (a Forge player read "only Fabric" while Forge packs installed). A loader core starts taking, or stops, fails
    /// here until the line says so.
    #[test]
    fn pack_help_names_the_loaders_that_install() {
        use pgl_core::atlauncher::PackLoader as Cf;
        use pgl_core::modrinth::mrpack::{Index, PackLoader};
        let loaders = [
            ("fabric-loader", "fabric", "Fabric"),
            ("quilt-loader", "quilt", "Quilt"),
            ("neoforge", "neoforge", "NeoForge"),
            ("forge", "forge", "Forge"),
        ];
        for (mr_key, cf_key, name) in loaders {
            let index: Index = serde_json::from_value(serde_json::json!({
                "formatVersion": 1, "game": "minecraft", "versionId": "1", "name": "p",
                "dependencies": {"minecraft": "1.20.1", mr_key: "1.0"}
            }))
            .unwrap();
            let mr = !matches!(index.loader(), PackLoader::Other(_));
            let manifest: pgl_core::curseforge::pack::Manifest =
                serde_json::from_value(serde_json::json!({
                    "manifestType": "minecraftModpack", "manifestVersion": 1,
                    "minecraft": {"version": "1.20.1",
                                  "modLoaders": [{"id": format!("{cf_key}-1.0"), "primary": true}]}
                }))
                .unwrap();
            let cf = matches!(
                manifest.loader(),
                Ok(Cf::Fabric(_) | Cf::Quilt(_) | Cf::NeoForge(_) | Cf::Forge(_))
            );
            for lang in [Lang::Pl, Lang::En] {
                let named = |s: Str| t(lang, s).split([' ', ',', '\u{a0}']).any(|w| w == name);
                assert_eq!(
                    named(Str::LibAddModrinthHelp),
                    mr,
                    "{name} {lang:?} Modrinth"
                );
                assert_eq!(
                    named(Str::LibAddCurseForgeHelp),
                    cf,
                    "{name} {lang:?} CurseForge"
                );
            }
        }
    }

    #[test]
    fn quitting_while_a_game_runs_is_refused_in_both_languages() {
        assert_eq!(t(Lang::Pl, Str::CloseGameFirst), "Najpierw zamknij grę.");
        assert_eq!(t(Lang::En, Str::CloseGameFirst), "Close the game first.");
    }

    #[test]
    fn default_lang_is_polish() {
        assert_eq!(Lang::default(), Lang::Pl);
    }

    #[test]
    fn every_error_kind_has_text() {
        for kind in KINDS {
            for lang in LANGS {
                assert!(!failure_text(lang, &plain(kind)).0.is_empty(), "{kind:?}");
            }
        }
        let (pl, step) = failure_text(Lang::Pl, &plain(ErrorKind::Network));
        assert!(pl.contains("internetem"), "{pl}");
        assert_eq!(step, NextStep::Retry);
        assert_eq!(
            failure_text(Lang::Pl, &plain(ErrorKind::AppNotApproved)),
            (
                t(Lang::Pl, Str::WaitingApproval).to_string(),
                NextStep::Back
            )
        );
        assert_eq!(
            failure_text(Lang::En, &plain(ErrorKind::Busy)),
            (
                "Another copy of the launcher is running already, or is installing the game. \
                 Quit this one and go back to the other."
                    .to_string(),
                NextStep::Back
            )
        );
    }

    #[test]
    fn auth_refinements_win() {
        assert_eq!(
            failure_text(
                Lang::Pl,
                &with_auth(ErrorKind::Other, AuthError::NoXboxAccount)
            ),
            (
                "To konto nie ma profilu Xbox. Załóż go na xbox.com i\u{a0}spróbuj ponownie."
                    .to_string(),
                NextStep::SignIn
            )
        );
        assert_eq!(
            failure_text(
                Lang::Pl,
                &with_auth(ErrorKind::LocalConfig, AuthError::NoClientId)
            ),
            (t(Lang::Pl, Str::NotConfigured).to_string(), NextStep::Back)
        );
        let (text, step) = failure_text(Lang::Pl, &plain(ErrorKind::LocalConfig));
        assert!(text.contains("„Przywróć domyślne”"));
        assert_eq!(step, NextStep::OpenAdvanced);
        assert_eq!(
            failure_text(
                Lang::En,
                &with_auth(ErrorKind::SignInAgain, AuthError::CodeExpired)
            ),
            (
                "The code expired. Choose “New code” to get a new one.".to_string(),
                NextStep::NewCode
            )
        );
        // The ones without their own text use their kind's row.
        for (auth, kind) in [
            (AuthError::NotSignedIn, ErrorKind::SignInAgain),
            (AuthError::SessionExpired, ErrorKind::SignInAgain),
            (AuthError::NotOwned, ErrorKind::NotOwned),
            (AuthError::AppNotApproved, ErrorKind::AppNotApproved),
        ] {
            for lang in LANGS {
                assert_eq!(
                    failure_text(lang, &with_auth(ErrorKind::Other, auth)),
                    failure_text(lang, &plain(kind)),
                    "{auth:?}"
                );
            }
        }
        let (pl, step) = failure_text(
            Lang::Pl,
            &with_auth(ErrorKind::Other, AuthError::XboxRefused(2_148_916_238)),
        );
        assert!(pl.starts_with("Xbox Live odmówił logowania (kod 2148916238)."));
        assert!(pl.contains("ustawieniach rodziny Microsoft"));
        assert_eq!(step, NextStep::Back);
    }

    #[test]
    fn every_auth_error_has_text_and_a_labelled_step() {
        for auth in AUTHS {
            for lang in LANGS {
                let (text, step) = failure_text(lang, &with_auth(ErrorKind::Other, auth));
                assert!(text.ends_with('.'), "{auth:?}: {text}");
                assert!(!t(lang, next_step_label(step)).is_empty());
            }
        }
        assert_eq!(
            t(Lang::Pl, next_step_label(NextStep::Retry)),
            "Spróbuj ponownie"
        );
        assert_eq!(t(Lang::En, next_step_label(NextStep::NewCode)), "New code");
        assert_eq!(
            t(Lang::Pl, next_step_label(NextStep::OpenAdvanced)),
            "Otwórz Zaawansowane"
        );
        assert_eq!(next_step_label(NextStep::Back), Str::Back);
    }

    #[test]
    fn progress_line_names_phase() {
        let assets = Progress {
            phase: Phase::Assets,
            done: 3,
            total: 10,
            bytes: 0,
        };
        assert_eq!(
            progress_line(Lang::Pl, &assets),
            "Pobieranie zasobów gry – 3\u{a0}z\u{a0}10\u{a0}plików (krok\u{a0}3\u{a0}z\u{a0}5)"
        );
        assert_eq!(
            progress_step(Lang::Pl, &assets),
            "krok\u{a0}3\u{a0}z\u{a0}5"
        );
        assert_eq!(
            progress_step(Lang::En, &assets),
            "step\u{a0}3\u{a0}of\u{a0}5"
        );
        assert_eq!(
            progress_line(Lang::En, &assets),
            "Downloading assets – 3\u{a0}of\u{a0}10\u{a0}files (step\u{a0}3\u{a0}of\u{a0}5)"
        );
        assert_eq!(
            progress_line_label_only(Lang::Pl, &assets),
            "Pobieranie zasobów gry – 3\u{a0}z\u{a0}10\u{a0}plików"
        );
        // One file is "z 1 pliku" / "of 1 file".
        let one = Progress::step(Phase::Runtime, 1, 1);
        assert_eq!(
            progress_line_label_only(Lang::Pl, &one),
            "Pobieranie Javy – 1\u{a0}z\u{a0}1\u{a0}pliku"
        );
        assert_eq!(
            progress_line_label_only(Lang::En, &one),
            "Downloading Java – 1\u{a0}of\u{a0}1\u{a0}file"
        );
        // Checking the versions and recording the install are one step each, as core counts
        // them (0 of 1, then 1 of 1): no number is shown for them.
        let start = Progress::step(Phase::Metadata, 0, 1);
        // The bar has a part per step: the step's place and the count.
        assert_eq!(progress_steps(&assets), (2, 5));
        assert_eq!(progress_steps(&start), (0, 5));
        assert_eq!(
            progress_line(Lang::Pl, &start),
            "Sprawdzanie wersji (krok\u{a0}1\u{a0}z\u{a0}5)"
        );
        assert_eq!(
            progress_line_label_only(Lang::En, &start),
            "Checking versions"
        );
        assert_eq!(
            progress_line(Lang::En, &Progress::step(Phase::Finishing, 1, 1)),
            "Finishing the install (step\u{a0}5\u{a0}of\u{a0}5)"
        );
    }

    /// The bar shows what the line beside it counts: this phase's files, and nothing before
    /// the first one or for a phase without files.
    #[test]
    fn the_bar_is_the_share_of_this_phases_files() {
        for phase in [Phase::Libraries, Phase::Assets, Phase::Runtime] {
            assert_eq!(progress_fraction(&Progress::step(phase, 0, 7)), None);
            assert_eq!(progress_fraction(&Progress::step(phase, 0, 0)), None);
            let half = progress_fraction(&Progress::step(phase, 5, 10));
            assert_eq!(half, Some(0.5), "{phase:?}");
            assert_eq!(progress_fraction(&Progress::step(phase, 7, 7)), Some(1.0));
            // A count past the total never overshoots.
            assert_eq!(progress_fraction(&Progress::step(phase, 9, 3)), Some(1.0));
            assert_eq!(progress_files(&Progress::step(phase, 9, 3)), Some((3, 3)));
        }
        for phase in [Phase::Metadata, Phase::Finishing] {
            for done in [0, 1] {
                let step = Progress::step(phase, done, 1);
                assert_eq!(progress_files(&step), None, "{phase:?}");
                assert_eq!(progress_fraction(&step), None, "{phase:?}");
            }
        }
    }

    #[test]
    fn warnings_and_toasts() {
        // Core's two gamescope warnings are never said: the launcher starts no game under gamescope.
        for lang in LANGS {
            assert_eq!(warning_text(lang, LaunchWarning::GamescopeMissing), None);
            assert_eq!(
                warning_text(lang, LaunchWarning::NestedGamescopeSkipped),
                None
            );
        }
        // Plain words: nothing that says the game has started (the warning stands beside a
        // tile that may say "Gra jest gotowa").
        for lang in LANGS {
            for warning in [LaunchWarning::OptionLeftOut, LaunchWarning::WrapperMissing] {
                let text = warning_text(lang, warning).unwrap().to_lowercase();
                for word in [
                    "uruchomiła",
                    "started",
                    "pominięto",
                    "were skipped",
                    "gamescope",
                ] {
                    assert!(!text.contains(word), "{word:?} in {text:?}");
                }
            }
        }
        assert_eq!(logged_in_as(Lang::Pl, "Steve"), "Zalogowano jako Steve");
        assert_eq!(logged_in_as(Lang::En, "Steve"), "Signed in as Steve");

        assert_eq!(game_ended(Lang::Pl, false), "Gra została zamknięta.");
        assert_eq!(
            game_ended(Lang::Pl, true),
            "Gra została przerwana. Szczegóły:\u{a0}Ustawienia\u{a0}→\u{a0}Diagnostyka\u{a0}→\u{a0}Zapisz\u{a0}raport."
        );
        assert_eq!(
            game_ended(Lang::En, true),
            "The game was stopped. Details:\u{a0}Settings\u{a0}→\u{a0}Diagnostics\u{a0}→\u{a0}Save\u{a0}report."
        );
        // A game that ended with an error is told on Home's tile: what happened, the code
        // last and in brackets (never "1. Zagraj…", which reads as a list). The tile's title
        // is the action, and the button under the column is the same "Zapisz raport" as on
        // the diagnostics screen.
        assert_eq!(
            crash_hint(Lang::Pl, 1),
            "Ostatnia gra zakończyła się błędem (kod\u{a0}1)."
        );
        assert_eq!(
            crash_hint(Lang::En, 134),
            "The last game stopped with an error (code\u{a0}134)."
        );
        assert_eq!(t(Lang::Pl, Str::PlayAgain), "Graj ponownie");
        assert_eq!(t(Lang::Pl, Str::Quit), "Wyjdź");
        assert_eq!(t(Lang::Pl, Str::DiagReport), "Zapisz raport");
        // The same way out as the general error, in the same words.
        for lang in LANGS {
            let other = t(lang, Str::ErrOther);
            let steps = other.split_once(": ").unwrap().1;
            // (In the toast the steps are tied to "Szczegóły:", so they wrap as one.)
            assert!(game_ended(lang, true).ends_with(steps), "{lang:?}");
        }

        assert_eq!(
            added_to_steam(Lang::Pl, 1),
            "Dodano launcher do Steam na 1\u{a0}koncie."
        );
        assert_eq!(
            added_to_steam(Lang::Pl, 3),
            "Dodano launcher do Steam na 3\u{a0}kontach."
        );
        assert_eq!(
            added_to_steam(Lang::En, 1),
            "Added the launcher to Steam for 1\u{a0}account."
        );
        assert_eq!(
            added_to_steam(Lang::En, 2),
            "Added the launcher to Steam for 2\u{a0}accounts."
        );
        assert!(added_to_steam(Lang::Pl, 0).starts_with("Nie dodano"));
    }

    /// „Dodaj do Steam” writes to every Steam account: the offer and the Steam screen say so.
    #[test]
    fn the_steam_offer_speaks_of_every_account() {
        for text in [Str::SteamOfferText, Str::SteamIntro] {
            assert!(t(Lang::Pl, text).contains("na każdym koncie Steam"));
            assert!(t(Lang::En, text).contains("every Steam account"));
        }
    }

    #[test]
    fn the_code_clock_counts_whole_seconds_down_to_zero() {
        use std::time::Duration;
        for (millis, text) in [
            (900_000, "15:00"),
            (899_001, "15:00"),
            (899_000, "14:59"),
            (60_000, "1:00"),
            (59_999, "1:00"),
            (9_000, "0:09"),
            (1, "0:01"),
            (0, "0:00"),
        ] {
            assert_eq!(clock(Duration::from_millis(millis)), text, "{millis} ms");
        }
        let left = Duration::from_secs(899);
        assert_eq!(
            code_valid_for(Lang::Pl, left),
            "Kod jest ważny jeszcze\u{a0}14:59"
        );
        assert_eq!(
            code_valid_for(Lang::En, left),
            "The code is valid for\u{a0}14:59"
        );
        assert_eq!(code_valid_for(Lang::Pl, Duration::ZERO), "Kod wygasł.");
        assert_eq!(
            code_valid_for(Lang::En, Duration::ZERO),
            "The code has expired."
        );
    }

    /// What a build without a client id says: that sign-in is not there yet in this test
    /// build and what that means, in plain words, with no "configured" in it.
    #[test]
    fn a_test_build_says_plainly_that_sign_in_is_not_there_yet() {
        let no_client = with_auth(ErrorKind::LocalConfig, AuthError::NoClientId);
        assert_eq!(
            failure_text(Lang::Pl, &no_client),
            (
                "Ta wersja testowa nie ma jeszcze logowania, więc gra się w\u{a0}niej nie uruchomi. Logowanie zostanie włączone w\u{a0}jednej z\u{a0}następnych wersji."
                    .to_string(),
                NextStep::Back
            )
        );
        assert_eq!(
            failure_text(Lang::En, &no_client).0,
            "This test build has no sign-in yet, so the game cannot start in it. Sign-in will be switched on in one of the next builds."
        );
        assert_eq!(
            t(Lang::Pl, Str::NotConfiguredTitle),
            "Logowanie nie jest jeszcze dostępne"
        );
    }

    #[test]
    fn ruled_copy_names_the_next_step() {
        let text = |lang, kind| failure_text(lang, &plain(kind));
        assert_eq!(
            text(Lang::Pl, ErrorKind::NotOwned),
            (
                "To konto nie ma Minecraft: Java Edition. Zaloguj się innym kontem.".to_string(),
                NextStep::SignIn
            )
        );
        assert!(
            text(Lang::En, ErrorKind::NotOwned)
                .0
                .ends_with("Sign in with another account.")
        );
        // The message says where the way out is (Zaawansowane, „Przywróć domyślne”); its only
        // button is the way back, as that reset is built with the settings screen.
        assert_eq!(
            text(Lang::Pl, ErrorKind::Unsupported),
            (
                "Ta wersja gry nie jest obsługiwana. Wróć i\u{a0}wybierz „Przywróć domyślne” w\u{a0}Zaawansowane."
                    .to_string(),
                NextStep::Back
            )
        );
        assert_eq!(
            text(Lang::En, ErrorKind::Unsupported),
            (
                "This game version is not supported. Go back and choose “Restore default” under Advanced."
                    .to_string(),
                NextStep::Back
            )
        );
        // The button the two sentences name is called exactly that, in both languages.
        for lang in LANGS {
            let label = t(lang, Str::RestoreDefault);
            for kind in [ErrorKind::Unsupported, ErrorKind::LocalConfig] {
                assert!(text(lang, kind).0.contains(label), "{kind:?} {lang:?}");
            }
            assert!(t(lang, Str::AdvVersionReset).contains(label), "{lang:?}");
        }
        // No text names a pad button: the hint bar does that, and a keyboard has no A.
        let expired = Failure {
            kind: ErrorKind::SignInAgain,
            auth: Some(AuthError::CodeExpired),
            service: None,
        };
        assert_eq!(
            failure_text(Lang::Pl, &expired).0,
            "Kod wygasł. Wybierz „Nowy kod”, aby pobrać nowy."
        );
        for lang in LANGS {
            let label = t(lang, next_step_label(NextStep::NewCode));
            assert!(failure_text(lang, &expired).0.contains(label));
            for text in all_texts(lang) {
                // The split setup's join line and the pick screen's are about the pad itself (the keyboard has its
                // own lines).
                if text == t(lang, Str::SplitPressA) || text == t(lang, Str::SplitPickPad) {
                    continue;
                }
                assert!(!text.contains(" A,") && !text.contains("Press A"), "{text}");
                // A help line names the button as a glyph of the input in use (`chrome::glyph_text`), never
                // the pad's letter in words (audit item 7: "A kopiuje" was wrong on a keyboard).
                assert!(
                    !text.starts_with("A\u{a0}")
                        && !text.contains(" A\u{a0}")
                        && !text.starts_with("A copies")
                        && !text.contains(" A installs"),
                    "{text}"
                );
            }
        }
    }

    /// Polish never leaves a one-letter word (z, w, i, a, o, u) at the end of a line: each is
    /// tied to the next word with a non-breaking space.
    #[test]
    fn settings_copy() {
        // The brief's texts, as given.
        for (s, pl, en) in [
            (Str::RestoreDefault, "Przywróć domyślne", "Restore default"),
            (Str::Quit, "Wyjdź", "Quit"),
            (Str::JavaCurrent, "Java jest aktualna", "Java is up to date"),
            (Str::JavaWasUpdated, "Java zaktualizowana", "Java updated"),
            (
                Str::AdvJava,
                "Sprawdź aktualizację Javy",
                "Check for a Java update",
            ),
            (Str::AdvRepair, "Napraw instalację", "Repair the install"),
            (Str::Nothing, "brak", "none"),
        ] {
            assert_eq!((t(Lang::Pl, s), t(Lang::En, s)), (pl, en));
        }
        assert_eq!(
            heap_value(Lang::Pl, None, 8192),
            "Domyślnie\u{a0}(8192\u{a0}MB)"
        );
        assert_eq!(
            heap_value(Lang::En, None, 4096),
            "Default\u{a0}(4096\u{a0}MB)"
        );
        assert_eq!(heap_value(Lang::Pl, Some(6144), 8192), "6144\u{a0}MB");
        assert_eq!(AUTHOR, "Bogusław Witek · bwitek.dev");
        assert_eq!(AUTHOR_URL, "https://bwitek.dev");
        // The author's line is the same in both languages, and the QR code's address has
        // nothing in it but the site.
        assert!(AUTHOR.ends_with(AUTHOR_URL.trim_start_matches("https://")));
    }

    #[test]
    fn polish_one_letter_words_never_end_a_line() {
        for text in all_texts(Lang::Pl) {
            let words: Vec<&str> = text.split(' ').collect();
            for word in &words[..words.len() - 1] {
                let last = word.rsplit(NBSP).next().unwrap_or(word);
                let letters: Vec<char> = last.chars().filter(|c| c.is_alphabetic()).collect();
                assert!(
                    !(letters.len() == 1 && last.chars().count() == 1),
                    "{last:?} can end a line in {text:?}"
                );
            }
        }
    }

    #[test]
    fn home_tile_copy() {
        // What A does is said in words, by state.
        for (s, pl, en) in [
            (Str::Play, "Graj", "Play"),
            (Str::CtaUpdate, "Zaktualizuj i\u{a0}graj", "Update and play"),
            (
                Str::CtaInstall,
                "Zainstaluj i\u{a0}graj",
                "Install and play",
            ),
            (Str::CtaSignIn, "Zaloguj się, aby grać", "Sign in to play"),
            (Str::CtaRepair, "Napraw i\u{a0}graj", "Repair and play"),
            (
                Str::HintSignIn,
                "Potrzebne jest konto Microsoft z\u{a0}kupioną\u{a0}grą.",
                "You need a Microsoft account that owns the game.",
            ),
        ] {
            assert_eq!((t(Lang::Pl, s), t(Lang::En, s)), (pl, en));
        }
        for (days, pl, en) in [
            (0, "Ostatnia gra: dziś.", "Last played: today."),
            (1, "Ostatnia gra: wczoraj.", "Last played: yesterday."),
            (
                3,
                "Ostatnia gra: 3\u{a0}dni temu.",
                "Last played: 3\u{a0}days ago.",
            ),
        ] {
            assert_eq!(last_played(Lang::Pl, days), pl);
            assert_eq!(last_played(Lang::En, days), en);
        }
        assert_eq!(
            game_summary("26.3", Some("0.20.1")),
            "Minecraft\u{a0}26.3 · Fabric\u{a0}0.20.1"
        );
        assert_eq!(game_summary("26.3", None), "Minecraft\u{a0}26.3");
    }

    /// An update is named by its versions, in words, when the install on disk says what it
    /// is for; never as "26.3 → 26.3", and a version that is not newer is no update.
    #[test]
    fn an_update_is_named_from_to() {
        let hint = |from, to| update_hint(Lang::Pl, from, to);
        assert_eq!(
            hint(Some(("26.2", Some("0.20.1"))), ("26.3", Some("0.20.1"))),
            "Aktualizacja z\u{a0}26.2 do\u{a0}26.3"
        );
        // A new game version is named alone, also when the loader changes with it.
        assert_eq!(
            hint(Some(("26.2", Some("0.19.0"))), ("26.3", Some("0.20.1"))),
            "Aktualizacja z\u{a0}26.2 do\u{a0}26.3"
        );
        // Only the loader changed: the game's version is not shown as an update of itself.
        assert_eq!(
            hint(Some(("26.3", Some("0.20.0"))), ("26.3", Some("0.20.1"))),
            "Aktualizacja Fabric z\u{a0}0.20.0 do\u{a0}0.20.1"
        );
        assert_eq!(
            update_hint(
                Lang::En,
                Some(("26.3", Some("0.20.0"))),
                ("26.3", Some("0.20.1"))
            ),
            "Fabric update from\u{a0}0.20.0 to\u{a0}0.20.1"
        );
        assert_eq!(
            update_hint(Lang::En, Some(("26.2", None)), ("26.3", None)),
            "Update from\u{a0}26.2 to\u{a0}26.3"
        );
        // Back to an older version (the backend test's 0.20.1 to 0.20.0): a change, not an
        // update.
        assert_eq!(
            hint(Some(("26.3", Some("0.20.1"))), ("26.3", Some("0.20.0"))),
            "Zmiana wersji"
        );
        assert_eq!(
            update_hint(Lang::En, Some(("26.3", None)), ("26.2", None)),
            "Version change"
        );
        // A loader added or dropped, or nothing known: the plain sentence.
        let plain = t(Lang::Pl, Str::HintUpdate);
        assert_eq!(hint(Some(("26.3", None)), ("26.3", Some("0.20.1"))), plain);
        assert_eq!(hint(Some(("26.3", Some("0.20.1"))), ("26.3", None)), plain);
        assert_eq!(hint(None, ("26.3", Some("0.20.1"))), plain);
        for lang in LANGS {
            for (from, to) in [
                (Some(("26.2", None)), ("26.3", None)),
                (None, ("26.3", None)),
            ] {
                let text = update_hint(lang, from, to);
                assert!(!text.contains('→'), "{text}");
            }
        }
    }

    #[test]
    fn versions_compare_by_their_numbers() {
        assert!(is_newer("26.3", "26.2"));
        assert!(is_newer("26.10", "26.9"));
        assert!(is_newer("26.3.1", "26.3"));
        assert!(is_newer("0.20.1", "0.20.0"));
        assert!(is_newer("26.3-snapshot-13", "26.3-snapshot-12"));
        assert!(!is_newer("0.20.0", "0.20.1"));
        assert!(!is_newer("26.3", "26.3"));
        assert!(!is_newer("26.3-pre1", "26.3-rc1"));
        // A pre-release comes before its release, and after the release before it.
        assert!(is_newer("26.3", "26.3-pre1"));
        assert!(is_newer("26.3", "26.3-snapshot-13"));
        assert!(!is_newer("26.3-pre1", "26.3"));
        assert!(!is_newer("26.3-rc2", "26.3"));
        assert!(is_newer("26.3-pre1", "26.2"));
        assert!(is_newer("26.3-pre2", "26.3-pre1"));
        assert!(is_newer("26.3.1-pre1", "26.3"));
        // Build metadata after a plus is no version of its own.
        assert!(!is_newer("26.3+build.2", "26.3"));
        assert!(!is_newer("26.3", "26.3+build.2"));
        assert_eq!(
            update_hint(Lang::Pl, Some(("26.3-pre1", None)), ("26.3", None)),
            "Aktualizacja z\u{a0}26.3-pre1 do\u{a0}26.3"
        );
        assert_eq!(
            update_hint(Lang::Pl, Some(("26.3", None)), ("26.3-pre1", None)),
            "Zmiana wersji"
        );
    }

    #[test]
    fn more_accounts_in_polish_plural() {
        let pl = |n| more_accounts(Lang::Pl, n);
        assert_eq!(pl(1), "…i\u{a0}1 konto więcej");
        for n in [2, 3, 4, 22, 104] {
            assert!(pl(n).ends_with(" konta więcej"), "{}", pl(n));
        }
        for n in [5, 11, 12, 13, 14, 20, 25, 112] {
            assert!(pl(n).ends_with(" kont więcej"), "{}", pl(n));
        }
        assert_eq!(more_accounts(Lang::En, 1), "…and 1 more account");
        assert_eq!(more_accounts(Lang::En, 3), "…and 3 more accounts");
    }

    #[test]
    fn screen_titles_are_listed_once() {
        for (i, title) in SCREEN_TITLES.iter().enumerate() {
            assert!(!SCREEN_TITLES[..i].contains(title));
        }
    }

    /// Every text a language can show: the table and each helper's output.
    fn all_texts(lang: Lang) -> Vec<String> {
        let mut texts: Vec<String> = Str::ALL.iter().map(|&s| t(lang, s).to_string()).collect();
        texts.extend(
            AUTHS
                .iter()
                .map(|&a| failure_text(lang, &with_auth(ErrorKind::Other, a)).0),
        );
        let progress = Progress::step(Phase::Assets, 1840, 4213);
        texts.push(progress_line(lang, &progress));
        texts.push(progress_step(lang, &progress));
        texts.push(progress_line(lang, &Progress::step(Phase::Runtime, 1, 1)));
        texts.push(logged_in_as(lang, "x"));
        texts.push(code_valid_for(lang, std::time::Duration::from_secs(899)));
        texts.push(code_valid_for(lang, std::time::Duration::ZERO));
        texts.push(game_ended(lang, false));
        texts.push(game_ended(lang, true));
        texts.push(crash_hint(lang, 1));
        texts.push(more_rows(lang, 3, true));
        texts.push(more_rows(lang, 3, false));
        texts.push(report_saved_as(lang, "diagnostics-1.txt"));
        texts.push(update_hint(lang, Some(("26.3", None)), ("26.2", None)));
        texts.push(added_to_steam(lang, 0));
        texts.push(added_to_steam(lang, 1));
        texts.push(added_to_steam(lang, 2));
        texts.push(steam_account_name(lang, None));
        texts.push(added_on_some(lang, 1, 3));
        for more in [1, 2, 5, 12, 22] {
            texts.push(more_accounts(lang, more));
        }
        for days in [0, 1, 2, 5, 365] {
            texts.push(last_played(lang, days));
        }
        texts.push(heap_value(lang, None, 8192));
        texts.push(heap_value(lang, Some(6144), 8192));
        texts.push(java_in_use(lang, "java-runtime-delta", 21));
        texts.push(AUTHOR.to_string());
        texts.push(game_summary("26.3", Some("0.20.1")));
        texts.push(game_summary("26.3", None));
        texts.push(update_hint(lang, Some(("26.2", None)), ("26.3", None)));
        texts.push(update_hint(
            lang,
            Some(("26.3", Some("0.20.0"))),
            ("26.3", Some("0.20.1")),
        ));
        texts.push(report_saved(lang, "/home/deck/x.txt"));
        texts.push(report_copied(lang, "/home/deck/x.txt"));
        for c in Component::ALL {
            let (name, fix) = component(lang, c);
            texts.push(name.to_string());
            texts.push(fix.to_string());
        }
        texts.extend(missing_lines(lang, &Component::ALL));
        texts.push(handover_done(lang, Some(0)));
        texts.push(handover_done(lang, None));
        texts.push(grid_position(lang, 3, 20, 2, 10));
        texts.push(pads_unavailable(lang, "x"));
        for loaded in [true, false] {
            let font = crate::theme::FontStatus {
                family: crate::theme::FONT_FAMILY,
                loaded,
            };
            texts.push(font_line(lang, &font));
        }
        assert_eq!(
            font_line(
                Lang::Pl,
                &crate::theme::FontStatus {
                    family: "X",
                    loaded: true
                }
            ),
            crate::theme::FontStatus {
                family: "X",
                loaded: true
            }
            .text(),
            "the Polish screen and the report say the same"
        );
        let host = pgl_core::HostInfo::from_sources(|_| None, |_| None, |_| None);
        texts.push(host_line(lang, &host));
        texts
    }

    /// Typographic marks only: an apostrophe is ’ and quotes are „…” or “…”, in every text
    /// (a straight one beside curly quotes reads as a typing slip).
    #[test]
    fn no_text_has_a_straight_apostrophe_or_quote() {
        for lang in LANGS {
            for text in all_texts(lang) {
                assert!(!text.contains(['\'', '"']), "{text:?}");
            }
        }
        assert!(t(Lang::En, Str::AboutScan).contains('’'));
    }

    /// The screen shown when another copy runs says nothing about windows: gaming mode has
    /// none.
    #[test]
    fn the_busy_texts_name_no_window() {
        for lang in LANGS {
            for s in [Str::BusyTitle, Str::BusyText, Str::ErrBusy] {
                let text = t(lang, s).to_lowercase();
                for word in ["okn", "window"] {
                    assert!(!text.contains(word), "{word:?} in {text:?}");
                }
            }
        }
    }

    /// GPUI falls back to a system font without a word, so every character we show must be in
    /// all three embedded faces.
    #[test]
    fn every_character_is_in_the_embedded_font() {
        let mut texts: Vec<String> = LANGS.into_iter().flat_map(all_texts).collect();
        texts.push(DISCLAIMER.to_string());
        for face in crate::theme::FONTS {
            let face = ttf_parser::Face::parse(face, 0).unwrap();
            for text in &texts {
                for c in text.chars() {
                    assert!(face.glyph_index(c).is_some(), "{c:?} in {text:?}");
                }
            }
        }
    }
}
