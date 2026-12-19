//! The one DNS question the launcher asks itself: the SRV record a Minecraft address may have
//! (`_minecraft._tcp.<host>`), as the game's own server list resolves it before connecting. A
//! single UDP query to the system's name servers (`/etc/resolv.conf`), bounded in time, the answer
//! checked (our id, from the server asked, a response, sizes within the packet). Everything else
//! goes through the system's resolver.

use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

/// The record type SRV.
const SRV: u16 = 33;
/// The largest name a DNS packet can carry.
const NAME_MAX: usize = 253;
/// Name servers asked at most (the first ones `resolv.conf` lists).
const SERVERS_MAX: usize = 3;
/// How long one name server is waited for.
const PER_SERVER: Duration = Duration::from_millis(1500);

/// The name servers of `resolv.conf`'s text, port 53.
pub fn name_servers(conf: &str) -> Vec<SocketAddr> {
    conf.lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            (w.next()? == "nameserver").then_some(())?;
            // A scoped IPv6 address (`fe80::1%eth0`) is left out: std cannot parse it.
            w.next()?.parse::<IpAddr>().ok()
        })
        .take(SERVERS_MAX)
        .map(|ip| SocketAddr::new(ip, 53))
        .collect()
}

/// The query for `name`'s SRV record with id `id`; `None` for a name DNS cannot carry.
pub fn query(id: u16, name: &str) -> Option<Vec<u8>> {
    let mut q = Vec::with_capacity(name.len() + 18);
    q.extend_from_slice(&id.to_be_bytes());
    // Recursion desired; one question.
    q.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]);
    put_name(&mut q, name)?;
    q.extend_from_slice(&SRV.to_be_bytes());
    q.extend_from_slice(&1u16.to_be_bytes());
    Some(q)
}

fn put_name(out: &mut Vec<u8>, name: &str) -> Option<()> {
    let name = name.trim_end_matches('.');
    if name.is_empty() || name.len() > NAME_MAX {
        return None;
    }
    for label in name.split('.') {
        if label.is_empty() || label.len() > 63 || !label.is_ascii() {
            return None;
        }
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
    Some(())
}

/// Reads a (possibly compressed) name at `at`; returns it and where the record goes on.
fn read_name(p: &[u8], mut at: usize) -> Option<(String, usize)> {
    let mut name = String::new();
    let mut next = None;
    // Pointers only go back and at most this many: no loop.
    for _ in 0..64 {
        let len = *p.get(at)? as usize;
        match len {
            0 => return Some((name, next.unwrap_or(at + 1))),
            l if l & 0xc0 == 0xc0 => {
                let ptr = ((l & 0x3f) << 8) | *p.get(at + 1)? as usize;
                if ptr >= at {
                    return None;
                }
                next.get_or_insert(at + 2);
                at = ptr;
            }
            l if l <= 63 => {
                let label = p.get(at + 1..at + 1 + l)?;
                if !label.is_ascii() {
                    return None;
                }
                if !name.is_empty() {
                    name.push('.');
                }
                name.push_str(std::str::from_utf8(label).ok()?);
                if name.len() > NAME_MAX {
                    return None;
                }
                at += 1 + l;
            }
            _ => return None,
        }
    }
    None
}

fn u16_at(p: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*p.get(at)?, *p.get(at + 1)?]))
}

/// The best SRV answer of a response to query `id`: the lowest priority, then the highest
/// weight. `None` when it is not our answer or has no SRV record.
pub fn parse(id: u16, p: &[u8]) -> Option<(String, u16)> {
    if u16_at(p, 0)? != id || p.get(2)? & 0x80 == 0 || p.get(3)? & 0x0f != 0 {
        return None;
    }
    let questions = u16_at(p, 4)?;
    let answers = u16_at(p, 6)?;
    let mut at = 12;
    for _ in 0..questions {
        at = read_name(p, at)?.1 + 4;
    }
    let mut best: Option<(u16, u16, String, u16)> = None;
    for _ in 0..answers {
        let (_, after) = read_name(p, at)?;
        let kind = u16_at(p, after)?;
        let len = u16_at(p, after + 8)? as usize;
        let data = after + 10;
        if data + len > p.len() {
            return None;
        }
        if kind == SRV && len >= 7 {
            let (prio, weight, port) =
                (u16_at(p, data)?, u16_at(p, data + 2)?, u16_at(p, data + 4)?);
            let (target, _) = read_name(p, data + 6)?;
            let better = best
                .as_ref()
                .is_none_or(|b| (prio, u16::MAX - weight) < (b.0, u16::MAX - b.1));
            if !target.is_empty() && port != 0 && better {
                best = Some((prio, weight, target, port));
            }
        }
        at = data + len;
    }
    best.map(|b| (b.2, b.3))
}

/// Asks the system's name servers for `name`'s SRV record, within `timeout` in all.
pub fn lookup_srv(name: &str, timeout: Duration) -> Option<(String, u16)> {
    let conf = std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    let servers = name_servers(&conf);
    let deadline = Instant::now() + timeout;
    let id = query_id();
    let q = query(id, name)?;
    for server in servers {
        let left = deadline.checked_duration_since(Instant::now())?;
        if left.is_zero() {
            return None;
        }
        let bind: SocketAddr = if server.is_ipv4() {
            "0.0.0.0:0".parse().ok()?
        } else {
            "[::]:0".parse().ok()?
        };
        let Ok(sock) = UdpSocket::bind(bind) else {
            continue;
        };
        if sock.connect(server).is_err() || sock.send(&q).is_err() {
            continue;
        }
        let mut buf = [0u8; 1500];
        loop {
            let left = match deadline.checked_duration_since(Instant::now()) {
                Some(l) if !l.is_zero() => l,
                _ => return None,
            };
            // A dead server gets at most `PER_SERVER`, so the next one still has time.
            let _ = sock.set_read_timeout(Some(left.min(PER_SERVER).max(Duration::from_millis(1))));
            match sock.recv(&mut buf) {
                // A connected UDP socket takes datagrams from that server only.
                Ok(n) => {
                    if u16_at(&buf[..n], 0) == Some(id) {
                        return parse(id, &buf[..n]);
                    }
                }
                Err(_) => break,
            }
        }
    }
    None
}

fn query_id() -> u16 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    (nanos ^ std::process::id().rotate_left(16)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An answer as a resolver sends it: our question, then SRV records with compressed names.
    fn answer(id: u16, records: &[(u16, u16, u16, &str)]) -> Vec<u8> {
        let mut p = query(id, "_minecraft._tcp.mc.playergency.com").unwrap();
        p[2] = 0x81;
        p[3] = 0x80;
        p[7] = records.len() as u8;
        for (prio, weight, port, target) in records {
            p.extend_from_slice(&[0xc0, 12]);
            p.extend_from_slice(&SRV.to_be_bytes());
            p.extend_from_slice(&1u16.to_be_bytes());
            p.extend_from_slice(&300u32.to_be_bytes());
            let mut data = Vec::new();
            data.extend_from_slice(&prio.to_be_bytes());
            data.extend_from_slice(&weight.to_be_bytes());
            data.extend_from_slice(&port.to_be_bytes());
            put_name(&mut data, target).unwrap();
            p.extend_from_slice(&(data.len() as u16).to_be_bytes());
            p.extend(data);
        }
        p
    }

    #[test]
    fn the_best_srv_record_is_taken() {
        let p = answer(
            7,
            &[
                (10, 5, 25570, "b.playergency.com"),
                (5, 1, 25566, "a.playergency.com"),
                (5, 9, 25567, "c.playergency.com"),
            ],
        );
        assert_eq!(parse(7, &p), Some(("c.playergency.com".into(), 25567)));
        // Not our id, not a response, an error code, cut short: nothing.
        assert_eq!(parse(8, &p), None);
        let mut q = p.clone();
        q[2] = 0x01;
        assert_eq!(parse(7, &q), None);
        let mut e = p.clone();
        e[3] = 0x83;
        assert_eq!(parse(7, &e), None);
        for cut in 0..p.len() {
            let _ = parse(7, &p[..cut]);
        }
        assert_eq!(parse(7, &answer(7, &[])), None);
    }

    #[test]
    fn a_pointer_loop_or_a_forward_pointer_is_refused() {
        let mut p = answer(1, &[(1, 1, 25565, "x.example")]);
        // The answer's name points at itself.
        let at = query(1, "_minecraft._tcp.mc.playergency.com")
            .unwrap()
            .len();
        p[at] = 0xc0;
        p[at + 1] = at as u8;
        assert_eq!(parse(1, &p), None);
    }

    #[test]
    fn name_servers_come_from_resolv_conf() {
        let conf =
            "# x\nnameserver 127.0.0.53\nsearch lan\nnameserver ::1\nnameserver fe80::1%eth0\n";
        let s = name_servers(conf);
        assert_eq!(
            s,
            [
                "127.0.0.53:53".parse().unwrap(),
                "[::1]:53".parse().unwrap()
            ]
        );
        assert!(query(1, "a..b").is_none() && query(1, &"a".repeat(300)).is_none());
    }

    #[test]
    fn a_local_server_answers_the_query() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = server.local_addr().unwrap();
        let t = std::thread::spawn(move || {
            let mut b = [0u8; 512];
            let (_, from) = server.recv_from(&mut b).unwrap();
            let id = u16::from_be_bytes([b[0], b[1]]);
            server
                .send_to(&answer(id, &[(0, 0, 25566, "lobby.example")]), from)
                .unwrap();
        });
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        sock.connect(addr).unwrap();
        sock.send(&query(42, "_minecraft._tcp.mc.example").unwrap())
            .unwrap();
        let mut buf = [0u8; 1500];
        let n = sock.recv(&mut buf).unwrap();
        assert_eq!(parse(42, &buf[..n]), Some(("lobby.example".into(), 25566)));
        t.join().unwrap();
    }
}
