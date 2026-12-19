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

/// The first display from `from` up to [`LAST_DISPLAY`] with neither a socket nor a lock file under `tmp`.
pub fn free_display(tmp: &Path, from: u32) -> Option<u32> {
    (from..=LAST_DISPLAY)
        .find(|d| !socket(tmp, *d).exists() && !tmp.join(format!(".X{d}-lock")).exists())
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
    let tmp = Path::new("/tmp");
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
            if socket(tmp, d).exists() {
                return Ok((server, d));
            }
            if let Ok(Some(status)) = server.try_wait() {
                last = format!("{xwayland} :{d} ended: {status}");
                break;
            }
            if t.elapsed() > SERVER_WAIT {
                let _ = server.kill();
                let _ = server.wait();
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
    let _ = server.kill();
    let _ = server.wait();
    code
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
