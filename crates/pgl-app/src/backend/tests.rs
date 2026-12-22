//! The backends against mock servers. Kept out of `core.rs` so that the scan in
//! `app_has_no_sign_in_sequencing` reads production code only.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use pgl_core::instance::{self, DEFAULT_INSTANCE};
use pgl_core::launch::LaunchWarning;
use pgl_core::testing::{self, Faults};
use pgl_core::{
    AuthError, ClientOpts, Ctx, Endpoints, ErrorKind, HostInfo, InstanceConfig, Layout, Phase,
    open_store, qr_matrix,
};
use wiremock::{MockServer, ResponseTemplate};

use super::core::CoreOpts;
use super::demo::{DEMO_USER_CODE, DEMO_VERIFICATION_URI, DemoOpts, demo_player};
use super::*;

/// Long enough for a slow CI machine; a test that waits this long has failed.
const WAIT: Duration = Duration::from_secs(20);

/// The "game" the mock world serves as `bin/java`: prints its arguments (the access token is
/// one of them), waits a moment so the test can look at the input flag, exits with 3.
const GAME: &[u8] = b"#!/bin/sh\necho \"args: $@\"\nsleep 0.4\nexit 3\n";
/// A `bin/java` that cannot be started (its interpreter does not exist).
const BROKEN_GAME: &[u8] = b"#!/nonexistent/interpreter\n";

fn host() -> HostInfo {
    HostInfo {
        gaming_mode: false,
        gamemoderun: None,
        mangohud: None,
        gamescope: None,
        is_steam_deck: false,
        total_ram_mb: 16_384,
    }
}

/// `/bin/sh --handover-probe` stands in for the launcher's own binary (it exits at once), and
/// the environment's `PGL_CLIENT_ID` is never read: an exported one cannot change a test.
/// Steam is nowhere: no home folder, no `/proc`, and `false` in place of the `steam` program,
/// so no test can reach the machine's own Steam.
fn opts() -> CoreOpts {
    CoreOpts {
        probe_exe: sh_exe(),
        client_id_env: Some(None),
        steam: super::steam_tests::nowhere(),
        install_self: false,
        skin_at_start: false,
    }
}

/// A program that exits 0 at once whatever its arguments: `/bin/sh` on unix; on Windows pgl-core's fake game
/// without a script.
pub(super) fn sh_exe() -> PathBuf {
    if cfg!(unix) {
        PathBuf::from("/bin/sh")
    } else {
        testing::fake_game_exe()
    }
}

/// Whether process `pid` still runs: `/proc` on unix, `tasklist` on Windows.
fn alive(pid: &str) -> bool {
    if cfg!(unix) {
        return Path::new(&format!("/proc/{pid}")).exists();
    }
    std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\"")))
}

/// The game a test serves for this host: the shell script itself on unix; on Windows the fake game with the same
/// steps (`examples/fake_game.rs`), its script in `dir` (the rig's temporary folder, above the data folder). A
/// windowless game cannot be asked to close there (`taskkill /T` asks windows), so the patient game is ended at
/// the grace and writes no `asked`.
fn host_game(dir: &Path, sh: &'static [u8]) -> &'static [u8] {
    let win = if sh == GAME {
        "out args: $@\nsleep 400\nexit 3"
    } else if sh == PATIENT_GAME {
        "write pid $$\nwait"
    } else {
        return sh;
    };
    testing::fake_program(dir, sh, win)
}

/// A game that stays until it is asked to close, and says that it was asked: it writes its
/// pid to `pid` and, on SIGTERM, `asked` (both in the game folder). It has a child, as a game
/// under a wrapper has.
const PATIENT_GAME: &[u8] =
    b"#!/bin/sh\ntrap 'echo asked > asked; exit 0' TERM\necho $$ > pid\nsleep 60 &\nwait\n";

/// Waits until `check` holds (for things that have no event, such as a file).
async fn eventually(what: &str, check: impl Fn() -> bool) {
    let started = Instant::now();
    while !check() {
        assert!(started.elapsed() < WAIT, "never happened: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

struct Rig {
    _dir: tempfile::TempDir,
    server: MockServer,
    layout: Layout,
    backend: CoreBackend,
    events: async_channel::Receiver<BackendEvent>,
    paused: Arc<AtomicBool>,
}

fn ctx_for(layout: &Layout, uri: &str) -> Ctx {
    Ctx::new(
        layout.clone(),
        Endpoints::all(uri),
        ClientOpts { allow_http: true },
    )
    .unwrap()
}

impl Rig {
    /// A backend on a fresh data folder, talking to a fresh mock server. `client_id` writes
    /// one into `config.toml` (the environment cannot be changed from a test).
    async fn new(client_id: bool) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path().join("data"));
        std::fs::create_dir_all(layout.root()).unwrap();
        if client_id {
            std::fs::write(layout.config_file(), "client_id = \"cid\"\n").unwrap();
        }
        let server = MockServer::start().await;
        Rig::start(dir, layout, server)
    }

    fn start(dir: tempfile::TempDir, layout: Layout, server: MockServer) -> Rig {
        let paused = Arc::new(AtomicBool::new(false));
        let (backend, events) = CoreBackend::start_with(
            ctx_for(&layout, &server.uri()),
            host(),
            paused.clone(),
            opts(),
        );
        Rig {
            _dir: dir,
            server,
            layout,
            backend,
            events,
            paused,
        }
    }

    /// The game's working directory.
    fn game_dir(&self) -> PathBuf {
        self.layout
            .instance(DEFAULT_INSTANCE)
            .unwrap()
            .join(".minecraft")
    }

    /// Starts [`PATIENT_GAME`] and returns its pid once it is up.
    async fn start_patient_game(&self) -> String {
        self.ready_to_play(PATIENT_GAME).await;
        self.backend.send(Cmd::play(DEFAULT_INSTANCE));
        let seen = self
            .until(|e| *e == BackendEvent::GameStarted || is_failed(e))
            .await;
        assert_eq!(seen.last(), Some(&BackendEvent::GameStarted), "{seen:?}");
        let pid = self.game_dir().join("pid");
        eventually("the game writes its pid", || {
            std::fs::read_to_string(&pid).is_ok_and(|t| t.ends_with('\n'))
        })
        .await;
        std::fs::read_to_string(&pid).unwrap().trim().to_string()
    }

    /// The token file of the test profile's account (`accounts/<uuid>.json`).
    fn account_file(&self) -> PathBuf {
        self.layout
            .root()
            .join("accounts")
            .join(format!("{}.json", testing::PROFILE_UUID))
    }

    fn launcher_log(&self) -> String {
        std::fs::read_to_string(self.layout.logs().join("launcher.log")).unwrap_or_default()
    }

    /// The next event; a test that waits in vain fails with the backend's own log, which
    /// says what it was doing.
    async fn next(&self) -> BackendEvent {
        match tokio::time::timeout(WAIT, self.events.recv()).await {
            Ok(Ok(e)) => e,
            Ok(Err(_)) => panic!("the backend closed its event channel"),
            Err(_) => panic!(
                "no event within {WAIT:?}; launcher.log:\n{}",
                self.launcher_log()
            ),
        }
    }

    /// Every event up to and including the first one `stop` accepts.
    async fn until(&self, stop: impl Fn(&BackendEvent) -> bool) -> Vec<BackendEvent> {
        let mut seen = Vec::new();
        loop {
            let e = self.next().await;
            let done = stop(&e);
            seen.push(e);
            if done {
                return seen;
            }
        }
    }

    /// Requests the mock has seen for `path`.
    async fn requests(&self, path: &str) -> usize {
        let all = self.server.received_requests().await.unwrap();
        all.iter().filter(|r| r.url.path() == path).count()
    }

    /// The whole world a Play needs: a saved account, its refresh, the login chain, the
    /// version lists and the install files, with `game` as the runtime's `bin/java`.
    async fn ready_to_play(&self, game: &'static [u8]) {
        testing::save_account(
            &self.layout,
            "Steve",
            testing::PROFILE_UUID,
            testing::MS_REFRESH,
        );
        testing::mount_refresh(
            &self.server,
            "",
            testing::ms_tokens(testing::MS_ACCESS_ROTATED, testing::MS_REFRESH_ROTATED),
        )
        .await;
        testing::mount_chain(&self.server, "Steve").await;
        testing::serve(
            &self.server,
            Faults {
                java: Some(host_game(self._dir.path(), game)),
                ..Faults::default()
            },
        )
        .await;
        testing::serve_loaders(&self.server).await;
    }
}

async fn next(events: &async_channel::Receiver<BackendEvent>) -> BackendEvent {
    match tokio::time::timeout(WAIT, events.recv()).await {
        Ok(Ok(e)) => e,
        Ok(Err(_)) => panic!("the backend closed its event channel"),
        Err(_) => panic!("no event within {WAIT:?}"),
    }
}

async fn until(
    events: &async_channel::Receiver<BackendEvent>,
    stop: impl Fn(&BackendEvent) -> bool,
) -> Vec<BackendEvent> {
    let mut seen = Vec::new();
    loop {
        let e = next(events).await;
        let done = stop(&e);
        seen.push(e);
        if done {
            return seen;
        }
    }
}

/// Asserts that nothing arrives for `quiet`.
async fn silent(events: &async_channel::Receiver<BackendEvent>, quiet: Duration) {
    if let Ok(e) = tokio::time::timeout(quiet, events.recv()).await {
        panic!("unexpected event: {e:?}");
    }
}

fn is_failed(e: &BackendEvent) -> bool {
    matches!(e, BackendEvent::Failed(..))
}

fn steve() -> PlayerSummary {
    PlayerSummary {
        name: "Steve".into(),
        uuid: testing::PROFILE_UUID.into(),
        needs_sign_in: false,
    }
}

// ---- login ----

#[tokio::test(flavor = "multi_thread")]
async fn login_runs_core_sequence() {
    let rig = Rig::new(true).await;
    testing::mount_device_code(&rig.server, 900).await;
    testing::mount_device_poll(
        &rig.server,
        testing::ms_tokens(testing::MS_ACCESS, testing::MS_REFRESH),
    )
    .await;
    testing::mount_chain(&rig.server, "Steve").await;

    let asked = Instant::now();
    rig.backend.send(Cmd::StartLogin);
    match rig.next().await {
        BackendEvent::DeviceCode {
            uri,
            user_code,
            qr,
            expires_at,
        } => {
            assert_eq!(uri, testing::VERIFICATION_URI);
            assert_eq!(user_code, testing::USER_CODE);
            assert_eq!(qr, qr_matrix(testing::VERIFICATION_URI).unwrap());
            let left = expires_at.duration_since(asked);
            assert!(
                (Duration::from_secs(900)..Duration::from_secs(960)).contains(&left),
                "{left:?}"
            );
        }
        other => panic!("expected the device code first, got {other:?}"),
    }
    assert_eq!(rig.next().await, BackendEvent::LoginDone(steve()));
    assert_eq!(rig.next().await, BackendEvent::Accounts(vec![steve()]));
    // Signed in, nothing installed yet.
    assert_eq!(
        rig.next().await,
        BackendEvent::Home(JavaTile::InstallNeeded)
    );

    testing::assert_mode(&rig.account_file(), 0o600);
    let saved = open_store(&rig.layout).load().unwrap().unwrap();
    assert_eq!(saved.name, "Steve");
    assert_eq!(saved.refresh.expose(), testing::MS_REFRESH);
}

/// Follow-up batch 2, „Zaloguj się jednorazowo”: a guest's device-code sign-in (mocked Microsoft, Xbox and profile)
/// is verified and answered with `GuestDone` only – no `Accounts`, no Home refresh, nothing in the accounts folder.
#[tokio::test(flavor = "multi_thread")]
async fn a_guest_sign_in_is_kept_in_memory_only() {
    let rig = Rig::new(false).await;
    testing::mount_device_code(&rig.server, 900).await;
    testing::mount_device_poll(
        &rig.server,
        testing::ms_tokens(testing::MS_ACCESS, testing::MS_REFRESH),
    )
    .await;
    testing::mount_chain(&rig.server, "Steve").await;
    rig.backend.send(Cmd::StartGuestLogin);
    assert!(matches!(rig.next().await, BackendEvent::DeviceCode { .. }));
    assert_eq!(rig.next().await, BackendEvent::GuestDone(steve()));
    // Nothing follows (no Accounts, no Home), and nothing was written.
    assert!(
        tokio::time::timeout(Duration::from_millis(300), rig.next())
            .await
            .is_err()
    );
    assert!(open_store(&rig.layout).load().unwrap().is_none());
    assert!(!rig.account_file().exists());
    let accounts = rig.layout.root().join("accounts");
    let files: Vec<_> = std::fs::read_dir(&accounts)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name())
        .filter(|n| n != ".lock")
        .collect();
    assert!(files.is_empty(), "{files:?}");
}

/// Player 1 of a split is a stored account's (his worlds, his game folder): a guest there is refused before anything.
#[tokio::test(flavor = "multi_thread")]
async fn a_split_never_starts_with_a_guest_as_player_one() {
    use super::{SplitPlayer, SplitRequest, SplitWorld};
    let rig = Rig::new(false).await;
    let player = |uuid: &str, guest| SplitPlayer {
        guest,
        uuid: uuid.into(),
        instance: "beta".into(),
        pad_nodes: Vec::new(),
        keyboard_mouse: true,
        kbm_nodes: Vec::new(),
        pad_hint: None,
    };
    rig.backend.send(Cmd::SplitStart(SplitRequest {
        layout: pgl_core::split::Layout::TopBottom,
        outer: (1280, 800),
        players: vec![player("g", true), player("1", false)],
        world: SplitWorld::Menu,
        lan: false,
    }));
    // A split is a Play: that it is over comes first.
    assert_eq!(rig.next().await, BackendEvent::PlayEnded);
    match rig.next().await {
        BackendEvent::SplitFailed { player, message } => {
            assert_eq!(player, Some(1), "{message}");
            let said = |l| crate::i18n::t(l, crate::i18n::Str::SplitGuestHost);
            use crate::i18n::Lang;
            assert!([Lang::Pl, Lang::En].map(said).contains(&message.as_str()));
        }
        e => panic!("{e:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn app_not_approved_saves_nothing() {
    let rig = Rig::new(true).await;
    testing::mount_device_code(&rig.server, 900).await;
    testing::mount_device_poll(
        &rig.server,
        testing::ms_tokens(testing::MS_ACCESS, testing::MS_REFRESH),
    )
    .await;
    testing::mount_xbox(&rig.server).await;
    testing::mount_login_with_xbox(&rig.server, ResponseTemplate::new(403)).await;
    testing::mount_owned_profile(&rig.server, "Steve").await;

    rig.backend.send(Cmd::StartLogin);
    assert!(matches!(rig.next().await, BackendEvent::DeviceCode { .. }));
    assert_eq!(
        rig.next().await,
        BackendEvent::LoginFailed(Failure {
            kind: ErrorKind::AppNotApproved,
            auth: Some(AuthError::AppNotApproved),
            service: None,
        })
    );
    assert!(!rig.account_file().exists());
    silent(&rig.events, Duration::from_millis(200)).await;
    // The reason is in the launcher's log (0600), in core's words.
    let log = rig.layout.logs().join("launcher.log");
    pgl_core::testing::assert_mode(&log, 0o600);
    assert!(
        rig.launcher_log().contains("login: "),
        "{}",
        rig.launcher_log()
    );
}

/// The sign-in screen's states on what the real backend says against the mock device-code
/// endpoint: every event goes into the state as the shell feeds it, and the screen's view
/// (and what it would draw) is read off the state. A code, then a code that ran out; a
/// code, then Mojang's refusal; a build without a client id.
#[tokio::test(flavor = "multi_thread")]
async fn the_sign_in_screen_follows_the_backend_on_the_mock_endpoint() {
    use crate::i18n::{Lang, Str};
    use crate::input::NavInput;
    use crate::settings::AppSettings;
    use crate::state::{AppState, LoginView, Msg, Screen, ids};
    use crate::ui::screens::login;

    /// The launcher signed out, A pressed on the tile: the command the state sends.
    fn asked() -> (AppState, Vec<Cmd>) {
        let mut state = AppState::new(&AppSettings::default());
        state.update(Msg::Backend(BackendEvent::Accounts(vec![])));
        state.update(Msg::Backend(BackendEvent::Home(JavaTile::NeedsLogin)));
        let cmds = state.update(Msg::Nav(NavInput::Accept));
        (state, cmds)
    }
    /// The backend's next event into the state, the clock read first as the shell does.
    async fn feed(rig: &Rig, state: &mut AppState) {
        let event = rig.next().await;
        state.update(Msg::Tick(Instant::now()));
        state.update(Msg::Backend(event));
    }
    let expired_token = || {
        ResponseTemplate::new(400).set_body_json(serde_json::json!({ "error": "expired_token" }))
    };

    // A code, and the code runs out.
    let rig = Rig::new(true).await;
    testing::mount_device_code(&rig.server, 900).await;
    testing::mount_device_poll(&rig.server, expired_token()).await;
    let (mut state, cmds) = asked();
    assert_eq!(cmds, [Cmd::StartLogin]);
    assert_eq!(state.login, LoginView::Starting);
    assert_eq!(login::title(&state.login), Str::LoginTitle);
    cmds.into_iter().for_each(|cmd| rig.backend.send(cmd));
    feed(&rig, &mut state).await;
    match &state.login {
        LoginView::Code {
            uri, user_code, qr, ..
        } => {
            assert_eq!(uri, testing::VERIFICATION_URI);
            assert_eq!(login::shown_code(user_code), testing::USER_CODE);
            assert_eq!(*qr, qr_matrix(testing::VERIFICATION_URI).unwrap());
        }
        other => panic!("no code on the screen: {other:?}"),
    }
    assert_eq!(state.screen(), Screen::Login);
    let left = login::time_left(&state).expect("a countdown");
    assert!(
        left <= Duration::from_secs(960) && left > Duration::from_secs(890),
        "{left:?}"
    );
    assert!(login::countdown(&state).is_some());
    feed(&rig, &mut state).await;
    assert_eq!(
        state.login,
        LoginView::Failed(Failure {
            kind: ErrorKind::SignInAgain,
            auth: Some(AuthError::CodeExpired),
            service: None,
        })
    );
    let panel = login::panel_text(Lang::Pl, &state.login).unwrap();
    assert_eq!(panel.title, "Kod wygasł");
    assert_eq!(state.login_step(), Some(NextStep::NewCode));
    assert_eq!(state.focus.current(), ids::LOGIN_STEP);
    // A on "Nowy kod" asks the same backend again, and a new code comes.
    let cmds = state.update(Msg::Nav(NavInput::Accept));
    assert_eq!(cmds, [Cmd::StartLogin]);
    cmds.into_iter().for_each(|cmd| rig.backend.send(cmd));
    feed(&rig, &mut state).await;
    assert!(matches!(state.login, LoginView::Code { .. }));
    drop(rig);

    // A code, the player signs in, Mojang has not approved the launcher.
    let rig = Rig::new(true).await;
    testing::mount_device_code(&rig.server, 900).await;
    testing::mount_device_poll(
        &rig.server,
        testing::ms_tokens(testing::MS_ACCESS, testing::MS_REFRESH),
    )
    .await;
    testing::mount_xbox(&rig.server).await;
    testing::mount_login_with_xbox(&rig.server, ResponseTemplate::new(403)).await;
    testing::mount_owned_profile(&rig.server, "Steve").await;
    let (mut state, cmds) = asked();
    cmds.into_iter().for_each(|cmd| rig.backend.send(cmd));
    feed(&rig, &mut state).await;
    assert!(matches!(state.login, LoginView::Code { .. }));
    feed(&rig, &mut state).await;
    assert_eq!(state.login, LoginView::WaitingApproval);
    assert_eq!(state.screen(), Screen::Login);
    assert_eq!(state.login_step(), None);
    assert_eq!(login::title(&state.login), Str::LoginTitleNeutral);
    assert_eq!(
        login::panel_text(Lang::Pl, &state.login).unwrap().title,
        "Logowanie jeszcze nie działa"
    );
    drop(rig);

    // Nothing configured: the compiled-in client ID asks for a code, which is shown.
    let rig = Rig::new(false).await;
    testing::mount_device_code(&rig.server, 900).await;
    let (mut state, cmds) = asked();
    cmds.into_iter().for_each(|cmd| rig.backend.send(cmd));
    feed(&rig, &mut state).await;
    assert!(
        matches!(state.login, LoginView::Code { .. }),
        "{:?}",
        state.login
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn no_override_uses_the_compiled_in_client_id() {
    // No `config.toml`, and the rig passes "no PGL_CLIENT_ID" whatever the environment holds.
    let rig = Rig::new(false).await;
    testing::mount_device_code(&rig.server, 900).await;
    testing::mount_device_poll(&rig.server, testing::authorization_pending()).await;
    rig.backend.send(Cmd::StartLogin);
    assert!(matches!(rig.next().await, BackendEvent::DeviceCode { .. }));
    let asked = rig.server.received_requests().await.unwrap();
    let body = String::from_utf8_lossy(&asked[0].body).into_owned();
    assert!(
        body.contains(&format!(
            "client_id={}",
            pgl_core::session::DEFAULT_CLIENT_ID
        )),
        "{body}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn client_id_from_the_environment_is_used() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path().join("data"));
    let server = MockServer::start().await;
    testing::mount_device_code(&server, 900).await;
    testing::mount_device_poll(&server, testing::authorization_pending()).await;
    let (backend, events) = CoreBackend::start_with(
        ctx_for(&layout, &server.uri()),
        host(),
        Arc::new(AtomicBool::new(false)),
        CoreOpts {
            client_id_env: Some(Some("env-id".into())),
            ..opts()
        },
    );
    backend.send(Cmd::StartLogin);
    assert!(matches!(
        next(&events).await,
        BackendEvent::DeviceCode { .. }
    ));
    let asked = server.received_requests().await.unwrap();
    assert!(
        String::from_utf8_lossy(&asked[0].body).contains("client_id=env-id"),
        "{:?}",
        String::from_utf8_lossy(&asked[0].body)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_login_stops_polling() {
    let rig = Rig::new(true).await;
    testing::mount_device_code(&rig.server, 900).await;
    testing::mount_device_poll(&rig.server, testing::authorization_pending()).await;

    rig.backend.send(Cmd::StartLogin);
    assert!(matches!(rig.next().await, BackendEvent::DeviceCode { .. }));
    // Polling has to be seen running before the cancel means anything.
    let started = Instant::now();
    while rig.requests(testing::TOKEN_PATH).await == 0 {
        assert!(started.elapsed() < WAIT, "the login never polled");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    rig.backend.send(Cmd::CancelLogin);
    // A request already on its way may still land.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let at_cancel = rig.requests(testing::TOKEN_PATH).await;
    silent(&rig.events, Duration::from_secs(2)).await;
    assert_eq!(rig.requests(testing::TOKEN_PATH).await, at_cancel);
    assert!(!rig.account_file().exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn starting_a_login_again_replaces_the_running_one() {
    let rig = Rig::new(true).await;
    // The first login gets code A, which Microsoft would accept at the first poll; the
    // second gets code B, which stays pending.
    testing::mount_device_code_as(&rig.server, "code-A", "AAAA-AAAA", 900, Some(1)).await;
    testing::mount_device_code_as(&rig.server, "code-B", "BBBB-BBBB", 900, None).await;
    testing::mount_device_poll_for(
        &rig.server,
        "code-A",
        testing::ms_tokens(testing::MS_ACCESS, testing::MS_REFRESH),
    )
    .await;
    testing::mount_device_poll_for(&rig.server, "code-B", testing::authorization_pending()).await;
    testing::mount_chain(&rig.server, "Steve").await;

    let user_code = |e: BackendEvent| match e {
        BackendEvent::DeviceCode { user_code, .. } => user_code,
        other => panic!("{other:?}"),
    };
    rig.backend.send(Cmd::StartLogin);
    assert_eq!(user_code(rig.next().await), "AAAA-AAAA");
    rig.backend.send(Cmd::StartLogin);
    assert_eq!(user_code(rig.next().await), "BBBB-BBBB");

    // B was started after A and polls at the same pace: once B has polled twice, a live A
    // would long have polled, been accepted and signed in.
    let started = Instant::now();
    while testing::device_polls(&rig.server, "code-B").await < 2 {
        assert!(started.elapsed() < WAIT, "the second login never polled");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(testing::device_polls(&rig.server, "code-A").await, 0);
    assert!(rig.events.is_empty(), "{:?}", rig.events.try_recv());
    assert!(!rig.account_file().exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn core_backend_lists_sets_primary_and_removes_one_account_of_two() {
    let rig = Rig::new(true).await;
    testing::save_account(
        &rig.layout,
        "Steve",
        testing::PROFILE_UUID,
        testing::MS_REFRESH,
    );
    testing::save_account(&rig.layout, "Alex", "uuid-2", "alex-refresh");
    let alex = PlayerSummary {
        name: "Alex".into(),
        uuid: "uuid-2".into(),
        needs_sign_in: false,
    };
    rig.backend.send(Cmd::Refresh);
    let seen = rig.until(|e| matches!(e, BackendEvent::Accounts(_))).await;
    assert_eq!(
        seen.last(),
        Some(&BackendEvent::Accounts(vec![steve(), alex.clone()]))
    );
    rig.backend.send(Cmd::SetPrimary {
        uuid: "uuid-2".into(),
    });
    let seen = rig.until(|e| matches!(e, BackendEvent::Accounts(_))).await;
    assert_eq!(
        seen.last(),
        Some(&BackendEvent::Accounts(vec![alex.clone(), steve()]))
    );
    rig.until(|e| *e == BackendEvent::SkinChanged).await;
    // Removing the other account leaves the primary and its token file alone.
    rig.backend.send(Cmd::RemoveAccount {
        uuid: testing::PROFILE_UUID.into(),
    });
    let seen = rig.until(|e| matches!(e, BackendEvent::Accounts(_))).await;
    assert_eq!(seen.last(), Some(&BackendEvent::Accounts(vec![alex])));
    let file = rig.account_file();
    eventually("the removed account's file goes", || !file.exists()).await;
    let alex_file = rig.layout.root().join("accounts/uuid-2.json");
    assert!(alex_file.exists());
    // Nobody was asked about either account.
    assert_eq!(rig.requests(testing::TOKEN_PATH).await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_the_primary_of_two_changes_homes_face() {
    let rig = Rig::new(true).await;
    testing::save_account(
        &rig.layout,
        "Steve",
        testing::PROFILE_UUID,
        testing::MS_REFRESH,
    );
    testing::save_account(&rig.layout, "Alex", "uuid-2", "alex-refresh");
    rig.backend.send(Cmd::Refresh);
    rig.until(|e| matches!(e, BackendEvent::Accounts(_))).await;
    rig.backend.send(Cmd::RemoveAccount {
        uuid: testing::PROFILE_UUID.into(),
    });
    // The primary is decided before its removal marker hides it: Home's face follows Alex.
    rig.until(|e| *e == BackendEvent::SkinChanged).await;
    assert!(!rig.account_file().exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn core_backend_logout_clears_store() {
    let rig = Rig::new(true).await;
    testing::save_account(&rig.layout, "Steve", "uuid-1", testing::MS_REFRESH);
    rig.backend.send(Cmd::Refresh);
    assert_eq!(rig.next().await, BackendEvent::Accounts(vec![steve()]));
    assert_eq!(
        rig.next().await,
        BackendEvent::Home(JavaTile::InstallNeeded)
    );

    // The UI is told at once; a refresh sent right behind the logout never shows the
    // account again, even if the file is still being removed.
    rig.backend.send(Cmd::Logout);
    rig.backend.send(Cmd::Refresh);
    // What the first Refresh says about the instance comes after its best-effort fetch of
    // the version lists, so it may land anywhere among these: only the account and the tile
    // are what this test is about.
    let mut seen = Vec::new();
    while seen.len() < 4 {
        match rig.next().await {
            BackendEvent::NoInstance(_)
            | BackendEvent::Instance(..)
            | BackendEvent::LastPlayed(_) => {}
            event => seen.push(event),
        }
    }
    assert_eq!(
        seen,
        [
            BackendEvent::Accounts(vec![]),
            BackendEvent::Home(JavaTile::NeedsLogin),
            BackendEvent::Accounts(vec![]),
            BackendEvent::Home(JavaTile::NeedsLogin),
        ]
    );
    let file = rig.account_file();
    eventually("the account file is removed", || !file.exists()).await;
    // A logout asks no server about the account. (The refreshes may fetch the public version
    // lists for the default instance, whenever they get to it: those requests do not count.)
    for path in [
        testing::TOKEN_PATH,
        testing::DEVICE_PATH,
        testing::LOGIN_WITH_XBOX_PATH,
    ] {
        assert_eq!(rig.requests(path).await, 0, "{path}");
    }
}

// ---- refresh ----

#[tokio::test(flavor = "multi_thread")]
async fn refresh_reports_accounts_tile_and_default_instance() {
    let rig = Rig::new(true).await;
    testing::serve_versions(&rig.server).await;

    rig.backend.send(Cmd::Refresh);
    // Who is signed in and the tile come first, from the disk alone.
    assert_eq!(rig.next().await, BackendEvent::Accounts(vec![]));
    assert_eq!(rig.next().await, BackendEvent::Home(JavaTile::NeedsLogin));
    // `main` is created from the public version lists, without an account.
    let made = InstanceConfig {
        fabric_loader: Some("0.20.1".into()),
        ..InstanceConfig::new(DEFAULT_INSTANCE, "26.3")
    };
    assert_eq!(
        rig.next().await,
        BackendEvent::Instance(made.clone(), host(), None)
    );
    assert_eq!(instance::load(&rig.layout, DEFAULT_INSTANCE).unwrap(), made);

    // With an account: the tile asks for the download.
    testing::save_account(&rig.layout, "Steve", "uuid-1", testing::MS_REFRESH);
    let before = rig.server.received_requests().await.unwrap().len();
    rig.backend.send(Cmd::Refresh);
    assert_eq!(rig.next().await, BackendEvent::Accounts(vec![steve()]));
    assert_eq!(
        rig.next().await,
        BackendEvent::Home(JavaTile::InstallNeeded)
    );
    assert!(matches!(rig.next().await, BackendEvent::Instance(..)));
    assert_eq!(
        rig.server.received_requests().await.unwrap().len(),
        before,
        "an existing instance needs no network"
    );
}

/// Once the player removed `main` it stays removed: Refresh does not make it again, Home's
/// events move to a game that exists, and a Play of `main` starts nothing and makes nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_removed_default_is_not_made_again_by_refresh_or_play() {
    let rig = Rig::new(true).await;
    testing::serve_versions(&rig.server).await;
    for id in [DEFAULT_INSTANCE, "wydajnosc"] {
        instance::create(&rig.layout, &InstanceConfig::new(id, "26.3")).unwrap();
    }
    instance::remove(&rig.layout, DEFAULT_INSTANCE).unwrap();
    rig.backend.send(Cmd::Refresh);
    let seen = rig
        .until(|e| matches!(e, BackendEvent::Instance(..) | BackendEvent::NoInstance(_)))
        .await;
    assert!(
        seen.contains(&BackendEvent::Target("wydajnosc".into())),
        "{seen:?}"
    );
    assert!(
        matches!(seen.last(), Some(BackendEvent::Instance(cfg, ..)) if cfg.name == "wydajnosc"),
        "{seen:?}"
    );
    assert_eq!(instance::list(&rig.layout).unwrap(), ["wydajnosc"]);

    rig.backend.send(Cmd::play(DEFAULT_INSTANCE));
    assert_eq!(rig.next().await, BackendEvent::PlayEnded);
    assert!(matches!(
        rig.next().await,
        BackendEvent::Failed(Origin::Play, _)
    ));
    // The last game removed too: nothing at all, and still nothing made.
    instance::remove(&rig.layout, "wydajnosc").unwrap();
    rig.backend.send(Cmd::Refresh);
    rig.until(|e| matches!(e, BackendEvent::Instance(..) | BackendEvent::NoInstance(_)))
        .await;
    silent(&rig.events, Duration::from_millis(300)).await;
    assert!(instance::list(&rig.layout).unwrap().is_empty());
    assert!(instance::default_removed(&rig.layout));
}

#[tokio::test(flavor = "multi_thread")]
async fn refresh_offline_is_silent() {
    // The mock answers 404 to the version lists: no instance can be created.
    let rig = Rig::new(true).await;
    rig.backend.send(Cmd::Refresh);
    assert_eq!(rig.next().await, BackendEvent::Accounts(vec![]));
    assert_eq!(rig.next().await, BackendEvent::Home(JavaTile::NeedsLogin));
    // No failure is told; Zaawansowane learns that there are no settings yet.
    assert_eq!(
        rig.next().await,
        BackendEvent::NoInstance(NoSettings::NotMade)
    );
    silent(&rig.events, Duration::from_millis(500)).await;
    assert!(instance::list(&rig.layout).unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn second_backend_on_a_locked_root_reports_busy() {
    let rig = Rig::new(true).await;
    rig.backend.send(Cmd::Refresh);
    rig.next().await;

    // A log that is due for rotation: only the launcher that holds the folder may move it.
    let log = rig.layout.logs().join("launcher.log");
    std::fs::create_dir_all(rig.layout.logs()).unwrap();
    std::fs::write(&log, vec![b'x'; 1024 * 1024 + 1]).unwrap();

    let (second, events) = CoreBackend::start_with(
        ctx_for(&rig.layout, &rig.server.uri()),
        host(),
        Arc::new(AtomicBool::new(false)),
        opts(),
    );
    let busy = BackendEvent::Failed(
        Origin::Backend,
        Failure {
            kind: ErrorKind::Busy,
            auth: None,
            service: None,
        },
    );
    // Told once at the start, and again for every command: nothing runs without the lock.
    assert_eq!(next(&events).await, busy);
    for cmd in [
        Cmd::Refresh,
        Cmd::play(DEFAULT_INSTANCE),
        Cmd::Logout,
        Cmd::StartLogin,
    ] {
        second.send(cmd);
        assert_eq!(next(&events).await, busy);
    }
    silent(&events, Duration::from_millis(200)).await;
    assert!(!rig.layout.logs().join("launcher.log.1").exists());
    assert!(std::fs::metadata(&log).unwrap().len() > 1024 * 1024);
}

#[tokio::test(flavor = "multi_thread")]
async fn launcher_log_is_rotated_at_a_start_that_holds_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path().join("data"));
    std::fs::create_dir_all(layout.logs()).unwrap();
    std::fs::write(
        layout.logs().join("launcher.log"),
        vec![b'x'; 1024 * 1024 + 1],
    )
    .unwrap();
    let rig = Rig::start(dir, layout, MockServer::start().await);
    rig.backend.send(Cmd::Refresh);
    rig.next().await;
    assert_eq!(
        std::fs::metadata(rig.layout.logs().join("launcher.log.1"))
            .unwrap()
            .len(),
        1024 * 1024 + 1
    );
}

// ---- play ----

#[tokio::test(flavor = "multi_thread")]
async fn play_without_account_reports_needs_login() {
    let rig = Rig::new(true).await;
    rig.backend.send(Cmd::play(DEFAULT_INSTANCE));
    let seen = rig
        .until(|e| matches!(e, BackendEvent::LoginFailed(_)))
        .await;
    assert_eq!(
        seen,
        [
            BackendEvent::PlayEnded,
            BackendEvent::Accounts(vec![]),
            BackendEvent::Home(JavaTile::NeedsLogin),
            BackendEvent::LoginFailed(Failure {
                kind: ErrorKind::SignInAgain,
                auth: Some(AuthError::NotSignedIn),
                service: None,
            }),
        ]
    );
    // Not signed in is decided from the disk: nothing was asked of any server.
    assert_eq!(rig.server.received_requests().await.unwrap().len(), 0);
    assert!(!rig.paused.load(Ordering::SeqCst));
}

#[tokio::test(flavor = "multi_thread")]
async fn rejected_saved_login_goes_back_to_sign_in() {
    let rig = Rig::new(true).await;
    testing::save_account(&rig.layout, "Steve", "uuid-1", testing::MS_REFRESH);
    testing::mount_refresh(&rig.server, "", testing::invalid_grant()).await;
    rig.backend.send(Cmd::play(DEFAULT_INSTANCE));
    let seen = rig
        .until(|e| matches!(e, BackendEvent::LoginFailed(_)))
        .await;
    // The card stays, marked to sign in again (the dead token is gone); Home asks to sign in.
    let marked = PlayerSummary {
        name: "Steve".into(),
        uuid: "uuid-1".into(),
        needs_sign_in: true,
    };
    assert_eq!(
        seen,
        [
            BackendEvent::PlayEnded,
            BackendEvent::Accounts(vec![marked.clone()]),
            BackendEvent::Home(JavaTile::NeedsLogin),
            BackendEvent::LoginFailed(Failure {
                kind: ErrorKind::SignInAgain,
                auth: Some(AuthError::RefreshRejected),
                service: None,
            }),
        ]
    );
    assert!(!rig.layout.root().join("accounts/uuid-1.json").exists());
    // A second Play asks for the sign-in again without asking Microsoft anything.
    let asked = rig.requests(testing::TOKEN_PATH).await;
    rig.backend.send(Cmd::play(DEFAULT_INSTANCE));
    let seen = rig
        .until(|e| matches!(e, BackendEvent::LoginFailed(_)))
        .await;
    assert_eq!(seen[0], BackendEvent::PlayEnded);
    assert_eq!(seen[1], BackendEvent::Accounts(vec![marked]));
    assert_eq!(rig.requests(testing::TOKEN_PATH).await, asked);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_survives_a_quit_before_its_file_goes() {
    let rig = Rig::new(true).await;
    testing::save_account(
        &rig.layout,
        "Steve",
        testing::PROFILE_UUID,
        testing::MS_REFRESH,
    );
    rig.backend.send(Cmd::Refresh);
    rig.until(|e| matches!(e, BackendEvent::Accounts(_))).await;
    // A second launcher's refresh holds the accounts lock: the file cannot go yet.
    let accounts = pgl_core::Accounts::new(&rig.layout);
    let held = accounts.lock().await.unwrap();
    rig.backend.send(Cmd::RemoveAccount {
        uuid: testing::PROFILE_UUID.into(),
    });
    let seen = rig.until(|e| matches!(e, BackendEvent::Accounts(_))).await;
    assert_eq!(seen.last(), Some(&BackendEvent::Accounts(vec![])));
    // The launcher quits meanwhile; its removal task is dropped.
    rig.backend.shutdown();
    drop(held);
    let file = rig.account_file();
    assert!(file.exists(), "the quit came before the file went");
    assert!(
        accounts.list().unwrap().accounts.is_empty(),
        "still not listed"
    );
    // The next start finishes it.
    accounts.prepare().await.unwrap();
    assert!(!file.exists());
    assert!(accounts.list().unwrap().accounts.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn logout_during_plays_sign_in_sticks() {
    let rig = Rig::new(true).await;
    // The refresh answers slowly and says when the request has arrived: the logout lands
    // while Play is signing in. Core saves the rotated token when the answer comes, which
    // must not bring the account back.
    testing::save_account(&rig.layout, "Steve", "uuid-1", testing::MS_REFRESH);
    let (slow, mut arrived) = testing::announcing(
        testing::ms_tokens(testing::MS_ACCESS_ROTATED, testing::MS_REFRESH_ROTATED)
            .set_delay(Duration::from_secs(1)),
    );
    testing::mount_refresh(&rig.server, "", slow).await;
    testing::mount_chain(&rig.server, "Steve").await;
    testing::serve(
        &rig.server,
        Faults {
            java: Some(host_game(rig._dir.path(), GAME)),
            ..Faults::default()
        },
    )
    .await;
    testing::serve_loaders(&rig.server).await;

    rig.backend.send(Cmd::play(DEFAULT_INSTANCE));
    tokio::time::timeout(WAIT, arrived.recv())
        .await
        .expect("Play never asked for a refresh");
    rig.backend.send(Cmd::Logout);
    assert_eq!(rig.next().await, BackendEvent::Accounts(vec![]));
    assert_eq!(rig.next().await, BackendEvent::Home(JavaTile::NeedsLogin));

    // That Play is over when a job of another kind is accepted again.
    let mut seen = Vec::new();
    loop {
        rig.backend.send(Cmd::HandoverProbe);
        let batch = rig
            .until(|e| {
                matches!(
                    e,
                    BackendEvent::Ignored(_) | BackendEvent::GameExited { .. }
                )
            })
            .await;
        let over = matches!(batch.last(), Some(BackendEvent::GameExited { .. }));
        seen.extend(batch);
        if over {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        rig.requests(testing::TOKEN_PATH).await,
        1,
        "Play did sign in"
    );
    // It told the UI only that it is over (else the tile would say "starting" for ever), and it started no game:
    // the only one is the probe.
    let told: Vec<_> = seen
        .iter()
        .filter(|e| !matches!(e, BackendEvent::Ignored(JobKind::HandoverProbe)))
        .collect();
    assert!(
        matches!(
            told[..],
            [
                BackendEvent::PlayEnded,
                BackendEvent::GameStarted,
                BackendEvent::GameExited { .. }
            ]
        ),
        "{seen:?}"
    );
    assert!(!rig.game_dir().exists());
    let file = rig.account_file();
    eventually("the logout clears what the sign-in saved", || {
        !file.exists()
    })
    .await;
    assert!(!rig.paused.load(Ordering::SeqCst));
    // And the next Play asks to sign in: sent right behind the probe's `GameExited`, it is
    // taken, because the job slot is free before that event goes out.
    rig.backend.send(Cmd::play(DEFAULT_INSTANCE));
    let seen = rig
        .until(|e| matches!(e, BackendEvent::LoginFailed(_)))
        .await;
    assert!(seen.contains(&BackendEvent::Home(JavaTile::NeedsLogin)));
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_during_verification_saves_nothing() {
    let rig = Rig::new(true).await;
    testing::mount_device_code(&rig.server, 900).await;
    testing::mount_device_poll(
        &rig.server,
        testing::ms_tokens(testing::MS_ACCESS, testing::MS_REFRESH),
    )
    .await;
    // Microsoft said yes at once; the Minecraft step is slow, and the user backs out.
    testing::mount_xbox(&rig.server).await;
    testing::mount_login_with_xbox(
        &rig.server,
        testing::mc_login(86_400).set_delay(Duration::from_millis(800)),
    )
    .await;
    testing::mount_owned_profile(&rig.server, "Steve").await;

    rig.backend.send(Cmd::StartLogin);
    assert!(matches!(rig.next().await, BackendEvent::DeviceCode { .. }));
    let started = Instant::now();
    while rig.requests("/xsts/authorize").await == 0 {
        assert!(started.elapsed() < WAIT, "the login never reached Xbox");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    rig.backend.send(Cmd::CancelLogin);
    silent(&rig.events, Duration::from_millis(1500)).await;
    assert!(!rig.account_file().exists());
}

/// Play to the end; returns every event up to the tile that follows the game's exit.
async fn play_through(rig: &Rig) -> Vec<BackendEvent> {
    rig.backend.send(Cmd::play(DEFAULT_INSTANCE));
    let mut seen = rig
        .until(|e| matches!(e, BackendEvent::GameExited { .. }) || is_failed(e))
        .await;
    seen.push(rig.next().await);
    seen
}

/// Every Play says once that it is over, before its last events: refused before anything (no such game), nobody
/// signed in, and played to the end (a logout meanwhile: `logout_during_plays_sign_in_sticks`).
#[tokio::test(flavor = "multi_thread")]
async fn every_play_says_that_it_ended() {
    let ended = |seen: &[BackendEvent]| {
        let n = (seen.iter())
            .filter(|e| **e == BackendEvent::PlayEnded)
            .count();
        assert_eq!(n, 1, "{seen:?}");
        let at = seen.iter().position(|e| *e == BackendEvent::PlayEnded);
        let last = seen.iter().position(|e| {
            matches!(
                e,
                BackendEvent::GameExited { .. } | BackendEvent::LoginFailed(_)
            ) || is_failed(e)
        });
        assert!(at < last, "{seen:?}");
    };
    let rig = Rig::new(true).await;
    rig.backend.send(Cmd::play("nie-ma"));
    ended(&rig.until(is_failed).await);
    rig.backend.send(Cmd::play(DEFAULT_INSTANCE));
    ended(
        &rig.until(|e| matches!(e, BackendEvent::LoginFailed(_)))
            .await,
    );
    let rig = Rig::new(true).await;
    rig.ready_to_play(GAME).await;
    ended(&play_through(&rig).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn play_installs_starts_the_game_and_reopens_input() {
    let rig = Rig::new(true).await;
    rig.ready_to_play(GAME).await;

    rig.backend.send(Cmd::play(DEFAULT_INSTANCE));
    let before = rig.until(|e| *e == BackendEvent::GameStarted).await;
    // Input is closed while the game has the screen.
    assert!(rig.paused.load(Ordering::SeqCst));
    assert_eq!(before[0], BackendEvent::Accounts(vec![steve()]));
    let phases: Vec<Phase> = before
        .iter()
        .filter_map(|e| match e {
            BackendEvent::Progress(p) => Some(p.phase),
            _ => None,
        })
        .collect();
    for phase in [
        Phase::Metadata,
        Phase::Libraries,
        Phase::Assets,
        Phase::Runtime,
        Phase::Finishing,
    ] {
        assert!(phases.contains(&phase), "{phase:?} missing from {phases:?}");
    }
    assert!(
        !before.iter().any(is_failed),
        "{before:?}\nlauncher.log:\n{}",
        rig.launcher_log()
    );
    // A refresh while the game runs says so, and starts nothing.
    rig.backend.send(Cmd::Refresh);
    rig.backend.send(Cmd::play(DEFAULT_INSTANCE));
    let during = rig
        .until(|e| matches!(e, BackendEvent::GameExited { .. }))
        .await;
    assert!(
        during.contains(&BackendEvent::Home(JavaTile::Running)),
        "{during:?}"
    );
    assert_eq!(
        during
            .iter()
            .filter(|e| **e == BackendEvent::GameStarted)
            .count(),
        0
    );
    let Some(BackendEvent::GameExited { code, log }) = during.last() else {
        unreachable!()
    };
    assert_eq!(*code, Some(3));
    assert!(log.starts_with(rig.layout.logs()), "{log:?}");
    assert!(!rig.paused.load(Ordering::SeqCst));
    assert_eq!(
        rig.next().await,
        BackendEvent::Home(JavaTile::Ready {
            version: "26.3".into()
        })
    );
    // The game has run here now: "last played" is today, also at the next start.
    assert_eq!(rig.next().await, BackendEvent::LastPlayed(Some(0)));
    rig.backend.send(Cmd::Refresh);
    let again = rig
        .until(|e| matches!(e, BackendEvent::LastPlayed(_)))
        .await;
    assert_eq!(again.last(), Some(&BackendEvent::LastPlayed(Some(0))));
}

/// A Play names its instance: a pack's own copy starts with its own game folder and log, Home's
/// events follow it, a saved favourite moves them back; an instance that is not there starts
/// nothing.
#[tokio::test(flavor = "multi_thread")]
async fn play_starts_the_instance_it_names_and_home_follows_the_target() {
    let rig = Rig::new(true).await;
    rig.ready_to_play(GAME).await;
    let first = play_through(&rig).await;
    assert!(!first.iter().any(is_failed), "{first:?}");
    let main = instance::load(&rig.layout, DEFAULT_INSTANCE).unwrap();
    instance::create(
        &rig.layout,
        &InstanceConfig {
            name: "wydajnosc".into(),
            pack: Some("wydajnosc".into()),
            ..main
        },
    )
    .unwrap();
    rig.backend.send(Cmd::play("wydajnosc"));
    let seen = rig
        .until(|e| matches!(e, BackendEvent::GameExited { .. }) || is_failed(e))
        .await;
    let at = |e: &BackendEvent| seen.iter().position(|x| x == e).expect("sent");
    assert!(
        at(&BackendEvent::Target("wydajnosc".into())) < at(&BackendEvent::GameStarted),
        "Home hears which game starts before it does: {seen:?}"
    );
    assert!(
        at(&BackendEvent::Target("wydajnosc".into())) < at(&BackendEvent::GameStarted),
        "Home hears which game starts before it does: {seen:?}"
    );
    let Some(BackendEvent::GameExited { log, .. }) = seen.last() else {
        panic!("{seen:?}")
    };
    let name = log.file_name().unwrap().to_string_lossy().into_owned();
    assert!(super::is_game_log_of(&name, "wydajnosc"), "{name}");
    assert!(
        rig.layout
            .instance("wydajnosc")
            .unwrap()
            .join(".minecraft")
            .is_dir(),
        "its own game folder"
    );
    // Played last and no favourite: Home stays on it. A favourite saved moves Home there.
    rig.backend
        .send(Cmd::SaveSettings(crate::settings::AppSettings {
            favourite: Some(DEFAULT_INSTANCE.into()),
            ..crate::settings::AppSettings::default()
        }));
    let back = rig
        .until(|e| *e == BackendEvent::Target(DEFAULT_INSTANCE.into()))
        .await;
    assert!(!back.iter().any(is_failed), "{back:?}");
    // Not there: refused before anything is signed in or started.
    rig.backend.send(Cmd::play("nie-ma"));
    let refused = rig.until(is_failed).await;
    assert!(!refused.contains(&BackendEvent::GameStarted), "{refused:?}");
}

/// A version move that was interrupted and cannot be undone yet: Play says so and starts nothing (half the game's mods
/// are aside); once it can be undone, the same Play puts them back and starts the game.
#[tokio::test(flavor = "multi_thread")]
async fn a_half_moved_game_starts_only_once_it_is_whole() {
    use pgl_core::packmove::{JOURNAL, WORK};
    let rig = Rig::new(true).await;
    rig.ready_to_play(GAME).await;
    let first = play_through(&rig).await;
    assert!(!first.iter().any(is_failed), "{first:?}");
    let dir = rig.layout.instance(DEFAULT_INSTANCE).unwrap();
    let aside = dir.join(WORK).join("old/mods");
    std::fs::create_dir_all(&aside).unwrap();
    std::fs::write(aside.join("mine.txt"), b"mine").unwrap();
    // Unreadable as a journal: what to put back where is not known.
    std::fs::write(dir.join(JOURNAL), b"\0").unwrap();
    rig.backend.send(Cmd::play(DEFAULT_INSTANCE));
    let seen = rig
        .until(|e| matches!(e, BackendEvent::GameExited { .. }) || is_failed(e))
        .await;
    assert!(!seen.contains(&BackendEvent::GameStarted), "{seen:?}");
    let Some(BackendEvent::Failed(Origin::Play, why)) = seen.last() else {
        panic!("{seen:?}")
    };
    assert_eq!(why.kind, ErrorKind::HalfMoved);
    assert!(aside.join("mine.txt").is_file());
    let journal = r#"{"from":"26.3","to":"26.4","files":[]}"#;
    std::fs::write(dir.join(JOURNAL), journal).unwrap();
    rig.until(|e| matches!(e, BackendEvent::Home(_))).await;
    let seen = play_through(&rig).await;
    assert!(seen.contains(&BackendEvent::GameStarted), "{seen:?}");
    assert!(dir.join(".minecraft/mods/mine.txt").is_file());
    assert!(!dir.join(WORK).exists());
}

/// Never installed and "installed, but for other versions" are two states: the first Play
/// installs, a later one updates.
#[tokio::test(flavor = "multi_thread")]
async fn a_changed_version_after_an_install_is_an_update() {
    let rig = Rig::new(true).await;
    rig.ready_to_play(GAME).await;
    rig.backend.send(Cmd::Refresh);
    let before = rig.until(|e| matches!(e, BackendEvent::Instance(..))).await;
    assert!(
        before.contains(&BackendEvent::Home(JavaTile::InstallNeeded)),
        "{before:?}"
    );
    let played = play_through(&rig).await;
    assert_eq!(
        played.last(),
        Some(&BackendEvent::Home(JavaTile::Ready {
            version: "26.3".into()
        })),
        "{played:?}\nlauncher.log:\n{}",
        rig.launcher_log()
    );

    // The instance now asks for another loader than the one that is installed (set in its
    // file: a save from the launcher changes the tuning, never the versions).
    let mut cfg = instance::load(&rig.layout, DEFAULT_INSTANCE).unwrap();
    cfg.fabric_loader = Some("0.20.0".into());
    instance::save(&rig.layout, &cfg).unwrap();
    rig.backend.send(Cmd::Refresh);
    let after = rig.until(|e| matches!(e, BackendEvent::Home(_))).await;
    assert_eq!(
        after.last(),
        // The tile is told what the install on disk is for, so it can name the update.
        Some(&BackendEvent::Home(JavaTile::UpdateAvailable {
            from: Some(InstalledFor {
                minecraft: "26.3".into(),
                fabric_loader: Some("0.20.1".into()),
            }),
        }))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn events_never_contain_tokens() {
    let rig = Rig::new(true).await;
    testing::mount_device_code(&rig.server, 900).await;
    testing::mount_device_poll(
        &rig.server,
        testing::ms_tokens(testing::MS_ACCESS, testing::MS_REFRESH),
    )
    .await;
    // Also mounts the refresh, the chain and the install world. (The seeded account is
    // replaced by the login below.)
    rig.ready_to_play(GAME).await;

    let mut events = Vec::new();
    rig.backend.send(Cmd::StartLogin);
    events.extend(rig.until(|e| matches!(e, BackendEvent::Home(_))).await);
    assert!(
        events.contains(&BackendEvent::LoginDone(steve())),
        "{events:?}"
    );
    events.extend(play_through(&rig).await);
    let Some(log) = events.iter().find_map(|e| match e {
        BackendEvent::GameExited { log, .. } => Some(log.clone()),
        _ => None,
    }) else {
        panic!("the game never ran: {events:?}");
    };
    // And the failures: a refresh the server rejects, then a login that is refused.
    rig.server.reset().await;
    testing::mount_device_code(&rig.server, 900).await;
    testing::mount_device_poll(
        &rig.server,
        testing::ms_tokens(testing::MS_ACCESS, testing::MS_REFRESH),
    )
    .await;
    testing::mount_xbox(&rig.server).await;
    testing::mount_login_with_xbox(&rig.server, ResponseTemplate::new(403)).await;
    rig.backend.send(Cmd::StartLogin);
    events.extend(
        rig.until(|e| matches!(e, BackendEvent::LoginFailed(_)))
            .await,
    );
    rig.backend.send(Cmd::play(DEFAULT_INSTANCE));
    events.extend(rig.until(is_failed).await);

    // The controls: every secret really went through this run. The refresh tokens reached
    // the store, the Minecraft token reached the game's command line (redacted in its log),
    // and the mock was sent the device code and both Microsoft tokens.
    let account = std::fs::read_to_string(rig.account_file()).unwrap();
    assert!(account.contains(testing::MS_REFRESH_ROTATED), "{account}");
    let game_log = std::fs::read_to_string(&log).unwrap();
    assert!(game_log.contains("--accessToken ***"), "{game_log}");
    let launcher_log = rig.launcher_log();
    assert!(launcher_log.contains("login: "), "{launcher_log}");

    let debug: Vec<String> = events.iter().map(|e| format!("{e:?}")).collect();
    assert!(debug.len() > 20, "a full run has many events: {debug:?}");
    for secret in testing::SECRETS {
        for line in &debug {
            assert!(!line.contains(secret), "{secret} in an event: {line}");
        }
        assert!(!game_log.contains(secret), "{secret} in the game log");
        assert!(!launcher_log.contains(secret), "{secret} in launcher.log");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn spawn_failure_reopens_input() {
    let rig = Rig::new(true).await;
    rig.ready_to_play(BROKEN_GAME).await;
    let seen = play_through(&rig).await;
    let n = seen.len();
    assert!(seen.contains(&BackendEvent::GameStarted), "{seen:?}");
    assert!(
        matches!(
            seen[n - 2],
            BackendEvent::Failed(Origin::Play, Failure { auth: None, .. })
        ),
        "{seen:?}"
    );
    // Installed, so the tile is ready again; and the pads work.
    assert!(
        matches!(seen[n - 1], BackendEvent::Home(JavaTile::Ready { .. })),
        "{seen:?}"
    );
    assert!(!rig.paused.load(Ordering::SeqCst));
    // The next Play is not blocked by the failed one.
    let again = play_through(&rig).await;
    assert!(again.contains(&BackendEvent::GameStarted), "{again:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn java_update_failure_still_plays() {
    let rig = Rig::new(true).await;
    rig.ready_to_play(GAME).await;
    let first = play_through(&rig).await;
    assert!(
        !first.iter().any(is_failed),
        "{first:?}\nlauncher.log:\n{}",
        rig.launcher_log()
    );

    // Second Play: Mojang's runtime index is gone (404); only the sign-in still answers.
    rig.server.reset().await;
    testing::mount_refresh(
        &rig.server,
        "",
        testing::ms_tokens(testing::MS_ACCESS_ROTATED, testing::MS_REFRESH_ROTATED),
    )
    .await;
    testing::mount_chain(&rig.server, "Steve").await;
    let second = play_through(&rig).await;
    assert!(
        !second.iter().any(is_failed),
        "{second:?}\nlauncher.log:\n{}",
        rig.launcher_log()
    );
    assert!(
        second.contains(&BackendEvent::GameStarted)
            && second
                .iter()
                .any(|e| matches!(e, BackendEvent::GameExited { code: Some(3), .. })),
        "{second:?}"
    );
    let log = rig.launcher_log();
    assert!(log.contains("java update at play"), "{log}");
}

#[tokio::test(flavor = "multi_thread")]
async fn session_about_to_expire_is_retried_once() {
    let rig = Rig::new(true).await;
    rig.ready_to_play(GAME).await;
    // Replace the chain: Minecraft tokens that are too short-lived to start a game with.
    rig.server.reset().await;
    testing::mount_refresh(
        &rig.server,
        "",
        testing::ms_tokens(testing::MS_ACCESS_ROTATED, testing::MS_REFRESH_ROTATED),
    )
    .await;
    testing::mount_xbox(&rig.server).await;
    testing::mount_login_with_xbox(&rig.server, testing::mc_login(30)).await;
    testing::mount_owned_profile(&rig.server, "Steve").await;
    testing::serve_versions(&rig.server).await;

    rig.backend.send(Cmd::play(DEFAULT_INSTANCE));
    let seen = rig.until(is_failed).await;
    assert_eq!(
        seen.last(),
        Some(&BackendEvent::Failed(
            Origin::Play,
            Failure {
                kind: ErrorKind::SignInAgain,
                auth: Some(AuthError::SessionExpired),
                service: None,
            }
        ))
    );
    assert!(!seen.contains(&BackendEvent::GameStarted));
    assert_eq!(
        rig.requests(testing::LOGIN_WITH_XBOX_PATH).await,
        2,
        "signed in again exactly once"
    );
    // The account stays: an expired session is not a rejected login.
    assert!(rig.account_file().exists());
}

/// The other half of the retry: when only the first session is too short-lived, the second
/// sign-in is good and the game starts. Exactly two sign-ins, never a third.
#[tokio::test(flavor = "multi_thread")]
async fn session_expired_retries_once() {
    let rig = Rig::new(true).await;
    testing::save_account(
        &rig.layout,
        "Steve",
        testing::PROFILE_UUID,
        testing::MS_REFRESH,
    );
    testing::mount_refresh(
        &rig.server,
        "",
        testing::ms_tokens(testing::MS_ACCESS_ROTATED, testing::MS_REFRESH_ROTATED),
    )
    .await;
    testing::mount_xbox(&rig.server).await;
    // The first Minecraft session expires within a minute; every later one lasts a day.
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .and(wiremock::matchers::path(testing::LOGIN_WITH_XBOX_PATH))
        .respond_with(testing::mc_login(30))
        .up_to_n_times(1)
        .mount(&rig.server)
        .await;
    testing::mount_login_with_xbox(&rig.server, testing::mc_login(86_400)).await;
    testing::mount_owned_profile(&rig.server, "Steve").await;
    let faults = Faults {
        java: Some(host_game(rig._dir.path(), GAME)),
        ..Faults::default()
    };
    testing::serve(&rig.server, faults).await;
    testing::serve_loaders(&rig.server).await;

    let seen = play_through(&rig).await;
    assert!(
        !seen.iter().any(is_failed),
        "{seen:?}\nlauncher.log:\n{}",
        rig.launcher_log()
    );
    assert!(seen.contains(&BackendEvent::GameStarted), "{seen:?}");
    assert!(
        seen.iter()
            .any(|e| matches!(e, BackendEvent::GameExited { code: Some(3), .. })),
        "{seen:?}"
    );
    assert_eq!(
        rig.requests(testing::LOGIN_WITH_XBOX_PATH).await,
        2,
        "signed in again exactly once"
    );
    assert!(rig.launcher_log().contains("the session expired"));
}

/// The sign-in servers cannot be reached and the primary signed in on this device: Play goes on offline (narrow
/// offline play). This game is not installed, so the Play ends with the plain reason (not a
/// network error), no game starts, and the account stays.
#[tokio::test(flavor = "multi_thread")]
async fn an_unreachable_sign_in_goes_offline_and_says_the_game_is_missing() {
    use crate::i18n::{self, Lang, Str, t};
    use crate::settings::AppSettings;
    use crate::state::{AppState, Modal, Msg};

    // An address nothing listens on (port 1, as core's own offline tests use).
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path().join("data"));
    std::fs::create_dir_all(layout.root()).unwrap();
    std::fs::write(layout.config_file(), "client_id = \"cid\"\n").unwrap();
    testing::save_account(&layout, "Steve", testing::PROFILE_UUID, testing::MS_REFRESH);
    let paused = Arc::new(AtomicBool::new(false));
    let (backend, events) = CoreBackend::start_with(
        ctx_for(&layout, "http://127.0.0.1:1"),
        host(),
        paused.clone(),
        opts(),
    );

    backend.send(Cmd::play(DEFAULT_INSTANCE));
    let seen = until(&events, ends_offline).await;
    assert!(seen.contains(&BackendEvent::Offline), "{seen:?}");
    assert_eq!(seen.last(), Some(&BackendEvent::OfflineNotInstalled));
    assert!(!seen.contains(&BackendEvent::GameStarted));
    assert!(!paused.load(Ordering::SeqCst));
    // The account is kept: being offline is not a rejected login.
    assert!(
        layout
            .root()
            .join(format!("accounts/{}.json", testing::PROFILE_UUID))
            .exists()
    );

    // What the user reads.
    let mut state = AppState::new(&AppSettings::default());
    for event in seen {
        state.update(Msg::Backend(event));
    }
    assert_eq!(
        state.modal(),
        Some(&Modal::Info(
            t(Lang::Pl, Str::OfflineNotInstalled).to_string()
        ))
    );
    // A network failure of the sign-in still says the game needs the internet (a Play without a cached profile); one
    // of another service names it and never blames Microsoft (review 1.0 #9).
    let network = |service| Failure {
        kind: ErrorKind::Network,
        auth: None,
        service,
    };
    for (lang, words) in [
        (Lang::Pl, "Gra wymaga internetu"),
        (Lang::En, "The game needs the internet"),
    ] {
        let (text, _) = i18n::failure_text(lang, &network(Some(pgl_core::Service::SignIn)));
        assert!(text.contains(words), "{text}");
        for other in [None, Some(pgl_core::Service::Modrinth)] {
            let (text, _) = i18n::failure_text(lang, &network(other));
            assert!(
                !text.contains(words) && !text.contains("Microsoft"),
                "{text}"
            );
        }
    }
    let (text, _) = i18n::failure_text(Lang::Pl, &network(Some(pgl_core::Service::Modrinth)));
    assert!(text.starts_with("Serwer Modrinth nie odpowiada"), "{text}");
}

/// alpha8: a LAN Play (host or guest) never goes offline: with the sign-in servers out of reach it fails as a network
/// error, and no offline session, game or server starts (our server checks every player with the session server).
#[tokio::test(flavor = "multi_thread")]
async fn a_lan_play_never_goes_offline() {
    for cmd in [
        Cmd::PlayLan {
            instance: DEFAULT_INSTANCE.into(),
            world: "Swiat".into(),
        },
        Cmd::JoinLan {
            instance: DEFAULT_INSTANCE.into(),
            address: "192.168.1.5:25601".into(),
        },
    ] {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path().join("data"));
        std::fs::create_dir_all(layout.root()).unwrap();
        std::fs::write(layout.config_file(), "client_id = \"cid\"\n").unwrap();
        testing::save_account(&layout, "Steve", testing::PROFILE_UUID, testing::MS_REFRESH);
        let paused = Arc::new(AtomicBool::new(false));
        let (backend, events) = CoreBackend::start_with(
            ctx_for(&layout, "http://127.0.0.1:1"),
            host(),
            paused.clone(),
            opts(),
        );
        backend.send(cmd.clone());
        let seen = until(&events, ends_offline).await;
        assert!(!seen.contains(&BackendEvent::Offline), "{cmd:?}: {seen:?}");
        assert!(
            matches!(seen.last(), Some(BackendEvent::Failed(Origin::Play, f)) if f.kind == ErrorKind::Network),
            "{cmd:?}: {seen:?}"
        );
        assert!(!seen.contains(&BackendEvent::GameStarted));
        assert!(!layout.root().join("instances/main/server").exists());
    }
}

/// Review 1.0 F1: narrow offline play only when the sign-in servers cannot be reached. The sign-in answers and a
/// download host is down (a Modrinth 503, here every download answers 503): the Play fails as that network error,
/// and never goes offline (Microsoft is asked, and answers).
#[tokio::test(flavor = "multi_thread")]
async fn a_download_outage_with_the_sign_in_up_offers_no_offline_play() {
    let rig = Rig::new(true).await;
    testing::save_account(
        &rig.layout,
        "Steve",
        testing::PROFILE_UUID,
        testing::MS_REFRESH,
    );
    testing::mount_refresh(
        &rig.server,
        "",
        testing::ms_tokens(testing::MS_ACCESS_ROTATED, testing::MS_REFRESH_ROTATED),
    )
    .await;
    testing::mount_chain(&rig.server, "Steve").await;
    // Every other request: 503, as a download host that is down (the sign-in's own mocks come first).
    wiremock::Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(503))
        .with_priority(u8::MAX)
        .mount(&rig.server)
        .await;
    {
        let cmd = Cmd::play(DEFAULT_INSTANCE);
        let signed_in = rig.requests(testing::LOGIN_WITH_XBOX_PATH).await;
        rig.backend.send(cmd.clone());
        let seen = rig.until(ends_offline).await;
        assert!(
            matches!(seen.last(), Some(BackendEvent::Failed(Origin::Play, f)) if f.kind == ErrorKind::Network),
            "{cmd:?}: {seen:?}"
        );
        assert!(!seen.contains(&BackendEvent::Offline), "{cmd:?}: {seen:?}");
        assert!(
            !seen.contains(&BackendEvent::GameStarted),
            "{cmd:?}: {seen:?}"
        );
        assert_eq!(
            rig.requests(testing::LOGIN_WITH_XBOX_PATH).await,
            signed_in + 1,
            "{cmd:?}: Microsoft is asked"
        );
    }
    assert!(!rig.launcher_log().contains("offline play"));
}

fn ends_offline(e: &BackendEvent) -> bool {
    matches!(
        e,
        BackendEvent::OfflineNotInstalled | BackendEvent::Failed(..)
    )
}

/// "Last played" is read off the newest game log: its own time (the game writes it until it
/// exits), whole days back, and only the default instance's logs count.
#[test]
fn last_played_comes_from_the_newest_game_log() {
    use super::core::days_since_last_game;
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join("logs");
    let now = std::time::SystemTime::now();
    let day = Duration::from_secs(86_400);
    assert_eq!(
        days_since_last_game(&logs, "main", now),
        None,
        "no folder yet"
    );
    std::fs::create_dir_all(&logs).unwrap();
    let touch = |name: &str, age: Duration| {
        let file = std::fs::File::create(logs.join(name)).unwrap();
        file.set_modified(now - age).unwrap();
    };
    // Not game logs: the launcher's own, the hand-over probe's, another instance's.
    touch("launcher.log", Duration::ZERO);
    touch("handover-1.log", Duration::ZERO);
    touch("other-20261101-120000.log", Duration::ZERO);
    assert_eq!(days_since_last_game(&logs, "main", now), None);

    touch(
        "main-20261101-120000.log",
        day * 9 + Duration::from_secs(60),
    );
    assert_eq!(days_since_last_game(&logs, "main", now), Some(9));
    touch("main-20261109-120000.log", day + Duration::from_secs(60));
    assert_eq!(
        days_since_last_game(&logs, "main", now),
        Some(1),
        "the newest counts"
    );
    touch("main-20261110-120000.log", day - Duration::from_secs(60));
    assert_eq!(days_since_last_game(&logs, "main", now), Some(0));
    // An instance whose id starts with another's never reads that one's logs, nor the other way.
    touch("main-2-20261110-120000.log", Duration::ZERO);
    touch("vanilla-plus-20261110-120000.log", Duration::ZERO);
    assert_eq!(days_since_last_game(&logs, "vanilla", now), None);
    assert_eq!(days_since_last_game(&logs, "vanilla-plus", now), Some(0));
    assert!(super::is_game_log_of(
        "main-2-20261110-120000.log",
        "main-2"
    ));
    assert!(!super::is_game_log_of("main-2-20261110-120000.log", "main"));
    assert!(!super::is_game_log_of("main-20261110-12000.log", "main"));
    // A clock that was set back does not make the game "played in the future".
    assert_eq!(days_since_last_game(&logs, "main", now - day * 30), Some(0));
}

#[cfg(unix)]
#[test]
fn game_log_name_is_never_reused() {
    // Core names the log by the second and refuses an existing file: a game that exits at
    // once and is started again in the same second must still get a log.
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    let now = std::time::SystemTime::now();
    let first = super::core::fresh_game_log(&layout, DEFAULT_INSTANCE, now).unwrap();
    assert_eq!(
        first,
        pgl_core::launch::log_path(&layout, DEFAULT_INSTANCE, now).unwrap()
    );
    std::fs::create_dir_all(layout.logs()).unwrap();
    std::fs::write(&first, "").unwrap();
    let second = super::core::fresh_game_log(&layout, DEFAULT_INSTANCE, now).unwrap();
    assert_ne!(second, first);
    assert!(!second.exists());
    // A dangling symlink at the name counts as taken too.
    std::os::unix::fs::symlink("/nonexistent", &second).unwrap();
    let third = super::core::fresh_game_log(&layout, DEFAULT_INSTANCE, now).unwrap();
    assert!(third != first && third != second, "{third:?}");
}

/// A start leaves the ten newest logs of the game's earlier runs (the viewer shows three): nothing else in `logs/`
/// goes, no crash file, no other game's log, not the launcher's own.
#[test]
fn old_run_logs_of_a_game_go_when_it_starts() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    let logs = layout.logs();
    std::fs::create_dir_all(&logs).unwrap();
    let now = std::time::SystemTime::now();
    let put = |name: &str, age: u64| {
        let f = std::fs::File::create(logs.join(name)).unwrap();
        f.set_modified(now - Duration::from_secs(age)).unwrap();
    };
    for i in 0..15 {
        put(&format!("main-202611{:02}-120000.log", 30 - i), i * 60);
    }
    let others = [
        "main-jvm-crash-20200101-120000.txt",
        "main-gracz2-20200101-120000.log",
        "main2-20200101-120000.log",
        "launcher.log",
        "diagnostics-1.txt",
    ];
    for name in others {
        put(name, 1_000_000);
    }
    let new = super::core::fresh_game_log(&layout, "main", now).unwrap();
    assert!(!new.exists());
    let mut left: Vec<String> = std::fs::read_dir(&logs)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| super::is_game_log_of(n, "main"))
        .collect();
    left.sort();
    let want: Vec<String> = (0..10)
        .rev()
        .map(|i| format!("main-202611{:02}-120000.log", 30 - i))
        .collect();
    assert_eq!(left, want);
    for name in others {
        assert!(logs.join(name).exists(), "{name}");
    }
}

/// Home's Play starts the favourite while it exists, else the one played last, else the default.
#[test]
fn the_play_target_is_the_favourite_then_the_last_played_then_the_default() {
    use super::play_target;
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    assert_eq!(play_target(&layout, None), DEFAULT_INSTANCE);
    for id in [DEFAULT_INSTANCE, "wydajnosc", "shadery"] {
        instance::create(&layout, &InstanceConfig::new(id, "26.3")).unwrap();
    }
    assert_eq!(
        play_target(&layout, None),
        DEFAULT_INSTANCE,
        "nothing played"
    );
    std::fs::create_dir_all(layout.logs()).unwrap();
    let now = std::time::SystemTime::now();
    let played = |id: &str, ago: u64| {
        let f =
            std::fs::File::create(layout.logs().join(format!("{id}-20261126-100000.log"))).unwrap();
        // After the instances were made (an older log is not theirs): `ago` before an hour on.
        f.set_modified(now + Duration::from_secs(3600 - ago))
            .unwrap();
    };
    played("main", 300);
    played("shadery", 60);
    assert_eq!(play_target(&layout, None), "shadery", "the last played");
    assert_eq!(
        play_target(&layout, Some("wydajnosc")),
        "wydajnosc",
        "the favourite"
    );
    // A favourite that was removed counts for nothing.
    assert_eq!(play_target(&layout, Some("usunieta")), "shadery");
    // A played instance that was removed neither.
    played("usunieta", 0);
    assert_eq!(play_target(&layout, None), "shadery");
    // Once `main` is removed, nothing played: the first game there is, never `main` again.
    let other = tempfile::tempdir().unwrap();
    let fresh = Layout::new(other.path());
    for id in [DEFAULT_INSTANCE, "wydajnosc", "shadery"] {
        instance::create(&fresh, &InstanceConfig::new(id, "26.3")).unwrap();
    }
    instance::remove(&fresh, DEFAULT_INSTANCE).unwrap();
    assert_eq!(play_target(&fresh, None), "shadery");
    assert_eq!(play_target(&fresh, Some(DEFAULT_INSTANCE)), "shadery");
    // From launcher.toml: a favourite that is not an instance (a removal that failed half-way)
    // is taken out of the file; one that is stays.
    use crate::settings::AppSettings;
    let with = |fav: &str| AppSettings {
        favourite: Some(fav.into()),
        ..AppSettings::default()
    };
    with("usunieta").save(&layout).unwrap();
    assert_eq!(super::play_target_saved(&layout), "shadery");
    assert_eq!(AppSettings::load(&layout).favourite, None);
    with("wydajnosc").save(&layout).unwrap();
    assert_eq!(super::play_target_saved(&layout), "wydajnosc");
    assert_eq!(
        AppSettings::load(&layout).favourite.as_deref(),
        Some("wydajnosc")
    );
}

/// „Wsparcie VR” off: Home's Play never starts a VR game (it is shown nowhere), not even the one played last or the
/// favourite; on, it is a game like any other.
#[test]
fn home_never_plays_a_hidden_vr_game() {
    use super::play_target;
    use pgl_core::instance::create;
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    for (name, pack) in [("shadery", "shadery"), ("vr", "vr")] {
        let mut cfg = InstanceConfig::new(name, "26.3");
        cfg.pack = Some(pack.into());
        create(&layout, &cfg).unwrap();
    }
    // Both played, the VR game last (as the other test: a log after the instances were made).
    std::fs::create_dir_all(layout.logs()).unwrap();
    let now = std::time::SystemTime::now();
    for (name, ago) in [("shadery", 300), ("vr", 60)] {
        let f = std::fs::File::create(layout.logs().join(format!("{name}-20261213-100000.log")))
            .unwrap();
        f.set_modified(now + Duration::from_secs(3600 - ago))
            .unwrap();
    }
    assert_eq!(play_target(&layout, None), "shadery");
    assert_eq!(play_target(&layout, Some("vr")), "shadery");
    let mut s = crate::settings::AppSettings::load(&layout);
    s.vr = true;
    s.save(&layout).unwrap();
    assert_eq!(play_target(&layout, None), "vr");
    assert_eq!(play_target(&layout, Some("shadery")), "shadery");
}

// ---- one job at a time, quitting ----

#[tokio::test(flavor = "multi_thread")]
async fn a_job_of_another_kind_is_reported_ignored() {
    let rig = Rig::new(true).await;
    assert!(!rig.backend.game_running());
    rig.start_patient_game().await;
    assert!(rig.backend.game_running());

    rig.backend.send(Cmd::Repair);
    assert_eq!(rig.next().await, BackendEvent::Ignored(JobKind::Repair));
    // A second press of Play is the same job: dropped without a word.
    rig.backend.send(Cmd::play(DEFAULT_INSTANCE));
    rig.backend.send(Cmd::UpdateJava);
    assert_eq!(rig.next().await, BackendEvent::Ignored(JobKind::UpdateJava));
    rig.backend.send(Cmd::HandoverProbe);
    assert_eq!(
        rig.next().await,
        BackendEvent::Ignored(JobKind::HandoverProbe)
    );
    assert!(rig.launcher_log().contains("Repair: ignored"));
}

#[tokio::test(flavor = "multi_thread")]
async fn shutdown_asks_the_game_to_close_then_frees_the_folder() {
    let rig = Rig::new(true).await;
    let pid = rig.start_patient_game().await;
    assert!(rig.backend.game_running());
    assert!(rig.paused.load(Ordering::SeqCst));
    assert!(matches!(rig.layout.lock(), Err(pgl_core::Error::Locked(_))));

    let started = Instant::now();
    rig.backend.shutdown();
    let took = started.elapsed();
    // Asked, not killed: the game's own handler ran and it left by itself, at once. (Windows: the fake game has
    // no window to ask, so it is ended at the grace; a real game's close on the ask is the split run's proof.)
    if cfg!(unix) {
        assert!(took < Duration::from_secs(8), "{took:?}");
        assert_eq!(
            std::fs::read_to_string(rig.game_dir().join("asked")).unwrap(),
            "asked\n"
        );
    } else {
        assert!(
            took < pgl_core::launch::STOP_GRACE + Duration::from_secs(8),
            "{took:?}"
        );
    }
    // No child is left, the input is open, the folder is free.
    assert!(!alive(&pid));
    assert!(!rig.backend.game_running());
    assert!(!rig.paused.load(Ordering::SeqCst));
    rig.layout.lock().expect("the lock is free after shutdown");

    // The exit was still reported, and then the channel closed with the thread.
    let mut rest = Vec::new();
    while let Ok(Ok(e)) = tokio::time::timeout(WAIT, rig.events.recv()).await {
        rest.push(e);
    }
    assert!(rig.events.is_closed(), "{rest:?}");
    // Unix: the game's own handler left with 0. Windows: the windowless fake game was ended at the grace.
    let want = if cfg!(unix) { Some(0) } else { Some(1) };
    assert!(
        rest.iter()
            .any(|e| matches!(e, BackendEvent::GameExited { code, .. } if *code == want)),
        "{rest:?}"
    );
    // Later commands and a second shutdown do nothing.
    rig.backend.send(Cmd::Refresh);
    rig.backend.shutdown();
}

#[tokio::test(flavor = "multi_thread")]
async fn shutdown_does_not_wait_for_a_login_or_a_download() {
    let rig = Rig::new(true).await;
    // A login that keeps polling.
    testing::mount_device_code(&rig.server, 900).await;
    testing::mount_device_poll(&rig.server, testing::authorization_pending()).await;
    // An install whose client jar takes a minute to arrive (mounted first, so it wins over
    // the world's own answer), and that says when it was asked for.
    let (slow, mut asked) =
        testing::announcing(ResponseTemplate::new(200).set_delay(Duration::from_secs(60)));
    wiremock::Mock::given(wiremock::matchers::path("/client.jar"))
        .respond_with(slow)
        .mount(&rig.server)
        .await;
    testing::serve(&rig.server, Faults::default()).await;
    testing::serve_loaders(&rig.server).await;

    rig.backend.send(Cmd::StartLogin);
    rig.until(|e| matches!(e, BackendEvent::DeviceCode { .. }))
        .await;
    rig.backend.send(Cmd::Refresh);
    rig.until(|e| matches!(e, BackendEvent::Instance(..))).await;
    rig.backend.send(Cmd::Repair);
    tokio::time::timeout(WAIT, asked.recv())
        .await
        .expect("the repair never asked for the client jar");

    let started = Instant::now();
    rig.backend.shutdown();
    let took = started.elapsed();
    assert!(took < Duration::from_secs(5), "{took:?}");
    rig.layout.lock().expect("the lock is free after shutdown");
    // The interrupted install left no install record behind.
    assert!(
        instance::installed(&rig.layout, DEFAULT_INSTANCE)
            .unwrap()
            .is_none()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn dropping_the_backend_shuts_it_down() {
    let rig = Rig::new(true).await;
    let pid = rig.start_patient_game().await;
    let Rig {
        backend,
        layout,
        _dir,
        ..
    } = rig;
    drop(backend);
    assert!(!alive(&pid));
    layout.lock().expect("the lock is free after the drop");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_panicking_task_is_reported_as_a_failure() {
    let other = BackendEvent::Failed(
        Origin::Backend,
        Failure {
            kind: ErrorKind::Other,
            auth: None,
            service: None,
        },
    );
    let panicked = tokio::spawn(async { panic!("a job panics (expected in this test)") }).await;
    assert_eq!(super::panic_event(&panicked), Some(other));
    let fine = tokio::spawn(async {}).await;
    assert_eq!(super::panic_event(&fine), None);
    // An aborted task (a cancelled login) is not a failure.
    let task = tokio::spawn(std::future::pending::<()>());
    task.abort();
    assert_eq!(super::panic_event(&task.await), None);
}

// ---- instance commands ----

#[tokio::test(flavor = "multi_thread")]
async fn saves_are_applied_in_the_order_they_were_sent() {
    let rig = Rig::new(true).await;
    testing::serve_versions(&rig.server).await;
    rig.backend.send(Cmd::Refresh);
    let seen = rig.until(|e| matches!(e, BackendEvent::Instance(..))).await;
    let Some(BackendEvent::Instance(cfg, ..)) = seen.last() else {
        unreachable!()
    };
    let heaps: Vec<u32> = (0..40).map(|i| 2048 + 512 * i).collect();
    for &heap in &heaps {
        rig.backend.send(Cmd::SaveInstance(InstanceConfig {
            java_heap_mb: Some(heap),
            ..cfg.clone()
        }));
    }
    let mut saved = Vec::new();
    while saved.len() < heaps.len() {
        match rig.next().await {
            BackendEvent::Instance(c, ..) => saved.push(c.java_heap_mb.unwrap()),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(saved, heaps);
    assert_eq!(
        instance::load(&rig.layout, DEFAULT_INSTANCE)
            .unwrap()
            .java_heap_mb,
        heaps.last().copied()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn save_update_java_and_repair_run_core_calls() {
    let rig = Rig::new(true).await;
    rig.ready_to_play(GAME).await;
    rig.backend.send(Cmd::Refresh);
    let seen = rig.until(|e| matches!(e, BackendEvent::Instance(..))).await;
    let Some(BackendEvent::Instance(cfg, ..)) = seen.last() else {
        unreachable!()
    };

    // Nothing installed yet: no Java to update.
    rig.backend.send(Cmd::UpdateJava);
    let seen = rig
        .until(|e| matches!(e, BackendEvent::JavaUpdated(_)) || is_failed(e))
        .await;
    assert_eq!(seen.last(), Some(&BackendEvent::JavaUpdated(false)));

    let tuned = InstanceConfig {
        java_heap_mb: Some(4096),
        ..cfg.clone()
    };
    rig.backend.send(Cmd::SaveInstance(tuned.clone()));
    assert_eq!(
        rig.next().await,
        BackendEvent::Instance(tuned.clone(), host(), None)
    );
    assert_eq!(
        instance::load(&rig.layout, DEFAULT_INSTANCE).unwrap(),
        tuned
    );

    // An invalid config is refused by core and changes nothing.
    rig.backend.send(Cmd::SaveInstance(InstanceConfig {
        java_heap_mb: Some(1),
        ..tuned.clone()
    }));
    assert_eq!(
        rig.next().await,
        BackendEvent::Failed(
            Origin::SaveInstance,
            Failure {
                kind: ErrorKind::LocalConfig,
                auth: None,
                service: None,
            }
        )
    );
    assert_eq!(
        instance::load(&rig.layout, DEFAULT_INSTANCE).unwrap(),
        tuned
    );

    // Repair installs everything (no account needed) and reports the runtime in use.
    rig.backend.send(Cmd::Repair);
    let seen = rig
        .until(|e| *e == BackendEvent::Repaired || is_failed(e))
        .await;
    assert_eq!(seen.last(), Some(&BackendEvent::Repaired));
    assert!(
        seen.iter()
            .any(|e| matches!(e, BackendEvent::Progress(p) if p.phase == Phase::Libraries)),
        "{seen:?}"
    );
    let after = rig.until(|e| matches!(e, BackendEvent::Instance(..))).await;
    assert!(
        after.contains(&BackendEvent::Home(JavaTile::Ready {
            version: "26.3".into()
        })),
        "{after:?}"
    );
    let Some(BackendEvent::Instance(_, _, Some(java))) = after.last() else {
        panic!("an installed instance names its Java: {after:?}");
    };
    assert!(java.major_version > 0);

    // Up to date: nothing changes, and the progress is the Java kind.
    rig.backend.send(Cmd::UpdateJava);
    let seen = rig
        .until(|e| matches!(e, BackendEvent::JavaUpdated(_)) || is_failed(e))
        .await;
    assert_eq!(seen.last(), Some(&BackendEvent::JavaUpdated(false)));
    assert!(
        !seen.iter().any(|e| matches!(e, BackendEvent::Progress(_))),
        "{seen:?}"
    );
}

/// Zaawansowane's "Przywróć domyślne" for the game's versions: the latest release with the
/// latest stable Fabric again; the tuning stays when the settings can be read, and settings
/// nobody can read are replaced by a fresh instance's.
#[tokio::test(flavor = "multi_thread")]
async fn restoring_the_versions_keeps_the_tuning_and_mends_unreadable_settings() {
    let rig = Rig::new(true).await;
    rig.ready_to_play(GAME).await;
    rig.backend.send(Cmd::Refresh);
    let seen = rig.until(|e| matches!(e, BackendEvent::Instance(..))).await;
    let Some(BackendEvent::Instance(defaults, ..)) = seen.last().cloned() else {
        unreachable!()
    };
    assert_eq!(defaults.fabric_loader.as_deref(), Some("0.20.1"));

    // Another loader and more memory, as set by hand.
    let tuned = InstanceConfig {
        fabric_loader: Some("0.20.0".into()),
        java_heap_mb: Some(4096),
        ..defaults.clone()
    };
    instance::save(&rig.layout, &tuned).unwrap();
    rig.backend.send(Cmd::RestoreVersions);
    let seen = rig
        .until(|e| matches!(e, BackendEvent::Instance(..)) || is_failed(e))
        .await;
    assert!(seen.contains(&BackendEvent::VersionsRestored), "{seen:?}");
    assert!(
        seen.iter().any(|e| matches!(e, BackendEvent::Home(_))),
        "the tile is told too: {seen:?}"
    );
    let restored = InstanceConfig {
        java_heap_mb: Some(4096),
        ..defaults.clone()
    };
    assert_eq!(
        seen.last(),
        Some(&BackendEvent::Instance(restored.clone(), host(), None))
    );
    assert_eq!(
        instance::load(&rig.layout, DEFAULT_INSTANCE).unwrap(),
        restored
    );

    // Settings that cannot be read at all (the "settings are invalid" message sends the
    // player to the same button).
    let file = rig
        .layout
        .instance(DEFAULT_INSTANCE)
        .unwrap()
        .join("instance.toml");
    std::fs::write(&file, "this is no instance\n").unwrap();
    assert!(instance::load(&rig.layout, DEFAULT_INSTANCE).is_err());
    rig.backend.send(Cmd::RestoreVersions);
    let seen = rig
        .until(|e| matches!(e, BackendEvent::Instance(..)) || is_failed(e))
        .await;
    assert_eq!(
        seen.last(),
        Some(&BackendEvent::Instance(defaults.clone(), host(), None)),
        "{seen:?}"
    );
    assert_eq!(
        instance::load(&rig.layout, DEFAULT_INSTANCE).unwrap(),
        defaults
    );

    // No settings file at all: made as on a first start.
    std::fs::remove_file(&file).unwrap();
    rig.backend.send(Cmd::RestoreVersions);
    let seen = rig
        .until(|e| matches!(e, BackendEvent::Instance(..)) || is_failed(e))
        .await;
    assert!(seen.contains(&BackendEvent::VersionsRestored), "{seen:?}");
    assert_eq!(
        instance::load(&rig.layout, DEFAULT_INSTANCE).unwrap(),
        defaults
    );
}

/// A save sent while the versions' reset runs waits for it and is written after it: it
/// brings its tuning and never the versions it was made from, which the reset has just
/// replaced.
#[tokio::test(flavor = "multi_thread")]
async fn a_save_sent_during_a_versions_reset_keeps_the_new_versions() {
    use wiremock::matchers::{method, path};

    const LOADERS: &str = "/v2/versions/loader/26.3";
    let rig = Rig::new(true).await;
    rig.ready_to_play(GAME).await;
    rig.backend.send(Cmd::Refresh);
    let seen = rig.until(|e| matches!(e, BackendEvent::Instance(..))).await;
    let Some(BackendEvent::Instance(defaults, ..)) = seen.last().cloned() else {
        unreachable!()
    };
    // Another loader, as set by hand: what the UI holds while the reset runs.
    let old = InstanceConfig {
        fabric_loader: Some("0.20.0".into()),
        ..defaults.clone()
    };
    instance::save(&rig.layout, &old).unwrap();

    // The loader list answers slowly from now on: the reset holds the files meanwhile.
    let asked = rig.requests(LOADERS).await;
    let loaders = r#"[{"loader": {"version": "0.20.1", "stable": true}},
        {"loader": {"version": "0.20.0", "stable": true}}]"#;
    wiremock::Mock::given(method("GET"))
        .and(path(LOADERS))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(loaders)
                .set_delay(Duration::from_millis(600)),
        )
        .with_priority(1)
        .mount(&rig.server)
        .await;
    rig.backend.send(Cmd::RestoreVersions);
    let started = Instant::now();
    while rig.requests(LOADERS).await == asked {
        assert!(
            started.elapsed() < WAIT,
            "the reset never asked for the loaders"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // Zaawansowane is left with more memory before the reset has ended.
    rig.backend.send(Cmd::SaveInstance(InstanceConfig {
        java_heap_mb: Some(4096),
        ..old.clone()
    }));

    let wanted = InstanceConfig {
        java_heap_mb: Some(4096),
        ..defaults.clone()
    };
    let seen = rig
        .until(|e| {
            matches!(e, BackendEvent::Instance(c, ..) if c.java_heap_mb == Some(4096))
                || is_failed(e)
        })
        .await;
    assert!(seen.contains(&BackendEvent::VersionsRestored), "{seen:?}");
    assert_eq!(
        seen.last(),
        Some(&BackendEvent::Instance(wanted.clone(), host(), None)),
        "{seen:?}"
    );
    assert_eq!(
        instance::load(&rig.layout, DEFAULT_INSTANCE).unwrap(),
        wanted
    );
}

/// A reset that cannot work says so as a plain failure of the reset: never "the settings are
/// invalid, choose Przywróć domyślne", which is the button that was just pressed.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_versions_reset_never_points_back_at_itself() {
    use wiremock::matchers::{method, path};

    // The version lists cannot be fetched at all.
    let rig = Rig::new(true).await;
    rig.backend.send(Cmd::RestoreVersions);
    let seen = rig.until(is_failed).await;
    let Some(BackendEvent::Failed(Origin::RestoreVersions, failure)) = seen.last() else {
        panic!("{seen:?}");
    };
    assert_ne!(failure.kind, ErrorKind::LocalConfig);
    assert!(rig.launcher_log().contains("RestoreVersions"));

    // Fabric has no stable loader for the latest release yet: core calls that a
    // configuration error.
    let rig = Rig::new(true).await;
    testing::serve(&rig.server, Faults::default()).await;
    wiremock::Mock::given(method("GET"))
        .and(path("/v2/versions/loader/26.3"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(r#"[{"loader": {"version": "0.21.0-beta.1", "stable": false}}]"#),
        )
        .mount(&rig.server)
        .await;
    rig.backend.send(Cmd::RestoreVersions);
    let seen = rig.until(is_failed).await;
    assert_eq!(
        seen.last(),
        Some(&BackendEvent::Failed(
            Origin::RestoreVersions,
            Failure {
                kind: ErrorKind::Other,
                auth: None,
                service: None,
            }
        )),
        "{seen:?}"
    );
}

#[cfg(unix)]
/// A save that really fails (the instance's folder cannot be written), after two changes
/// under Zaawansowane: "try again" sends the settings as they are now, not the first ones,
/// and the backend then saves exactly those.
#[tokio::test(flavor = "multi_thread")]
async fn retrying_a_failed_save_sends_the_latest_settings() {
    use pgl_core::os::fs::PermissionsExt as _;

    use crate::input::{Dir, NavInput};
    use crate::settings::AppSettings;
    use crate::state::{AppState, Modal, Msg, Screen, ids};

    // Root writes through a read-only folder, so the save would not fail and this proves nothing.
    if !testing::permissions_enforced() {
        return;
    }
    let rig = Rig::new(true).await;
    testing::serve_versions(&rig.server).await;
    rig.backend.send(Cmd::Refresh);
    let mut state = AppState::new(&AppSettings::default());
    for event in rig.until(|e| matches!(e, BackendEvent::Instance(..))).await {
        state.update(Msg::Backend(event));
    }
    let stored = instance::load(&rig.layout, DEFAULT_INSTANCE).unwrap();

    let folder = rig.layout.instance(DEFAULT_INSTANCE).unwrap();
    let allow = |mode: u32| {
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    allow(0o555);

    // One step more memory under Zaawansowane, then back: a save. Twice.
    let change = |state: &mut AppState| {
        state.open(Screen::Advanced);
        assert_eq!(state.focus.current(), ids::ADV_HEAP);
        state.update(Msg::Nav(NavInput::Move(Dir::Right)));
        let cmds = state.update(Msg::Nav(NavInput::Back));
        for cmd in &cmds {
            rig.backend.send(cmd.clone());
        }
        cmds
    };
    let first = change(&mut state);
    let second = change(&mut state);
    let latest = InstanceConfig {
        java_heap_mb: Some(9216),
        ..stored.clone()
    };
    assert_eq!(second, [Cmd::SaveInstance(latest.clone())]);
    assert_ne!(first, second);

    // Both fail for real, and nothing was written. Each failure is followed by the
    // settings as they are stored, so the state stops showing what was not saved.
    assert_eq!(state.instance.as_ref().map(|i| &i.0), Some(&latest));
    for _ in 0..2 {
        let event = rig.next().await;
        assert!(
            matches!(event, BackendEvent::Failed(Origin::SaveInstance, _)),
            "{event:?}\nlauncher.log:\n{}",
            rig.launcher_log()
        );
        state.update(Msg::Backend(event));
        let event = rig.next().await;
        assert_eq!(event, BackendEvent::Instance(stored.clone(), host(), None));
        state.update(Msg::Backend(event));
    }
    assert_eq!(state.instance.as_ref().map(|i| &i.0), Some(&stored));
    assert_eq!(
        instance::load(&rig.layout, DEFAULT_INSTANCE).unwrap(),
        stored
    );
    assert!(matches!(state.modal(), Some(Modal::Failure(_))));
    assert_eq!(
        state.focus.current(),
        ids::MODAL_STEP,
        "it offers to try again"
    );

    // The folder can be written again: "try again" saves the latest settings.
    allow(0o755);
    let retry = state.update(Msg::Nav(NavInput::Accept));
    assert_eq!(retry, second);
    for cmd in retry {
        rig.backend.send(cmd);
    }
    assert_eq!(
        rig.next().await,
        BackendEvent::Instance(latest.clone(), host(), None)
    );
    assert_eq!(
        instance::load(&rig.layout, DEFAULT_INSTANCE).unwrap(),
        latest
    );
}

// ---- Steam (the flow itself: `steam_tests`) ----

/// A backend whose Steam is `world`'s.
#[cfg(unix)]
fn steam_backend(
    world: &super::steam_tests::World,
) -> (CoreBackend, async_channel::Receiver<BackendEvent>) {
    CoreBackend::start_with(
        ctx_for(&world.layout, "http://127.0.0.1:9"),
        host(),
        Arc::new(AtomicBool::new(false)),
        CoreOpts {
            steam: world.env.clone(),
            ..opts()
        },
    )
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn steam_commands_reach_the_flow_and_answer() {
    let world = super::steam_tests::World::new();
    let user = world.native("11111111");
    let (backend, events) = steam_backend(&world);
    backend.send(Cmd::SteamApply { restart: false });
    let BackendEvent::Steam(SteamOutcome::Applied {
        accounts, flatpak, ..
    }) = next(&events).await
    else {
        panic!("not applied");
    };
    assert!(!flatpak);
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].report.problem, None);
    let vdf = super::steam_tests::vdf_of(&user);
    let written = std::fs::read(&vdf).unwrap();

    // Refreshing the pictures answers nothing and says what it did in the log.
    backend.send(Cmd::SteamArtworkOnly);
    let log = world.layout.logs().join("launcher.log");
    eventually("the artwork line", || {
        std::fs::read_to_string(&log).is_ok_and(|t| t.contains("artwork checked on 1 of 1"))
    })
    .await;
    silent(&events, Duration::from_millis(100)).await;
    assert_eq!(std::fs::read(&vdf).unwrap(), written);
}

#[cfg(unix)]
/// What adding ran into reaches the diagnostics report through the launcher's log: the reason,
/// with the account folders as "konto N" and the home folder as `~`. Neither an account's name
/// nor its number nor the home path is in the report; the log itself keeps the numbers.
#[tokio::test(flavor = "multi_thread")]
async fn the_diagnostics_report_gets_the_steam_lines_without_names() {
    let world = super::steam_tests::World::new();
    let good = world.native("424242421");
    let bad = world.native("535353531");
    // Both accounts are written to: the damaged one is reported, the other gets its entry.
    world.name_accounts(
        &[("424242421", "Blokowy Kuba"), ("535353531", "Ania_MC")],
        Some("535353531"),
    );
    std::fs::write(super::steam_tests::vdf_of(&bad), b"damaged").unwrap();
    let (backend, events) = steam_backend(&world);
    backend.send(Cmd::SteamApply { restart: false });
    let BackendEvent::Steam(SteamOutcome::Applied { accounts, .. }) = next(&events).await else {
        panic!("not applied");
    };
    assert_eq!(accounts.len(), 2);
    assert_eq!(accounts[1].name.as_deref(), Some("Ania_MC"));
    assert!(super::steam_tests::vdf_of(&good).exists());
    let home = world.env.home.clone().unwrap();
    let home = home.to_str().unwrap();
    let lines = crate::diag::steam_log_lines(&world.layout, Some(home));
    let report = crate::diag::report(
        |_| None,
        &crate::diag::DiagFacts {
            steam_log: lines.clone(),
            ..crate::diag::DiagFacts::default()
        },
    );
    assert!(
        lines
            .iter()
            .any(|l| l
                .contains("~/.local/share/Steam/userdata/[konto 1]: shortcuts.vdf cannot be read")),
        "{lines:?}"
    );
    for secret in ["424242421", "535353531", home] {
        assert!(!report.contains(secret), "{secret} in {report}");
    }
    let log = std::fs::read_to_string(world.layout.logs().join("launcher.log")).unwrap();
    assert!(
        log.contains("/535353531: shortcuts.vdf cannot be read"),
        "{log}"
    );
    for name in ["Kuba", "Ania_MC"] {
        assert!(!report.contains(name), "{report}");
        let log = std::fs::read_to_string(world.layout.logs().join("launcher.log")).unwrap();
        assert!(!log.contains(name), "{log}");
    }
}

#[cfg(unix)]
/// A second "add" while the first still waits for Steam to close is dropped: one answer.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_steam_apply_while_one_runs_is_dropped() {
    let world = super::steam_tests::World::new();
    world.native("11111111");
    world.steam_runs();
    world.steam_is_stubborn();
    let (backend, events) = steam_backend(&world);
    backend.send(Cmd::SteamApply { restart: true });
    backend.send(Cmd::SteamApply { restart: true });
    assert_eq!(
        next(&events).await,
        BackendEvent::Steam(SteamOutcome::ShutdownTimedOut)
    );
    silent(&events, Duration::from_millis(500)).await;
    assert_eq!(world.calls(), "shutdown\n");
    let log = std::fs::read_to_string(world.layout.logs().join("launcher.log")).unwrap();
    assert!(log.contains("SteamApply: ignored, one is running"), "{log}");
    // Free again afterwards.
    backend.send(Cmd::SteamApply { restart: false });
    assert_eq!(
        next(&events).await,
        BackendEvent::Steam(SteamOutcome::NeedsRestart)
    );
}

/// The harness's own backends have no Steam at all (`opts`).
#[tokio::test(flavor = "multi_thread")]
async fn the_test_backend_has_no_steam() {
    let rig = Rig::new(true).await;
    rig.backend.send(Cmd::SteamApply { restart: true });
    assert_eq!(rig.next().await, BackendEvent::Steam(SteamOutcome::NoSteam));
    rig.backend.send(Cmd::SteamArtworkOnly);
    eventually("the artwork line", || {
        rig.launcher_log().contains("artwork checked on 0 of 0")
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn handover_probe_runs_like_a_game() {
    let rig = Rig::new(true).await;
    rig.backend.send(Cmd::HandoverProbe);
    assert_eq!(rig.next().await, BackendEvent::GameStarted);
    // `/bin/sh --handover-probe` stands in for the launcher's own binary: it exits at once.
    match rig.next().await {
        BackendEvent::GameExited { code, log } => {
            assert!(code.is_some());
            assert!(log.starts_with(rig.layout.logs()), "{log:?}");
        }
        other => panic!("{other:?}"),
    }
    assert!(!rig.paused.load(Ordering::SeqCst));
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_are_written_to_the_data_folder() {
    use crate::i18n::Lang;
    use crate::settings::AppSettings;
    let rig = Rig::new(true).await;
    let settings = AppSettings {
        lang: Lang::En,
        steam_setup_done: true,
        steam_added: true,
        favourite: None,
        ..Default::default()
    };
    rig.backend.send(Cmd::SaveSettings(settings.clone()));
    let layout = rig.layout.clone();
    eventually("settings saved", move || {
        AppSettings::load(&layout) == settings
    })
    .await;
    // Saving answers nothing when it worked.
    silent(&rig.events, Duration::from_millis(100)).await;
}

/// The job slot is free before a job's last event goes out: whatever is sent in answer to
/// "the game exited" or "it failed" is taken. (It used to be freed a moment later, and a
/// command sent in that moment was dropped without a word, or answered `Ignored`.)
#[tokio::test(flavor = "multi_thread")]
async fn a_job_sent_right_behind_a_jobs_last_event_is_taken() {
    let rig = Rig::new(true).await;
    let ended = |e: &BackendEvent| {
        matches!(
            e,
            BackendEvent::GameExited { .. } | BackendEvent::Ignored(_)
        ) || is_failed(e)
    };
    // The same kind again, the instant the last one ended: a repeat of a running job would
    // be dropped silently, so a slot freed late shows as a timeout here.
    for round in 0..25 {
        rig.backend.send(Cmd::HandoverProbe);
        let seen = rig.until(ended).await;
        assert!(
            matches!(
                seen[..],
                [BackendEvent::GameStarted, BackendEvent::GameExited { .. }]
            ),
            "round {round}: {seen:?}"
        );
    }
    // Another kind, right behind a failure and right behind a game: never `Ignored`.
    for round in 0..25 {
        rig.backend.send(Cmd::Repair);
        let seen = rig
            .until(|e| is_failed(e) || matches!(e, BackendEvent::Ignored(_)))
            .await;
        assert!(
            matches!(seen.last(), Some(BackendEvent::Failed(Origin::Repair, _))),
            "round {round}: nothing is installed, so the repair fails: {seen:?}"
        );
        rig.backend.send(Cmd::HandoverProbe);
        let seen = rig.until(ended).await;
        assert!(
            matches!(seen.last(), Some(BackendEvent::GameExited { .. })),
            "round {round}: {seen:?}"
        );
    }
    assert!(
        !rig.launcher_log().contains("ignored"),
        "{}",
        rig.launcher_log()
    );
}

// ---- the rule the app must keep ----

#[test]
fn app_has_no_sign_in_sequencing() {
    // The order of refresh, save and verify is core's (`session`). `crates/pgl-app/clippy.toml`
    // forbids the calls by path; this scan also catches a re-export or a renamed import.
    let src = include_str!("core.rs");
    for banned in [
        ".refresh(",
        "minecraft_session(",
        "StoredAccount {",
        ".save(",
    ] {
        assert!(!src.contains(banned), "core.rs contains `{banned}`");
    }
    assert!(!src.contains("#[cfg(test)]"), "core.rs holds no tests");
}

mod own_options {
    use pgl_core::launch::{Arg, LaunchPlan};
    use pgl_core::secret::Secret;

    /// The log names the wrapper and the variables (by name), never a value or the token.
    #[test]
    fn the_log_line_names_the_wrapper_and_variables_never_a_value() {
        let plain = |s: &str| Arg::Plain(s.into());
        let plan = LaunchPlan {
            program: "/usr/bin/gamemoderun".into(),
            args: vec![
                plain("/usr/bin/prime-run"),
                plain("/rt/bin/java"),
                plain("-Xmx4096M"),
                plain("-XX:+UseZGC"),
                Arg::Secret(Secret::new("tok-123".to_string())),
            ],
            cwd: "/g".into(),
            warnings: Vec::new(),
            env: Vec::new(),
            redact: Vec::new(),
            user_env: vec![("SECRET_THING".into(), "value-456".into())],
        };
        let mut cfg = pgl_core::InstanceConfig::new("main", "26.3");
        cfg.extra_jvm_args = vec!["-XX:+UseZGC".into(), "-javaagent:x.jar".into()];
        cfg.wrapper = vec!["prime-run".into()];
        let line = super::super::core::own_options_line(&plan, &cfg);
        assert!(
            line.contains("/usr/bin/gamemoderun /usr/bin/prime-run /rt/bin/java"),
            "{line}"
        );
        assert!(
            line.contains("SECRET_THING") && line.contains("-XX:+UseZGC"),
            "{line}"
        );
        for hidden in ["value-456", "tok-123", "javaagent", "Xmx"] {
            assert!(!line.contains(hidden), "{hidden} in {line}");
        }
    }
}

// ---- fake and demo ----

#[test]
fn fake_backend_records_commands() {
    let fake = FakeBackend::default();
    let shared = fake.clone();
    let backend: &dyn Backend = &fake;
    backend.send(Cmd::Refresh);
    backend.send(Cmd::SteamApply { restart: true });
    assert_eq!(
        *shared.sent.borrow(),
        [Cmd::Refresh, Cmd::SteamApply { restart: true }]
    );
    assert!(!backend.game_running());
    shared.running.set(true);
    assert!(backend.game_running());
    backend.shutdown();
    assert_eq!(shared.shutdowns.get(), 1);
}

struct Demo {
    _dir: tempfile::TempDir,
    layout: Layout,
    backend: DemoBackend,
    events: async_channel::Receiver<BackendEvent>,
    paused: Arc<AtomicBool>,
}

fn demo(login_fails_after: Duration, phase: Duration) -> Demo {
    demo_with_game(login_fails_after, phase, &sh_exe().display().to_string())
}

fn demo_with_game(login_fails_after: Duration, phase: Duration, game_exe: &str) -> Demo {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path().join("data"));
    let paused = Arc::new(AtomicBool::new(false));
    let (backend, events) = DemoBackend::start_with(
        layout.clone(),
        host(),
        paused.clone(),
        DemoOpts {
            login_fails_after,
            phase,
            game_exe: PathBuf::from(game_exe),
        },
    );
    Demo {
        _dir: dir,
        layout,
        backend,
        events,
        paused,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn demo_login_shows_a_code_then_waits_for_approval() {
    let d = demo(Duration::from_millis(300), Duration::from_millis(10));
    let asked = Instant::now();
    d.backend.send(Cmd::StartLogin);
    match next(&d.events).await {
        BackendEvent::DeviceCode {
            uri,
            user_code,
            qr,
            expires_at,
        } => {
            assert_eq!(uri, DEMO_VERIFICATION_URI);
            assert_eq!(uri, "https://www.microsoft.com/link");
            assert_eq!(user_code, DEMO_USER_CODE);
            assert_eq!(user_code, "ABCD-EFGH");
            assert_eq!(qr, qr_matrix("https://www.microsoft.com/link").unwrap());
            assert!(expires_at > asked + Duration::from_secs(60));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        next(&d.events).await,
        BackendEvent::LoginFailed(Failure {
            kind: ErrorKind::AppNotApproved,
            auth: Some(AuthError::AppNotApproved),
            service: None,
        })
    );
    assert!(asked.elapsed() >= Duration::from_millis(300));

    // Cancelled: the refusal never comes.
    d.backend.send(Cmd::StartLogin);
    assert!(matches!(
        next(&d.events).await,
        BackendEvent::DeviceCode { .. }
    ));
    d.backend.send(Cmd::CancelLogin);
    silent(&d.events, Duration::from_millis(700)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn demo_play_shows_five_phases_then_the_probe() {
    let d = demo(Duration::from_secs(10), Duration::from_millis(40));
    // The demo starts signed in, so the account screen has something to show.
    d.backend.send(Cmd::Refresh);
    assert_eq!(
        next(&d.events).await,
        BackendEvent::Accounts(vec![demo_player()])
    );
    assert_eq!(
        next(&d.events).await,
        BackendEvent::Home(JavaTile::InstallNeeded)
    );
    assert!(matches!(
        next(&d.events).await,
        BackendEvent::Instance(_, _, None)
    ));

    let asked = Instant::now();
    d.backend.send(Cmd::play(DEFAULT_INSTANCE));
    let seen = until(&d.events, |e| *e == BackendEvent::GameStarted).await;
    assert!(asked.elapsed() >= Duration::from_millis(5 * 40));
    let mut phases: Vec<Phase> = seen
        .iter()
        .filter_map(|e| match e {
            BackendEvent::Progress(p) => Some(p.phase),
            _ => None,
        })
        .collect();
    phases.dedup();
    assert_eq!(
        phases,
        [
            Phase::Metadata,
            Phase::Libraries,
            Phase::Assets,
            Phase::Runtime,
            Phase::Finishing
        ]
    );
    // Each phase starts at zero and ends complete.
    for phase in phases {
        let of: Vec<_> = seen
            .iter()
            .filter_map(|e| match e {
                BackendEvent::Progress(p) if p.phase == phase => Some(*p),
                _ => None,
            })
            .collect();
        assert_eq!(of[0].done, 0, "{of:?}");
        let last = of[of.len() - 1];
        assert_eq!(last.done, last.total, "{of:?}");
    }
    assert_eq!(next(&d.events).await, BackendEvent::PlayEnded);
    match next(&d.events).await {
        BackendEvent::GameExited { code, log } => {
            assert!(code.is_some());
            assert!(log.starts_with(d.layout.logs()), "{log:?}");
        }
        other => panic!("{other:?}"),
    }
    assert!(!d.paused.load(Ordering::SeqCst));
    assert!(matches!(
        next(&d.events).await,
        BackendEvent::Home(JavaTile::Ready { .. })
    ));
    assert_eq!(next(&d.events).await, BackendEvent::LastPlayed(Some(0)));
    // The demo never signs in, never installs: no account file, no instance.
    assert!(!d.layout.root().join("account.json").exists());
    assert!(!d.layout.root().join("accounts").exists());
    assert!(!d.layout.instances().exists());
}

/// A "game" that could not be started was not played: the tile does not say "today".
#[tokio::test(flavor = "multi_thread")]
async fn demo_says_played_today_only_after_a_game_that_ran() {
    let d = demo_with_game(
        Duration::from_secs(10),
        Duration::from_millis(5),
        "/nonexistent/pgl-demo-game",
    );
    d.backend.send(Cmd::play(DEFAULT_INSTANCE));
    let seen = until(&d.events, is_failed).await;
    assert!(matches!(
        seen.last(),
        Some(BackendEvent::Failed(Origin::Play, _))
    ));
    assert!(matches!(next(&d.events).await, BackendEvent::Home(_)));
    silent(&d.events, Duration::from_millis(300)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn demo_answers_every_other_command() {
    let d = demo(Duration::from_secs(10), Duration::from_millis(10));
    let cfg = InstanceConfig {
        java_heap_mb: Some(4096),
        ..InstanceConfig::new(DEFAULT_INSTANCE, "26.3")
    };
    d.backend.send(Cmd::SaveInstance(cfg.clone()));
    assert_eq!(
        next(&d.events).await,
        BackendEvent::Instance(cfg.clone(), host(), None)
    );
    d.backend.send(Cmd::Refresh);
    let seen = until(&d.events, |e| matches!(e, BackendEvent::Instance(..))).await;
    assert_eq!(
        seen.last(),
        Some(&BackendEvent::Instance(cfg, host(), None))
    );
    d.backend.send(Cmd::UpdateJava);
    assert_eq!(next(&d.events).await, BackendEvent::JavaUpdated(false));
    d.backend.send(Cmd::Repair);
    assert_eq!(next(&d.events).await, BackendEvent::Repaired);
    // Signed out: the states without an account, until the demo is started again.
    d.backend.send(Cmd::Logout);
    assert_eq!(next(&d.events).await, BackendEvent::Accounts(vec![]));
    assert_eq!(
        next(&d.events).await,
        BackendEvent::Home(JavaTile::NeedsLogin)
    );
    d.backend.send(Cmd::play(DEFAULT_INSTANCE));
    assert_eq!(next(&d.events).await, BackendEvent::Accounts(vec![]));
    assert_eq!(
        next(&d.events).await,
        BackendEvent::Home(JavaTile::NeedsLogin)
    );
    assert_eq!(
        next(&d.events).await,
        BackendEvent::LoginFailed(Failure {
            kind: ErrorKind::SignInAgain,
            auth: Some(AuthError::NotSignedIn),
            service: None,
        })
    );
    d.backend.send(Cmd::Refresh);
    assert_eq!(next(&d.events).await, BackendEvent::Accounts(vec![]));
    assert_eq!(
        next(&d.events).await,
        BackendEvent::Home(JavaTile::NeedsLogin)
    );
    assert!(matches!(next(&d.events).await, BackendEvent::Instance(..)));
    d.backend.send(Cmd::SteamApply { restart: false });
    assert_eq!(
        next(&d.events).await,
        BackendEvent::Steam(SteamOutcome::Applied {
            accounts: vec![],
            flatpak: false,
            restarted: false,
            exe: PathBuf::from(
                "/home/demo/.local/share/playergency-launcher/bin/playergency-launcher"
            ),
        })
    );
    d.backend.send(Cmd::SteamArtworkOnly);
    // A demo writes no settings either.
    d.backend
        .send(Cmd::SaveSettings(crate::settings::AppSettings {
            lang: crate::i18n::Lang::En,
            steam_setup_done: true,
            steam_added: true,
            favourite: None,
            ..Default::default()
        }));
    silent(&d.events, Duration::from_millis(200)).await;
    assert!(!d.layout.root().join(crate::settings::FILE).exists());
    assert!(!d.backend.game_running());
    d.backend.shutdown();
    d.backend.send(Cmd::Refresh);
    assert!(d.events.recv().await.is_err(), "closed after shutdown");
    assert!(!Path::new(&d.layout.root().join("instances")).exists());
}

#[test]
fn warnings_travel_as_typed_values() {
    // The UI picks its text from the value; the backend never sends core's English text.
    let e = BackendEvent::Warnings(vec![LaunchWarning::WrapperMissing]);
    assert_eq!(format!("{e:?}"), "Warnings([WrapperMissing])");
}

/// Adopted ruling F4: started from the desktop by another copy, the backend copies it to the
/// place Steam starts (the UI is not waited for, nothing is said); started by Steam, or from
/// the installed copy itself, nothing is written.
#[tokio::test(flavor = "multi_thread")]
async fn a_desktop_start_updates_the_copy_steam_starts() {
    let start = |dir: &Path, by_steam: bool, current: PathBuf| {
        let layout = Layout::new(dir.join("data"));
        std::fs::create_dir_all(layout.root()).unwrap();
        let mut steam = super::steam_tests::nowhere();
        steam.launched_by_steam = by_steam;
        steam.current_exe = current;
        let (backend, events) = CoreBackend::start_with(
            ctx_for(&layout, "http://127.0.0.1:9"),
            host(),
            Arc::new(AtomicBool::new(false)),
            CoreOpts {
                steam,
                install_self: true,
                ..opts()
            },
        );
        (layout, backend, events)
    };
    let dir = tempfile::tempdir().unwrap();
    let build = dir.path().join("playergency-launcher");
    std::fs::write(&build, b"new build").unwrap();

    // From the desktop: the new build lands in bin/, without a command.
    let (layout, backend, _events) = start(&dir.path().join("desktop"), false, build.clone());
    let bin = layout.bin_path();
    eventually("the build is copied", || {
        std::fs::read(&bin).is_ok_and(|b| b == b"new build")
    })
    .await;
    backend.shutdown();

    // Started by Steam: nothing is copied.
    let (layout, backend, events) = start(&dir.path().join("steam"), true, build.clone());
    backend.send(Cmd::Refresh);
    next(&events).await;
    backend.shutdown();
    assert!(!layout.bin_path().exists());

    // Over the updater's own install (install.toml): never, whichever is newer (selfinstall's test has both).
    let managed = dir.path().join("managed");
    let bin = Layout::new(managed.join("data")).bin_path();
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(&bin, b"the updater's").unwrap();
    std::fs::write(bin.with_file_name("install.toml"), "kind = \"own\"\n").unwrap();
    let (_, backend, events) = start(&managed, false, build.clone());
    backend.send(Cmd::Refresh);
    next(&events).await;
    backend.shutdown();
    assert_eq!(std::fs::read(&bin).unwrap(), b"the updater's");

    // Started from the installed copy itself: it is left as it is.
    let root = dir.path().join("installed");
    let installed = Layout::new(root.join("data")).bin_path();
    std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
    std::fs::write(&installed, b"old build").unwrap();
    let (_, backend, events) = start(&root, false, installed.clone());
    backend.send(Cmd::Refresh);
    next(&events).await;
    backend.shutdown();
    assert_eq!(std::fs::read(&installed).unwrap(), b"old build");
}

/// Final review I2: a save sent right before the shutdown (the window closed from
/// Zaawansowane, or a signal) is written before the backend ends, also while a job held the
/// files: the job is stopped first, then the queued save is applied.
#[tokio::test(flavor = "multi_thread")]
async fn a_save_sent_before_the_shutdown_is_written() {
    use wiremock::matchers::{method, path};

    let rig = Rig::new(true).await;
    rig.ready_to_play(GAME).await;
    rig.backend.send(Cmd::Refresh);
    let seen = rig.until(|e| matches!(e, BackendEvent::Instance(..))).await;
    let Some(BackendEvent::Instance(defaults, ..)) = seen.last().cloned() else {
        unreachable!()
    };
    let tuned = |heap| InstanceConfig {
        java_heap_mb: Some(heap),
        ..defaults.clone()
    };

    // Nothing running: sent and shut down at once.
    rig.backend.send(Cmd::SaveInstance(tuned(4096)));
    rig.backend.shutdown();
    assert_eq!(
        instance::load(&rig.layout, DEFAULT_INSTANCE).unwrap(),
        tuned(4096)
    );

    // A versions' reset waits for a slow answer and holds the files meanwhile.
    const LOADERS: &str = "/v2/versions/loader/26.3";
    let Rig {
        _dir,
        server,
        layout,
        ..
    } = rig;
    let rig = Rig::start(_dir, layout, server);
    wiremock::Mock::given(method("GET"))
        .and(path(LOADERS))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(30)))
        .with_priority(1)
        .mount(&rig.server)
        .await;
    let asked = rig.requests(LOADERS).await;
    rig.backend.send(Cmd::RestoreVersions);
    eventually_async(&rig, LOADERS, asked).await;
    rig.backend.send(Cmd::SaveInstance(tuned(6144)));
    let started = Instant::now();
    rig.backend.shutdown();
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(
        instance::load(&rig.layout, DEFAULT_INSTANCE).unwrap(),
        tuned(6144)
    );
}

/// Waits until the mock server has had more requests for `path` than `before`.
async fn eventually_async(rig: &Rig, path: &str, before: usize) {
    let started = Instant::now();
    while rig.requests(path).await == before {
        assert!(started.elapsed() < WAIT, "never asked for {path}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Final review minor: what the start could not set up (a „Polecenie startowe” the launcher refuses, written by hand)
/// is told after the game, when the launcher has the screen again, not under the game. A file that still asks for
/// gamescope (an older launcher's setting) starts without it and without a word, and is not rewritten.
#[tokio::test(flavor = "multi_thread")]
async fn launch_warnings_come_after_the_game() {
    let rig = Rig::new(true).await;
    rig.ready_to_play(GAME).await;
    rig.backend.send(Cmd::Refresh);
    let seen = rig.until(|e| matches!(e, BackendEvent::Instance(..))).await;
    let Some(BackendEvent::Instance(mut cfg, ..)) = seen.last().cloned() else {
        unreachable!()
    };
    cfg.gamescope.enabled = true;
    cfg.wrapper = vec!["pgl-no-such-wrapper".into()];
    instance::save(&rig.layout, &cfg).unwrap();
    rig.backend.send(Cmd::play(DEFAULT_INSTANCE));
    let seen = rig
        .until(|e| matches!(e, BackendEvent::Warnings(_)) || is_failed(e))
        .await;
    let exited = seen
        .iter()
        .position(|e| matches!(e, BackendEvent::GameExited { .. }))
        .unwrap_or_else(|| panic!("{seen:?}"));
    assert_eq!(seen.len(), exited + 2, "{seen:?}");
    assert_eq!(
        seen.last(),
        Some(&BackendEvent::Warnings(vec![LaunchWarning::OptionLeftOut]))
    );
    assert!(
        instance::load(&rig.layout, DEFAULT_INSTANCE)
            .unwrap()
            .gamescope
            .enabled,
        "the file keeps what it said"
    );
}

/// Play's sign-in brings the profile's skin, and its picture is fetched beside the
/// game, never before it: with a slow texture server the game starts first, the cache is
/// written afterwards and `SkinChanged` tells Home and Skórka.
#[tokio::test(flavor = "multi_thread")]
async fn plays_sign_in_refreshes_the_skin_without_delaying_the_game() {
    use wiremock::Mock;
    use wiremock::matchers::{method, path};
    let rig = Rig::new(true).await;
    let picture = crate::library::skins::encode(&crate::library::SkinTexture::blank()).unwrap();
    Mock::given(method("GET"))
        .and(path("/minecraft/profile"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": testing::PROFILE_UUID, "name": "Steve",
            "skins": [{"state": "ACTIVE", "variant": "SLIM",
                       "url": format!("{}/texture/slow", rig.server.uri())}],
        })))
        .with_priority(1)
        .mount(&rig.server)
        .await;
    Mock::given(method("GET"))
        .and(path("/texture/slow"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_bytes(picture.clone())
                .set_delay(Duration::from_secs(3)),
        )
        .mount(&rig.server)
        .await;
    rig.ready_to_play(PATIENT_GAME).await;
    let cache =
        crate::library::skins::profile_dir(&rig.layout.root().join("skin"), testing::PROFILE_UUID)
            .unwrap();

    rig.backend.send(Cmd::play(DEFAULT_INSTANCE));
    let started = Instant::now();
    let before = rig
        .until(|e| *e == BackendEvent::GameStarted || is_failed(e))
        .await;
    assert_eq!(
        before.last(),
        Some(&BackendEvent::GameStarted),
        "{before:?}"
    );
    assert!(!before.contains(&BackendEvent::SkinChanged), "{before:?}");
    assert!(
        !cache.join("profile.png").exists(),
        "the game waited for the skin ({:?})",
        started.elapsed()
    );

    let after = rig.until(|e| *e == BackendEvent::SkinChanged).await;
    assert!(!after.iter().any(is_failed), "{after:?}");
    assert_eq!(std::fs::read(cache.join("profile.png")).unwrap(), picture);
    let meta = crate::library::skins::profile_meta(&cache).unwrap();
    assert!(meta.slim);
    assert_eq!(meta.uuid, testing::PROFILE_UUID);
    assert!(rig.launcher_log().contains("skin picture: HTTP 2xx"));
    assert_eq!(rig.requests("/texture/slow").await, 1);
    rig.backend.send(Cmd::StopGame);
    rig.until(|e| matches!(e, BackendEvent::GameExited { .. }))
        .await;
}

/// A saved account at start: the profile's skin is read (a silent sign-in), its picture cached and
/// `SkinChanged` said; an upload answered 429 says „try later”, a reset is done; `launcher.log` has
/// the sign-in and skin lines and no secret.
#[tokio::test(flavor = "multi_thread")]
async fn the_profiles_skin_is_read_at_start_and_uploads_and_resets_answer() {
    use wiremock::Mock;
    use wiremock::matchers::{method, path};
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path().join("data"));
    std::fs::create_dir_all(layout.root()).unwrap();
    std::fs::write(layout.config_file(), "client_id = \"cid\"\n").unwrap();
    testing::save_account(&layout, "Steve", testing::PROFILE_UUID, testing::MS_REFRESH);
    let server = MockServer::start().await;
    testing::mount_refresh(
        &server,
        "",
        testing::ms_tokens(testing::MS_ACCESS_ROTATED, testing::MS_REFRESH_ROTATED),
    )
    .await;
    let picture = crate::library::skins::encode(&crate::library::SkinTexture::blank()).unwrap();
    Mock::given(method("GET"))
        .and(path("/minecraft/profile"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": testing::PROFILE_UUID, "name": "Steve",
            "skins": [{"state": "ACTIVE", "variant": "SLIM",
                       "url": format!("{}/texture/abc", server.uri())}],
        })))
        .with_priority(1)
        .mount(&server)
        .await;
    testing::mount_chain(&server, "Steve").await;
    Mock::given(method("GET"))
        .and(path("/texture/abc"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(picture.clone()))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/minecraft/profile/skins"))
        .respond_with(ResponseTemplate::new(429))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/minecraft/profile/skins/active"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let (backend, events) = CoreBackend::start_with(
        ctx_for(&layout, &server.uri()),
        host(),
        Arc::new(AtomicBool::new(false)),
        CoreOpts {
            skin_at_start: true,
            ..opts()
        },
    );
    let rig = Rig {
        _dir: dir,
        server,
        layout,
        backend,
        events,
        paused: Arc::new(AtomicBool::new(false)),
    };
    rig.until(|e| *e == BackendEvent::SkinChanged).await;
    let cache = rig
        .layout
        .root()
        .join("skin/profiles")
        .join(testing::PROFILE_UUID);
    assert_eq!(std::fs::read(cache.join("profile.png")).unwrap(), picture);
    let meta = crate::library::skins::profile_meta(&cache).unwrap();
    assert!(meta.slim);

    rig.backend.send(Cmd::SkinUpload {
        png: picture.clone(),
        slim: false,
    });
    let seen = rig.until(|e| matches!(e, BackendEvent::Skin(..))).await;
    assert_eq!(
        seen.last(),
        Some(&BackendEvent::Skin(
            SkinAction::Upload,
            Err(SkinFailure::TryLater)
        ))
    );
    rig.backend.send(Cmd::SkinReset);
    let seen = rig.until(|e| matches!(e, BackendEvent::Skin(..))).await;
    assert_eq!(
        seen.last(),
        Some(&BackendEvent::Skin(SkinAction::Reset, Ok(())))
    );

    let log = rig.launcher_log();
    assert!(
        log.contains("sign-in ok (refresh): Steve, uuid uuid-1…"),
        "{log}"
    );
    assert!(log.contains("skin read: HTTP 2xx"), "{log}");
    assert!(log.contains("skin picture: HTTP 2xx"), "{log}");
    assert!(log.contains("skin upload: HTTP 429"), "{log}");
    assert!(log.contains("skin reset: HTTP 2xx"), "{log}");
    for secret in testing::SECRETS {
        assert!(!log.contains(secret), "{secret} in launcher.log");
    }
}

/// A saved account at start: its owned capes are cached (list and pictures, from the textures host) and
/// `Capes` said; a cape change sends one PUT and answers; an id the fresh profile does not list is never sent,
/// answers „no longer owned” and the list is read again; „no cape” is one DELETE; nothing secret in the log.
#[tokio::test(flavor = "multi_thread")]
async fn owned_capes_are_cached_and_a_cape_is_worn_or_taken_off() {
    use wiremock::Mock;
    use wiremock::matchers::{method, path};
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path().join("data"));
    std::fs::create_dir_all(layout.root()).unwrap();
    std::fs::write(layout.config_file(), "client_id = \"cid\"\n").unwrap();
    testing::save_account(&layout, "Steve", testing::PROFILE_UUID, testing::MS_REFRESH);
    let server = MockServer::start().await;
    testing::mount_refresh(
        &server,
        "",
        testing::ms_tokens(testing::MS_ACCESS_ROTATED, testing::MS_REFRESH_ROTATED),
    )
    .await;
    let cape = crate::library::skins::demo_cape(0x203040, 0xc0a040);
    let picture = crate::library::skins::encode_cape(&cape).unwrap();
    Mock::given(method("GET"))
        .and(path("/minecraft/profile"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": testing::PROFILE_UUID, "name": "Steve",
            "capes": [
                {"id": "c-1", "state": "ACTIVE", "alias": "Migrator",
                 "url": format!("{}/texture/c1", server.uri())},
                {"id": "c-2", "state": "INACTIVE", "alias": "Pan",
                 "url": format!("{}/texture/c2", server.uri())},
            ],
        })))
        .with_priority(1)
        .mount(&server)
        .await;
    testing::mount_chain(&server, "Steve").await;
    for p in ["/texture/c1", "/texture/c2"] {
        Mock::given(method("GET"))
            .and(path(p))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(picture.clone()))
            .mount(&server)
            .await;
    }
    Mock::given(method("PUT"))
        .and(path("/minecraft/profile/capes/active"))
        .and(wiremock::matchers::body_json(
            serde_json::json!({"capeId": "c-2"}),
        ))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/minecraft/profile/capes/active"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let (backend, events) = CoreBackend::start_with(
        ctx_for(&layout, &server.uri()),
        host(),
        Arc::new(AtomicBool::new(false)),
        CoreOpts {
            skin_at_start: true,
            ..opts()
        },
    );
    let rig = Rig {
        _dir: dir,
        server,
        layout,
        backend,
        events,
        paused: Arc::new(AtomicBool::new(false)),
    };
    let seen = rig
        .until(|e| matches!(e, BackendEvent::Capes(Some(c)) if c.len() == 2))
        .await;
    let Some(BackendEvent::Capes(Some(capes))) = seen.last() else {
        unreachable!()
    };
    assert_eq!((capes[0].id.as_str(), capes[0].active), ("c-1", true));
    assert_eq!(capes[1].alias, "Pan");
    assert_eq!(capes[1].texture.as_ref(), Some(&cape));
    let cache = rig
        .layout
        .root()
        .join("skin/profiles")
        .join(testing::PROFILE_UUID);
    assert_eq!(std::fs::read(cache.join("capes/c-2.png")).unwrap(), picture);

    rig.backend.send(Cmd::CapeSet {
        id: Some("c-2".into()),
    });
    let seen = rig.until(|e| matches!(e, BackendEvent::Skin(..))).await;
    assert_eq!(
        seen.last(),
        Some(&BackendEvent::Skin(SkinAction::CapeSet, Ok(())))
    );
    // Pictures already cached are not fetched again.
    assert_eq!(rig.requests("/texture/c2").await, 1);

    let reads = rig.requests("/minecraft/profile").await;
    rig.backend.send(Cmd::CapeSet {
        id: Some("c-9".into()),
    });
    let seen = rig.until(|e| matches!(e, BackendEvent::Skin(..))).await;
    assert_eq!(
        seen.last(),
        Some(&BackendEvent::Skin(
            SkinAction::CapeSet,
            Err(SkinFailure::CapeNotOwned)
        ))
    );
    assert!(
        rig.requests("/minecraft/profile").await >= reads + 2,
        "the list is read again"
    );
    assert_eq!(
        rig.requests("/minecraft/profile/capes/active").await,
        1,
        "c-9 never sent"
    );

    rig.backend.send(Cmd::CapeSet { id: None });
    let seen = rig.until(|e| matches!(e, BackendEvent::Skin(..))).await;
    assert_eq!(
        seen.last(),
        Some(&BackendEvent::Skin(SkinAction::CapeHide, Ok(())))
    );
    assert_eq!(rig.requests("/minecraft/profile/capes/active").await, 2);

    let log = rig.launcher_log();
    assert!(log.contains("cape picture: HTTP 2xx"), "{log}");
    assert!(log.contains("skin cape: HTTP 2xx"), "{log}");
    assert!(log.contains("skin cape off: HTTP 2xx"), "{log}");
    for secret in testing::SECRETS {
        assert!(!log.contains(secret), "{secret} in launcher.log");
    }
}

/// The split findings: player 2's own folder had neither the pack's shader choice (Iris
/// "no valid shaderpack is selected") nor the Playergency server on its list. Every non-primary folder gets both,
/// once (a removal and a "shaders off" stay); the primary's folder is the pack's own and is left to the library.
#[test]
fn a_split_players_folder_gets_the_packs_shader_and_our_server() {
    let dir = tempfile::tempdir().unwrap();
    let inst = dir.path();
    let own = inst.join(".minecraft");
    let p2 = inst.join("players/u2");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::create_dir_all(&p2).unwrap();
    let act = pgl_core::packact::Activation {
        shader: Some("ComplementaryUnbound_r5.10.zip".into()),
        ..Default::default()
    };
    pgl_core::packact::apply(&own, inst, "k1", &act).unwrap();
    assert!(super::core::prepare_player_folder(inst, &own, true, &[]).is_empty());
    assert!(!own.join(crate::library::servers::SEED_MARKER).exists());
    assert!(super::core::prepare_player_folder(inst, &p2, false, &[]).is_empty());
    let iris = std::fs::read_to_string(p2.join(pgl_core::packact::IRIS_CONFIG)).unwrap();
    assert!(
        iris.contains("shaderPack=ComplementaryUnbound_r5.10.zip"),
        "{iris}"
    );
    assert_eq!(
        std::fs::read_to_string(p2.join(crate::library::servers::SEED_MARKER)).unwrap(),
        "added\n"
    );
    let servers = std::fs::read(p2.join("servers.dat")).unwrap();
    assert!(
        servers
            .windows(b"playergency".len())
            .any(|w| w.eq_ignore_ascii_case(b"playergency")),
        "our server is on player 2's list"
    );
    // Player 2 deletes the server and turns shaders off: the next start keeps both.
    std::fs::remove_file(p2.join("servers.dat")).unwrap();
    std::fs::write(
        p2.join(pgl_core::packact::IRIS_CONFIG),
        "enableShaders=false\n",
    )
    .unwrap();
    assert!(super::core::prepare_player_folder(inst, &p2, false, &[]).is_empty());
    assert!(
        !p2.join("servers.dat").exists() || {
            let b = std::fs::read(p2.join("servers.dat")).unwrap();
            !b.windows(11)
                .any(|w| w.eq_ignore_ascii_case(b"playergency"))
        }
    );
    assert_eq!(
        std::fs::read_to_string(p2.join(pgl_core::packact::IRIS_CONFIG)).unwrap(),
        "enableShaders=false\n"
    );
}

/// One comparison: the pack's own folder prepared as the
/// library prepares it (its mod settings, the comfortable first options, the pack's activation, the map key, our
/// server), then a fresh player 2 folder through the split's per-player step – both agree on every key the pack
/// or the launcher defines.
#[test]
fn a_fresh_player_two_folder_matches_the_packs_on_every_pack_key() {
    use std::io::Write as _;
    let dir = tempfile::tempdir().unwrap();
    let inst = dir.path();
    let own = inst.join(".minecraft");
    let p2 = inst.join("players/u2");
    std::fs::create_dir_all(own.join("mods")).unwrap();
    std::fs::create_dir_all(own.join("config/jade")).unwrap();
    std::fs::create_dir_all(own.join("config/xaero/minimap")).unwrap();
    std::fs::create_dir_all(&p2).unwrap();
    // Xaero's World Map in the pack's mods/.
    let mut jar = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    jar.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default())
        .unwrap();
    jar.write_all(br#"{"schemaVersion":1,"id":"xaeroworldmap","version":"1"}"#)
        .unwrap();
    std::fs::write(
        own.join("mods/xaeroworldmap.jar"),
        jar.finish().unwrap().into_inner(),
    )
    .unwrap();
    // The pack's own folder as the library leaves it.
    for (f, text) in [
        (
            "config/voxy-config.json",
            "{\"section_render_distance\":16.0}",
        ),
        ("config/jade/jade.json", "{\"overlay\":true}"),
        (
            "config/xaero/minimap/default_radar_categories_client.json",
            "{}",
        ),
    ] {
        std::fs::write(own.join(f), text).unwrap();
    }
    std::fs::write(
        own.join("options.txt"),
        "version:5023\nkey_gui.xaero_open_map:key.keyboard.m\n",
    )
    .unwrap();
    let comfort = pgl_core::comfort::defaults(pgl_core::comfort::Profile::PadTv, 16_000);
    pgl_core::comfort::write(&own, &comfort).unwrap();
    let act = pgl_core::packact::Activation {
        shader: Some("ComplementaryUnbound_r5.10.zip".into()),
        resource_packs: vec!["FreshAnimations.zip".into(), "Faithful 64x.zip".into()],
        options: vec![
            ("renderDistance".into(), "8".into()),
            ("simulationDistance".into(), "6".into()),
        ],
        ..Default::default()
    };
    pgl_core::packact::apply(&own, inst, "k1", &act).unwrap();
    pgl_core::modkeys::apply(&pgl_core::modkeys::XAERO_MAP, inst, &own).unwrap();
    crate::library::servers::seed_default(&own).unwrap();

    assert!(super::core::prepare_player_folder(inst, &p2, false, &comfort).is_empty());

    for f in [
        "config/voxy-config.json",
        "config/jade/jade.json",
        "config/xaero/minimap/default_radar_categories_client.json",
    ] {
        assert_eq!(
            std::fs::read(own.join(f)).unwrap(),
            std::fs::read(p2.join(f)).unwrap(),
            "{f}"
        );
    }
    let keys = |dir: &Path, file: &str, sep: char| -> std::collections::BTreeMap<String, String> {
        (std::fs::read_to_string(dir.join(file)).unwrap().lines())
            .filter_map(|l| l.split_once(sep))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    let (o1, o2) = (
        keys(&own, "options.txt", ':'),
        keys(&p2, "options.txt", ':'),
    );
    for k in [
        "renderDistance",
        "simulationDistance",
        "tutorialStep",
        "autoJump",
        "onboardAccessibility",
        "resourcePacks",
        "incompatibleResourcePacks",
    ] {
        assert_eq!(o1.get(k), o2.get(k), "options.txt {k}");
        assert!(o2.contains_key(k), "options.txt {k} set for player 2");
    }
    assert_eq!(o2["tutorialStep"], "none");
    assert_eq!(o1["key_gui.xaero_open_map"], "key.keyboard.j");
    // The map key waits for the game's own file in player 2's folder (a key name in a file without `version:` makes
    // the game drop it, `modkeys`); the start after its first session moves it.
    assert!(!o2.contains_key("key_gui.xaero_open_map"));
    let first = std::fs::read_to_string(p2.join("options.txt")).unwrap();
    std::fs::write(
        p2.join("options.txt"),
        format!("version:5023\n{first}key_gui.xaero_open_map:key.keyboard.m\n"),
    )
    .unwrap();
    assert!(super::core::prepare_player_folder(inst, &p2, false, &comfort).is_empty());
    assert_eq!(
        keys(&p2, "options.txt", ':')["key_gui.xaero_open_map"],
        "key.keyboard.j"
    );
    let (i1, i2) = (
        keys(&own, pgl_core::packact::IRIS_CONFIG, '='),
        keys(&p2, pgl_core::packact::IRIS_CONFIG, '='),
    );
    for k in ["enableShaders", "shaderPack"] {
        assert_eq!(i1.get(k), i2.get(k), "iris.properties {k}");
    }
    for f in [crate::library::servers::SEED_MARKER, "servers.dat"] {
        assert_eq!(
            std::fs::read(own.join(f)).unwrap(),
            std::fs::read(p2.join(f)).unwrap(),
            "{f}"
        );
    }
}

/// Najlepsza grafika's crash guards (best-graphics) in a player 2 folder that was made before the
/// pack had them: its config was seeded once already (instance-prep's marker), so the copy does not bring them;
/// the pack's next Play writes a record with them under a new key and the next split start's per-player step puts
/// them into player 2's own `config/` – the one writer, once per key.
#[test]
fn an_existing_player_two_folder_gets_new_pack_mod_settings_once_per_key() {
    let dir = tempfile::tempdir().unwrap();
    let inst = dir.path();
    let own = inst.join(".minecraft");
    let p2 = inst.join("players/u2");
    std::fs::create_dir_all(own.join("config")).unwrap();
    std::fs::create_dir_all(&p2).unwrap();
    let sodium = "config/sodium-options.json";
    let flag = |d: &Path| -> serde_json::Value {
        let text = std::fs::read_to_string(d.join(sodium)).unwrap();
        serde_json::from_str::<serde_json::Value>(&text).unwrap()["performance"]
            ["use_no_error_g_l_context"]
            .clone()
    };
    let mut act = pgl_core::packact::Activation {
        shader: Some("ComplementaryUnbound_r5.10.zip".into()),
        ..Default::default()
    };
    let key = |a: &pgl_core::packact::Activation| pgl_core::packact::key("p=1,", a);
    pgl_core::packact::apply(&own, inst, &key(&act), &act).unwrap();
    assert!(super::core::prepare_player_folder(inst, &p2, false, &[]).is_empty());
    // Sodium's own first start in player 2's folder: its default, the no-error context on.
    std::fs::write(
        p2.join(sodium),
        r#"{"performance":{"use_no_error_g_l_context":true,"chunk_builder_threads":2}}"#,
    )
    .unwrap();
    // The launcher with the pack's settings: the next Play.
    act.settings = vec![(
        sodium.into(),
        "performance.use_no_error_g_l_context".into(),
        "false".into(),
    )];
    pgl_core::packact::apply(&own, inst, &key(&act), &act).unwrap();
    assert!(super::core::prepare_player_folder(inst, &p2, false, &[]).is_empty());
    assert_eq!(flag(&p2), false);
    let text = std::fs::read_to_string(p2.join(sodium)).unwrap();
    assert!(text.contains("\"chunk_builder_threads\": 2"), "{text}");
    // Player 2 turns it back on in Sodium's menu: the next start keeps it.
    std::fs::write(
        p2.join(sodium),
        r#"{"performance":{"use_no_error_g_l_context":true}}"#,
    )
    .unwrap();
    pgl_core::packact::apply(&own, inst, &key(&act), &act).unwrap();
    assert!(super::core::prepare_player_folder(inst, &p2, false, &[]).is_empty());
    assert_eq!(flag(&p2), true);
}

/// „Dołącz” on a server, per version family: the words that start the game straight into the server, or why not.
#[test]
fn a_server_is_joined_the_way_its_version_takes_one() {
    use super::core::server_join_args;
    let named: Vec<String> = ["--version", "26.3", "--gameDir", "/g"]
        .map(String::from)
        .to_vec();
    let positional: Vec<String> = ["${auth_player_name}", "-"].map(String::from).to_vec();
    let words = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let ok = |mc: &str, addr: &str, args: &[String], late: bool| {
        server_join_args(mc, addr, args, late).unwrap_or_else(|e| panic!("{mc} {addr}: {e}"))
    };
    let refused = |mc: &str, addr: &str, args: &[String], late: bool| {
        server_join_args(mc, addr, args, late)
            .expect_err(mc)
            .to_string()
    };
    // Quick play from 1.20 (and the year-numbered releases).
    for mc in ["26.3", "1.21.4", "1.20.1"] {
        assert_eq!(
            ok(mc, "mc.zosia.pl:25570", &named, false),
            words(&["--quickPlayMultiplayer", "mc.zosia.pl:25570"]),
            "{mc}"
        );
    }
    // 1.6–1.13 and 1.19.1 on: --server, and --port when the address has one.
    for mc in ["1.12.2", "1.6.4", "1.13.2", "1.19.4"] {
        assert_eq!(
            ok(mc, "mc.zosia.pl:25570", &named, false),
            words(&["--server", "mc.zosia.pl", "--port", "25570"]),
            "{mc}"
        );
        assert_eq!(
            ok(mc, "mc.zosia.pl", &named, false),
            words(&["--server", "mc.zosia.pl"]),
            "{mc}"
        );
    }
    // 1.14–1.19 crash when they connect at start: our jar's late join, else refused with the way that works.
    for mc in ["1.16.5", "1.14.4", "1.18.2", "1.19"] {
        assert_eq!(
            ok(mc, "mc.zosia.pl:25570", &named, true),
            words(&["--playergencyJoin", "mc.zosia.pl:25570"]),
            "{mc}"
        );
        assert!(
            refused(mc, "mc.zosia.pl:25570", &named, false).contains("zawiesza się"),
            "{mc}"
        );
    }
    // Before 1.6 Mojang's JSONs name --gameDir too: --server/--port (Fabric's applet launcher hands them to the
    // applet); a game with positional arguments only gets nothing, refused.
    assert_eq!(
        ok("1.5.2", "mc.zosia.pl:25570", &named, false),
        words(&["--server", "mc.zosia.pl", "--port", "25570"])
    );
    assert!(refused("1.5.2", "mc.zosia.pl", &positional, false).contains("nie przyjmuje"));
    // An address no game may be started into.
    for bad in ["", "-demo", "mc zosia", "mc.zosia.pl/x"] {
        assert!(
            refused("26.3", bad, &named, false).contains("nie da się otworzyć"),
            "{bad:?}"
        );
    }
}

/// „Dołącz” on a server through the real backend: the same sign-in and install as Play, the game started straight into
/// the server; a Play is not; an address that is no server's and a game that would crash connecting at start (no
/// late join) are refused before anything starts or is installed.
#[tokio::test(flavor = "multi_thread")]
async fn joining_a_server_starts_the_game_into_it() {
    let rig = Rig::new(true).await;
    rig.ready_to_play(GAME).await;
    let join = |instance: &str, address: &str| Cmd::JoinServer {
        instance: instance.into(),
        address: address.into(),
    };
    let game_args = |seen: &[BackendEvent]| match seen.last() {
        Some(BackendEvent::GameExited { log, .. }) => std::fs::read_to_string(log).unwrap(),
        _ => panic!("the game never ran: {seen:?}"),
    };
    rig.backend
        .send(join(DEFAULT_INSTANCE, "mc.zosia.pl:25570"));
    let seen = rig
        .until(|e| matches!(e, BackendEvent::GameExited { .. }) || is_failed(e))
        .await;
    let mc = instance::load(&rig.layout, DEFAULT_INSTANCE)
        .unwrap()
        .minecraft;
    assert!(pgl_core::split::has_quick_play(&mc), "{mc}");
    let args = game_args(&seen);
    assert!(
        args.contains("--quickPlayMultiplayer mc.zosia.pl:25570"),
        "{args}"
    );
    assert!(
        rig.launcher_log()
            .contains("play: joining server mc.zosia.pl:25570"),
        "{}",
        rig.launcher_log()
    );
    rig.next().await;
    // A Play is the game as it is.
    let plain = play_through(&rig).await;
    let plain = plain
        .iter()
        .find_map(|e| match e {
            BackendEvent::GameExited { log, .. } => Some(std::fs::read_to_string(log).unwrap()),
            _ => None,
        })
        .expect("played");
    assert!(
        !plain.contains("quickPlay") && !plain.contains("--server"),
        "{plain}"
    );

    // An address no game may be started into: refused, no game.
    rig.backend.send(join(DEFAULT_INSTANCE, "-demo"));
    let refused = rig.until(is_failed).await;
    assert!(!refused.contains(&BackendEvent::GameStarted), "{refused:?}");

    // 1.16.5 without our jar crashes when it connects at start: refused before its install (the mock serves no 1.16.5,
    // so an install would fail as a download, not with the crash's words).
    let main = instance::load(&rig.layout, DEFAULT_INSTANCE).unwrap();
    instance::create(
        &rig.layout,
        &InstanceConfig {
            name: "stara".into(),
            minecraft: "1.16.5".into(),
            fabric_loader: None,
            ..main
        },
    )
    .unwrap();
    rig.backend.send(join("stara", "mc.zosia.pl:25570"));
    let refused = rig.until(is_failed).await;
    assert!(!refused.contains(&BackendEvent::GameStarted), "{refused:?}");
    assert!(
        rig.launcher_log().contains("Minecraft 1.16.5 zawiesza się"),
        "{}",
        rig.launcher_log()
    );
}
