//! The split agent's own keyboards and mice (splitall step 2, `pgl_core::split::seats`): every keyboard-and-mouse
//! player with his own devices gets their evdev events forwarded by this thread – keys into his own X server by
//! XTEST, his mouse as a virtual pointer of his own sway seat (`p<N>`), whose cursor is kept inside his tile. Nothing
//! is grabbed: the devices are read, as the pad watch reads pads.
//!
//! Each player's X server gets the launcher's keyboard layout when the forwarder first reaches it (a Polish launcher gives Polish – AltGr letters –, any other language English; never the desktop's layout):
//! [`apply_layout`] with the plan's [`seats::KeyLayout`].

use pgl_core::split::seats::{self, Confine, Ev};
use pgl_core::split::{AgentPlan, Tile, sway};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_pointer, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::ConnectionExt as _;
use x11rb::protocol::xtest::ConnectionExt as _;

/// The Wayland side: the seats' names as sway announces them.
#[derive(Default)]
struct Wl {
    seats: Vec<(wl_seat::WlSeat, Option<String>)>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Wl {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Wl {
    fn event(
        st: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Name { name } = event
            && let Some(e) = st.seats.iter_mut().find(|(s, _)| s == seat)
        {
            e.1 = Some(name);
        }
    }
}

impl Dispatch<ZwlrVirtualPointerManagerV1, ()> for Wl {
    fn event(
        _: &mut Self,
        _: &ZwlrVirtualPointerManagerV1,
        _: <ZwlrVirtualPointerManagerV1 as wayland_client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrVirtualPointerV1, ()> for Wl {
    fn event(
        _: &mut Self,
        _: &ZwlrVirtualPointerV1,
        _: <ZwlrVirtualPointerV1 as wayland_client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// One player's devices and where they go.
struct Player {
    n: u8,
    runtime: PathBuf,
    files: Vec<(PathBuf, std::fs::File)>,
    pointer: ZwlrVirtualPointerV1,
    confine: Confine,
    /// His X server's display and our connection to it.
    x: Option<(String, x11rb::rust_connection::RustConnection)>,
    /// Motion of the report being read (`SYN_REPORT` sends it).
    dx: i32,
    dy: i32,
}

/// Puts `layout` into the X server of `c` ([`seats::layout_keys`], [`seats::layout_modmap`]): the nine Polish letters
/// and right Alt's keysyms, right Alt's modifier. Returns how many keys were written.
pub fn apply_layout(
    c: &impl x11rb::connection::Connection,
    layout: seats::KeyLayout,
) -> Result<usize, String> {
    let e = |e: &dyn std::fmt::Display| e.to_string();
    let keys = seats::layout_keys(layout);
    for (code, syms) in &keys {
        c.change_keyboard_mapping(1, *code, 6, syms)
            .map_err(|x| e(&x))?;
    }
    let mods = (c.get_modifier_mapping())
        .map_err(|x| e(&x))?
        .reply()
        .map_err(|x| e(&x))?;
    let (_, map) = seats::layout_modmap(&mods.keycodes, mods.keycodes_per_modifier(), layout);
    // Busy: a modifier is held right now; tried again a moment later, then left (the letters' keysyms are in).
    for _ in 0..10 {
        let r = (c.set_modifier_mapping(&map))
            .map_err(|x| e(&x))?
            .reply()
            .map_err(|x| e(&x))?;
        if r.status == x11rb::protocol::xproto::MappingStatus::SUCCESS {
            return Ok(keys.len());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("the modifier map stayed busy".into())
}

/// Starts the forwarding thread when some player has his own devices; its errors go to the agent's log through
/// `log`.
pub fn start(
    plan: &AgentPlan,
    tiles: &[Tile],
    runtime_base: &Path,
    log: impl Fn(String) + Send + 'static,
) -> Option<std::thread::JoinHandle<()>> {
    let own: Vec<(u8, Vec<PathBuf>)> = plan
        .slots
        .iter()
        .filter(|s| !s.kbm_nodes.is_empty())
        .map(|s| (s.player, s.kbm_nodes.clone()))
        .collect();
    if own.is_empty() {
        return None;
    }
    let tiles = tiles.to_vec();
    let base = runtime_base.to_path_buf();
    let layout = plan.keys;
    std::thread::Builder::new()
        .name("split-seats".into())
        .spawn(move || {
            if let Err(e) = run(&own, &tiles, &base, layout, &log) {
                log(format!("seats: {e}"));
            }
        })
        .ok()
}

fn run(
    own: &[(u8, Vec<PathBuf>)],
    tiles: &[Tile],
    base: &Path,
    layout: seats::KeyLayout,
    log: &impl Fn(String),
) -> Result<(), String> {
    use pgl_core::os::fs::OpenOptionsExt;
    let socket = std::env::var_os("SWAYSOCK").ok_or("no SWAYSOCK")?;
    let mut ipc = sway::Ipc::connect(Path::new(&socket)).map_err(|e| e.to_string())?;
    let players: Vec<u8> = own.iter().map(|(n, _)| *n).collect();
    for c in seats::setup_commands(&players, tiles) {
        if let Err(e) = ipc.command(&c) {
            log(format!("seats: {c}: {e}"));
        }
    }
    let conn = Connection::connect_to_env().map_err(|e| format!("wayland: {e}"))?;
    let (globals, mut queue) =
        registry_queue_init::<Wl>(&conn).map_err(|e| format!("wayland: {e}"))?;
    let qh = queue.handle();
    let manager: ZwlrVirtualPointerManagerV1 = globals
        .bind(&qh, 1..=2, ())
        .map_err(|e| format!("no virtual pointer in sway: {e}"))?;
    let mut wl = Wl::default();
    for g in globals.contents().clone_list() {
        if g.interface == "wl_seat" && g.version >= 2 {
            let s: wl_seat::WlSeat = globals.registry().bind(g.name, 2, &qh, ());
            wl.seats.push((s, None));
        }
    }
    queue
        .roundtrip(&mut wl)
        .map_err(|e| format!("wayland: {e}"))?;
    let mut ps = Vec::new();
    for (n, nodes) in own {
        let name = seats::seat_name(*n);
        let seat = wl
            .seats
            .iter()
            .find(|(_, s)| s.as_deref() == Some(name.as_str()))
            .map(|(s, _)| s.clone())
            .ok_or_else(|| format!("no sway seat {name}"))?;
        let tile = *tiles
            .iter()
            .find(|t| t.player == *n)
            .ok_or_else(|| format!("no tile for player {n}"))?;
        let mut files = Vec::new();
        for node in nodes {
            match std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(pgl_core::os::libc::O_NONBLOCK | pgl_core::os::libc::O_CLOEXEC)
                .open(node)
            {
                Ok(f) => files.push((node.clone(), f)),
                Err(e) => log(format!("player {n}: {}: {e}", node.display())),
            }
        }
        log(format!(
            "seats: player {n} on seat {name}: {} device(s)",
            files.len()
        ));
        ps.push(Player {
            n: *n,
            runtime: base.join(format!("p{n}")),
            files,
            pointer: manager.create_virtual_pointer(Some(&seat), &qh, ()),
            confine: Confine::new(tile),
            x: None,
            dx: 0,
            dy: 0,
        });
    }
    conn.flush().map_err(|e| format!("wayland: {e}"))?;
    let started = Instant::now();
    let mut warps: Vec<(u8, (i32, i32))> = Vec::new();
    let mut last_look = Instant::now() - Duration::from_secs(1);
    loop {
        // His X server comes and goes (a rejoin, the pick screen): its display file says which one is there.
        if last_look.elapsed() > Duration::from_millis(250) {
            last_look = Instant::now();
            for p in &mut ps {
                let now = seats::display_of(&p.runtime);
                if now.as_deref() != p.x.as_ref().map(|(d, _)| d.as_str()) {
                    p.x = now.and_then(|d| {
                        x11rb::connect(Some(&d)).ok().map(|(c, _)| {
                            log(format!("seats: player {} keys to {d}", p.n));
                            match apply_layout(&c, layout) {
                                Ok(n) => log(format!(
                                    "seats: player {}'s layout {layout:?} ({n} keys)",
                                    p.n
                                )),
                                Err(e) => log(format!("seats: player {}'s layout: {e}", p.n)),
                            }
                            (d, c)
                        })
                    });
                }
            }
        }
        let mut fds: Vec<rustix::event::PollFd<'_>> = Vec::new();
        for p in &ps {
            for (_, f) in &p.files {
                fds.push(rustix::event::PollFd::new(f, rustix::event::PollFlags::IN));
            }
        }
        let timeout = rustix::time::Timespec {
            tv_sec: 0,
            tv_nsec: 250_000_000,
        };
        if let Err(e) = rustix::event::poll(&mut fds, Some(&timeout)) {
            if e != rustix::io::Errno::INTR {
                return Err(format!("poll: {e}"));
            }
            continue;
        }
        drop(fds);
        let time = u32::try_from(started.elapsed().as_millis() % u128::from(u32::MAX)).unwrap_or(0);
        for p in &mut ps {
            let mut events = Vec::new();
            p.files.retain_mut(|(node, f)| {
                use std::io::Read;
                let mut buf = [0u8; 24 * 64];
                loop {
                    match f.read(&mut buf) {
                        Ok(0) => return false,
                        Ok(k) => {
                            events.extend(
                                buf[..k]
                                    .as_chunks::<24>()
                                    .0
                                    .iter()
                                    .filter_map(seats::decode),
                            );
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return true,
                        Err(e) => {
                            log(format!("player {}: {} gone: {e}", p.n, node.display()));
                            return false;
                        }
                    }
                }
            });
            for ev in events {
                if let Some(at) = forward(p, ev, time) {
                    warps.push((p.n, at));
                }
            }
        }
        conn.flush().map_err(|e| format!("wayland: {e}"))?;
        // A cursor that left its tile goes back to its edge – after sway has taken the motion that moved it.
        if !warps.is_empty() {
            queue
                .roundtrip(&mut wl)
                .map_err(|e| format!("wayland: {e}"))?;
            for (n, (x, y)) in warps.drain(..) {
                if let Err(e) = ipc.command(&Confine::warp_command(&seats::seat_name(n), x, y)) {
                    log(format!("player {n}: cursor: {e}"));
                }
            }
        }
        for p in &ps {
            if let Some((_, x)) = &p.x {
                let _ = x.flush();
            }
        }
    }
}

/// One event of player `p`'s devices to his X server or his seat; `Some` where his cursor must be put back.
fn forward(p: &mut Player, ev: Ev, time: u32) -> Option<(i32, i32)> {
    match ev {
        Ev::Key { code, down } if seats::is_button(code) => {
            let state = if down {
                wl_pointer::ButtonState::Pressed
            } else {
                wl_pointer::ButtonState::Released
            };
            p.pointer.button(time, u32::from(code), state);
            p.pointer.frame();
        }
        Ev::Key { code, down } => {
            // Keys only while his X server is there: never into someone else's game.
            if let (Some((_, x)), Some(key)) = (&p.x, seats::x_keycode(code)) {
                let kind = if down {
                    x11rb::protocol::xproto::KEY_PRESS_EVENT
                } else {
                    x11rb::protocol::xproto::KEY_RELEASE_EVENT
                };
                let _ = x.xtest_fake_input(kind, key, 0, x11rb::NONE, 0, 0, 0);
            }
        }
        Ev::Rel { dx, dy } => {
            p.dx += dx;
            p.dy += dy;
        }
        Ev::Wheel { vertical, notches } => {
            // Wayland's vertical axis grows downwards, evdev's wheel upwards.
            let (axis, steps) = if vertical {
                (wl_pointer::Axis::VerticalScroll, -notches)
            } else {
                (wl_pointer::Axis::HorizontalScroll, notches)
            };
            p.pointer.axis_source(wl_pointer::AxisSource::Wheel);
            p.pointer
                .axis_discrete(time, axis, f64::from(steps) * 15.0, steps);
            p.pointer.frame();
        }
        Ev::Sync => {
            if (p.dx, p.dy) != (0, 0) {
                let (dx, dy) = (std::mem::take(&mut p.dx), std::mem::take(&mut p.dy));
                p.pointer.motion(time, f64::from(dx), f64::from(dy));
                p.pointer.frame();
                return p.confine.moved(dx, dy);
            }
        }
    }
    None
}
