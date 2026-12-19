//! LAN games before 1.3 (alpha7, goal 3): the games themselves have no "Open to LAN", so the launcher does what
//! 1.3+'s integrated server does. A host who opens his pre-1.3 world to the network (an explicit choice in the split
//! setup; a split-only session stays on loopback) gets our server bound to every interface, and his launcher sends
//! a short UDP datagram to a multicast group every [`EVERY`]: the game's Mojang id, the server's port and the host's
//! name. Other launchers on the LAN listen ([`Listener`]) and list the game as a server to join (the source address
//! of the datagram is the host's address), as 26.3 lists a LAN world.
//!
//! The datagram is untrusted input: it is parsed strictly ([`parse`]) and only ever becomes an entry the player may
//! pick. Joining goes through the server's own join check (`legacyjoin`: the host's launcher asks Mojang's session
//! server whether the guest's own launcher joined), never through anything in the datagram.
//!
//! Our own group port ([`PORT`]), not vanilla's 4445: a 1.3+ game listening there never sees our datagrams.

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The multicast group (vanilla's LAN group; our own port below).
pub const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 2, 60);
/// Our announce port.
pub const PORT: u16 = 4447;
/// How often a host announces.
pub const EVERY: Duration = Duration::from_millis(1500);
/// A game not announced for this long is gone from the list.
pub const FRESH: Duration = Duration::from_secs(6);
const MAGIC: &str = "PGL-LAN1";
const MAX_LEN: usize = 256;

/// One announced game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Game {
    /// The game's Mojang id: a guest lists only games of his own version.
    pub minecraft: String,
    /// `ip:port` to join (the datagram's source address with the announced port).
    pub address: String,
    /// The host's player name.
    pub host: String,
}

/// The datagram a host sends.
pub fn datagram(minecraft: &str, port: u16, host: &str) -> Vec<u8> {
    format!("{MAGIC}\n{minecraft}\n{port}\n{host}\n").into_bytes()
}

fn id_ok(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn name_ok(s: &str) -> bool {
    (1..=16).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// A received datagram from `from`, or `None` for anything that is not exactly ours (wrong magic, a bad id, port or
/// name, extra lines, too long).
pub fn parse(bytes: &[u8], from: SocketAddr) -> Option<Game> {
    if bytes.len() > MAX_LEN {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.strip_suffix('\n')?.split('\n');
    let (magic, id, port, host) = (lines.next()?, lines.next()?, lines.next()?, lines.next()?);
    if lines.next().is_some() || magic != MAGIC || !id_ok(id) || !name_ok(host) {
        return None;
    }
    // One spelling only ("+25565", "025565" are not ours).
    let port: u16 = (port.parse().ok()).filter(|p: &u16| *p != 0 && p.to_string() == port)?;
    let ip = match from {
        SocketAddr::V4(a) => *a.ip(),
        SocketAddr::V6(_) => return None,
    };
    Some(Game {
        minecraft: id.to_string(),
        address: format!("{ip}:{port}"),
        host: host.to_string(),
    })
}

/// A host's announcer: sends [`datagram`] every [`EVERY`] until dropped.
pub struct Announcer {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Announcer {
    pub fn start(minecraft: &str, port: u16, host: &str) -> std::io::Result<Announcer> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        socket.set_multicast_ttl_v4(1)?;
        socket.set_multicast_loop_v4(true)?;
        let data = datagram(minecraft, port, host);
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::Builder::new()
            .name("pgl-lan-announce".into())
            .spawn(move || {
                let to = SocketAddrV4::new(GROUP, PORT);
                while !flag.load(Ordering::Relaxed) {
                    // A network that is down now may be up at the next round.
                    let _ = socket.send_to(&data, to);
                    let until = Instant::now() + EVERY;
                    while Instant::now() < until && !flag.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            })?;
        Ok(Announcer {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Announcer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// A guest's listener: the games announced within [`FRESH`].
pub struct Listener {
    socket: UdpSocket,
    seen: Vec<(Game, Instant)>,
}

impl Listener {
    /// Binds the announce port on every interface and joins the group. Fails when another program holds the port
    /// (a second launcher on this machine): the caller lists no LAN games then.
    pub fn bind() -> std::io::Result<Listener> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, PORT))?;
        socket.join_multicast_v4(&GROUP, &Ipv4Addr::UNSPECIFIED)?;
        socket.set_nonblocking(true)?;
        Ok(Listener {
            socket,
            seen: Vec::new(),
        })
    }

    /// Reads every datagram waiting and returns the fresh games, newest announcement kept per address.
    pub fn poll(&mut self) -> Vec<Game> {
        let mut buf = [0u8; MAX_LEN + 1];
        let now = Instant::now();
        // Bounded: a flood of datagrams never keeps the caller here.
        for _ in 0..256 {
            match self.socket.recv_from(&mut buf) {
                Ok((n, from)) => {
                    if let Some(g) = parse(&buf[..n], from) {
                        self.seen.retain(|(s, _)| s.address != g.address);
                        self.seen.push((g, now));
                    }
                }
                Err(_) => break,
            }
        }
        self.seen.retain(|(_, t)| now.duration_since(*t) < FRESH);
        self.seen.truncate(32);
        self.seen.iter().map(|(g, _)| g.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from(ip: &str) -> SocketAddr {
        format!("{ip}:51234").parse().unwrap()
    }

    #[test]
    fn a_datagram_round_trips_with_the_senders_address() {
        let d = datagram("b1.7.3", 25601, "PglGracz1");
        assert_eq!(
            parse(&d, from("192.168.1.152")),
            Some(Game {
                minecraft: "b1.7.3".into(),
                address: "192.168.1.152:25601".into(),
                host: "PglGracz1".into(),
            })
        );
    }

    #[test]
    fn anything_not_exactly_ours_is_dropped() {
        let ok = from("10.0.0.2");
        for bad in [
            &b"PGL-LAN2\nb1.7.3\n25601\nPgl\n"[..],
            b"PGL-LAN1\nb1.7.3\n25601\nPgl",
            b"PGL-LAN1\nb1.7.3\n0\nPgl\n",
            b"PGL-LAN1\nb1.7.3\n025601\nPgl\n",
            b"PGL-LAN1\nb1.7.3\n+25601\nPgl\n",
            b"PGL-LAN1\nb1.7.3\n70000\nPgl\n",
            b"PGL-LAN1\nb1 7.3\n25601\nPgl\n",
            b"PGL-LAN1\nb1.7.3\n25601\nPgl Gracz\n",
            b"PGL-LAN1\nb1.7.3\n25601\nPglGraczTooLongName1\n",
            b"PGL-LAN1\nb1.7.3\n25601\nPgl\nextra\n",
            b"PGL-LAN1\n\n25601\nPgl\n",
            b"\xff\xfe",
        ] {
            assert_eq!(parse(bad, ok), None, "{:?}", String::from_utf8_lossy(bad));
        }
        let long = format!("PGL-LAN1\nb1.7.3\n25601\nPgl\n{}", "x".repeat(300));
        assert_eq!(parse(long.as_bytes(), ok), None);
        assert_eq!(
            parse(&datagram("1.2.5", 1, "a"), "[::1]:5".parse().unwrap()),
            None,
            "IPv4 only"
        );
    }
}
