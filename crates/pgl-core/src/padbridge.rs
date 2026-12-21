//! The pad bridge: the launcher reads every pad and serves each game its own pad's
//! state over loopback.
//!
//! **Why:** on Windows only 26.x games read pads themselves (the game's SDL3). The Java 8 games (Alpha, Beta, 1.0–1.12.2
//! on Ornithe) and the 1.14–1.21.x Fabric games (LWJGL 3 without SDL, Java 21 without FFM) cannot read a pad on
//! Windows at all, and none of them can rumble or read a gyro there. The launcher reads the pads once, through SDL3
//! (`sdl3` crate, safe API: XInput pads, DualShock 4, DualSense, Switch Pro and every other pad SDL's HIDAPI drivers and
//! mapping database know, rumble and gyro included, without window focus), and every game gets the same snapshots.
//! The same reader feeds the launcher's own navigation, so the split join screen pins exactly what the bridge serves.
//!
//! **Transport:** loopback TCP (`127.0.0.1`, a port Windows picks), `TCP_NODELAY`: the games run Java 8, which has no
//! Unix sockets (as `legacyjoin`). Text lines, at most [`MAX_LINE`] bytes each way.
//!
//! **Grants:** the port alone is no capability. Each started game gets its own random key ([`Ticket`]) in its
//! environment ([`ENV`] = `<port>:<key>`, never argv), mapped to its pin: the pad the launcher gave that player (the
//! join screen's pad), or any pad for a single game. A game sees and opens only pads its grant allows; the key dies
//! with its [`Ticket`] (the game exited), and so do its open streams. A connection that does not authenticate within
//! [`HELLO_TIMEOUT`] is closed; at most [`MAX_CLIENTS`] at once. SECURITY-CHECKLIST.md "Pad bridge".
//!
//! ```text
//! game -> PGLPAD1 <key>                  launcher -> OK            (else the connection closes)
//! game -> LIST                           launcher -> DEV\t<path>\t<name>\t<vendor>\t<product>\t<serial|->\t<type>\t<caps>
//!                                                    ... END        (only the pads the grant allows)
//! game -> OPEN <path>                    launcher -> OPEN\t<path>\t<caps> | ERR <reason>
//!                                        launcher -> P <lx> <ly> <rx> <ry> <lt> <rt> <buttons>   on every change
//!                                        launcher -> G <x> <y> <z>  gyro in deg/s (SDL's axes), while GYRO is on
//!                                        launcher -> GONE           the pad went; the connection closes
//! game -> RUMBLE <low> <high> <ms>       (0..65535, ms <= MAX_RUMBLE_MS; the open pad only)
//! game -> GYRO on|off
//! ```
//!
//! Sticks are -32768..32767 with Y positive down (SDL's and evdev's way), triggers 0..32767, buttons in the pad mod's
//! `Pad` bit order ([`bits`]). `caps` is `rumble`, `gyro`, both comma-separated, or `-`.
//!
//! **Linux: the launcher-side helper.** Linux games read their own pads (evdev, the 2 ms gate),
//! but the Java 8 games (no ioctl) and the 1.14–1.21.x Fabric games (Java 17/21, no FFM) can neither upload a
//! force-feedback effect nor read a gyro's resolution. The same hub runs on Linux with the evdev reader of [`linux`]:
//! `LIST` gives every gamepad node the grant allows (path `/dev/input/eventN`, the node's `phys` as the serial, so the
//! launcher's `phys:` pins match, kind `evdev`) with a ninth field, the node's axis ranges `code:min:max,…` (what a
//! game without `EVIOCGABS` passes as `playergency.pad.abs`); `OPEN` sends **no** `P` lines (the game keeps
//! its own reader); `RUMBLE` uploads one `FF_RUMBLE` effect in place and plays it; `GYRO on` reads the pad's motion
//! node (same `uniq`, else `phys`) and sends `G` = `ABS_RX/RY/RZ` over their resolution. 26.x games on Linux ignore the
//! bridge (FFM does both itself).

use crate::error::Result;
use crate::secret::Secret;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// The environment variable a game gets: `<port>:<key>`.
pub const ENV: &str = "PGL_PAD_BRIDGE";
/// The protocol's version word.
pub const VERSION: &str = "PGLPAD1";
/// The longest line either way (bytes, newline included): a HID path is about 120.
pub const MAX_LINE: usize = 512;
/// How long a new connection has to authenticate.
pub const HELLO_TIMEOUT: Duration = Duration::from_secs(2);
/// Connections at once (a split has at most four games, each with one stream and a look now and then).
pub const MAX_CLIENTS: usize = 32;
/// The longest rumble one command may ask for.
pub const MAX_RUMBLE_MS: u32 = 5000;
/// Messages queued for one stream before it counts as stuck and is closed (about 4 s of a 250 Hz pad).
const QUEUE: usize = 1024;
/// The longest a `LIST` or `OPEN` waits for the reader's fresh look at the pads ([`Feed::refresh_requests`]).
pub const REFRESH_WAIT: Duration = Duration::from_secs(1);

/// The pad mod's `Pad` button bits (`mod/core/.../pad/Pad.java`), the wire's button order.
pub mod bits {
    pub const A: u16 = 1;
    pub const B: u16 = 1 << 1;
    pub const X: u16 = 1 << 2;
    pub const Y: u16 = 1 << 3;
    pub const LB: u16 = 1 << 4;
    pub const RB: u16 = 1 << 5;
    pub const SELECT: u16 = 1 << 6;
    pub const START: u16 = 1 << 7;
    pub const GUIDE: u16 = 1 << 8;
    pub const L3: u16 = 1 << 9;
    pub const R3: u16 = 1 << 10;
    pub const UP: u16 = 1 << 11;
    pub const DOWN: u16 = 1 << 12;
    pub const LEFT: u16 = 1 << 13;
    pub const RIGHT: u16 = 1 << 14;
}

/// One pad as the bridge knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevInfo {
    /// SDL's path: `XInput#<slot>` for an XInput pad, the HID path for the others. The join screen's pin.
    pub path: String,
    pub name: String,
    pub vendor: u16,
    pub product: u16,
    /// A DualShock 4's or DualSense's Bluetooth address, where SDL has one: pins one of two identical pads across a
    /// replug (`phys:<serial>`).
    pub serial: Option<String>,
    /// SDL's gamepad type (`xbox360`, `ps4`, `ps5`, `switchpro`, …): the pad mod's glyphs.
    pub kind: String,
    pub rumble: bool,
    pub gyro: bool,
    /// Linux: the node's axis ranges `code:min:max,…` (sent as the `DEV` line's ninth field); empty elsewhere.
    pub abs: String,
}

impl DevInfo {
    /// Whether a grant's pin allows this pad: no pin (a single game) allows every pad, `none` none, else the pad's
    /// path or `phys:<serial>`.
    pub fn allowed_by(&self, pin: Option<&str>) -> bool {
        match pin {
            None => true,
            Some("none") => false,
            Some(p) => {
                p == self.path
                    || (p.strip_prefix("phys:")).is_some_and(|s| self.serial.as_deref() == Some(s))
            }
        }
    }

    fn caps(&self) -> String {
        match (self.rumble, self.gyro) {
            (true, true) => "rumble,gyro".into(),
            (true, false) => "rumble".into(),
            (false, true) => "gyro".into(),
            (false, false) => "-".into(),
        }
    }

    /// The `DEV` line (tabs and line breaks in a name become spaces); the ninth field only when there are ranges.
    pub fn line(&self) -> String {
        let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
        let abs = if self.abs.is_empty() {
            String::new()
        } else {
            format!("\t{}", clean(&self.abs))
        };
        format!(
            "DEV\t{}\t{}\t{}\t{}\t{}\t{}\t{}{abs}\n",
            clean(&self.path),
            clean(&self.name),
            self.vendor,
            self.product,
            self.serial
                .as_deref()
                .map_or_else(|| "-".to_string(), clean),
            clean(&self.kind),
            self.caps()
        )
    }
}

/// One snapshot of a pad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct State {
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
    pub lt: i16,
    pub rt: i16,
    pub buttons: u16,
}

impl State {
    pub fn line(&self) -> String {
        format!(
            "P {} {} {} {} {} {} {}\n",
            self.lx, self.ly, self.rx, self.ry, self.lt, self.rt, self.buttons
        )
    }
}

/// What a game asks of its open pad, for the reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cmd {
    Rumble {
        path: String,
        low: u16,
        high: u16,
        ms: u32,
    },
    Gyro {
        path: String,
        on: bool,
    },
}

/// A stick or trigger, for the launcher's own navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    LeftX,
    LeftY,
    RightX,
    RightY,
    LeftTrigger,
    RightTrigger,
}

/// The launcher's own navigation feed: what the reader saw, as it saw it.
#[derive(Debug, Clone, PartialEq)]
pub enum Ui {
    Connected {
        id: u32,
        info: DevInfo,
    },
    Disconnected {
        id: u32,
    },
    /// One of [`bits`].
    Button {
        id: u32,
        bit: u16,
        down: bool,
    },
    /// -1..1, Y positive down; triggers 0..1.
    Axis {
        id: u32,
        axis: Axis,
        value: f32,
    },
}

enum Msg {
    State(State),
    Gyro([f32; 3]),
    Gone,
}

struct Sub {
    key: String,
    path: String,
    tx: SyncSender<Msg>,
}

struct Shared {
    /// key -> pin (None: any pad).
    grants: Mutex<HashMap<String, Option<String>>>,
    /// Joystick id and pad, in the order they came.
    devices: Mutex<Vec<(u32, DevInfo)>>,
    /// The newest state of every pad (an OPEN starts with it).
    states: Mutex<HashMap<String, State>>,
    subs: Mutex<Vec<Sub>>,
    ui: Mutex<Vec<Sender<Ui>>>,
    cmds: Mutex<Sender<Cmd>>,
    clients: AtomicUsize,
    /// A reader that polls (Linux) looks again on request before `LIST` and `OPEN` answer: each request carries the
    /// sender its scan answers on.
    refresh: Mutex<Option<Sender<SyncSender<()>>>>,
}

impl Shared {
    fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn send(&self, path: &str, msg: impl Fn() -> Msg) {
        Self::lock(&self.subs).retain(|s| s.path != path || s.tx.try_send(msg()).is_ok());
    }

    fn ui(&self, e: &Ui) {
        Self::lock(&self.ui).retain(|tx| tx.send(e.clone()).is_ok());
    }

    fn has_gyro(&self, path: &str) -> bool {
        Self::lock(&self.devices)
            .iter()
            .any(|(_, d)| d.path == path && d.gyro)
    }

    /// Asks a polling reader for a fresh look and waits for it, at most [`REFRESH_WAIT`]; no lock is held while
    /// waiting. Without one (SDL's reader sees every change as it happens) this returns at once.
    fn refresh(&self) {
        let Some(tx) = Self::lock(&self.refresh).clone() else {
            return;
        };
        let (done, wait) = mpsc::sync_channel(1);
        if tx.send(done).is_ok() {
            let _ = wait.recv_timeout(REFRESH_WAIT);
        }
    }
}

/// The reader's side: what it saw goes in here.
#[derive(Clone)]
pub struct Feed(Arc<Shared>);

impl Feed {
    /// For a reader that polls: the hub's requests for a fresh look (before each `LIST` and `OPEN`). The reader
    /// scans, makes its `added`/`removed` calls, then answers every request it holds. Without this a pad unplugged
    /// and plugged back on the same node between two scans was opened on its old entry, and the scan that followed
    /// sent the new stream the old pad's `GONE` (the gyro lost after a replug).
    pub fn refresh_requests(&self) -> Receiver<SyncSender<()>> {
        let (tx, rx) = mpsc::channel();
        *Shared::lock(&self.0.refresh) = Some(tx);
        rx
    }

    /// A pad arrived (or its info changed).
    pub fn added(&self, id: u32, info: DevInfo) {
        {
            let mut d = Shared::lock(&self.0.devices);
            d.retain(|(i, x)| *i != id && x.path != info.path);
            d.push((id, info.clone()));
        }
        self.0.ui(&Ui::Connected { id, info });
    }

    /// A pad went: its streams get `GONE` and close.
    pub fn removed(&self, id: u32) {
        let path = {
            let mut d = Shared::lock(&self.0.devices);
            let path = d
                .iter()
                .find(|(i, _)| *i == id)
                .map(|(_, x)| x.path.clone());
            d.retain(|(i, _)| *i != id);
            path
        };
        if let Some(p) = path {
            Shared::lock(&self.0.states).remove(&p);
            self.0.send(&p, || Msg::Gone);
            Shared::lock(&self.0.subs).retain(|s| s.path != p);
        }
        self.0.ui(&Ui::Disconnected { id });
    }

    /// A pad's new state.
    pub fn state(&self, path: &str, s: State) {
        // Sent under the states' lock: a stream opening now takes its snapshot under the same lock, so it gets this
        // state exactly once (in its snapshot, or sent here after it subscribed).
        let mut states = Shared::lock(&self.0.states);
        states.insert(path.to_string(), s);
        self.0.send(path, || Msg::State(s));
    }

    /// A gyro sample (deg/s, SDL's axes).
    pub fn gyro(&self, path: &str, v: [f32; 3]) {
        self.0.send(path, || Msg::Gyro(v));
    }

    /// For the launcher's navigation.
    pub fn ui(&self, e: Ui) {
        self.0.ui(&e);
    }

    /// Whether any game reads this pad now (the reader skips the work for pads nobody reads).
    pub fn read(&self, path: &str) -> bool {
        Shared::lock(&self.0.subs).iter().any(|s| s.path == path)
    }
}

/// The running bridge: its listener and its grants.
pub struct Hub {
    port: u16,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Hub(127.0.0.1:{})", self.port)
    }
}

impl Hub {
    /// Binds the listener on loopback and starts accepting; the reader feeds [`Feed`] and takes `Cmd`s from the
    /// returned receiver.
    pub fn start() -> std::io::Result<(Hub, Feed, Receiver<Cmd>)> {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
        let port = listener.local_addr()?.port();
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared {
            grants: Mutex::new(HashMap::new()),
            devices: Mutex::new(Vec::new()),
            states: Mutex::new(HashMap::new()),
            subs: Mutex::new(Vec::new()),
            ui: Mutex::new(Vec::new()),
            cmds: Mutex::new(tx),
            clients: AtomicUsize::new(0),
            refresh: Mutex::new(None),
        });
        let s = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("pad-bridge".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    if s.clients.load(Ordering::SeqCst) >= MAX_CLIENTS {
                        continue;
                    }
                    s.clients.fetch_add(1, Ordering::SeqCst);
                    let s2 = Arc::clone(&s);
                    let spawned = std::thread::Builder::new()
                        .name("pad-bridge-client".into())
                        .spawn(move || {
                            let _ = serve(&s2, stream);
                            s2.clients.fetch_sub(1, Ordering::SeqCst);
                        });
                    if spawned.is_err() {
                        s.clients.fetch_sub(1, Ordering::SeqCst);
                    }
                }
            })?;
        Ok((
            Hub {
                port,
                shared: Arc::clone(&shared),
            },
            Feed(shared),
            rx,
        ))
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// A grant for one game: `pin` its pad (the join screen's), None any pad. Dropping the ticket revokes it and
    /// closes its streams.
    pub fn ticket(&self, pin: Option<&str>) -> Result<Ticket> {
        let key = random_key()?;
        Shared::lock(&self.shared.grants).insert(key.clone(), pin.map(str::to_string));
        Ok(Ticket {
            port: self.port,
            key: Secret::new(key),
            shared: Arc::downgrade(&self.shared),
        })
    }

    /// The launcher's navigation feed: every pad already there as `Connected` first, then what comes.
    pub fn ui(&self) -> Receiver<Ui> {
        let (tx, rx) = mpsc::channel();
        let mut ui = Shared::lock(&self.shared.ui);
        for (id, info) in Shared::lock(&self.shared.devices).iter() {
            let _ = tx.send(Ui::Connected {
                id: *id,
                info: info.clone(),
            });
        }
        ui.push(tx);
        rx
    }

    /// The pads the bridge knows now.
    pub fn devices(&self) -> Vec<DevInfo> {
        Shared::lock(&self.shared.devices)
            .iter()
            .map(|(_, d)| d.clone())
            .collect()
    }
}

/// One game's way to its pad: its port and key, handed over only through [`Ticket::attach`]. Dropping it revokes the
/// key (the game ended, or its start failed on the way) and closes its streams.
pub struct Ticket {
    port: u16,
    key: Secret,
    shared: Weak<Shared>,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        if let Some(s) = self.shared.upgrade() {
            Shared::lock(&s.grants).remove(self.key.expose());
            Shared::lock(&s.subs).retain(|x| x.key != self.key.expose());
        }
    }
}

impl std::fmt::Debug for Ticket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Ticket({}:***)", self.port)
    }
}

impl Ticket {
    /// Hands the ticket to a game about to start: [`ENV`] in its environment (never argv), the key among what its
    /// output is redacted of.
    pub fn attach(&self, plan: &mut crate::launch::LaunchPlan) {
        plan.env.push((ENV.to_string(), self.env_value()));
        plan.redact.push(Secret::new(self.key.expose().to_string()));
    }

    /// `<port>:<key>`.
    pub fn env_value(&self) -> Secret {
        Secret::new(format!("{}:{}", self.port, self.key.expose()))
    }
}

/// One line of at most [`MAX_LINE`] bytes, without its line break; None at the end of the stream; an error for a
/// longer line.
fn read_line(r: &mut impl BufRead) -> std::io::Result<Option<String>> {
    let mut buf = Vec::new();
    let n = r.take(MAX_LINE as u64).read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Ok(None);
    }
    if buf.last() != Some(&b'\n') {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "line too long",
        ));
    }
    let s = String::from_utf8(buf)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "not UTF-8"))?;
    Ok(Some(s.trim_end_matches(['\r', '\n']).to_string()))
}

fn serve(shared: &Arc<Shared>, stream: TcpStream) -> std::io::Result<()> {
    // Loopback only: the listener is bound to 127.0.0.1, this is the second lock.
    if !stream.peer_addr()?.ip().is_loopback() {
        return Ok(());
    }
    stream.set_nodelay(true)?;
    // The timeout on the handle that reads: Windows does not share it between a socket's duplicated handles
    // (`try_clone`), so set on `stream` it never reached the reader, whose 2 s then closed every quiet stream (the Windows test machine: an old game's pad gone and opened again every 2 s).
    let reading = stream.try_clone()?;
    reading.set_read_timeout(Some(HELLO_TIMEOUT))?;
    let mut r = BufReader::new(reading);
    let Some(hello) = read_line(&mut r)? else {
        return Ok(());
    };
    let key = match hello.split_once(' ') {
        Some((VERSION, k)) => k.to_string(),
        _ => return Ok(()),
    };
    let pin = match Shared::lock(&shared.grants).get(&key) {
        Some(p) => p.clone(),
        None => return Ok(()),
    };
    r.get_ref().set_read_timeout(None)?;
    let out = Arc::new(Mutex::new(stream.try_clone()?));
    let write = |s: &str| -> std::io::Result<()> { Shared::lock(&out).write_all(s.as_bytes()) };
    write("OK\n")?;
    let mut open: Option<DevInfo> = None;
    let mut gyro_on = false;
    let result = (|| -> std::io::Result<()> {
        while let Some(line) = read_line(&mut r)? {
            // The grant may have been revoked meanwhile (the game's ticket dropped).
            if !Shared::lock(&shared.grants).contains_key(&key) {
                return Ok(());
            }
            let (verb, rest) = line.split_once(' ').unwrap_or((line.as_str(), ""));
            match (verb, &open) {
                ("LIST", _) => {
                    shared.refresh();
                    let mut text = String::new();
                    for (_, d) in Shared::lock(&shared.devices).iter() {
                        if d.allowed_by(pin.as_deref()) {
                            text.push_str(&d.line());
                        }
                    }
                    text.push_str("END\n");
                    write(&text)?;
                }
                ("OPEN", None) => {
                    shared.refresh();
                    let found = (Shared::lock(&shared.devices).iter())
                        .find(|(_, d)| d.path == rest && d.allowed_by(pin.as_deref()))
                        .map(|(_, d)| d.clone());
                    let Some(d) = found else {
                        write("ERR no such pad\n")?;
                        continue;
                    };
                    let (tx, rx) = mpsc::sync_channel(QUEUE);
                    // Subscribed before the answer, under the devices' lock and only while the pad is still listed: a
                    // removal is then either before (no such pad) or after (this stream gets its GONE). Subscribed
                    // after the answer, a pad gone in between left the stream open with no GONE ever (the game read a
                    // dead pad). The pad's last state goes first into the stream's own queue, taken under the states'
                    // lock that `Feed::state` sends under, so a state arriving meanwhile comes once, after it. The
                    // queue is written only by the stream's thread, started after the answer: `OPEN` comes first.
                    // Lock order: devices, states, subs.
                    let listed = {
                        let devices = Shared::lock(&shared.devices);
                        let listed = devices.iter().any(|(_, x)| x.path == d.path);
                        if listed {
                            let states = Shared::lock(&shared.states);
                            if let Some(s) = states.get(&d.path) {
                                let _ = tx.try_send(Msg::State(*s));
                            }
                            Shared::lock(&shared.subs).push(Sub {
                                key: key.clone(),
                                path: d.path.clone(),
                                tx,
                            });
                        }
                        listed
                    };
                    if !listed {
                        write("ERR no such pad\n")?;
                        continue;
                    }
                    write(&format!("OPEN\t{}\t{}\n", d.path, d.caps()))?;
                    let w = Arc::clone(&out);
                    std::thread::Builder::new()
                        .name("pad-bridge-stream".into())
                        .spawn(move || forward(&rx, &w))?;
                    open = Some(d);
                }
                ("RUMBLE", Some(d)) if d.rumble => {
                    let n: Vec<u32> = rest.split(' ').filter_map(|x| x.parse().ok()).collect();
                    if let [low, high, ms] = n[..] {
                        let _ = Shared::lock(&shared.cmds).send(Cmd::Rumble {
                            path: d.path.clone(),
                            low: u16::try_from(low).unwrap_or(u16::MAX),
                            high: u16::try_from(high).unwrap_or(u16::MAX),
                            ms: ms.min(MAX_RUMBLE_MS),
                        });
                    }
                }
                ("RUMBLE", Some(_)) => {}
                // The pad's caps as the reader knows them now: a motion node can show up after the pad's node.
                ("GYRO", Some(d)) if d.gyro || shared.has_gyro(&d.path) => {
                    let on = rest == "on";
                    if on != gyro_on {
                        gyro_on = on;
                        let _ = Shared::lock(&shared.cmds).send(Cmd::Gyro {
                            path: d.path.clone(),
                            on,
                        });
                    }
                }
                ("GYRO", Some(_)) => {}
                _ => return Ok(()),
            }
        }
        Ok(())
    })();
    if let Some(d) = &open {
        let cmds = Shared::lock(&shared.cmds);
        if gyro_on {
            let _ = cmds.send(Cmd::Gyro {
                path: d.path.clone(),
                on: false,
            });
        }
        if d.rumble {
            let _ = cmds.send(Cmd::Rumble {
                path: d.path.clone(),
                low: 0,
                high: 0,
                ms: 0,
            });
        }
    }
    let _ = stream.shutdown(std::net::Shutdown::Both);
    result
}

/// Writes one stream's messages until the pad goes, the grant is revoked (the sender dropped) or the game is gone.
fn forward(rx: &Receiver<Msg>, out: &Mutex<TcpStream>) {
    loop {
        let text = match rx.recv() {
            Ok(Msg::State(s)) => s.line(),
            Ok(Msg::Gyro([x, y, z])) => format!("G {x:.3} {y:.3} {z:.3}\n"),
            Ok(Msg::Gone) => {
                let mut o = Shared::lock(out);
                let _ = o.write_all(b"GONE\n");
                let _ = o.shutdown(std::net::Shutdown::Both);
                return;
            }
            Err(_) => {
                let _ = Shared::lock(out).shutdown(std::net::Shutdown::Both);
                return;
            }
        };
        if Shared::lock(out).write_all(text.as_bytes()).is_err() {
            return;
        }
    }
}

/// The process's bridge, started with its first use; None where there is none or when it could not start (logged by
/// the caller through [`start_error`]). Windows: the whole pad (SDL3); Linux: rumble, gyro and axis ranges for the
/// games that cannot do them ([`linux`]).
pub fn global() -> Option<&'static Hub> {
    GLOBAL.get_or_init(start_global).as_ref().ok()
}

/// Why the bridge did not start, if it did not.
pub fn start_error() -> Option<String> {
    GLOBAL.get().and_then(|r| r.as_ref().err().cloned())
}

static GLOBAL: std::sync::OnceLock<std::result::Result<Hub, String>> = std::sync::OnceLock::new();

#[cfg(windows)]
fn start_global() -> std::result::Result<Hub, String> {
    let (hub, feed, cmds) = Hub::start().map_err(|e| format!("pad bridge: {e}"))?;
    sdl::spawn(feed, cmds).map_err(|e| format!("pad bridge reader: {e}"))?;
    Ok(hub)
}

#[cfg(target_os = "linux")]
fn start_global() -> std::result::Result<Hub, String> {
    let (hub, feed, cmds) = Hub::start().map_err(|e| format!("pad bridge: {e}"))?;
    linux::spawn(feed, cmds).map_err(|e| format!("pad bridge reader: {e}"))?;
    Ok(hub)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn start_global() -> std::result::Result<Hub, String> {
    Err("no pad bridge on this system".into())
}

/// A ticket for a game about to start, attached to its plan; None where there is no bridge. The caller keeps it
/// until the game has exited.
pub fn attach(plan: &mut crate::launch::LaunchPlan, pin: Option<&str>) -> Result<Option<Ticket>> {
    let Some(hub) = global() else {
        return Ok(None);
    };
    let t = hub.ticket(pin)?;
    t.attach(plan);
    Ok(Some(t))
}

#[cfg(windows)]
mod sdl;

#[cfg(target_os = "linux")]
pub mod linux;

/// 32 hex digits from the kernel's random source (getrandom).
pub(crate) fn random_key() -> Result<String> {
    // The kernel's getrandom(2), not a file: a sandbox that mounts /dev `nodev` (the rig's per-player bwrap: "/dev/urandom: Permission denied") still has it. 16 bytes never come back short from it.
    let mut b = [0u8; 16];
    let n = crate::os::rustix::rand::getrandom(
        &mut b,
        crate::os::rustix::rand::GetRandomFlags::empty(),
    )
    .map_err(|e| crate::Error::Io {
        path: "getrandom".into(),
        source: e.into(),
    })?;
    if n != b.len() {
        return Err(crate::Error::Config("getrandom gave too few bytes".into()));
    }
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

#[cfg(test)]
mod tests;
