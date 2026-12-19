//! The bridge's protocol and grants with a stand-in reader (the test drives the [`Feed`] as SDL's thread would).

use super::*;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

fn pad(path: &str, serial: Option<&str>) -> DevInfo {
    DevInfo {
        path: path.into(),
        name: "PS4 Controller".into(),
        vendor: 0x054c,
        product: 0x05c4,
        serial: serial.map(str::to_string),
        kind: "ps4".into(),
        rumble: true,
        gyro: true,
        abs: String::new(),
    }
}

struct Client {
    r: BufReader<TcpStream>,
    w: TcpStream,
}

impl Client {
    fn connect(hub: &Hub, key: &str) -> Client {
        let s = TcpStream::connect(("127.0.0.1", hub.port())).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut c = Client {
            r: BufReader::new(s.try_clone().unwrap()),
            w: s,
        };
        c.send(&format!("{VERSION} {key}"));
        c
    }
    fn send(&mut self, line: &str) {
        let _ = self.w.write_all(format!("{line}\n").as_bytes());
    }
    /// The next line, or None when the launcher closed the connection.
    fn line(&mut self) -> Option<String> {
        let mut s = String::new();
        match self.r.read_line(&mut s) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(s.trim_end().to_string()),
        }
    }
    fn list(&mut self) -> Vec<String> {
        self.send("LIST");
        let mut out = Vec::new();
        loop {
            let l = self.line().expect("list line");
            if l == "END" {
                return out;
            }
            out.push(l);
        }
    }
}

fn key(t: &Ticket) -> String {
    t.env_value()
        .expose()
        .split_once(':')
        .unwrap()
        .1
        .to_string()
}

fn wait_for(mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !f() {
        assert!(Instant::now() < end, "timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_game_sees_and_reads_only_its_own_pad() {
    let (hub, feed, _cmds) = Hub::start().unwrap();
    feed.added(1, pad("XInput#0", None));
    feed.added(2, pad("hid-b", Some("c0-13-37-00-00-02")));
    let t1 = hub.ticket(Some("XInput#0")).unwrap();
    let t2 = hub.ticket(Some("phys:c0-13-37-00-00-02")).unwrap();
    let mut c1 = Client::connect(&hub, &key(&t1));
    let mut c2 = Client::connect(&hub, &key(&t2));
    assert_eq!(c1.line().as_deref(), Some("OK"));
    assert_eq!(c2.line().as_deref(), Some("OK"));
    let l1 = c1.list();
    assert_eq!(l1.len(), 1);
    assert!(l1[0].starts_with("DEV\tXInput#0\tPS4 Controller\t1356\t1476\t-\tps4\trumble,gyro"));
    let l2 = c2.list();
    assert_eq!(l2.len(), 1);
    assert!(l2[0].contains("\thid-b\t") && l2[0].contains("c0-13-37-00-00-02"));
    // Another player's pad cannot be opened.
    c1.send("OPEN hid-b");
    assert_eq!(c1.line().as_deref(), Some("ERR no such pad"));
    c1.send("OPEN XInput#0");
    assert_eq!(c1.line().as_deref(), Some("OPEN\tXInput#0\trumble,gyro"));
    c2.send("OPEN hid-b");
    assert_eq!(c2.line().as_deref(), Some("OPEN\thid-b\trumble,gyro"));
    wait_for(|| feed.read("XInput#0") && feed.read("hid-b"));
    feed.state(
        "XInput#0",
        State {
            lx: 100,
            buttons: bits::A,
            ..State::default()
        },
    );
    feed.state(
        "hid-b",
        State {
            ry: -32768,
            ..State::default()
        },
    );
    assert_eq!(c1.line().as_deref(), Some("P 100 0 0 0 0 0 1"));
    assert_eq!(c2.line().as_deref(), Some("P 0 0 0 -32768 0 0 0"));
    feed.gyro("hid-b", [1.0, -2.5, 0.25]);
    assert_eq!(c2.line().as_deref(), Some("G 1.000 -2.500 0.250"));
}

#[test]
fn a_single_game_sees_every_pad_and_a_keyboard_player_none() {
    let (hub, feed, _cmds) = Hub::start().unwrap();
    feed.added(1, pad("XInput#0", None));
    feed.added(2, pad("hid-b", Some("s")));
    let any = hub.ticket(None).unwrap();
    let none = hub.ticket(Some("none")).unwrap();
    let mut a = Client::connect(&hub, &key(&any));
    a.line();
    assert_eq!(a.list().len(), 2);
    let mut n = Client::connect(&hub, &key(&none));
    n.line();
    assert!(n.list().is_empty());
}

#[test]
fn a_wrong_key_or_no_hello_is_closed() {
    let (hub, _feed, _cmds) = Hub::start().unwrap();
    let _t = hub.ticket(None).unwrap();
    let mut c = Client::connect(&hub, "0123456789abcdef0123456789abcdef");
    assert_eq!(c.line(), None);
    // Silence: closed after the hello timeout.
    let s = TcpStream::connect(("127.0.0.1", hub.port())).unwrap();
    // Our own read timeout is far past the hub's, so an end before it is the hub's close (a loaded host cannot
    // stretch the close that far; the old margin of 2 s could be).
    s.set_read_timeout(Some(HELLO_TIMEOUT + Duration::from_secs(60)))
        .unwrap();
    let t0 = Instant::now();
    let mut r = BufReader::new(s);
    let mut line = String::new();
    assert!(matches!(r.read_line(&mut line), Ok(0) | Err(_)));
    assert!(t0.elapsed() < HELLO_TIMEOUT + Duration::from_secs(30));
    // A line longer than the limit is refused.
    let t = hub.ticket(None).unwrap();
    let mut c = Client::connect(&hub, &key(&t));
    c.line();
    c.send(&"x".repeat(MAX_LINE * 2));
    assert_eq!(c.line(), None);
}

#[test]
fn a_dropped_ticket_closes_its_stream_and_its_key() {
    let (hub, feed, _cmds) = Hub::start().unwrap();
    feed.added(1, pad("XInput#0", None));
    let t = hub.ticket(None).unwrap();
    let k = key(&t);
    let mut c = Client::connect(&hub, &k);
    c.line();
    c.send("OPEN XInput#0");
    c.line();
    wait_for(|| feed.read("XInput#0"));
    drop(t);
    assert!(!feed.read("XInput#0"));
    assert_eq!(c.line(), None);
    let mut again = Client::connect(&hub, &k);
    assert_eq!(again.line(), None);
}

#[test]
fn a_pad_that_goes_says_gone_and_comes_back_in_the_list() {
    let (hub, feed, _cmds) = Hub::start().unwrap();
    feed.added(7, pad("XInput#1", None));
    let t = hub.ticket(Some("XInput#1")).unwrap();
    let mut c = Client::connect(&hub, &key(&t));
    c.line();
    c.send("OPEN XInput#1");
    c.line();
    wait_for(|| feed.read("XInput#1"));
    feed.removed(7);
    assert_eq!(c.line().as_deref(), Some("GONE"));
    assert_eq!(c.line(), None);
    let mut c = Client::connect(&hub, &key(&t));
    c.line();
    assert!(c.list().is_empty());
    feed.added(8, pad("XInput#1", None));
    assert_eq!(c.list().len(), 1);
}

#[test]
fn rumble_and_gyro_reach_the_reader_bounded_and_end_with_the_stream() {
    let (hub, feed, cmds) = Hub::start().unwrap();
    feed.added(1, pad("XInput#0", None));
    let t = hub.ticket(None).unwrap();
    let mut c = Client::connect(&hub, &key(&t));
    c.line();
    // Nothing before OPEN.
    c.send("OPEN XInput#0");
    c.line();
    c.send("RUMBLE 70000 100 999999");
    c.send("GYRO on");
    c.send("GYRO on");
    let next = || cmds.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(
        next(),
        Cmd::Rumble {
            path: "XInput#0".into(),
            low: u16::MAX,
            high: 100,
            ms: MAX_RUMBLE_MS
        }
    );
    assert_eq!(
        next(),
        Cmd::Gyro {
            path: "XInput#0".into(),
            on: true
        }
    );
    drop(c);
    // The stream's end switches its gyro off and stops its rumble.
    assert_eq!(
        next(),
        Cmd::Gyro {
            path: "XInput#0".into(),
            on: false
        }
    );
    assert!(matches!(next(), Cmd::Rumble { ms: 0, .. }));
}

#[test]
fn the_launchers_feed_starts_with_the_pads_already_there() {
    let (hub, feed, _cmds) = Hub::start().unwrap();
    feed.added(3, pad("XInput#2", None));
    let ui = hub.ui();
    assert!(matches!(ui.recv().unwrap(), Ui::Connected { id: 3, .. }));
    feed.ui(Ui::Button {
        id: 3,
        bit: bits::A,
        down: true,
    });
    assert_eq!(
        ui.recv().unwrap(),
        Ui::Button {
            id: 3,
            bit: bits::A,
            down: true
        }
    );
    feed.removed(3);
    assert_eq!(ui.recv().unwrap(), Ui::Disconnected { id: 3 });
}

#[test]
fn the_ticket_goes_into_the_environment_never_argv_and_is_redacted() {
    let (hub, _feed, _cmds) = Hub::start().unwrap();
    let t = hub.ticket(None).unwrap();
    let mut plan = crate::launch::LaunchPlan {
        program: "java".into(),
        args: Vec::new(),
        cwd: ".".into(),
        warnings: Vec::new(),
        env: Vec::new(),
        redact: Vec::new(),
        user_env: Vec::new(),
    };
    t.attach(&mut plan);
    assert!(plan.args.is_empty());
    assert_eq!(plan.env.len(), 1);
    assert_eq!(plan.env[0].0, ENV);
    assert_eq!(plan.redact[0].expose(), key(&t));
    assert!(!format!("{t:?}").contains(&key(&t)));
}

#[test]
fn pins_match_path_or_serial() {
    let d = pad("p", Some("s1"));
    assert!(d.allowed_by(None));
    assert!(d.allowed_by(Some("p")));
    assert!(d.allowed_by(Some("phys:s1")));
    assert!(!d.allowed_by(Some("phys:s2")));
    assert!(!d.allowed_by(Some("none")));
    assert!(!pad("p", None).allowed_by(Some("phys:")));
}

/// A pad at rest sends nothing for long: its stream stays open past the hello's timeout (Windows keeps a read timeout
/// per duplicated socket handle; set on the wrong one it closed every quiet stream after 2 s, the Windows test machine).
#[test]
fn a_quiet_stream_outlives_the_hello_timeout() {
    let (hub, feed, _cmds) = Hub::start().unwrap();
    feed.added(1, pad("XInput#0", None));
    let t = hub.ticket(None).unwrap();
    let mut c = Client::connect(&hub, &key(&t));
    c.line();
    c.send("OPEN XInput#0");
    c.line();
    wait_for(|| feed.read("XInput#0"));
    std::thread::sleep(HELLO_TIMEOUT + Duration::from_secs(1));
    assert!(
        feed.read("XInput#0"),
        "the stream closed while the pad was quiet"
    );
    feed.state(
        "XInput#0",
        State {
            buttons: bits::B,
            ..State::default()
        },
    );
    assert_eq!(c.line().as_deref(), Some("P 0 0 0 0 0 0 2"));
}

#[test]
fn a_dev_line_carries_the_ranges_only_when_there_are_some() {
    let mut d = pad("/dev/input/event12", Some("usb-1/input0"));
    let plain = d.line();
    assert_eq!(plain.trim_end().split('\t').count(), 8);
    d.abs = "0:0:255,1:0:255".into();
    let l = d.line();
    let f: Vec<&str> = l.trim_end().split('\t').collect();
    assert_eq!(f.len(), 9);
    assert_eq!(f[8], "0:0:255,1:0:255");
    // A `phys:` pin matches the node's phys sent as its serial (the Linux pins).
    assert!(d.allowed_by(Some("phys:usb-1/input0")));
    assert!(d.allowed_by(Some("/dev/input/event12")));
    assert!(!d.allowed_by(Some("/dev/input/event13")));
}

#[test]
fn open_waits_for_the_readers_fresh_look_so_a_quick_replug_keeps_its_new_stream() {
    // GY1211: the pad unplugged and plugged back on the same node between two scans; the game opened it
    // on the old entry and the next scan's `removed` sent the new stream the old pad's GONE. Now OPEN asks the reader
    // to look first: the stand-in reader sees the replug only when asked.
    let (hub, feed, _cmds) = Hub::start().unwrap();
    feed.added(1, pad("/dev/input/event18", None));
    let wake = feed.refresh_requests();
    let replugged = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let (feed, replugged) = (feed.clone(), Arc::clone(&replugged));
        std::thread::spawn(move || {
            for done in wake {
                if replugged.swap(false, Ordering::SeqCst) {
                    feed.removed(1);
                    feed.added(2, pad("/dev/input/event18", None));
                }
                let _ = done.try_send(());
            }
        });
    }
    let t = hub.ticket(None).unwrap();
    let mut old = Client::connect(&hub, &key(&t));
    old.line();
    old.send("OPEN /dev/input/event18");
    assert!(old.line().unwrap().starts_with("OPEN\t/dev/input/event18"));
    replugged.store(true, Ordering::SeqCst);
    let mut new = Client::connect(&hub, &key(&t));
    new.line();
    new.send("OPEN /dev/input/event18");
    assert!(new.line().unwrap().starts_with("OPEN\t/dev/input/event18"));
    // The replug was seen before the new stream subscribed: the old stream ended, the new one reads on.
    assert_eq!(old.line().as_deref(), Some("GONE"));
    assert!(!replugged.load(Ordering::SeqCst));
    wait_for(|| feed.read("/dev/input/event18"));
    feed.gyro("/dev/input/event18", [1.0, 2.0, 3.0]);
    assert_eq!(new.line().as_deref(), Some("G 1.000 2.000 3.000"));
}
