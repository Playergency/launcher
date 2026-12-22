//! The split-screen session's in-process modes of the launcher binary (stages S6.5 and 4b):
//!
//! - `--split-agent <agent.json>`: sway's one `exec`. Starts every player at once (splitall: each game a window of
//!   sway, or of its own Xwayland; only the old gamescope chain starts them one after another), floats each window
//!   onto its tile by the pid of its client below the player's process (`pgl_core::split::sway`), writes each player's state (`state/p<N>.json`), hands a woken pad back through
//!   the player's pad file, and exits when the last game has exited. A game exiting leaves its tile dark; nobody
//!   is the host. On SIGTERM it asks every game to quit, then every gamescope, then exits.
//! - `--split-exit`: sway's IPC `exit`, run by `agent.sh` after the agent however it ended, so sway ends with it.
//! - `--split-x11 <W>x<H> -- <cmd…>`: an X11 game's or the pick screen's own X server (`pgl_core::split::x11`).
//! - `--split-exec <spec.json>`: the player's game step. Takes its spec (read once, unlinked; the token is in
//!   it), runs java with single play's redacted 0600 log and writes java's exit code for the agent.
//!
//! All run before any display connection or data-folder lock (`split_entry`).

use crate::i18n;
use pgl_core::split::{self, AgentPlan, Phase, PlayerState, padwake, rejoin, sway};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

/// Runs a split mode when the arguments ask for one: `--split-agent <file>`, `--split-exec <file>`, `--split-exit`.
pub fn split_entry(args: &[String]) -> Option<ExitCode> {
    match args {
        [flag, file] if flag == "--split-agent" => Some(run_agent(Path::new(file))),
        [flag, file] if flag == "--split-exec" => Some(run_exec(Path::new(file))),
        [flag, file] if flag == "--split-pick" => {
            Some(crate::split_pick::run_pick(Path::new(file)))
        }
        [flag] if flag == "--split-exit" => Some(run_exit()),
        [flag, size, sep, cmd @ ..] if flag == "--split-x11" && sep == "--" => {
            Some(run_x11(size, cmd))
        }
        [flag, ..] if flag == "--split-agent" || flag == "--split-exec" => {
            eprintln!("{flag} takes one file");
            Some(ExitCode::from(2))
        }
        [flag, ..] if flag == "--split-x11" => {
            eprintln!("{flag} takes <W>x<H> -- <command>");
            Some(ExitCode::from(2))
        }
        _ => None,
    }
}

/// sway's IPC socket, from the variable sway gives its `exec` children.
fn sway_socket() -> Option<PathBuf> {
    std::env::var_os("SWAYSOCK").map(PathBuf::from)
}

fn run_exit() -> ExitCode {
    let done = sway_socket()
        .ok_or_else(|| "no SWAYSOCK".to_string())
        .and_then(|s| sway::Ipc::connect(&s).map_err(|e| e.to_string()))
        .and_then(|mut ipc| match ipc.request(sway::RUN_COMMAND, "exit") {
            Ok(body) => sway::command_result(&body),
            // sway may end before it answers `exit`.
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(()),
            Err(e) => Err(e.to_string()),
        });
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("split exit: {e}");
            ExitCode::from(1)
        }
    }
}

/// `--split-x11 <W>x<H> -- <cmd…>`: `cmd` on its own rootful Xwayland at that size (`split::x11`), an X11 game's or
/// the pick screen's.
fn run_x11(size: &str, cmd: &[String]) -> ExitCode {
    let Some(size) = split::x11::parse_size(size) else {
        eprintln!("split x11: {size} is not <W>x<H>");
        return ExitCode::from(2);
    };
    let code = split::x11::serve(&split::tool("Xwayland"), size, cmd);
    ExitCode::from(u8::try_from(code.clamp(0, 255)).unwrap_or(1))
}

fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}

// ---------------------------------------------------------------- exec

fn run_exec(spec_path: &Path) -> ExitCode {
    let spec = match split::take_spec(spec_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("split exec: {e}");
            return ExitCode::from(2);
        }
    };
    let (log, exit) = (spec.log.clone(), spec.exit.clone());
    let (program, cwd) = (spec.program.clone(), spec.cwd.clone());
    let code = match runtime() {
        Ok(rt) => rt.block_on(async {
            match pgl_core::launch::spawn(spec.into_plan(), &log, &[]).await {
                Ok(status) => status.code().unwrap_or(128),
                Err(e) => {
                    // What the kernel refused: the program, its folder chain, the working folder.
                    let x = |p: &Path| {
                        rustix::fs::access(p, rustix::fs::Access::EXEC_OK)
                            .map_err(|e| e.to_string())
                    };
                    let chain: Vec<String> = program
                        .ancestors()
                        .map(|a| format!("{}={:?}", a.display(), x(a)))
                        .collect();
                    eprintln!(
                        "split exec: {e}; cwd {} {:?}; {}",
                        cwd.display(),
                        x(&cwd),
                        chain.join(" ")
                    );
                    127
                }
            }
        }),
        Err(e) => {
            eprintln!("split exec: {e}");
            127
        }
    };
    let tmp = exit.with_extension("tmp");
    let _ = std::fs::write(&tmp, code.to_string()).and_then(|()| std::fs::rename(&tmp, &exit));
    ExitCode::from(u8::try_from(code.clamp(0, 255)).unwrap_or(1))
}

// ---------------------------------------------------------------- agent

struct Log(PathBuf);

impl Log {
    fn line(&self, text: &str) {
        use pgl_core::os::fs::OpenOptionsExt;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&self.0)
        {
            let _ = writeln!(f, "{text}");
        }
    }
}

fn run_agent(plan_path: &Path) -> ExitCode {
    let plan: AgentPlan = match std::fs::read(plan_path)
        .map_err(|e| e.to_string())
        .and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
    {
        Ok(p) => p,
        Err(e) => {
            eprintln!("split agent: {}: {e}", plan_path.display());
            return ExitCode::from(2);
        }
    };
    let log = Log(plan.log.clone());
    let rt = match runtime() {
        Ok(rt) => rt,
        Err(e) => {
            log.line(&format!("error: no runtime: {e}"));
            return ExitCode::from(90);
        }
    };
    match rt.block_on(agent(&plan, &log)) {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, why)) => {
            log.line(&format!("error: {why}"));
            ExitCode::from(code)
        }
    }
}

/// sway's IPC, connected once (the agent's own socket from `SWAYSOCK`).
fn connect_sway() -> Result<sway::Ipc, String> {
    let socket = sway_socket().ok_or("no SWAYSOCK from sway")?;
    for _ in 0..50 {
        if let Ok(ipc) = sway::Ipc::connect(&socket) {
            return Ok(ipc);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("cannot reach sway at {}", socket.display()))
}

/// Every pad now (`/sys/class/input/event*` with a joystick sibling), as the pad watch reads it: its input device,
/// `phys`, `uniq`, whether Steam made it, and whether its node is in our own `/dev/input`.
fn read_devs() -> Vec<padwake::Dev> {
    let sys = Path::new("/sys/class/input");
    let mut out = Vec::new();
    for e in std::fs::read_dir(sys).into_iter().flatten().flatten() {
        let Some(event) = e.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if !event.starts_with("event") {
            continue;
        }
        let dev = e.path().join("device");
        let joystick = std::fs::read_dir(&dev)
            .into_iter()
            .flatten()
            .flatten()
            .any(|c| c.file_name().to_str().is_some_and(|n| n.starts_with("js")));
        if !joystick {
            continue;
        }
        let Some(input) = std::fs::read_link(&dev)
            .ok()
            .and_then(|l| l.file_name().and_then(|n| n.to_str()).map(str::to_string))
        else {
            continue;
        };
        let read = |f: &str| {
            std::fs::read_to_string(dev.join(f))
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        let steam_virtual =
            (read("id/vendor").as_str(), read("id/product").as_str()) == split::STEAM_VIRTUAL;
        out.push(padwake::Dev {
            reachable: Path::new("/dev/input").join(&event).exists(),
            event,
            input,
            phys: read("phys"),
            uniq: read("uniq"),
            steam_virtual,
        });
    }
    out.sort_by(|a, b| a.event.cmp(&b.event));
    out
}

/// The new pads the watch reads presses from (open, non-blocking; nothing grabbed): any key pressed counts.
#[derive(Default)]
struct Presses {
    open: std::collections::BTreeMap<String, (String, std::fs::File)>,
}

impl Presses {
    /// Keeps `devs` open (by input device), drops the rest, and returns the input devices pressed since last time.
    fn read(&mut self, devs: &[padwake::Dev]) -> std::collections::BTreeSet<String> {
        use pgl_core::os::fs::OpenOptionsExt;
        use std::io::Read;
        self.open.retain(|input, (event, _)| {
            devs.iter().any(|d| &d.input == input && &d.event == event)
        });
        let mut pressed = std::collections::BTreeSet::new();
        for d in devs {
            if !self.open.contains_key(&d.input) {
                let node = Path::new("/dev/input").join(&d.event);
                // An evdev reader sees only events after its open: an earlier press is not one for us.
                if let Ok(f) = std::fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
                    .open(&node)
                {
                    self.open.insert(d.input.clone(), (d.event.clone(), f));
                }
            }
        }
        for (input, (_, f)) in &mut self.open {
            let mut buf = [0u8; 24 * 64];
            while let Ok(n) = f.read(&mut buf) {
                if n == 0 {
                    break;
                }
                for c in buf[..n].as_chunks::<24>().0 {
                    let kind = u16::from_ne_bytes([c[16], c[17]]);
                    let value = i32::from_ne_bytes([c[20], c[21], c[22], c[23]]);
                    if kind == 1 && value == 1 {
                        pressed.insert(input.clone());
                    }
                }
            }
        }
        pressed
    }
}

/// The names of a slot's nodes (`eventN`): the first is the pad the game pins.
fn names_of(slot: &split::AgentSlot) -> Vec<String> {
    slot.pads
        .iter()
        .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_string))
        .collect()
}

/// One look of the pad watch: a lost pad's player told `none` at once (no stale node for a reused number), a woken
/// (or new) pad handed to its player through its pad file.
fn pad_watch(
    plan: &AgentPlan,
    states: &mut [PlayerState],
    tracker: &mut padwake::Tracker,
    presses: &mut Presses,
    started: std::time::Instant,
    log: &Log,
) {
    let devs = read_devs();
    let pressed = presses.read(&tracker.watch(&devs));
    let at = started.elapsed();
    for action in tracker.step(&devs, &pressed, at) {
        let (player, dev) = match &action {
            padwake::Action::Lost { player, dev } | padwake::Action::Bind { player, dev, .. } => {
                (*player, dev)
            }
        };
        let Some(i) = plan.slots.iter().position(|s| s.player == player) else {
            continue;
        };
        let Some(file) = &plan.slots[i].pad_file else {
            continue;
        };
        match action {
            padwake::Action::Lost { .. } => {
                log.line(&format!(
                    "player {player} pad lost ({} {})",
                    dev.event, dev.input
                ));
                states[i].pad_lost = true;
                let _ = split::write_state(&plan.state, &states[i]);
                if let Err(e) = split::write_pad_file(file, None) {
                    log.line(&format!("player {player}: pad file: {e}"));
                }
            }
            padwake::Action::Bind { reason, .. } => {
                let node = Path::new("/dev/input").join(&dev.event);
                match split::write_pad_file(file, Some((&node, &dev.input))) {
                    Ok(()) => {
                        log.line(&format!(
                            "player {player} pad back: {} {} ({})",
                            dev.event,
                            dev.input,
                            reason.word()
                        ));
                        states[i].pad_lost = false;
                        let _ = split::write_state(&plan.state, &states[i]);
                    }
                    Err(e) => {
                        log.line(&format!("player {player}: pad file {}: {e}", dev.event));
                        tracker.unbind(player, at);
                    }
                }
            }
        }
    }
}

fn read_code(exit: &Path) -> Option<i32> {
    std::fs::read_to_string(exit).ok()?.trim().parse().ok()
}

async fn agent(plan: &AgentPlan, log: &Log) -> Result<(), (u8, String)> {
    // „Zakończ grę” on the session reaches the agent by this pid (the backend asks us before the session's group).
    let pid_file = plan.state.join("agent.pid");
    let _ = std::fs::write(&pid_file, std::process::id().to_string());
    // gamescope carries the file capability cap_sys_nice: with it its processes are not dumpable and Steam's
    // performance overlay (mangoapp) dies on their fdinfo (TV PC). No new privileges for our children.
    if let Err(e) = rustix::thread::set_no_new_privs(true) {
        log.line(&format!("no_new_privs: {e}"));
    }
    let tiles = split::layout_in(plan.players, plan.outer.0, plan.outer.1, plan.layout);
    if tiles.len() != plan.slots.len() {
        return Err((92, format!("no tiles for {} players", plan.slots.len())));
    }
    let mut ipc = connect_sway().map_err(|e| (90, e))?;
    if let Some(appid) = plan.steam_game {
        let display = std::env::var("STEAM_GAME_DISPLAY_0").unwrap_or_else(|_| ":0".into());
        tokio::task::spawn_blocking(move || steam_game(&display, appid))
            .await
            .map_err(|e| (94, e.to_string()))?
            .map_err(|e| (94, format!("STEAM_GAME not set: {e}")))?;
    }
    if plan.fullscreen
        && let Ok(display) = std::env::var("DISPLAY")
    {
        let outer = plan.outer;
        match tokio::task::spawn_blocking(move || fullscreen(&display, outer)).await {
            Ok(Ok(())) => log.line("sway's window full screen"),
            Ok(Err(e)) => log.line(&format!("full screen: {e}")),
            Err(e) => log.line(&format!("full screen: {e}")),
        }
    }
    let base = match &plan.runtime {
        Some(r) => r.clone(),
        None => PathBuf::from(
            std::env::var("XDG_RUNTIME_DIR").map_err(|_| (92, "no XDG_RUNTIME_DIR".to_string()))?,
        ),
    };
    // Own keyboards and mice (splitall step 2): forwarded by their own thread for the whole session.
    let _seats = {
        let log_file = plan.log.clone();
        crate::split_seats::start(plan, &tiles, &base, move |l| Log(log_file.clone()).line(&l))
    };
    let real_runtime = std::env::var("XDG_RUNTIME_DIR").map(PathBuf::from).ok();
    let wayland = std::env::var("WAYLAND_DISPLAY")
        .map_err(|_| (92, "no WAYLAND_DISPLAY from sway".to_string()))?;
    let wayland = match (&real_runtime, Path::new(&wayland).is_absolute()) {
        (_, true) => PathBuf::from(&wayland),
        (Some(r), false) => r.join(&wayland),
        (None, false) => {
            return Err((
                92,
                "a relative WAYLAND_DISPLAY without XDG_RUNTIME_DIR".into(),
            ));
        }
    };
    // The split tools' prefix (a test host's) set its libraries for sway only: the players get the caller's back.
    let ld_restore = std::env::var_os("PGL_SPLIT_LD_RESTORE");
    // The pad watch knows every pad that is here before the games start: only pads that come later are offered.
    let started = std::time::Instant::now();
    let watched: Vec<(u8, String)> = plan
        .slots
        .iter()
        .filter(|s| s.pad_file.is_some())
        .filter_map(|s| names_of(s).first().map(|n| (s.player, n.clone())))
        .collect();
    let mut tracker = padwake::Tracker::new(&watched, &read_devs(), started.elapsed());
    let mut presses = Presses::default();
    // A pad file still `none` (the launcher could not read the pad's input device) gets the pad the game starts on.
    for slot in &plan.slots {
        if let (Some(file), Some(node)) = (&slot.pad_file, slot.pads.first())
            && std::fs::read_to_string(file).is_ok_and(|t| t.trim() == "none")
            && let Some(input) = split::input_of(Path::new("/sys/class/input"), node)
        {
            let _ = split::write_pad_file(file, Some((node, &input)));
        }
    }
    let mut children: Vec<Option<tokio::process::Child>> = Vec::new();
    let mut states = Vec::new();
    let env = PlayerEnv {
        base: &base,
        wayland: &wayland,
        ld_restore: ld_restore.as_deref(),
        real_runtime: real_runtime.as_deref(),
    };
    // The players start in the tick loop, so a stop, the tiling and the pad watch work while a later one waits. On
    // the plain chain (splitall) all start at the first tick; behind a nested gamescope (the old chain) the next one
    // only once the one before has a game that draws (`split::drawing_under`), has exited, or `split::START_GATE` ran
    // out (splitchain step 1).
    for slot in &plan.slots {
        let st = PlayerState {
            player: slot.player,
            phase: Phase::Starting,
            pid: None,
            code: None,
            pad_lost: false,
            game_log: slot.game_log.clone(),
        };
        let _ = split::write_state(&plan.state, &st);
        children.push(None);
        states.push(st);
    }
    let mut pids: Vec<(u8, u32)> = plan.slots.iter().map(|s| (s.player, 0)).collect();
    // The next player to start and when the one before it started.
    let mut next = 0usize;
    let mut gate_since = std::time::Instant::now();

    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .map_err(|e| (90, format!("SIGTERM: {e}")))?;
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    let mut game_gone: Vec<Option<std::time::Instant>> = vec![None; plan.slots.len()];
    let mut termed = vec![false; plan.slots.len()];
    let mut hosting = vec![false; plan.slots.len()];
    let mut placer = sway::Placer::default();
    let mut place_failed = false;
    // A player who leaves while others play may get his tile back (`split::rejoin`; on unless PGL_SPLIT_REJOIN=off).
    let players: Vec<u8> = plan.slots.iter().map(|s| s.player).collect();
    let mode = rejoin::mode(std::env::var(rejoin::ENV).ok().as_deref());
    let mut rejoin = rejoin::Rejoin::new(mode != rejoin::Mode::Off, &players);
    // Each asking player's pick screen (`--split-pick`, `Mode::Pick`): not a game, never in `children`.
    let mut picks: Vec<Option<tokio::process::Child>> = std::iter::repeat_with(|| None)
        .take(plan.slots.len())
        .collect();
    loop {
        tokio::select! {
            _ = term.recv() => {
                // Every game first, as `rig split quit` does: java gets SIGTERM (it saves and quits) while its
                // gamescope stays, so its window does not vanish under a game still saving.
                log.line("stop asked: asking every game to quit");
                for c in children.iter().flatten() {
                    for java in c.id().map(|g| split::java_under(Path::new("/proc"), g)).unwrap_or_default() {
                        if let Some(pid) = i32::try_from(java).ok().and_then(rustix::process::Pid::from_raw) {
                            let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
                        }
                    }
                }
                let saved = tokio::time::sleep(split::QUIT_GRACE);
                tokio::pin!(saved);
                loop {
                    if plan.slots.iter().zip(&children).all(|(s, c)| c.is_none() || read_code(&s.exit).is_some()) { break; }
                    tokio::select! {
                        () = &mut saved => { log.line("stop: a game did not quit in time"); break; }
                        () = tokio::time::sleep(Duration::from_millis(100)) => {}
                    }
                }
                for k in picks.iter_mut().flatten() {
                    let _ = k.start_kill();
                }
                log.line("stop asked: closing every player");
                for c in children.iter_mut().flatten() {
                    if let Some(pid) = c.id().and_then(|p| i32::try_from(p).ok()).and_then(rustix::process::Pid::from_raw) {
                        let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
                    }
                }
                let grace = tokio::time::sleep(pgl_core::launch::STOP_GRACE);
                tokio::pin!(grace);
                loop {
                    let all = children.iter_mut().all(|c| c.as_mut().is_none_or(|c| c.try_wait().ok().flatten().is_some()));
                    if all { break; }
                    tokio::select! {
                        () = &mut grace => break,
                        () = tokio::time::sleep(Duration::from_millis(100)) => {}
                    }
                }
                for (i, slot) in plan.slots.iter().enumerate() {
                    finish(&mut states[i], slot, &plan.state, None, log);
                }
                return Ok(());
            }
            _ = tick.tick() => {}
        }
        if next < plan.slots.len() {
            // Only a nested gamescope waits for the one before it to draw.
            let gated = next > 0 && plan.slots[next - 1].chain == split::Chain::Gamescope;
            let open = !gated || {
                let prev = next - 1;
                let pid = pids[prev].1;
                let gone = children[prev]
                    .as_mut()
                    .is_none_or(|c| c.try_wait().ok().flatten().is_some());
                if gone {
                    log.line(&format!("player {} start: the one before exited", next + 1));
                    true
                } else if gate_since.elapsed() > GAME_GONE_AFTER
                    && !split::game_under(Path::new("/proc"), pid)
                {
                    log.line(&format!(
                        "player {} start: player {}'s game is gone",
                        next + 1,
                        pids[prev].0
                    ));
                    true
                } else if split::drawing_under(Path::new("/proc"), pid) {
                    log.line(&format!(
                        "player {} draws after {} ms",
                        pids[prev].0,
                        gate_since.elapsed().as_millis()
                    ));
                    true
                } else if gate_since.elapsed() > split::START_GATE {
                    log.line(&format!(
                        "player {} not drawing after {} s: starting the next anyway",
                        pids[prev].0,
                        split::START_GATE.as_secs()
                    ));
                    true
                } else {
                    false
                }
            };
            if open {
                let (slot, tile) = (&plan.slots[next], &tiles[next]);
                let n = slot.player;
                let child = spawn_player(plan, slot, &env).map_err(|e| (92, e))?;
                let pid = child.id().unwrap_or(0);
                log.line(&format!("player {n} started pid {pid}"));
                // The rule floats and sizes a gamescope's window as it maps (before its first frame); on the plain
                // chain the window is its game's or its Xwayland's (another pid), and the placer moves it onto its
                // tile at the next tick.
                if let Err(e) = ipc.command(&sway::rule(tile, pid)) {
                    log.line(&format!("player {n}: rule: {e}"));
                }
                states[next].phase = Phase::Running;
                states[next].pid = Some(pid);
                let _ = split::write_state(&plan.state, &states[next]);
                children[next] = Some(child);
                pids[next] = (n, pid);
                next += 1;
                gate_since = std::time::Instant::now();
                if next == plan.slots.len() {
                    log.line(split::AGENT_READY);
                }
            }
        }
        if let Some(share) = &plan.share {
            split::relay(share, plan.players);
        }
        if !watched.is_empty() {
            pad_watch(plan, &mut states, &mut tracker, &mut presses, started, log);
        }
        let running: Vec<(u8, u32)> = (pids.iter().zip(&children).zip(&picks))
            .filter(|((_, c), k)| c.is_some() || k.is_some())
            .map(|((p, _), _)| *p)
            .collect();
        match placer.look(&mut ipc, &tiles, &running, plan.pin) {
            Ok(lines) => {
                place_failed = false;
                for line in lines {
                    log.line(&line);
                    eprintln!("{line}");
                }
            }
            Err(e) if !place_failed => {
                place_failed = true;
                log.line(&format!("sway: {e}"));
            }
            Err(_) => {}
        }
        let mut actions: Vec<(rejoin::Action, Option<i32>)> = Vec::new();
        for slot in &plan.slots {
            if matches!(rejoin.life(slot.player), Some(rejoin::Life::Asking { .. }))
                && let Some(answer) = rejoin::take_answer(&plan.state, slot.player)
            {
                log.line(&format!("player {} rejoin answer {answer:?}", slot.player));
                actions.extend(
                    rejoin
                        .answered(slot.player, answer)
                        .into_iter()
                        .map(|a| (a, None)),
                );
            }
        }
        actions.extend(
            rejoin
                .tick(started.elapsed())
                .into_iter()
                .map(|a| (a, None)),
        );
        for (i, slot) in plan.slots.iter().enumerate() {
            let st = &mut states[i];
            if st.phase == Phase::Exited || children[i].is_none() {
                continue;
            }
            if read_code(&slot.exit).is_none() {
                hosting[i] = offers_world(slot);
            }
            let exited = children[i]
                .as_mut()
                .and_then(|c| c.try_wait().ok().flatten());
            if let Some(status) = exited {
                children[i] = None;
                // It offered the shared world when it went (its own `world-<N>.json` at the last look while the game
                // ran: the mod removes the file itself as the game quits): the world goes with it.
                let hosted = hosting[i] || offers_world(slot);
                hosting[i] = false;
                let code = status.code();
                for action in rejoin.exited(slot.player, hosted, started.elapsed()) {
                    actions.push((action, code));
                }
                continue;
            }
            // The game has exited (its exec step wrote the code) but the player's process stays: a nested gamescope
            // may hang after "Primary child shut down" (the NVIDIA test machine). It gets 3 s, then SIGTERM, then
            // SIGKILL after 3 s more, so the tile goes dark and the session can end.
            if read_code(&slot.exit).is_some() {
                let since = *game_gone[i].get_or_insert_with(std::time::Instant::now);
                let waited = since.elapsed();
                if let Some(c) = children[i].as_mut() {
                    if waited > Duration::from_secs(6) {
                        let _ = c.start_kill();
                    } else if waited > Duration::from_secs(3) && !termed[i] {
                        termed[i] = true;
                        log.line(&format!(
                            "player {}: its {} stayed after the game, closing it",
                            slot.player,
                            if slot.chain == split::Chain::Gamescope {
                                "gamescope"
                            } else {
                                "process"
                            }
                        ));
                        if let Some(pid) = c
                            .id()
                            .and_then(|p| i32::try_from(p).ok())
                            .and_then(rustix::process::Pid::from_raw)
                        {
                            let _ =
                                rustix::process::kill_process(pid, rustix::process::Signal::TERM);
                        }
                    }
                }
            }
        }
        for (action, code) in actions {
            match action {
                rejoin::Action::Close(p) => {
                    if let Some(i) = plan.slots.iter().position(|s| s.player == p) {
                        if let Some(mut k) = picks[i].take() {
                            let _ = k.start_kill();
                        }
                        finish(&mut states[i], &plan.slots[i], &plan.state, code, log);
                        tracker.retire(p);
                        let _ = std::fs::remove_file(rejoin::ask_file(&plan.state, p));
                    }
                }
                rejoin::Action::Ask(p) => {
                    let Some(i) = plan.slots.iter().position(|s| s.player == p) else {
                        continue;
                    };
                    // The others' join buttons for its old game go, as on any exit.
                    for f in &plan.slots[i].share_files {
                        let _ = std::fs::remove_file(f);
                    }
                    log.line(&format!(
                        "player {p} left (code {}): asking for a new start",
                        read_code(&plan.slots[i].exit)
                            .or(code)
                            .map_or("?".to_string(), |c| c.to_string())
                    ));
                    if mode == rejoin::Mode::Pick {
                        let slot = &plan.slots[i];
                        let pick = rejoin::pick_file(&plan.state, p);
                        let tile = tiles[i];
                        let spec = rejoin::PickSpec {
                            player: p,
                            pad_file: slot.pad_file.clone(),
                            choice: rejoin::choice_file(&plan.state, p),
                            tile: Some((tile.w, tile.h)),
                            lang: plan.keys.lang().into(),
                        };
                        let _ = std::fs::remove_file(&spec.choice);
                        let _ = std::fs::remove_file(spec.choice.with_extension("keys"));
                        let started_pick = rejoin::write_pick(&pick, &spec)
                            .and_then(|()| {
                                split::pick_argv(&slot.argv, slot.chain, &tile, &pick)
                                    .ok_or_else(|| "no exec step in argv".to_string())
                            })
                            .and_then(|argv| spawn_argv(plan, slot, &env, &argv));
                        match started_pick {
                            Ok(child) => {
                                let pid = child.id().unwrap_or(0);
                                log.line(&format!("player {p} pick pid {pid}"));
                                if let Err(e) = ipc.command(&sway::rule(&tiles[i], pid)) {
                                    log.line(&format!("player {p}: rule: {e}"));
                                }
                                pids[i] = (p, pid);
                                picks[i] = Some(child);
                            }
                            Err(e) => log.line(&format!("player {p}: pick screen: {e}")),
                        }
                    }
                    let f = rejoin::ask_file(&plan.state, p);
                    let tmp = f.with_extension("tmp");
                    if let Err(e) =
                        std::fs::write(&tmp, b"").and_then(|()| std::fs::rename(&tmp, &f))
                    {
                        log.line(&format!("player {p}: rejoin ask: {e}"));
                    }
                }
                rejoin::Action::Restart(p) => {
                    let Some(i) = plan.slots.iter().position(|s| s.player == p) else {
                        continue;
                    };
                    if let Some(mut k) = picks[i].take() {
                        let _ = k.start_kill();
                    }
                    game_gone[i] = None;
                    termed[i] = false;
                    match spawn_player(plan, &plan.slots[i], &env) {
                        Ok(child) => {
                            let pid = child.id().unwrap_or(0);
                            log.line(&format!("player {p} rejoined pid {pid}"));
                            if let Err(e) = ipc.command(&sway::rule(&tiles[i], pid)) {
                                log.line(&format!("player {p}: rule: {e}"));
                            }
                            pids[i] = (p, pid);
                            children[i] = Some(child);
                            states[i].pid = Some(pid);
                            states[i].code = None;
                            let _ = split::write_state(&plan.state, &states[i]);
                            rejoin.restarted(p, started.elapsed());
                        }
                        Err(e) => {
                            // Counted as a leave that is not offered again: its tile goes dark.
                            log.line(&format!("player {p}: rejoin start: {e}"));
                            for a in rejoin.exited(p, true, started.elapsed()) {
                                if let rejoin::Action::Close(q) = a
                                    && let Some(j) = plan.slots.iter().position(|s| s.player == q)
                                {
                                    finish(&mut states[j], &plan.slots[j], &plan.state, None, log);
                                    tracker.retire(q);
                                }
                            }
                        }
                    }
                }
                rejoin::Action::End => {}
            }
        }
        if rejoin.over() {
            log.line("every player exited");
            return Ok(());
        }
    }
}

/// How long after a player's start its gate takes "nothing but Xwayland under its gamescope" for a game that is gone
/// (before that the game may not have been started by its gamescope yet).
const GAME_GONE_AFTER: Duration = Duration::from_secs(5);

/// What every player's gamescope gets from the agent's own environment.
struct PlayerEnv<'a> {
    base: &'a Path,
    wayland: &'a Path,
    ld_restore: Option<&'a std::ffi::OsStr>,
    real_runtime: Option<&'a Path>,
}

/// The language of a plan or a pick file by its code; an unknown or empty one (an older file): Polish.
pub(crate) fn plan_lang(code: &str) -> i18n::Lang {
    crate::settings::lang_from_code(code).unwrap_or_default()
}

/// Starts one player's gamescope (its argv, its own runtime folder), at the session's start and again for a rejoin.
fn spawn_player(
    plan: &AgentPlan,
    slot: &split::AgentSlot,
    env: &PlayerEnv<'_>,
) -> Result<tokio::process::Child, String> {
    let _ = std::fs::remove_file(&slot.exit);
    spawn_argv(plan, slot, env, &slot.argv)
}

/// Starts `argv` (a player's gamescope argv, or its pick screen's) with the player's environment.
fn spawn_argv(
    plan: &AgentPlan,
    slot: &split::AgentSlot,
    env: &PlayerEnv<'_>,
    argv: &[String],
) -> Result<tokio::process::Child, String> {
    let n = slot.player;
    let own = env.base.join(format!("p{n}"));
    split::make_private_dir(&own).map_err(|e| format!("player {n} folders: {e}"))?;
    let mut cmd =
        tokio::process::Command::new(argv.first().ok_or_else(|| format!("player {n}: no argv"))?);
    cmd.args(&argv[1..])
        .env("XDG_RUNTIME_DIR", &own)
        .env("WAYLAND_DISPLAY", env.wayland)
        .env_remove("SWAYSOCK")
        .env_remove("PGL_SPLIT_LD_RESTORE")
        .env(
            "PULSE_PROP",
            format!(
                "application.name='Playergency – {}'",
                i18n::split_player(plan_lang(plan.keys.lang()), n)
            ),
        )
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    match env.ld_restore {
        Some(v) if !v.is_empty() => {
            cmd.env("LD_LIBRARY_PATH", v);
        }
        Some(_) => {
            cmd.env_remove("LD_LIBRARY_PATH");
        }
        None => {}
    }
    // The per-player runtime folder hides the sound server's sockets: name them by path.
    if let Some(r) = env.real_runtime {
        if r.join("pulse/native").exists() {
            cmd.env(
                "PULSE_SERVER",
                format!("unix:{}", r.join("pulse/native").display()),
            );
        }
        if r.join("pipewire-0").exists() {
            cmd.env("PIPEWIRE_REMOTE", r.join("pipewire-0"));
        }
    }
    for (k, v) in &plan.env {
        cmd.env(k, v);
    }
    for k in &plan.env_remove {
        cmd.env_remove(k);
    }
    cmd.spawn().map_err(|e| format!("player {n}: {e}"))
}

/// The player's game offers the shared world now (its own `world-<N>.json` share file is there).
fn offers_world(slot: &split::AgentSlot) -> bool {
    slot.share_files.iter().any(|f| {
        f.file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("world-"))
            && f.is_file()
    })
}

/// Marks a player exited with java's code (the exec step's file, else gamescope's own code).
fn finish(
    st: &mut PlayerState,
    slot: &split::AgentSlot,
    state_dir: &Path,
    gamescope: Option<i32>,
    log: &Log,
) {
    if st.phase == Phase::Exited {
        return;
    }
    st.phase = Phase::Exited;
    st.code = read_code(&slot.exit).or(gamescope);
    for f in &slot.share_files {
        let _ = std::fs::remove_file(f);
    }
    log.line(&format!(
        "player {} exited code {}",
        st.player,
        st.code.map_or("?".to_string(), |c| c.to_string())
    ));
    let _ = split::write_state(state_dir, st);
}

/// `STEAM_GAME` = `appid` on every viewable top-level window of `display` (sway's output window is the only one),
/// as Steam does for its game: the rig's headless gamescope composites only a window with an appid. Under real
/// Steam the shortcut's compositor is tagged by Steam itself (S6.2a), so the launcher leaves this off.
fn steam_game(display: &str, appid: u32) -> Result<(), String> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, MapState, PropMode};
    use x11rb::wrapper::ConnectionExt as _;
    let e = |err: &dyn std::fmt::Display| err.to_string();
    let (conn, screen) = x11rb::connect(Some(display)).map_err(|err| e(&err))?;
    let root = conn.setup().roots.get(screen).ok_or("no X11 screen")?.root;
    let atom = conn
        .intern_atom(false, b"STEAM_GAME")
        .map_err(|err| e(&err))?
        .reply()
        .map_err(|err| e(&err))?
        .atom;
    let start = std::time::Instant::now();
    loop {
        let mut tagged = 0;
        for w in conn
            .query_tree(root)
            .map_err(|err| e(&err))?
            .reply()
            .map_err(|err| e(&err))?
            .children
        {
            let viewable = conn
                .get_window_attributes(w)
                .map_err(|err| e(&err))?
                .reply()
                .is_ok_and(|a| a.map_state == MapState::VIEWABLE);
            if viewable {
                conn.change_property32(PropMode::REPLACE, w, atom, AtomEnum::CARDINAL, &[appid])
                    .map_err(|err| e(&err))?;
                tagged += 1;
            }
        }
        conn.flush().map_err(|err| e(&err))?;
        if tagged > 0 {
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(10) {
            return Err("no viewable window in 10 s".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// sway's output window (wlroots names it `wlroots - X11-1`) made full screen on its X server through the window
/// manager (`_NET_WM_STATE_FULLSCREEN`, a client message to the root): on a desktop it opens as an ordinary window
/// (flatpak proof, item 9). It waits up to 10 s for the window. The output's size is the session's (the launcher
/// asks for its monitor's), so the tiles stay right.
fn fullscreen(display: &str, outer: (u32, u32)) -> Result<(), String> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, MapState,
    };
    let e = |err: &dyn std::fmt::Display| err.to_string();
    let (conn, screen) = x11rb::connect(Some(display)).map_err(|err| e(&err))?;
    let root = conn.setup().roots.get(screen).ok_or("no X11 screen")?.root;
    let atom = |name: &[u8]| -> Result<u32, String> {
        Ok(conn
            .intern_atom(false, name)
            .map_err(|err| e(&err))?
            .reply()
            .map_err(|err| e(&err))?
            .atom)
    };
    let (state, full, net_name, utf8) = (
        atom(b"_NET_WM_STATE")?,
        atom(b"_NET_WM_STATE_FULLSCREEN")?,
        atom(b"_NET_WM_NAME")?,
        atom(b"UTF8_STRING")?,
    );
    let children = |w: u32| -> Vec<u32> {
        conn.query_tree(w)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.children)
            .unwrap_or_default()
    };
    let start = std::time::Instant::now();
    loop {
        let mut found = None;
        // A reparenting window manager puts the window inside its frame: KWin on X11 nests it three deep (root,
        // frame, wrapper, window; TV PC desktop mode: "no sway window in 10 s"). Four levels down.
        let mut all = Vec::new();
        let mut level = children(root);
        for _ in 0..4 {
            let next: Vec<u32> = level.iter().flat_map(|&t| children(t)).collect();
            all.append(&mut level);
            level = next;
        }
        for w in all {
            let viewable = conn
                .get_window_attributes(w)
                .map_err(|err| e(&err))?
                .reply()
                .is_ok_and(|a| a.map_state == MapState::VIEWABLE);
            if !viewable {
                continue;
            }
            let name = |prop: u32, kind: u32| {
                conn.get_property(false, w, prop, kind, 0, 256)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .map(|r| String::from_utf8_lossy(&r.value).into_owned())
                    .unwrap_or_default()
            };
            let title = [
                name(net_name, utf8),
                name(AtomEnum::WM_NAME.into(), AtomEnum::STRING.into()),
            ];
            if title.iter().any(|t| t.starts_with("wlroots - ")) {
                found = Some(w);
                break;
            }
        }
        if let Some(w) = found {
            // _NET_WM_STATE_ADD = 1, source 1 (an application).
            let ev = ClientMessageEvent::new(32, w, state, [1, full, 0, 1, 0]);
            conn.send_event(
                false,
                root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                ev,
            )
            .map_err(|err| e(&err))?;
            conn.flush().map_err(|err| e(&err))?;
            let _ = outer;
            // A window manager that has not managed the window yet drops the request (KWin X11, TV PC: the window stayed maximized under the panel): asked again until its state says full screen.
            std::thread::sleep(Duration::from_millis(250));
            let now = conn
                .get_property(false, w, state, AtomEnum::ATOM, 0, 32)
                .ok()
                .and_then(|c| c.reply().ok())
                .and_then(|r| r.value32().map(|v| v.collect::<Vec<u32>>()))
                .unwrap_or_default();
            if now.contains(&full) {
                return Ok(());
            }
        }
        if start.elapsed() > Duration::from_secs(10) {
            return Err("sway's window not full screen in 10 s".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
