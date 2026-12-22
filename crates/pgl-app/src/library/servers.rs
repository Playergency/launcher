//! The real server list: the instance's `servers.dat` (uncompressed NBT, a compound with the list
//! `servers` of `{name, ip, icon?, acceptTextures?, hidden?}`), and the server-list ping.
//!
//! Every change reads the file again first, finds its entry by position, name and address (a
//! game that rewrote the list meanwhile is not overwritten blindly), changes only that entry and
//! writes the file atomically; entries and fields we do not know stay as they are. Entries the
//! game keeps `hidden` (its direct-connect history) are not listed and never touched.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::nbt::{self, Tag};
use super::{LangCell, Outcome, Server, ServerList};
use crate::i18n::Lang;

/// The file in the game folder.
pub const FILE: &str = "servers.dat";

/// The domain of our own servers: listed first.
pub const PINNED_DOMAIN: &str = "playergency.com";

/// Our server, put at the top of every instance's list once ([`seed_default`]).
pub const DEFAULT_ADDRESS: &str = "mc.playergency.com";
pub const DEFAULT_NAME: &str = "Playergency";
/// The marker beside `servers.dat` that says our server was put on this game folder's list once
/// (`added`) and, seen gone later, that the player removed it (`removed`). Present: never added
/// again. In the game folder, so each instance (multi-instance) has its own.
pub const SEED_MARKER: &str = "pgl-default-server";

/// The largest `servers.dat` read (icons are base64 PNGs, a few KB each).
const MAX_FILE: u64 = 8 << 20;

/// How an address is pinged (the real ping; a shot's fixture answers without the network).
pub type Pinger = std::sync::Arc<dyn Fn(&str) -> Option<(u32, Option<(u32, u32)>)> + Send + Sync>;

/// Where the lists are: one folder for every instance (the shots, the tests), or each instance's
/// own game folder.
enum Folder {
    Fixed(PathBuf),
    Instances(super::instances::GameDirs),
}

/// The kept servers of removed packs (note 20), in the data folder outside `instances/`.
pub const KEPT_FILE: &str = "kept-servers.json";

pub struct DatServers {
    folder: Folder,
    lang: std::sync::Arc<LangCell>,
    pinger: Pinger,
}

impl DatServers {
    /// The list in `game_dir`, whatever instance is asked for (a shot, a test).
    pub fn new(game_dir: impl Into<PathBuf>, lang: std::sync::Arc<LangCell>) -> Self {
        Self::with_folder(Folder::Fixed(game_dir.into()), lang)
    }

    /// Each instance's own list, in its game folder.
    pub fn of(dirs: super::instances::GameDirs, lang: std::sync::Arc<LangCell>) -> Self {
        Self::with_folder(Folder::Instances(dirs), lang)
    }

    fn with_folder(folder: Folder, lang: std::sync::Arc<LangCell>) -> Self {
        Self {
            folder,
            lang,
            pinger: std::sync::Arc::new(|address| {
                let resolver: Arc<dyn Resolve> = Arc::new(SystemResolver);
                ping(address, &resolver, PING_DEADLINE).ok()
            }),
        }
    }

    pub fn with_pinger(mut self, pinger: Pinger) -> Self {
        self.pinger = pinger;
        self
    }

    /// `instance`'s game folder (a name an instance cannot have is refused).
    fn game_dir(&self, instance: &str) -> Result<PathBuf, String> {
        match &self.folder {
            Folder::Fixed(dir) => Ok(dir.clone()),
            Folder::Instances(dirs) => dirs.game(instance),
        }
    }

    fn say(&self, pl: &str, en: &str) -> String {
        match self.lang.get() {
            Lang::Pl => pl.into(),
            Lang::En => en.into(),
        }
    }

    /// The file's root and its `servers` list; a file that is not there is an empty list.
    fn read(&self, instance: &str) -> Result<(Vec<u8>, Tag), String> {
        let path = self.game_dir(instance)?.join(FILE);
        read_file(&path).map_err(|why| {
            self.say(
                &format!("Nie da się odczytać listy serwerów: {why}"),
                &format!("The server list cannot be read: {why}"),
            )
        })
    }

    fn write(&self, instance: &str, name: &[u8], root: &Tag) -> Outcome {
        let dir = match self.game_dir(instance) {
            Ok(d) => d,
            Err(why) => return Outcome::Failed(why),
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return Outcome::Failed(self.say(
                &format!("Nie da się zapisać listy serwerów: {e}"),
                &format!("The server list cannot be saved: {e}"),
            ));
        }
        match pgl_core::write_players_file(&dir.join(FILE), &nbt::write(name, root)) {
            Ok(()) => Outcome::Done,
            Err(e) => Outcome::Failed(self.say(
                &format!("Nie da się zapisać listy serwerów: {e}"),
                &format!("The server list cannot be saved: {e}"),
            )),
        }
    }

    /// Changes the entry `id` (`<position>`, checked against its name and address) with `f`;
    /// `f` returning `false` removes it.
    fn change(&self, instance: &str, id: &str, f: impl FnOnce(&mut Tag) -> bool) -> Outcome {
        let (name, mut root) = match self.read(instance) {
            Ok(r) => r,
            Err(why) => return Outcome::Failed(why),
        };
        let gone = || {
            Outcome::Failed(self.say(
                "Tego serwera już nie ma na liście (gra mogła ją zmienić). Lista została odczytana od nowa.",
                "That server is no longer on the list (the game may have changed it). The list was read again.",
            ))
        };
        let Tag::Compound(items) = &mut root else {
            return gone();
        };
        let Some((_, Tag::List(10, list))) = items.iter_mut().find(|(k, _)| k == b"servers") else {
            return gone();
        };
        let Some(at) = (list.iter().enumerate()).position(|(i, e)| entry_id(i, e) == id) else {
            return gone();
        };
        if !f(&mut list[at]) {
            list.remove(at);
        }
        self.write(instance, &name, &root)
    }
}

/// What [`seed_default`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seeded {
    /// Our server was put at the top of the list (the file written, or made).
    Added,
    /// It was on the list already (written by hand, or a write before the marker's): only the
    /// marker was written.
    WasThere,
    /// The marker says it was added before: nothing changed (the marker notes a removal).
    Before,
}

/// Puts our server at the top of `game_dir`'s `servers.dat` once per game folder: the first time
/// on a fresh folder and on one whose list exists already (installs from before this), never
/// again once the marker is there – a player who removed it does not get it back. The list is
/// written first, then the marker: a crash between the two leaves our entry, which the next call
/// finds and only marks. The caller makes sure the game is not running (the shell's write gate:
/// [`super::Act::SeedServer`] is a write of the game's files).
pub fn seed_default(game_dir: &Path) -> Result<Seeded, String> {
    let marker = game_dir.join(SEED_MARKER);
    // A hidden entry with our address (the game's direct-connect history) is not on the list.
    let ours = |e: &Tag| {
        if hidden(e) {
            return false;
        }
        let ip = e.get("ip").and_then(Tag::as_str).unwrap_or_default();
        split_address(&ip)
            .0
            .trim_end_matches('.')
            .eq_ignore_ascii_case(DEFAULT_ADDRESS)
    };
    let (name, mut root) = read_file(&game_dir.join(FILE))?;
    let Tag::Compound(items) = &mut root else {
        return Err("unknown servers.dat format".into());
    };
    let Some((_, Tag::List(_, list))) = items.iter_mut().find(|(k, _)| k == b"servers") else {
        return Err("unknown servers.dat format".into());
    };
    let there = list.iter().any(ours);
    let mark = |state: &str| {
        pgl_core::write_atomic(&marker, format!("{state}\n").as_bytes(), 0o644)
            .map_err(|e| e.to_string())
    };
    match std::fs::read_to_string(&marker) {
        Ok(state) => {
            if state.trim() == "added" && !there {
                mark("removed")?;
            }
            return Ok(Seeded::Before);
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }
    if there {
        mark("added")?;
        return Ok(Seeded::WasThere);
    }
    list.insert(
        0,
        Tag::Compound(vec![
            (b"hidden".to_vec(), Tag::Byte(0)),
            (b"ip".to_vec(), Tag::text(DEFAULT_ADDRESS)),
            (b"name".to_vec(), Tag::text(DEFAULT_NAME)),
        ]),
    );
    std::fs::create_dir_all(game_dir).map_err(|e| e.to_string())?;
    pgl_core::write_players_file(&game_dir.join(FILE), &nbt::write(&name, &root))
        .map_err(|e| e.to_string())?;
    mark("added")?;
    Ok(Seeded::Added)
}

fn read_file(path: &Path) -> Result<(Vec<u8>, Tag), String> {
    let bytes = match std::fs::File::open(path) {
        Ok(f) => {
            let mut b = Vec::new();
            f.take(MAX_FILE + 1)
                .read_to_end(&mut b)
                .map_err(|e| e.to_string())?;
            if b.len() as u64 > MAX_FILE {
                return Err("the file is too big".into());
            }
            b
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok((
                Vec::new(),
                Tag::Compound(vec![(b"servers".to_vec(), Tag::List(10, vec![]))]),
            ));
        }
        Err(e) => return Err(e.to_string()),
    };
    let (name, mut root) = nbt::read(&bytes)?;
    match root.get("servers") {
        Some(Tag::List(10, _)) => {}
        // None yet, or an empty list written as a list of nothing: entries are compounds.
        None | Some(Tag::List(0, _)) => root.set("servers", Tag::List(10, vec![])),
        // Something we do not know: never replaced (the next write would drop it).
        Some(_) => return Err("unknown servers.dat format".into()),
    }
    Ok((name, root))
}

/// An entry's id: its position, name and address (so an id from a list the game has changed
/// since finds nothing instead of the wrong entry).
fn entry_id(at: usize, e: &Tag) -> String {
    let text = |k: &str| e.get(k).and_then(Tag::as_str).unwrap_or_default();
    format!("{at}\u{1f}{}\u{1f}{}", text("name"), text("ip"))
}

/// Server-list entry `entry` as Minecraft `minecraft` keeps it: the keys that version reads
/// ([`super::eras::entry_key_read`]: `icon` only from 1.7.2, `acceptTextures` from 1.3, `hidden` from 1.19-pre1, …),
/// never hidden (a copy is a server of the list), `name` and `ip` always. Keys we do not know are kept: a game reads
/// an entry by its keys and skips the rest. The file's format is the same uncompressed NBT in every version.
pub fn convert_entry(entry: &Tag, minecraft: &str) -> Tag {
    let mut items: Vec<(Vec<u8>, Tag)> = match entry {
        Tag::Compound(items) => items
            .iter()
            .filter(|(k, _)| super::eras::entry_key_read(minecraft, &String::from_utf8_lossy(k)))
            .filter(|(k, _)| k != b"hidden")
            .cloned()
            .collect(),
        _ => Vec::new(),
    };
    for key in [b"name".as_slice(), b"ip"] {
        if !items.iter().any(|(k, _)| k == key) {
            items.push((key.to_vec(), Tag::text("")));
        }
    }
    if super::eras::entry_key_read(minecraft, "hidden") {
        items.push((b"hidden".to_vec(), Tag::Byte(0)));
    }
    Tag::Compound(items)
}

fn hidden(e: &Tag) -> bool {
    e.get("hidden").and_then(Tag::as_i64).unwrap_or(0) != 0
}

/// Whether `address` is one of ours.
pub fn pinned(address: &str) -> bool {
    let (host, _) = split_address(address);
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == PINNED_DOMAIN || host.ends_with(&format!(".{PINNED_DOMAIN}"))
}

/// `host[:port]` (IPv6 in brackets) into the host and the port, 25565 when none is given.
pub fn split_address(address: &str) -> (&str, u16) {
    let a = address.trim();
    if let Some(rest) = a.strip_prefix('[')
        && let Some(end) = rest.find(']')
    {
        let port = rest[end + 1..]
            .strip_prefix(':')
            .and_then(|p| p.parse().ok());
        return (&rest[..end], port.unwrap_or(25565));
    }
    match a.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => (h, p.parse().unwrap_or(25565)),
        _ => (a, 25565),
    }
}

/// Whether `address` names its own port (then no SRV record is asked, as in the game).
pub fn has_port(address: &str) -> bool {
    let a = address.trim();
    match a.strip_prefix('[') {
        Some(rest) => rest
            .find(']')
            .is_some_and(|end| rest[end + 1..].starts_with(':')),
        None => a.rsplit_once(':').is_some_and(|(h, _)| !h.contains(':')),
    }
}

impl ServerList for DatServers {
    fn servers(&self, instance: &str) -> Result<Vec<Server>, String> {
        let (_, root) = self.read(instance)?;
        let Some(Tag::List(_, list)) = root.get("servers") else {
            return Ok(Vec::new());
        };
        Ok((list.iter().enumerate())
            .filter(|(_, e)| !hidden(e))
            .map(|(i, e)| {
                let text = |k: &str| e.get(k).and_then(Tag::as_str).unwrap_or_default();
                let address = text("ip");
                Server {
                    id: entry_id(i, e),
                    name: text("name"),
                    pinned: pinned(&address),
                    address,
                    ping_ms: None,
                    players: None,
                    pinging: true,
                }
            })
            .collect())
    }

    fn kept_file(&self) -> Option<PathBuf> {
        match &self.folder {
            Folder::Fixed(_) => None,
            Folder::Instances(dirs) => Some(dirs.layout().root().join(KEPT_FILE)),
        }
    }

    fn add(&self, instance: &str, name: &str, address: &str) -> Outcome {
        let (file_name, mut root) = match self.read(instance) {
            Ok(r) => r,
            Err(why) => return Outcome::Failed(why),
        };
        if let Tag::Compound(items) = &mut root
            && let Some((_, Tag::List(_, list))) = items.iter_mut().find(|(k, _)| k == b"servers")
        {
            // The game's own new entry: name, address, hidden 0 (acceptTextures is left out: the
            // game asks the first time).
            list.push(Tag::Compound(vec![
                (b"hidden".to_vec(), Tag::Byte(0)),
                (b"ip".to_vec(), Tag::text(address)),
                (b"name".to_vec(), Tag::text(name)),
            ]));
        }
        self.write(instance, &file_name, &root)
    }

    fn edit(&self, instance: &str, id: &str, name: &str, address: &str) -> Outcome {
        let mut old = None;
        let done = self.change(instance, id, |e| {
            old = e.get("ip").and_then(Tag::as_str);
            let moved = old.as_deref() != Some(address);
            e.set("name", Tag::text(name));
            e.set("ip", Tag::text(address));
            if moved && let Tag::Compound(items) = e {
                // The icon belonged to the old address.
                items.retain(|(k, _)| k != b"icon");
            }
            true
        });
        // Xaero's waypoints and map follow the new address (they are keyed by it, never by the name).
        if done == Outcome::Done
            && let Some(old) = old
        {
            self.follow_data(instance, &old, instance, address);
        }
        done
    }

    fn remove(&self, instance: &str, id: &str) -> Outcome {
        self.change(instance, id, |_| false)
    }

    /// The whole entry (its icon, its resource-pack answer, keys we do not know) goes to the target's list with the
    /// keys the target's version reads ([`convert_entry`]); an entry no longer there is added by name and address.
    fn add_copy(
        &self,
        instance: &str,
        id: &str,
        target: &str,
        target_minecraft: &str,
        server: &Server,
    ) -> Outcome {
        let entry = self.read(instance).ok().and_then(|(_, root)| {
            let Some(Tag::List(_, list)) = root.get("servers") else {
                return None;
            };
            (list.iter().enumerate()).find_map(|(i, e)| (entry_id(i, e) == id).then(|| e.clone()))
        });
        let Some(entry) = entry else {
            return self.add(target, &server.name, &server.address);
        };
        let (file_name, mut root) = match self.read(target) {
            Ok(r) => r,
            Err(why) => return Outcome::Failed(why),
        };
        let Tag::Compound(items) = &mut root else {
            return Outcome::Failed(self.say(
                "Lista serwerów tej gry jest nieczytelna.",
                "That game's server list cannot be read.",
            ));
        };
        let entry = convert_entry(&entry, target_minecraft);
        match items.iter_mut().find(|(k, _)| k == b"servers") {
            Some((_, Tag::List(_, list))) => list.push(entry),
            Some((_, other)) => *other = Tag::List(10, vec![entry]),
            None => items.push((b"servers".to_vec(), Tag::List(10, vec![entry]))),
        }
        self.write(target, &file_name, &root)
    }

    /// Xaero's data of server `old` in `instance` follows it to `address` in `target`: moved unless a server still
    /// on `instance`'s list keeps the old key (then copied, both servers keeping their map).
    fn follow_data(&self, instance: &str, old: &str, target: &str, address: &str) {
        let (Ok(from), Ok(to)) = (self.game_dir(instance), self.game_dir(target)) else {
            return;
        };
        let keys = |a: &str| {
            (
                super::xaero::minimap_server_key(a).to_lowercase(),
                super::xaero::world_map_server_key(a).to_lowercase(),
            )
        };
        let still_used = self.servers(instance).is_ok_and(|list| {
            list.iter()
                .any(|s| keys(&s.address).0 == keys(old).0 || keys(&s.address).1 == keys(old).1)
        });
        let of = super::xaero::Of::Server;
        if let Err(e) = super::xaero::follow(&from, of(old), &to, of(address), !still_used) {
            eprintln!("xaero: the map data of server {old} did not follow it: {e}");
        }
    }

    fn ping(&self, address: &str) -> Option<(u32, Option<(u32, u32)>)> {
        (self.pinger)(address)
    }

    fn seed_default(&self, instance: &str) -> Outcome {
        match self.game_dir(instance).and_then(|dir| seed_default(&dir)) {
            Ok(_) => Outcome::Done,
            Err(why) => Outcome::Failed(why),
        }
    }
}

/// How long a ping waits to connect to one address.
pub const PING_TIMEOUT: Duration = Duration::from_secs(3);
/// How long one ping may take in all: the name lookups, the connects, the answers.
pub const PING_DEADLINE: Duration = Duration::from_secs(5);
/// The largest status answer read (a favicon is about 10–20 KB of base64).
const MAX_STATUS: usize = 256 << 10;

fn put_varint(out: &mut Vec<u8>, v: i32) {
    let mut v = v as u32;
    loop {
        if v & !0x7f == 0 {
            out.push(v as u8);
            return;
        }
        out.push((v as u8 & 0x7f) | 0x80);
        v >>= 7;
    }
}

fn read_varint(r: &mut impl Read) -> std::io::Result<i32> {
    let mut v: u32 = 0;
    for i in 0..5 {
        let mut b = [0u8];
        r.read_exact(&mut b)?;
        v |= u32::from(b[0] & 0x7f) << (7 * i);
        if b[0] & 0x80 == 0 {
            return Ok(v as i32);
        }
    }
    Err(std::io::Error::other("varint too long"))
}

fn packet(id: i32, body: &[u8]) -> Vec<u8> {
    let mut inner = Vec::new();
    put_varint(&mut inner, id);
    inner.extend_from_slice(body);
    let mut out = Vec::new();
    put_varint(&mut out, inner.len() as i32);
    out.extend(inner);
    out
}

/// How the ping finds a server: the SRV record of a host, and the host's addresses.
pub trait Resolve: Send + Sync {
    /// `name`'s SRV record (`_minecraft._tcp.<host>`): the target host and port.
    fn srv(&self, name: &str, timeout: Duration) -> Option<(String, u16)>;
    fn addrs(&self, host: &str, port: u16) -> std::io::Result<Vec<SocketAddr>>;
}

/// The system's: our own SRV query to its name servers, its resolver for the addresses.
pub struct SystemResolver;

impl Resolve for SystemResolver {
    fn srv(&self, name: &str, timeout: Duration) -> Option<(String, u16)> {
        super::dns::lookup_srv(name, timeout)
    }
    fn addrs(&self, host: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
        Ok((host, port).to_socket_addrs()?.collect())
    }
}

/// Runs `f` on its own thread and waits at most `timeout` for it (a name lookup has no timeout
/// of its own); `None` when it did not finish in time. The thread ends on its own later.
fn bounded<T: Send + 'static>(
    timeout: Duration,
    f: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("pgl-ping-dns".into())
        .spawn(move || {
            let _ = tx.send(f());
        })
        .ok()?;
    rx.recv_timeout(timeout).ok()
}

/// What is left until `deadline`; an error once it has passed.
fn left(deadline: Instant) -> std::io::Result<Duration> {
    match deadline.checked_duration_since(Instant::now()) {
        Some(d) if !d.is_zero() => Ok(d),
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "ping deadline",
        )),
    }
}

/// A stream whose every read and write waits only until the ping's deadline: a server that
/// drips its answer a byte at a time cannot hold the ping past it.
struct Bounded {
    s: TcpStream,
    deadline: Instant,
}

impl Read for Bounded {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.s.set_read_timeout(Some(left(self.deadline)?))?;
        self.s.read(buf)
    }
}

impl Write for Bounded {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.s.set_write_timeout(Some(left(self.deadline)?))?;
        self.s.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.s.flush()
    }
}

/// Where to connect for `address` and which host to name in the handshake: an IP address or an
/// address with its own port as given; else the host's SRV record when it has one (the game's
/// own server list does the same, and names the record's target), else the host on 25565.
fn route(
    address: &str,
    resolver: &Arc<dyn Resolve>,
    deadline: Instant,
) -> std::io::Result<(String, u16, Vec<SocketAddr>)> {
    let (host, port) = split_address(address);
    let host = host.trim_end_matches('.').to_string();
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return Ok((host, port, vec![SocketAddr::new(ip, port)]));
    }
    let (host, port) = if has_port(address) {
        (host, port)
    } else {
        let r = resolver.clone();
        let name = format!("_minecraft._tcp.{host}");
        let budget = left(deadline)?.min(SRV_TIMEOUT);
        match bounded(budget, move || r.srv(&name, budget)).flatten() {
            Some((target, p)) => (target.trim_end_matches('.').to_string(), p),
            None => (host, port),
        }
    };
    let r = resolver.clone();
    let (h, p) = (host.clone(), port);
    let addrs = bounded(left(deadline)?, move || r.addrs(&h, p))
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::TimedOut, "name lookup"))??;
    if addrs.is_empty() {
        return Err(std::io::Error::other("no address"));
    }
    Ok((host, port, addrs))
}

/// The longest wait for an SRV answer.
const SRV_TIMEOUT: Duration = Duration::from_millis(2000);

/// The server-list ping of the Java edition (handshake with next state 1, the status request,
/// then a ping and its pong): the latency in ms and the players online and allowed, when the
/// answer says. Plain TCP to the address the player gave (after its SRV record); everything,
/// name lookups too, ends by `within`. Each resolved address is tried in turn while time is
/// left. When only the pong fails, the status answer's own round trip is the latency.
pub fn ping(
    address: &str,
    resolver: &Arc<dyn Resolve>,
    within: Duration,
) -> std::io::Result<(u32, Option<(u32, u32)>)> {
    let deadline = Instant::now() + within;
    let (host, port, addrs) = route(address, resolver, deadline)?;
    let mut last = std::io::Error::other("no address");
    for addr in addrs {
        let wait = left(deadline)?.min(PING_TIMEOUT);
        match TcpStream::connect_timeout(&addr, wait) {
            Ok(s) => return status(Bounded { s, deadline }, &host, port),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn status(mut s: Bounded, host: &str, port: u16) -> std::io::Result<(u32, Option<(u32, u32)>)> {
    let mut hs = Vec::new();
    // Protocol -1: "whichever you speak", as the vanilla client's status check allows.
    put_varint(&mut hs, -1);
    put_varint(&mut hs, host.len() as i32);
    hs.extend_from_slice(host.as_bytes());
    hs.extend_from_slice(&port.to_be_bytes());
    put_varint(&mut hs, 1);
    let mut out = packet(0, &hs);
    out.extend(packet(0, &[]));
    let asked = Instant::now();
    s.write_all(&out)?;
    let len = read_varint(&mut s)?;
    let len = usize::try_from(len).map_err(|_| std::io::Error::other("bad length"))?;
    if len > MAX_STATUS {
        return Err(std::io::Error::other("status answer too big"));
    }
    let mut body = vec![0u8; len];
    s.read_exact(&mut body)?;
    let status_ms = ms(asked);
    let mut r = &body[..];
    if read_varint(&mut r)? != 0 {
        return Err(std::io::Error::other("not a status answer"));
    }
    let n =
        usize::try_from(read_varint(&mut r)?).map_err(|_| std::io::Error::other("bad length"))?;
    let json = r
        .get(..n)
        .ok_or_else(|| std::io::Error::other("short status"))?;
    let players = serde_json::from_slice::<serde_json::Value>(json)
        .ok()
        .and_then(|v| {
            let p = v.get("players")?;
            let n = |k: &str| u32::try_from(p.get(k)?.as_u64()?).ok();
            Some((n("online")?, n("max")?))
        });
    match pong(&mut s) {
        Ok(ms) => Ok((ms, players)),
        // The server answered; only its pong did not come: what it said stands.
        Err(_) => Ok((status_ms, players)),
    }
}

fn pong(s: &mut Bounded) -> std::io::Result<u32> {
    let started = Instant::now();
    s.write_all(&packet(1, &0x5047_4c00_i64.to_be_bytes()))?;
    let len = read_varint(s)?;
    if !(1..=16).contains(&len) {
        return Err(std::io::Error::other("bad pong"));
    }
    let mut pong = vec![0u8; len as usize];
    s.read_exact(&mut pong)?;
    Ok(ms(started))
}

fn ms(since: Instant) -> u32 {
    since.elapsed().as_millis().min(u128::from(u32::MAX)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The player's own servers.dat linked in from elsewhere stays a link: our server and the player's changes go
    /// into the file it names. A planted link at our own marker is replaced, as ever.
    #[cfg(unix)]
    #[test]
    fn a_linked_server_list_stays_a_link() {
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        let own = d.path().join("servers.dat");
        seed_default(d.path()).unwrap();
        let (name, mut root) = read_file(&own).unwrap();
        if let Tag::Compound(items) = &mut root
            && let Some((_, Tag::List(_, l))) = items.iter_mut().find(|(k, _)| k == b"servers")
        {
            l.clear();
        }
        std::fs::write(&own, nbt::write(&name, &root)).unwrap();
        std::fs::write(d.path().join("other"), "other").unwrap();
        symlink(&own, game.join(FILE)).unwrap();
        assert_eq!(seed_default(&game).unwrap(), Seeded::Added);
        let link = std::fs::symlink_metadata(game.join(FILE)).unwrap();
        assert!(link.is_symlink());
        assert_eq!(
            std::fs::read(&own).unwrap(),
            std::fs::read(game.join(FILE)).unwrap()
        );
        assert_ne!(std::fs::read(&own).unwrap(), nbt::write(&name, &root));
        std::fs::remove_file(game.join(SEED_MARKER)).unwrap();
        symlink(d.path().join("other"), game.join(SEED_MARKER)).unwrap();
        assert_eq!(seed_default(&game).unwrap(), Seeded::Before);
        assert_eq!(std::fs::read(d.path().join("other")).unwrap(), b"other");
    }

    fn system() -> Arc<dyn Resolve> {
        Arc::new(SystemResolver)
    }

    /// Answers the status request on `listener` once: `drip` sends the answer a byte at a time
    /// with that pause; `pong` false closes without the pong.
    fn serve_status(listener: std::net::TcpListener, drip: Option<Duration>, pong: bool) {
        let Ok((mut c, _)) = listener.accept() else {
            return;
        };
        for _ in 0..2 {
            let Ok(n) = read_varint(&mut c) else { return };
            let mut b = vec![0; n as usize];
            if c.read_exact(&mut b).is_err() {
                return;
            }
        }
        let json = br#"{"players":{"max":20,"online":3}}"#;
        let mut body = Vec::new();
        put_varint(&mut body, json.len() as i32);
        body.extend_from_slice(json);
        let answer = packet(0, &body);
        match drip {
            Some(pause) => {
                for b in answer {
                    if c.write_all(&[b]).is_err() {
                        return;
                    }
                    std::thread::sleep(pause);
                }
            }
            None => {
                let _ = c.write_all(&answer);
            }
        }
        if pong {
            let Ok(n) = read_varint(&mut c) else { return };
            let mut b = vec![0; n as usize];
            if c.read_exact(&mut b).is_ok() {
                let _ = c.write_all(&packet(1, &b[1..]));
            }
        }
    }

    /// A resolver that knows one SRV record and sends every name to 127.0.0.1, and says what
    /// it was asked.
    struct Fake {
        srv: Option<(String, u16)>,
        asked: std::sync::Mutex<Vec<String>>,
    }

    impl Resolve for Fake {
        fn srv(&self, name: &str, _: Duration) -> Option<(String, u16)> {
            self.asked.lock().unwrap().push(format!("srv {name}"));
            self.srv.clone()
        }
        fn addrs(&self, host: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
            self.asked
                .lock()
                .unwrap()
                .push(format!("addr {host}:{port}"));
            // A dead address first: the next one is tried.
            let dead = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?;
            Ok(vec![dead, SocketAddr::from(([127, 0, 0, 1], port))])
        }
    }

    #[test]
    fn the_srv_record_decides_where_the_ping_goes() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || serve_status(listener, None, true));
        let fake = Arc::new(Fake {
            srv: Some(("lobby.playergency.com.".into(), port)),
            asked: Default::default(),
        });
        let r: Arc<dyn Resolve> = fake.clone();
        let (_, players) = ping("mc.playergency.com", &r, Duration::from_secs(5)).unwrap();
        assert_eq!(players, Some((3, 20)));
        server.join().unwrap();
        assert_eq!(
            *fake.asked.lock().unwrap(),
            [
                "srv _minecraft._tcp.mc.playergency.com".to_string(),
                format!("addr lobby.playergency.com:{port}")
            ]
        );
        // Without a record: the host itself on 25565; with a port of its own: no SRV question.
        let fake = Arc::new(Fake {
            srv: None,
            asked: Default::default(),
        });
        let r: Arc<dyn Resolve> = fake.clone();
        let _ = route("mc.example", &r, Instant::now() + Duration::from_secs(1));
        let _ = route(
            "mc.example:25570",
            &r,
            Instant::now() + Duration::from_secs(1),
        );
        assert_eq!(
            *fake.asked.lock().unwrap(),
            [
                "srv _minecraft._tcp.mc.example",
                "addr mc.example:25565",
                "addr mc.example:25570"
            ]
        );
        assert!(has_port("[::1]:25565") && !has_port("[::1]") && !has_port("::1"));
    }

    #[test]
    fn a_dripping_server_cannot_hold_the_ping_past_its_deadline() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            serve_status(listener, Some(Duration::from_millis(200)), true)
        });
        let started = Instant::now();
        let r = ping(
            &format!("127.0.0.1:{port}"),
            &system(),
            Duration::from_millis(700),
        );
        assert!(r.is_err());
        let took = started.elapsed();
        assert!(took < Duration::from_millis(1500), "took {took:?}");
        server.join().unwrap();
    }

    #[test]
    fn players_stay_when_only_the_pong_fails() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || serve_status(listener, None, false));
        let (_, players) = ping(
            &format!("127.0.0.1:{port}"),
            &system(),
            Duration::from_secs(3),
        )
        .unwrap();
        assert_eq!(players, Some((3, 20)));
        server.join().unwrap();
    }

    fn store(dir: &Path) -> DatServers {
        DatServers::new(dir, Arc::new(LangCell::new(Lang::Pl)))
    }

    /// A `servers.dat` as the game writes it, with an entry of the game's history (hidden), an
    /// icon and a field we do not know.
    fn fixture(dir: &Path) {
        let entry = |name: &str, ip: &str, extra: Vec<(Vec<u8>, Tag)>| {
            let mut items = vec![
                (b"hidden".to_vec(), Tag::Byte(0)),
                (b"ip".to_vec(), Tag::text(ip)),
                (b"name".to_vec(), Tag::text(name)),
            ];
            items.extend(extra);
            Tag::Compound(items)
        };
        let root = Tag::Compound(vec![(
            b"servers".to_vec(),
            Tag::List(
                10,
                vec![
                    entry(
                        "Dom 🏠",
                        "192.168.1.20",
                        vec![(b"icon".to_vec(), Tag::text("iVBOR"))],
                    ),
                    entry(
                        "Serwer Minecrafta",
                        "mc.playergency.com",
                        vec![(b"acceptTextures".to_vec(), Tag::Byte(1))],
                    ),
                    Tag::Compound(vec![
                        (b"hidden".to_vec(), Tag::Byte(1)),
                        (b"ip".to_vec(), Tag::text("ostatni.example.org")),
                        (b"name".to_vec(), Tag::text("Minecraft Server")),
                    ]),
                    entry(
                        "Kuba",
                        "kuba.example.org:25570",
                        vec![(b"future".to_vec(), Tag::Int(7))],
                    ),
                ],
            ),
        )]);
        std::fs::write(dir.join(FILE), nbt::write(b"", &root)).unwrap();
    }

    fn names_and_ips(dir: &Path) -> Vec<(String, String)> {
        let (_, root) = read_file(&dir.join(FILE)).unwrap();
        let Some(Tag::List(_, list)) = root.get("servers") else {
            panic!("no list")
        };
        (list.iter())
            .map(|e| {
                let t = |k: &str| e.get(k).and_then(Tag::as_str).unwrap_or_default();
                (t("name"), t("ip"))
            })
            .collect()
    }

    fn marker(dir: &Path) -> String {
        std::fs::read_to_string(dir.join(SEED_MARKER)).unwrap()
    }

    #[test]
    fn our_server_goes_on_a_fresh_list_once() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("minecraft");
        assert_eq!(seed_default(&game), Ok(Seeded::Added));
        assert_eq!(
            names_and_ips(&game),
            [(DEFAULT_NAME.to_string(), DEFAULT_ADDRESS.to_string())]
        );
        assert_eq!(marker(&game), "added\n");
        assert_eq!(seed_default(&game), Ok(Seeded::Before));
        assert_eq!(names_and_ips(&game).len(), 1);
        let listed = store(&game).servers("main").unwrap();
        assert!(listed[0].pinned);
    }

    /// An install from before (the Deck and AMD test machine): the list is there, the marker is not.
    #[test]
    fn our_server_goes_on_top_of_an_existing_list_and_the_rest_stays() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path());
        assert_eq!(s.add("main", "Dom", "192.168.1.20"), Outcome::Done);
        assert_eq!(
            s.add("main", "Kuba", "kuba.example.org:25570"),
            Outcome::Done
        );
        assert_eq!(seed_default(dir.path()), Ok(Seeded::Added));
        let ips: Vec<String> = names_and_ips(dir.path()).into_iter().map(|e| e.1).collect();
        assert_eq!(
            ips,
            [DEFAULT_ADDRESS, "192.168.1.20", "kuba.example.org:25570"]
        );
        // A list that has it already (by hand, any case, a port): only marked, never twice.
        let other = tempfile::tempdir().unwrap();
        fixture(other.path());
        let before = std::fs::read(other.path().join(FILE)).unwrap();
        assert_eq!(seed_default(other.path()), Ok(Seeded::WasThere));
        assert_eq!(std::fs::read(other.path().join(FILE)).unwrap(), before);
        assert_eq!(marker(other.path()), "added\n");
    }

    /// Removed by the player (in the launcher or in the game): the next starts never add it back.
    #[test]
    fn a_removed_default_server_stays_removed() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path());
        assert_eq!(s.add("main", "Dom", "192.168.1.20"), Outcome::Done);
        assert_eq!(seed_default(dir.path()), Ok(Seeded::Added));
        let ours = s
            .servers("main")
            .unwrap()
            .into_iter()
            .find(|e| e.pinned)
            .unwrap();
        assert_eq!(s.remove("main", &ours.id), Outcome::Done);
        // The launcher starts again, twice.
        assert_eq!(seed_default(dir.path()), Ok(Seeded::Before));
        assert_eq!(seed_default(dir.path()), Ok(Seeded::Before));
        assert_eq!(names_and_ips(dir.path()).len(), 1);
        assert_eq!(marker(dir.path()), "removed\n");
        // Even with the whole list gone.
        std::fs::remove_file(dir.path().join(FILE)).unwrap();
        assert_eq!(seed_default(dir.path()), Ok(Seeded::Before));
        assert!(!dir.path().join(FILE).exists());
    }

    /// A direct connect to our server once left a hidden entry: it is not the list's entry.
    #[test]
    fn a_hidden_history_entry_is_not_our_server_on_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let root = Tag::Compound(vec![(
            b"servers".to_vec(),
            Tag::List(
                10,
                vec![Tag::Compound(vec![
                    (b"hidden".to_vec(), Tag::Byte(1)),
                    (b"ip".to_vec(), Tag::text(DEFAULT_ADDRESS)),
                    (b"name".to_vec(), Tag::text("Minecraft Server")),
                ])],
            ),
        )]);
        std::fs::write(dir.path().join(FILE), nbt::write(b"", &root)).unwrap();
        assert_eq!(seed_default(dir.path()), Ok(Seeded::Added));
        let listed = store(dir.path()).servers("main").unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].address, DEFAULT_ADDRESS);
        assert!(listed[0].id.starts_with("0\u{1f}"), "{:?}", listed[0].id);
    }

    #[test]
    fn a_damaged_list_gets_no_default_server_and_no_marker() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), b"\x0anot nbt").unwrap();
        assert!(seed_default(dir.path()).is_err());
        assert!(!dir.path().join(SEED_MARKER).exists());
    }

    #[test]
    fn lists_the_shown_entries_and_pins_ours() {
        let dir = tempfile::tempdir().unwrap();
        fixture(dir.path());
        let s = store(dir.path());
        let list = s.servers("main").unwrap();
        let names: Vec<_> = list.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Dom 🏠", "Serwer Minecrafta", "Kuba"]);
        assert_eq!(
            list.iter().map(|s| s.pinned).collect::<Vec<_>>(),
            [false, true, false]
        );
        assert!(list.iter().all(|s| s.pinging));
        assert_eq!(super::super::ordered(list)[0].address, "mc.playergency.com");
        // No file yet: an empty list, and the first add makes the file.
        let empty = tempfile::tempdir().unwrap();
        let s = store(empty.path());
        assert!(s.servers("main").unwrap().is_empty());
        assert_eq!(s.add("main", "Nowy", "nowy.example.org"), Outcome::Done);
        assert_eq!(s.servers("main").unwrap()[0].name, "Nowy");
    }

    /// An entry of every format (b1.8 name and ip; 1.3 acceptTextures; 1.5–1.6 hideAddress;
    /// 1.7 icon; 1.19 hidden; 1.21.11 acceptedCodeOfConduct) is listed, and copied to a game of each version with the
    /// keys that version reads; a game before b1.8 gets nothing (it keeps no list).
    #[test]
    fn every_entry_format_is_read_and_converted_for_the_target_version() {
        let dir = tempfile::tempdir().unwrap();
        let layout = pgl_core::Layout::new(dir.path());
        let s = DatServers::of(
            super::super::instances::GameDirs::core(layout),
            Arc::new(LangCell::new(Lang::Pl)),
        );
        let game = |id: &str| dir.path().join("instances").join(id).join(".minecraft");
        let main = game("main");
        std::fs::create_dir_all(&main).unwrap();
        let byte = |k: &str, v: i8| (k.as_bytes().to_vec(), Tag::Byte(v));
        let text = |k: &str, v: &str| (k.as_bytes().to_vec(), Tag::text(v));
        let formats = [
            (
                "b1.8",
                vec![text("name", "Beta"), text("ip", "beta.example.org")],
            ),
            (
                "1.3",
                vec![
                    text("name", "Tekstury"),
                    text("ip", "t.example.org"),
                    byte("acceptTextures", 1),
                ],
            ),
            (
                "1.6.4",
                vec![
                    text("name", "Ukryty adres"),
                    text("ip", "h.example.org"),
                    byte("acceptTextures", 0),
                    byte("hideAddress", 1),
                ],
            ),
            (
                "1.7.10",
                vec![
                    text("name", "Ikona"),
                    text("ip", "i.example.org"),
                    byte("acceptTextures", 1),
                    text("icon", "iVBOR"),
                ],
            ),
            (
                "26.3",
                vec![
                    byte("hidden", 0),
                    text("ip", "n.example.org"),
                    text("name", "Nowy"),
                    text("icon", "iVBOR"),
                    byte("acceptTextures", 1),
                    byte("acceptedCodeOfConduct", 1),
                ],
            ),
        ];
        let root = Tag::Compound(vec![(
            b"servers".to_vec(),
            Tag::List(
                10,
                formats
                    .iter()
                    .map(|(_, e)| Tag::Compound(e.clone()))
                    .collect(),
            ),
        )]);
        std::fs::write(main.join(FILE), nbt::write(b"", &root)).unwrap();
        let listed: Vec<String> = s
            .servers("main")
            .unwrap()
            .into_iter()
            .map(|x| x.name)
            .collect();
        assert_eq!(
            listed,
            ["Beta", "Tekstury", "Ukryty adres", "Ikona", "Nowy"]
        );
        let keys = |target: &str| -> Vec<String> {
            let (_, root) = s.read(target).unwrap();
            let Some(Tag::List(_, list)) = root.get("servers") else {
                panic!("{target}: no list");
            };
            let Tag::Compound(items) = list.last().unwrap() else {
                panic!()
            };
            let mut k: Vec<String> = items
                .iter()
                .map(|(k, _)| String::from_utf8_lossy(k).into())
                .collect();
            k.sort();
            k
        };
        let id = |name: &str| {
            s.servers("main")
                .unwrap()
                .into_iter()
                .find(|x| x.name == name)
                .unwrap()
                .id
        };
        let lang = Lang::Pl;
        // The newest entry to a game of each version: only what that version reads.
        for (target, version, want) in [
            ("t-b18", "b1.8", vec!["ip", "name"]),
            ("t-125", "1.2.5", vec!["ip", "name"]),
            ("t-152", "1.5.2", vec!["acceptTextures", "ip", "name"]),
            (
                "t-1710",
                "1.7.10",
                vec!["acceptTextures", "icon", "ip", "name"],
            ),
            (
                "t-1182",
                "1.18.2",
                vec!["acceptTextures", "icon", "ip", "name"],
            ),
            (
                "t-1194",
                "1.19.4",
                vec!["acceptTextures", "hidden", "icon", "ip", "name"],
            ),
            (
                "t-263",
                "26.3",
                vec![
                    "acceptTextures",
                    "acceptedCodeOfConduct",
                    "hidden",
                    "icon",
                    "ip",
                    "name",
                ],
            ),
        ] {
            assert_eq!(
                s.send_to("main", &id("Nowy"), target, version, false, lang),
                Outcome::Done,
                "{target}"
            );
            assert_eq!(keys(target), want, "{target}");
        }
        // hideAddress stays for 1.6.4, not for 1.7.10.
        assert_eq!(
            s.send_to("main", &id("Ukryty adres"), "t-164", "1.6.4", false, lang),
            Outcome::Done
        );
        assert!(keys("t-164").contains(&"hideAddress".to_string()));
        assert_eq!(
            s.send_to("main", &id("Ukryty adres"), "t-1710", "1.7.10", false, lang),
            Outcome::Done
        );
        assert!(!keys("t-1710").contains(&"hideAddress".to_string()));
        // An old entry to a new game: it keeps what it has, and gets the new game's hidden 0.
        assert_eq!(
            s.send_to("main", &id("Beta"), "t-263", "26.3", false, lang),
            Outcome::Done
        );
        assert_eq!(keys("t-263"), ["hidden", "ip", "name"]);
        // No list before b1.8: refused, nothing written.
        for (target, version) in [
            ("t-b173", "b1.7.3"),
            ("t-a126", "a1.2.6"),
            ("t-c030", "c0.30_01c"),
        ] {
            assert!(matches!(
                s.send_to("main", &id("Beta"), target, version, false, lang),
                Outcome::Failed(_)
            ));
            assert!(!game(target).join(FILE).exists(), "{target}");
        }
        assert_eq!(
            s.servers("main").unwrap().len(),
            5,
            "copies leave the list as it was"
        );
    }

    #[test]
    fn xaeros_map_data_follows_a_servers_address_and_the_server_to_another_game() {
        let dir = tempfile::tempdir().unwrap();
        let layout = pgl_core::Layout::new(dir.path());
        let s = DatServers::of(
            super::super::instances::GameDirs::core(layout),
            Arc::new(LangCell::new(Lang::Pl)),
        );
        let main = dir.path().join("instances/main/.minecraft");
        let pack = dir.path().join("instances/wydajnosc/.minecraft");
        std::fs::create_dir_all(&main).unwrap();
        fixture(&main);
        // Both targets have Xaero's mods (a game without them gets no map data: `xaero::installed`).
        for game in ["wydajnosc", "trzecia"] {
            let mods = dir
                .path()
                .join("instances")
                .join(game)
                .join(".minecraft/mods");
            std::fs::create_dir_all(&mods).unwrap();
            std::fs::write(mods.join("xaeroworldmap.jar"), "jar").unwrap();
        }
        let data = |game: &Path, kind: &str, key: &str| game.join("xaero").join(kind).join(key);
        for kind in ["minimap", "world-map"] {
            let d = data(&main, kind, "Multiplayer_kuba.example.org");
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("waypoints.txt"), "dom").unwrap();
        }
        let kuba = |s: &DatServers| {
            let list = s.servers("main").unwrap();
            list.into_iter()
                .find(|x| x.name.starts_with("Kuba"))
                .unwrap()
                .id
        };
        // A new name, a new port: the key stays, nothing moves.
        assert_eq!(
            s.edit("main", &kuba(&s), "Kuba 2", "kuba.example.org"),
            Outcome::Done
        );
        assert!(data(&main, "minimap", "Multiplayer_kuba.example.org").is_dir());
        // A new host: both mods' data move with it.
        assert_eq!(
            s.edit("main", &kuba(&s), "Kuba 2", "kuba.example.net"),
            Outcome::Done
        );
        for kind in ["minimap", "world-map"] {
            assert!(!data(&main, kind, "Multiplayer_kuba.example.org").exists());
            assert!(
                data(&main, kind, "Multiplayer_kuba.example.net")
                    .join("waypoints.txt")
                    .is_file()
            );
        }
        // Copied to another game: the data is copied, both games keep it.
        let lang = Lang::Pl;
        assert_eq!(
            s.send_to("main", &kuba(&s), "wydajnosc", "26.3", false, lang),
            Outcome::Done
        );
        assert!(
            data(&pack, "minimap", "Multiplayer_kuba.example.net")
                .join("waypoints.txt")
                .is_file()
        );
        assert!(data(&main, "minimap", "Multiplayer_kuba.example.net").is_dir());
        // Moved to a third game: it leaves this one with the server.
        assert_eq!(
            s.send_to("main", &kuba(&s), "trzecia", "26.3", true, lang),
            Outcome::Done
        );
        let third = dir.path().join("instances/trzecia/.minecraft");
        assert!(
            data(&third, "world-map", "Multiplayer_kuba.example.net")
                .join("waypoints.txt")
                .is_file()
        );
        assert!(!data(&main, "world-map", "Multiplayer_kuba.example.net").exists());
    }

    #[test]
    fn changes_touch_only_their_entry_and_keep_what_we_do_not_know() {
        let dir = tempfile::tempdir().unwrap();
        fixture(dir.path());
        let s = store(dir.path());
        let before = std::fs::read(dir.path().join(FILE)).unwrap();
        let list = s.servers("main").unwrap();
        assert_eq!(
            s.edit("main", &list[2].id, "Kuba 2", "kuba.example.org:25570"),
            Outcome::Done
        );
        let (_, root) = read_file(&dir.path().join(FILE)).unwrap();
        let Some(Tag::List(10, entries)) = root.get("servers") else {
            panic!("no list");
        };
        assert_eq!(entries.len(), 4);
        assert_eq!(
            entries[3].get("future"),
            Some(&Tag::Int(7)),
            "unknown field kept"
        );
        assert_eq!(
            entries[3].get("name").and_then(Tag::as_str).as_deref(),
            Some("Kuba 2")
        );
        assert_eq!(
            entries[2].get("hidden"),
            Some(&Tag::Byte(1)),
            "the game's history kept"
        );
        // The first entry is byte for byte what it was (the emoji in modified UTF-8 too).
        let (_, old) = read_file_bytes(&before);
        let Some(Tag::List(_, old)) = old.get("servers") else {
            panic!()
        };
        assert_eq!(nbt::write(b"", &entries[0]), nbt::write(b"", &old[0]));
        // And against the file as the game wrote it: everything before the edited entry is
        // the original bytes (not our own write of our own reading).
        let after = std::fs::read(dir.path().join(FILE)).unwrap();
        let same = before
            .iter()
            .zip(&after)
            .take_while(|(a, b)| a == b)
            .count();
        let history = old[2].get("ip").and_then(Tag::as_str).unwrap();
        let at = (before.windows(history.len()))
            .position(|w| w == history.as_bytes())
            .unwrap();
        assert!(
            same > at + history.len(),
            "the file differs from byte {same}"
        );
        // A new address drops the old icon; the same address keeps it.
        let list = s.servers("main").unwrap();
        assert_eq!(
            s.edit("main", &list[0].id, "Dom", "192.168.1.20"),
            Outcome::Done
        );
        assert!(s.servers("main").is_ok());
        let (_, root) = read_file(&dir.path().join(FILE)).unwrap();
        let Some(Tag::List(_, entries)) = root.get("servers") else {
            panic!()
        };
        assert!(entries[0].get("icon").is_some());
        let list = s.servers("main").unwrap();
        assert_eq!(
            s.edit("main", &list[0].id, "Dom", "10.0.0.2"),
            Outcome::Done
        );
        let (_, root) = read_file(&dir.path().join(FILE)).unwrap();
        let Some(Tag::List(_, entries)) = root.get("servers") else {
            panic!()
        };
        assert!(entries[0].get("icon").is_none());
        // Remove: only that one goes.
        let list = s.servers("main").unwrap();
        assert_eq!(s.remove("main", &list[1].id), Outcome::Done);
        let names: Vec<_> = s
            .servers("main")
            .unwrap()
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(names, ["Dom", "Kuba 2"]);
        let (_, root) = read_file(&dir.path().join(FILE)).unwrap();
        let Some(Tag::List(_, entries)) = root.get("servers") else {
            panic!()
        };
        assert_eq!(entries.len(), 3, "the hidden entry stays");
    }

    fn read_file_bytes(b: &[u8]) -> (Vec<u8>, Tag) {
        nbt::read(b).unwrap()
    }

    #[test]
    fn an_id_from_a_list_the_game_changed_finds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        fixture(dir.path());
        let s = store(dir.path());
        let old = s.servers("main").unwrap();
        // The game removed the first entry meanwhile.
        assert_eq!(s.remove("main", &old[0].id), Outcome::Done);
        assert!(
            matches!(s.remove("main", &old[1].id), Outcome::Failed(_)),
            "positions moved"
        );
        assert_eq!(s.servers("main").unwrap().len(), 2);
    }

    #[test]
    fn a_damaged_file_is_said_and_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), [10, 0, 0, 9]).unwrap();
        let s = store(dir.path());
        assert!(s.servers("main").is_err());
        assert!(matches!(s.add("main", "x", "y"), Outcome::Failed(_)));
        assert_eq!(std::fs::read(dir.path().join(FILE)).unwrap(), [10, 0, 0, 9]);
    }

    #[test]
    fn addresses_split_and_ours_are_known() {
        assert_eq!(
            split_address("mc.playergency.com"),
            ("mc.playergency.com", 25565)
        );
        assert_eq!(split_address("a.b:25570"), ("a.b", 25570));
        assert_eq!(split_address("[::1]:1234"), ("::1", 1234));
        assert_eq!(split_address("::1"), ("::1", 25565));
        assert!(pinned("mc.playergency.com") && pinned("Lobby.PlayerGency.com.:25566"));
        assert!(pinned("playergency.com") && !pinned("notplayergency.com"));
    }

    /// A local listener that answers the status request as a server does.
    #[test]
    fn ping_reads_players_and_latency_from_a_local_server() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut c, _) = listener.accept().unwrap();
            // Handshake and status request.
            for _ in 0..2 {
                let n = read_varint(&mut c).unwrap() as usize;
                let mut b = vec![0; n];
                c.read_exact(&mut b).unwrap();
            }
            let json =
                br#"{"version":{"name":"26.3","protocol":800},"players":{"max":200,"online":37}}"#;
            let mut body = Vec::new();
            put_varint(&mut body, json.len() as i32);
            body.extend_from_slice(json);
            c.write_all(&packet(0, &body)).unwrap();
            let n = read_varint(&mut c).unwrap() as usize;
            let mut b = vec![0; n];
            c.read_exact(&mut b).unwrap();
            c.write_all(&packet(1, &b[1..])).unwrap();
        });
        let (ms, players) = ping(
            &format!("127.0.0.1:{port}"),
            &system(),
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(players, Some((37, 200)));
        assert!(ms < 5000);
        server.join().unwrap();
        // Nobody listening: an error, quickly.
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = closed.local_addr().unwrap().port();
        drop(closed);
        assert!(
            ping(
                &format!("127.0.0.1:{port}"),
                &system(),
                Duration::from_secs(2)
            )
            .is_err()
        );
    }

    #[test]
    fn a_huge_status_answer_is_refused() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut c, _) = listener.accept().unwrap();
            let mut len = Vec::new();
            put_varint(&mut len, i32::MAX);
            let _ = c.write_all(&len);
            std::thread::sleep(Duration::from_millis(200));
        });
        assert!(
            ping(
                &format!("127.0.0.1:{port}"),
                &system(),
                Duration::from_secs(2)
            )
            .is_err()
        );
        server.join().unwrap();
    }
}
