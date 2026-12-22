//! A split player's own X server (splitall, no gamescope per player). A game that draws only
//! through X11 (LWJGL 2 before 1.13, GLFW up to 1.21.x, the launcher's own pick screen) gets a rootful Xwayland at
//! its tile's size: one Wayland window of sway (found by the agent below the process it started, as a game's own
//! window is), one X server per player, so each X server has exactly one client window and its own keyboard focus.
//! `playergency-launcher --split-x11 <W>x<H> -- <cmd…>` (and the rig's `pgl-rig-probe --xwayland`) run [`serve`]:
//! the server first, then the command with `DISPLAY` set to it, then the server is closed when the command ends.

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The first display number tried: clear of a desktop's (`:0`, `:1`) and of the X servers Steam and gamescope start.
pub const FIRST_DISPLAY: u32 = 32;
/// The last one tried.
pub const LAST_DISPLAY: u32 = 99;
/// How long a server gets to end by itself (it removes its lock and its socket then).
#[cfg(unix)]
const STOP_WAIT: Duration = Duration::from_secs(2);
/// How long a new server gets to open its socket.
pub const SERVER_WAIT: Duration = Duration::from_secs(10);

/// `<W>x<H>`, both from 1 to 16384.
pub fn parse_size(s: &str) -> Option<(u32, u32)> {
    let (w, h) = s.split_once('x')?;
    let n = |v: &str| v.parse::<u32>().ok().filter(|n| (1..=16384).contains(n));
    Some((n(w)?, n(h)?))
}

/// The socket of display `d` under `tmp` (`/tmp`).
pub fn socket(tmp: &Path, d: u32) -> std::path::PathBuf {
    tmp.join(".X11-unix").join(format!("X{d}"))
}

fn lock(tmp: &Path, d: u32) -> std::path::PathBuf {
    tmp.join(format!(".X{d}-lock"))
}

/// The pid in display `d`'s lock file.
fn lock_pid(tmp: &Path, d: u32) -> Option<u32> {
    std::fs::read_to_string(lock(tmp, d))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// The first display from `from` up to [`LAST_DISPLAY`] with neither a socket nor a lock file under `tmp`, or with
/// what a killed server of this user's left there: its lock names no process and nobody answers on its socket. Nothing
/// is removed here: the X server that starts on it replaces a dead lock and socket itself, under its own lock.
pub fn free_display(tmp: &Path, from: u32) -> Option<u32> {
    let there = |p: &Path| std::fs::symlink_metadata(p).is_ok();
    (from..=LAST_DISPLAY).find(|d| {
        let (lock, socket) = (lock(tmp, *d), socket(tmp, *d));
        if !there(&lock) {
            return !there(&socket);
        }
        ours(&lock)
            && lock_pid(tmp, *d).is_some_and(dead)
            && (!there(&socket) || (ours(&socket) && unanswered(&socket)))
    })
}

/// Whether this user owns `file` (another user's leftovers cannot be replaced in `/tmp`).
fn ours(file: &Path) -> bool {
    use crate::os::fs::MetadataExt;
    std::fs::symlink_metadata(file)
        .is_ok_and(|m| m.uid() == crate::os::rustix::process::geteuid().as_raw())
}

#[cfg(unix)]
fn pid_of(pid: u32) -> Option<rustix::process::Pid> {
    rustix::process::Pid::from_raw(i32::try_from(pid).ok()?)
}

/// No process has `pid` (one of another user's counts as there).
#[cfg(unix)]
fn dead(pid: u32) -> bool {
    pid_of(pid)
        .is_some_and(|p| rustix::process::test_kill_process(p) == Err(rustix::io::Errno::SRCH))
}

/// Nobody listens on `socket`. Asked only of one whose lock is dead: its server may be in another PID namespace.
fn unanswered(socket: &Path) -> bool {
    crate::os::net::UnixStream::connect(socket)
        .is_err_and(|e| e.kind() == std::io::ErrorKind::ConnectionRefused)
}

// No X server on Windows: what is there is taken.
#[cfg(windows)]
fn dead(_pid: u32) -> bool {
    false
}

/// The server's arguments: rootful at the tile's size, never reset when the last client goes (an LWJGL 2 game opens
/// and closes connections while it starts), no TCP.
pub fn server_args(d: u32, size: (u32, u32)) -> Vec<String> {
    vec![
        format!(":{d}"),
        "-geometry".into(),
        format!("{}x{}", size.0, size.1),
        "-noreset".into(),
        "-nolisten".into(),
        "tcp".into(),
    ]
}

/// Starts a server on the first free display (another one if a display was taken meanwhile, e.g. an abstract
/// socket of the host's that no file shows): the server and its display number.
pub fn start(xwayland: &str, size: (u32, u32)) -> Result<(Child, u32), String> {
    start_in(Path::new("/tmp"), xwayland, size)
}

/// [`start`] with the displays' folder given (`/tmp`; the tests').
fn start_in(tmp: &Path, xwayland: &str, size: (u32, u32)) -> Result<(Child, u32), String> {
    let mut from = FIRST_DISPLAY;
    let mut last = String::from("no free display");
    for _ in 0..8 {
        let d = free_display(tmp, from).ok_or_else(|| last.clone())?;
        let mut server = Command::new(xwayland)
            .args(server_args(d, size))
            .stdin(Stdio::null())
            .spawn()
            .map_err(|e| format!("{xwayland}: {e}"))?;
        let t = Instant::now();
        loop {
            // Ours: its lock names it and its socket is there and answers – not a killed server's leftovers, nor the
            // server of another player who started at the same moment (ours ends then, and the next display is tried).
            if lock_pid(tmp, d) == Some(server.id())
                && crate::os::net::UnixStream::connect(socket(tmp, d)).is_ok()
            {
                return Ok((server, d));
            }
            if let Ok(Some(status)) = server.try_wait() {
                last = format!("{xwayland} :{d} ended: {status}");
                break;
            }
            if t.elapsed() > SERVER_WAIT {
                stop(&mut server);
                last = format!("{xwayland} :{d}: no socket in {} s", SERVER_WAIT.as_secs());
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        from = d + 1;
    }
    Err(last)
}

/// Runs `cmd` on its own X server at `size` and returns its exit code (127 when it could not start); the server is
/// closed after it.
pub fn serve(xwayland: &str, size: (u32, u32), cmd: &[String]) -> i32 {
    let Some((program, args)) = cmd.split_first() else {
        eprintln!("split x11: no command");
        return 2;
    };
    let (mut server, d) = match start(xwayland, size) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("split x11: {e}");
            return 127;
        }
    };
    // Where the agent finds this player's X server (his own keyboard goes there, `split::seats`).
    let file =
        std::env::var_os("XDG_RUNTIME_DIR").map(|r| Path::new(&r).join(super::seats::DISPLAY_FILE));
    if let Some(f) = &file {
        let tmp = f.with_extension("tmp");
        let _ = std::fs::write(&tmp, format!("{d}\n")).and_then(|()| std::fs::rename(&tmp, f));
    }
    // No Wayland for the command: a GLFW 3.4 or SDL game would otherwise take sway's socket beside the X server.
    let code = match Command::new(program)
        .args(args)
        .env("DISPLAY", format!(":{d}"))
        .env_remove("WAYLAND_DISPLAY")
        .status()
    {
        Ok(s) => s.code().unwrap_or(128),
        Err(e) => {
            eprintln!("split x11: {program}: {e}");
            127
        }
    };
    if let Some(f) = &file {
        let _ = std::fs::remove_file(f);
    }
    stop(&mut server);
    code
}

/// Ends the server: asked first, so it removes its lock and its socket; killed when it does not.
fn stop(server: &mut Child) {
    #[cfg(unix)]
    if let Some(pid) = pid_of(server.id())
        && let Ok(None) = server.try_wait()
    {
        let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
        let t = Instant::now();
        while t.elapsed() < STOP_WAIT {
            if let Ok(Some(_)) = server.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let _ = server.kill();
    let _ = server.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(parse_size("1280x400"), Some((1280, 400)));
        for bad in [
            "1280",
            "0x400",
            "x400",
            "1280x",
            "-1x2",
            "99999x1",
            "1280x400x2",
        ] {
            assert_eq!(parse_size(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_display_with_a_socket_or_a_lock_is_taken() {
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path();
        std::fs::create_dir(t.join(".X11-unix")).unwrap();
        assert_eq!(free_display(t, FIRST_DISPLAY), Some(32));
        std::fs::write(socket(t, 32), "").unwrap();
        std::fs::write(t.join(".X33-lock"), "").unwrap();
        assert_eq!(free_display(t, FIRST_DISPLAY), Some(34));
        assert_eq!(free_display(t, LAST_DISPLAY + 1), None);
        assert_eq!(
            server_args(34, (640, 800)),
            [
                ":34",
                "-geometry",
                "640x800",
                "-noreset",
                "-nolisten",
                "tcp"
            ]
        );
    }

    /// A killed server leaves its lock and its socket: the lock's pid is dead and nobody answers on the socket.
    #[cfg(unix)]
    #[test]
    fn a_dead_servers_leftovers_are_free_and_a_live_ones_never() {
        use std::os::unix::net::UnixListener;
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path();
        std::fs::create_dir(t.join(".X11-unix")).unwrap();
        let lock = |d: u32, pid: u32| {
            std::fs::write(t.join(format!(".X{d}-lock")), format!("{pid:10}\n")).unwrap();
        };
        let mut gone = Command::new("true").spawn().unwrap();
        let dead = gone.id();
        gone.wait().unwrap();
        // 32: a killed server's: both files there, nobody behind them.
        drop(UnixListener::bind(socket(t, 32)).unwrap());
        lock(32, dead);
        assert_eq!(free_display(t, 32), Some(32));
        // 33: the lock of a running process. 34: a lock that names nobody here, but its socket answers (a server of
        // another PID namespace). 35: no lock, its socket answers.
        lock(33, std::process::id());
        let _a = UnixListener::bind(socket(t, 34)).unwrap();
        lock(34, dead);
        let _b = UnixListener::bind(socket(t, 35)).unwrap();
        // 36: a lock that cannot be read as a pid.
        std::fs::write(t.join(".X36-lock"), "x").unwrap();
        assert_eq!(free_display(t, 33), Some(37));
        // Looking removes nothing.
        assert!(t.join(".X32-lock").exists() && socket(t, 34).exists());
    }

    /// A stand-in for Xwayland: the lock with its pid, a listening socket, both gone on SIGTERM (as X's own exit).
    #[cfg(unix)]
    const FAKE_X: &str = r#"#!/usr/bin/env python3
import os, signal, socket, sys, time
tmp, d = os.path.dirname(os.path.abspath(__file__)), sys.argv[1][1:]
lock, sock = f"{tmp}/.X{d}-lock", f"{tmp}/.X11-unix/X{d}"
def alive(pid):
    try: os.kill(pid, 0)
    except ProcessLookupError: return False
    return True
time.sleep(0.05)
try: fd = os.open(lock, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o444)
except FileExistsError:
    if alive(int(open(lock).read())): sys.exit(1)
    os.unlink(lock); fd = os.open(lock, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o444)
os.write(fd, b"%10d\n" % os.getpid()); os.close(fd)
time.sleep(0.2)
if os.path.exists(sock): os.unlink(sock)
s = socket.socket(socket.AF_UNIX); s.bind(sock); s.listen(8)
def end(*_):
    os.unlink(sock); os.unlink(lock); os._exit(0)
signal.signal(signal.SIGTERM, end)
while True: time.sleep(1)
"#;

    #[cfg(unix)]
    fn fake_x(t: &Path) -> String {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir(t.join(".X11-unix")).unwrap();
        let x = t.join("Xwayland");
        std::fs::write(&x, FAKE_X).unwrap();
        std::fs::set_permissions(&x, std::fs::Permissions::from_mode(0o755)).unwrap();
        x.display().to_string()
    }

    #[cfg(unix)]
    #[test]
    fn a_closed_server_leaves_its_display_free() {
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path();
        let x = fake_x(t);
        for _ in 0..3 {
            let (mut server, d) = start_in(t, &x, (640, 400)).unwrap();
            assert_eq!(d, FIRST_DISPLAY, "the same number every session");
            stop(&mut server);
            assert!(!socket(t, d).exists() && !t.join(format!(".X{d}-lock")).exists());
        }
        // Killed (the whole session was): the leftovers do not cost the number either.
        let (mut server, d) = start_in(t, &x, (640, 400)).unwrap();
        server.kill().unwrap();
        server.wait().unwrap();
        assert!(t.join(format!(".X{d}-lock")).exists());
        let (mut server, again) = start_in(t, &x, (640, 400)).unwrap();
        assert_eq!(again, d);
        assert!(std::os::unix::net::UnixStream::connect(socket(t, d)).is_ok());
        stop(&mut server);
    }

    /// Four players starting at once, over a killed server's leftovers: each gets a server of his own.
    #[cfg(unix)]
    #[test]
    fn players_starting_together_never_share_a_server() {
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path();
        let x = fake_x(t);
        let mut got: Vec<(Child, u32)> = std::thread::scope(|s| {
            let all: Vec<_> = (0..4)
                .map(|_| s.spawn(|| start_in(t, &x, (640, 400)).unwrap()))
                .collect();
            all.into_iter().map(|h| h.join().unwrap()).collect()
        });
        for (server, d) in &mut got {
            assert!(server.try_wait().unwrap().is_none(), ":{d} runs");
        }
        let mut displays: Vec<u32> = got.iter().map(|(_, d)| *d).collect();
        displays.sort_unstable();
        displays.dedup();
        assert_eq!(displays.len(), 4, "{displays:?}");
        for (server, _) in &mut got {
            stop(server);
        }
    }

    /// A server that cannot start is 127, no command 2 (the real server: the rig's split sessions).
    #[cfg(unix)]
    #[test]
    fn a_server_that_cannot_start_is_127() {
        assert_eq!(
            serve("/nonexistent/Xwayland", (640, 400), &["true".into()]),
            127
        );
        assert_eq!(serve("true", (640, 400), &[]), 2);
    }
}
