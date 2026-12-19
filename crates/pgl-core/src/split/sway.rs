//! The split session's compositor, sway (stage 4b, call after the Flatpak proof: one chain on every channel).
//!
//! sway runs nested on wlroots' X11 backend (Steam's game Xwayland in Gaming Mode, the desktop's X server or
//! Xwayland on a desktop). Each player's gamescope is a Wayland client of it; its window is found by the pid sway
//! reads from the client's socket – the pid of the gamescope the agent started – and floated onto the player's tile.
//! A `for_window [pid=P]` rule floats, sizes and places it as it maps; the agent also checks the tree every tick and
//! moves a window whose rectangle is not its tile's ([`place_command`]).
//!
//! The IPC is i3's: `"i3-ipc"`, a u32 length, a u32 type (native endian), the payload; the reply has the same
//! header. Only `RUN_COMMAND` (0) and `GET_TREE` (4) are used.

use super::Tile;
use crate::os::net::UnixStream;
use std::io::{Read, Write};
use std::path::Path;

const MAGIC: &[u8; 6] = b"i3-ipc";
pub const RUN_COMMAND: u32 = 0;
pub const GET_TREE: u32 = 4;
/// The largest reply read (a tree of a few windows is a few kB).
const REPLY_MAX: usize = 8 << 20;

/// One IPC message: header and payload.
pub fn frame(kind: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(14 + payload.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(
        &u32::try_from(payload.len())
            .unwrap_or(u32::MAX)
            .to_ne_bytes(),
    );
    out.extend_from_slice(&kind.to_ne_bytes());
    out.extend_from_slice(payload);
    out
}

/// A connection to sway's IPC socket (`$SWAYSOCK`).
pub struct Ipc {
    stream: UnixStream,
}

impl Ipc {
    pub fn connect(socket: &Path) -> std::io::Result<Ipc> {
        let stream = UnixStream::connect(socket)?;
        stream.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
        stream.set_write_timeout(Some(std::time::Duration::from_secs(5)))?;
        Ok(Ipc { stream })
    }

    /// One request and its reply's payload.
    pub fn request(&mut self, kind: u32, payload: &str) -> std::io::Result<Vec<u8>> {
        self.stream.write_all(&frame(kind, payload.as_bytes()))?;
        let mut head = [0u8; 14];
        self.stream.read_exact(&mut head)?;
        if &head[..6] != MAGIC {
            return Err(std::io::Error::other("not an i3-ipc reply"));
        }
        let len = u32::from_ne_bytes([head[6], head[7], head[8], head[9]]) as usize;
        if len > REPLY_MAX {
            return Err(std::io::Error::other("i3-ipc reply too large"));
        }
        let mut body = vec![0u8; len];
        self.stream.read_exact(&mut body)?;
        Ok(body)
    }

    /// Runs a command list; `Err` names the first command sway refused.
    pub fn command(&mut self, cmd: &str) -> Result<(), String> {
        let body = self.request(RUN_COMMAND, cmd).map_err(|e| e.to_string())?;
        command_result(&body)
    }

    pub fn tree(&mut self) -> Result<serde_json::Value, String> {
        let body = self.request(GET_TREE, "").map_err(|e| e.to_string())?;
        serde_json::from_slice(&body).map_err(|e| format!("tree: {e}"))
    }
}

/// `Ok` when every command of a `RUN_COMMAND` reply succeeded.
pub fn command_result(body: &[u8]) -> Result<(), String> {
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|e| format!("reply: {e}"))?;
    let list = v.as_array().ok_or("reply: not a list")?;
    match list
        .iter()
        .find(|r| r.get("success").and_then(|s| s.as_bool()) != Some(true))
    {
        None => Ok(()),
        Some(r) => Err(r
            .get("error")
            .and_then(|e| e.as_str())
            .unwrap_or("refused")
            .to_string()),
    }
}

/// A client window in the tree: its pid, rectangle and whether it has the focus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    pub id: i64,
    pub pid: u32,
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
    pub focused: bool,
}

/// Every window of a `GET_TREE` reply (tiled and floating), in tree order.
pub fn windows(tree: &serde_json::Value) -> Vec<Window> {
    let mut out = Vec::new();
    walk(tree, &mut out);
    out
}

fn walk(node: &serde_json::Value, out: &mut Vec<Window>) {
    let int = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_i64()).unwrap_or(0);
    if let Some(pid) = node
        .get("pid")
        .and_then(|p| p.as_u64())
        .and_then(|p| u32::try_from(p).ok())
        && pid > 0
    {
        let r = node.get("rect").cloned().unwrap_or_default();
        out.push(Window {
            id: int(node, "id"),
            pid,
            x: int(&r, "x"),
            y: int(&r, "y"),
            w: int(&r, "width"),
            h: int(&r, "height"),
            focused: node.get("focused").and_then(|f| f.as_bool()) == Some(true),
        });
    }
    for key in ["nodes", "floating_nodes"] {
        for c in node
            .get(key)
            .and_then(|n| n.as_array())
            .into_iter()
            .flatten()
        {
            walk(c, out);
        }
    }
}

/// The commands that put a window on its tile (floating, no border, the tile's size and place).
fn placement(t: &Tile) -> String {
    format!(
        "floating enable, border none, resize set {} {}, move absolute position {} {}",
        t.w, t.h, t.x, t.y
    )
}

/// The rule that floats, sizes and places player `t.player`'s gamescope window (pid `pid`) whenever it maps. Its
/// commands are quoted: unquoted, IPC splits the line at the commas and runs all but the first at once (on
/// nothing). No `border` (`default_floating_border none` covers it).
pub fn rule(t: &Tile, pid: u32) -> String {
    format!(
        "for_window [pid={pid}] \"floating enable, resize set {} {}, move absolute position {} {}\"",
        t.w, t.h, t.x, t.y
    )
}

/// The command that puts that window on its tile now.
pub fn place_command(t: &Tile, pid: u32) -> String {
    format!("[pid={pid}] {}", placement(t))
}

/// Whether `w` covers exactly `t`.
pub fn on_tile(w: &Window, t: &Tile) -> bool {
    (w.x, w.y, w.w, w.h)
        == (
            i64::from(t.x),
            i64::from(t.y),
            i64::from(t.w),
            i64::from(t.h),
        )
}

/// The line the agent logs for a window it found on its tile: the KWin script's line of before stage 4b, so `rig split check` reads
/// both (`pgl-splitscreen: tiled pgl-player-<N> <x>,<y> <w>x<h> pid <pid> by pid`). `pid` is the process the agent
/// started for the player (its gamescope, or in the plain chain the game's sandbox), which owns the window.
pub fn tiled_line(player: u8, w: &Window, pid: u32) -> String {
    format!(
        "pgl-splitscreen: tiled pgl-player-{player} {},{} {}x{} pid {pid} by pid",
        w.x, w.y, w.w, w.h
    )
}

/// The command that puts window `id` (sway's con_id) on tile `t` now.
pub fn place_con_command(t: &Tile, id: i64) -> String {
    format!("[con_id={id}] {}", placement(t))
}

/// Whether `pid` is `root` or a process below it, by the parents in `proc_root` (`/proc`). In the plain chain
/// (splitchain step 2) a player's window belongs to its game (java, under the sandbox the agent started), not to
/// the started process itself as a gamescope's does.
pub fn descends_from(proc_root: &Path, pid: u32, root: u32) -> bool {
    let mut p = pid;
    for _ in 0..64 {
        if p == root {
            return true;
        }
        if p <= 1 {
            return false;
        }
        let Some(pp) = std::fs::read_to_string(proc_root.join(p.to_string()).join("stat"))
            .ok()
            .and_then(|s| {
                s.rsplit_once(')')
                    .and_then(|(_, rest)| rest.split_whitespace().nth(1))
                    .and_then(|v| v.parse::<u32>().ok())
            })
        else {
            return false;
        };
        p = pp;
    }
    false
}

/// The window of the player whose started process is `root`: the window with that pid, else (the plain chain) one
/// whose process descends from it.
pub fn window_of<'a>(proc_root: &Path, windows: &'a [Window], root: u32) -> Option<&'a Window> {
    windows.iter().find(|w| w.pid == root).or_else(|| {
        (root > 1)
            .then(|| {
                windows
                    .iter()
                    .find(|w| descends_from(proc_root, w.pid, root))
            })
            .flatten()
    })
}

/// What [`Placer`] remembers between two looks: the rectangle last logged per player, the player that had the focus.
#[derive(Debug, Default)]
pub struct Placer {
    logged: std::collections::BTreeMap<u8, Window>,
    active: Option<u8>,
}

impl Placer {
    /// The player whose window had the focus at the last look.
    pub fn active(&self) -> Option<u8> {
        self.active
    }

    /// One look at sway's tree: every listed player's window (`pids`: player, gamescope pid) put on its tile when
    /// it is not; the keyboard-and-mouse player's window (`pin`) given the focus back when another has it. Returns
    /// the lines to log: a `tiled` line each time a window is found on its tile with a new rectangle, `active
    /// pgl-player-<N>` when the focus moved to a player, `pinned pgl-player-<N>` when it was taken back (the KWin
    /// script's lines; `rig split check` reads them).
    pub fn look(
        &mut self,
        ipc: &mut Ipc,
        tiles: &[Tile],
        pids: &[(u8, u32)],
        pin: Option<u8>,
    ) -> Result<Vec<String>, String> {
        let windows = windows(&ipc.tree()?);
        let mut lines = Vec::new();
        for &(n, pid) in pids {
            let (Some(tile), Some(w)) = (
                tiles.iter().find(|t| t.player == n),
                window_of(Path::new("/proc"), &windows, pid),
            ) else {
                continue;
            };
            if !on_tile(w, tile) {
                ipc.command(&place_con_command(tile, w.id))
                    .map_err(|e| format!("player {n}: place: {e}"))?;
                continue;
            }
            let same = self
                .logged
                .get(&n)
                .is_some_and(|o| (o.x, o.y, o.w, o.h, o.pid) == (w.x, w.y, w.w, w.h, w.pid));
            if !same {
                lines.push(tiled_line(n, w, pid));
                self.logged.insert(n, w.clone());
            }
        }
        let focused = (windows.iter().find(|w| w.focused))
            .and_then(|w| {
                pids.iter()
                    .find(|(_, p)| *p == w.pid || descends_from(Path::new("/proc"), w.pid, *p))
            })
            .map(|(n, _)| *n);
        if focused.is_some() && focused != self.active {
            self.active = focused;
            lines.push(format!(
                "pgl-splitscreen: active pgl-player-{}",
                focused.unwrap_or(0)
            ));
        }
        if let Some((n, pid)) = pin.and_then(|p| pids.iter().find(|(n, _)| *n == p))
            && focused != Some(*n)
            && let Some(w) = window_of(Path::new("/proc"), &windows, *pid)
        {
            ipc.command(&format!("[con_id={}] focus", w.id))?;
            lines.push(format!("pgl-splitscreen: pinned pgl-player-{n}"));
        }
        Ok(lines)
    }
}

/// sway's config for a split session: the output at the session's size, nothing drawn but the players' windows
/// (no bar – none is configured –, no borders, no Xwayland of its own: each gamescope brings one), focus only where
/// the agent puts it (never by the pointer), the pointer hidden once it rests, and the agent started once.
pub fn config(w: u32, h: u32, agent_sh: &Path) -> String {
    format!(
        "# The Playergency launcher's split-screen session (pgl_core::split::sway).\n\
         xwayland disable\n\
         output * mode --custom {w}x{h}\n\
         default_border none\n\
         default_floating_border none\n\
         floating_maximum_size -1 x -1\n\
         floating_minimum_size 1 x 1\n\
         focus_follows_mouse no\n\
         mouse_warping none\n\
         focus_on_window_activation none\n\
         seat * hide_cursor 1000\n\
         exec {}\n",
        super::sh_quote(&agent_sh.display().to_string())
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_i3_ipc() {
        let f = frame(RUN_COMMAND, b"exit");
        assert_eq!(&f[..6], b"i3-ipc");
        assert_eq!(u32::from_ne_bytes([f[6], f[7], f[8], f[9]]), 4);
        assert_eq!(u32::from_ne_bytes([f[10], f[11], f[12], f[13]]), 0);
        assert_eq!(&f[14..], b"exit");
    }

    #[test]
    fn command_results() {
        assert!(command_result(br#"[{"success":true},{"success":true}]"#).is_ok());
        assert_eq!(
            command_result(br#"[{"success":true},{"success":false,"error":"No matching node."}]"#),
            Err("No matching node.".into())
        );
        assert!(command_result(b"{}").is_err());
    }

    #[test]
    fn windows_from_a_tree() {
        let tree: serde_json::Value = serde_json::from_str(
            r#"{"id":1,"type":"root","nodes":[{"id":3,"type":"output","nodes":[{"id":4,"type":"workspace",
            "nodes":[{"id":7,"pid":42,"focused":false,"rect":{"x":0,"y":0,"width":1280,"height":400}}],
            "floating_nodes":[{"id":8,"pid":43,"focused":true,"rect":{"x":0,"y":400,"width":1280,"height":400}}]}]}]}"#,
        )
        .unwrap();
        let w = windows(&tree);
        assert_eq!(w.len(), 2);
        assert_eq!((w[0].pid, w[0].h, w[0].focused), (42, 400, false));
        assert_eq!((w[1].pid, w[1].y, w[1].focused), (43, 400, true));
        let t = Tile {
            player: 2,
            x: 0,
            y: 400,
            w: 1280,
            h: 400,
        };
        assert!(on_tile(&w[1], &t) && !on_tile(&w[0], &t));
        assert_eq!(
            tiled_line(2, &w[1], 43),
            "pgl-splitscreen: tiled pgl-player-2 0,400 1280x400 pid 43 by pid"
        );
    }

    #[test]
    fn a_window_belongs_to_the_player_whose_process_it_descends_from() {
        let tmp = tempfile::tempdir().unwrap();
        for (pid, ppid) in [(10, 1), (11, 10), (12, 11), (20, 1), (21, 20)] {
            let d = tmp.path().join(pid.to_string());
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("stat"), format!("{pid} (x y) S {ppid} 1")).unwrap();
        }
        assert!(descends_from(tmp.path(), 12, 10) && descends_from(tmp.path(), 10, 10));
        assert!(!descends_from(tmp.path(), 12, 20) && !descends_from(tmp.path(), 99, 10));
        let win = |id, pid| Window {
            id,
            pid,
            x: 0,
            y: 0,
            w: 1,
            h: 1,
            focused: false,
        };
        let ws = [win(5, 21), win(6, 12), win(7, 10)];
        assert_eq!(
            window_of(tmp.path(), &ws, 10).map(|w| w.id),
            Some(7),
            "its own pid first"
        );
        assert_eq!(window_of(tmp.path(), &ws[..2], 10).map(|w| w.id), Some(6));
        assert_eq!(window_of(tmp.path(), &ws, 20).map(|w| w.id), Some(5));
        assert_eq!(window_of(tmp.path(), &ws, 0), None);
        let t = Tile {
            player: 1,
            x: 0,
            y: 400,
            w: 1280,
            h: 400,
        };
        assert_eq!(
            place_con_command(&t, 6),
            "[con_id=6] floating enable, border none, resize set 1280 400, move absolute position 0 400"
        );
    }

    #[test]
    fn rule_and_place() {
        let t = Tile {
            player: 1,
            x: 0,
            y: 0,
            w: 640,
            h: 800,
        };
        assert_eq!(
            rule(&t, 9),
            "for_window [pid=9] \"floating enable, resize set 640 800, move absolute position 0 0\""
        );
        assert!(place_command(&t, 9).starts_with("[pid=9] floating enable"));
        let c = config(1280, 800, Path::new("/run/x/agent.sh"));
        assert!(c.contains("output * mode --custom 1280x800\n"));
        assert!(c.contains("exec '/run/x/agent.sh'\n"));
        assert!(c.contains("xwayland disable\n"));
    }
}
