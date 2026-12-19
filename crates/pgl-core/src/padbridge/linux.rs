//! The pad bridge's Linux reader: the launcher-side helper for the games that cannot talk to the
//! kernel's input devices themselves (Java 8 has no ioctl, Java 17/21 no FFM). The games keep reading their own pad
//! nodes (evdev with plain I/O); this side does only what needs an ioctl:
//!
//! - **the list:** every gamepad node (`BTN_SOUTH`, `ABS_X`, `ABS_RX` in its sysfs capabilities, the rule the Java 8
//!   modules' `LegacyEvdev.isGamepad` uses) that this process can open, looked for again every [`SCAN`]; each with its
//!   axis ranges ([`abs_spec`], the `DEV` line's ninth field), `FF_RUMBLE` as `rumble`, a motion sibling as `gyro`;
//! - **rumble:** one `FF_RUMBLE` effect per pad, uploaded on the first `RUMBLE` (the node opened read-write then, not
//!   before), updated in place for each next one and played once; `0 0 0` stops it, and so does the worker itself at
//!   the effect's end (a uinput pad's owner, e.g. Steam Input, may not time the effect by its length);
//! - **gyro:** on `GYRO on` the pad's motion node ([`motion_sibling`]: `INPUT_PROP_ACCELEROMETER` and the three gyro
//!   axes, same `uniq`, else same `phys`) is read on its own thread and every report goes out as deg/s
//!   (`ABS_RX/RY/RZ` over each axis's resolution, the kernel's axes = the `G` line's), until `GYRO off`.
//!
//! Uploads may block until the device answers (a uinput pad's owner answers each), so each pad has its own worker
//! thread. Nothing here is `unsafe`: the `evdev` crate's safe API does the ioctls.

use super::{Cmd, DevInfo, Feed};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the gamepad nodes are looked for again (hot-plug).
pub const SCAN: Duration = Duration::from_secs(1);

const BTN_SOUTH: usize = 0x130;
const ABS_X: usize = 0;
const ABS_RX: usize = 3;
const ABS_RY: usize = 4;
const ABS_RZ: usize = 5;
const INPUT_PROP_ACCELEROMETER: usize = 6;
/// The axes a game maps (sticks, triggers, hat), in the order of the ranges' text.
const ABS_CODES: [u16; 8] = [0, 1, 2, 3, 4, 5, 16, 17];

/// Whether bit `n` is set in a sysfs bitmap (hex words, most significant first, each a C long of 64 bits).
pub fn bit(bitmap: &str, n: usize) -> bool {
    let words: Vec<&str> = bitmap.split_whitespace().collect();
    let (word, at) = (n / 64, n % 64);
    let Some(w) = words.len().checked_sub(word + 1).and_then(|i| words.get(i)) else {
        return false;
    };
    u64::from_str_radix(w, 16).is_ok_and(|v| v >> at & 1 == 1)
}

/// A gamepad by its sysfs capabilities: `BTN_SOUTH` and both sticks' X axes.
pub fn is_gamepad(key: &str, abs: &str) -> bool {
    bit(key, BTN_SOUTH) && bit(abs, ABS_X) && bit(abs, ABS_RX)
}

/// A motion-sensor node by its sysfs properties and capabilities: `INPUT_PROP_ACCELEROMETER` and the gyro's three axes.
pub fn is_motion(properties: &str, abs: &str) -> bool {
    bit(properties, INPUT_PROP_ACCELEROMETER)
        && bit(abs, ABS_RX)
        && bit(abs, ABS_RY)
        && bit(abs, ABS_RZ)
}

/// The ranges text a game without `EVIOCGABS` uses (`playergency.pad.abs`): `code:min:max` for each of the mapped
/// axes the node has, comma-separated, in [`ABS_CODES`] order.
pub fn abs_spec(ranges: &[(u16, i32, i32)]) -> String {
    let mut out = Vec::new();
    for code in ABS_CODES {
        if let Some((c, lo, hi)) = ranges.iter().find(|r| r.0 == code) {
            out.push(format!("{c}:{lo}:{hi}"));
        }
    }
    out.join(",")
}

/// One input node as sysfs shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SysNode {
    /// `eventN`.
    pub event: String,
    pub name: String,
    pub uniq: String,
    pub phys: String,
    pub vendor: u16,
    pub product: u16,
    /// The input device behind it (`input31`): a new device on a reused event number is a new pad.
    pub input: String,
    pub gamepad: bool,
    pub motion: bool,
}

/// Every `event*` node of `sys_input` (`/sys/class/input`).
pub fn sys_nodes(sys_input: &Path) -> Vec<SysNode> {
    let mut out: Vec<SysNode> = std::fs::read_dir(sys_input)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let event = e.file_name().to_str()?.to_string();
            event.starts_with("event").then_some(())?;
            let dev = e.path().join("device");
            let r = |f: &str| {
                std::fs::read_to_string(dev.join(f))
                    .unwrap_or_default()
                    .trim()
                    .to_string()
            };
            let hex = |f: &str| u16::from_str_radix(&r(f), 16).unwrap_or(0);
            let input = std::fs::read_link(&dev)
                .ok()
                .and_then(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_string))
                .unwrap_or_default();
            let (key, abs) = (r("capabilities/key"), r("capabilities/abs"));
            Some(SysNode {
                name: r("name"),
                uniq: r("uniq"),
                phys: r("phys"),
                vendor: hex("id/vendor"),
                product: hex("id/product"),
                input,
                gamepad: is_gamepad(&key, &abs),
                motion: is_motion(&r("properties"), &abs),
                event,
            })
        })
        .collect();
    out.sort_by_key(|n| {
        n.event
            .trim_start_matches("event")
            .parse::<u32>()
            .unwrap_or(u32::MAX)
    });
    out
}

/// The motion node of `pad` among `nodes`: same `uniq` when the pad has one, else same `phys` when both have one
/// (core's `MotionNodes.sibling`; never by name or number, so a second pad of the model lends no gyro).
pub fn motion_sibling<'a>(pad: &SysNode, nodes: &'a [SysNode]) -> Option<&'a SysNode> {
    nodes.iter().find(|n| {
        n.motion
            && n.event != pad.event
            && if pad.uniq.is_empty() {
                !pad.phys.is_empty() && n.phys == pad.phys
            } else {
                n.uniq == pad.uniq
            }
    })
}

/// Starts the scan and the command threads.
pub fn spawn(feed: Feed, cmds: Receiver<Cmd>) -> std::io::Result<()> {
    spawn_at(
        feed,
        cmds,
        PathBuf::from("/sys/class/input"),
        PathBuf::from("/dev/input"),
    )
}

/// [`spawn`] over other folders (tests).
pub fn spawn_at(
    feed: Feed,
    cmds: Receiver<Cmd>,
    sys_input: PathBuf,
    dev_input: PathBuf,
) -> std::io::Result<()> {
    let nodes: Arc<Mutex<Vec<SysNode>>> = Arc::new(Mutex::new(Vec::new()));
    {
        let (feed, nodes, sys, dev) = (feed.clone(), Arc::clone(&nodes), sys_input, dev_input);
        let wake = feed.refresh_requests();
        std::thread::Builder::new()
            .name("pad-bridge-scan".into())
            .spawn(move || scan_loop(&feed, &nodes, &sys, &dev, &wake))?;
    }
    std::thread::Builder::new()
        .name("pad-bridge-cmds".into())
        .spawn(move || {
            let mut workers: HashMap<String, Sender<Cmd>> = HashMap::new();
            for c in cmds {
                let path = match &c {
                    Cmd::Rumble { path, .. } | Cmd::Gyro { path, .. } => path.clone(),
                };
                let tx = workers.entry(path.clone()).or_insert_with(|| {
                    let (tx, rx) = mpsc::channel();
                    let (feed, nodes, p) = (feed.clone(), Arc::clone(&nodes), path.clone());
                    let _ = std::thread::Builder::new()
                        .name("pad-bridge-pad".into())
                        .spawn(move || worker(&feed, &nodes, &p, &rx));
                    tx
                });
                if tx.send(c.clone()).is_err() {
                    workers.remove(&path);
                }
            }
        })?;
    Ok(())
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A known pad: its bridge id, the input device it was, its node path, what the hub was told about it.
struct Known {
    id: u32,
    input: String,
    path: String,
    info: DevInfo,
}

/// Scans every [`SCAN`], and at once when the hub asks (`wake`: before a game's `LIST` or `OPEN`), answering each
/// request after the scan's `added`/`removed` calls.
fn scan_loop(
    feed: &Feed,
    nodes: &Mutex<Vec<SysNode>>,
    sys: &Path,
    dev: &Path,
    wake: &Receiver<SyncSender<()>>,
) {
    let mut known: Vec<Known> = Vec::new();
    let mut next_id: u32 = 1;
    let mut asked: Vec<SyncSender<()>> = Vec::new();
    loop {
        let all = sys_nodes(sys);
        // Gone: the node left sysfs, became another device, or vanished from this process's /dev/input.
        known.retain(|k| {
            let ev = Path::new(&k.path).file_name().and_then(|n| n.to_str());
            let still = all
                .iter()
                .any(|n| Some(n.event.as_str()) == ev && n.input == k.input && n.gamepad)
                && Path::new(&k.path).exists();
            if !still {
                feed.removed(k.id);
            }
            still
        });
        // A known pad's motion node may come after its pad node (a scan right at the replug): its gyro cap then.
        for k in &mut known {
            let ev = Path::new(&k.path).file_name().and_then(|n| n.to_str());
            if let Some(n) = all.iter().find(|n| Some(n.event.as_str()) == ev) {
                let gyro = motion_sibling(n, &all).is_some();
                if gyro != k.info.gyro {
                    k.info.gyro = gyro;
                    feed.added(k.id, k.info.clone());
                }
            }
        }
        for n in all.iter().filter(|n| n.gamepad) {
            let path = dev.join(&n.event);
            let p = path.to_string_lossy().to_string();
            if known.iter().any(|k| k.path == p) {
                continue;
            }
            // Only nodes this process can open: in the rig's sandbox sysfs lists every pad of the machine, its
            // /dev/input only the session's own.
            let Some(info) = dev_info(&path, n, &all) else {
                continue;
            };
            known.push(Known {
                id: next_id,
                input: n.input.clone(),
                path: p,
                info: info.clone(),
            });
            feed.added(next_id, info);
            next_id = next_id.wrapping_add(1).max(1);
        }
        *lock(nodes) = all;
        for done in asked.drain(..) {
            let _ = done.try_send(());
        }
        match wake.recv_timeout(SCAN) {
            Ok(done) => {
                asked.push(done);
                asked.extend(wake.try_iter());
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => std::thread::sleep(SCAN),
        }
    }
}

/// The bridge's view of a gamepad node, read once (its ranges and force-feedback bits need it open); None when it
/// cannot be opened.
fn dev_info(path: &Path, n: &SysNode, all: &[SysNode]) -> Option<DevInfo> {
    let d = evdev::Device::open(path).ok()?;
    let ranges: Vec<(u16, i32, i32)> = d
        .get_absinfo()
        .map(|it| {
            it.map(|(c, a)| (c.0, a.minimum(), a.maximum()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let rumble = d
        .supported_ff()
        .is_some_and(|f| f.contains(evdev::FFEffectCode::FF_RUMBLE));
    let id = d.input_id();
    Some(DevInfo {
        path: path.to_string_lossy().to_string(),
        name: d.name().map_or_else(|| n.name.clone(), str::to_string),
        vendor: id.vendor(),
        product: id.product(),
        serial: (!n.phys.is_empty()).then(|| n.phys.clone()),
        kind: "evdev".into(),
        rumble,
        gyro: motion_sibling(n, all).is_some(),
        abs: abs_spec(&ranges),
    })
}

/// One pad's commands, in order, on its own thread.
fn worker(feed: &Feed, nodes: &Mutex<Vec<SysNode>>, path: &str, rx: &Receiver<Cmd>) {
    let mut ff: Option<(evdev::Device, Option<evdev::FFEffect>)> = None;
    let mut gyro: Option<Arc<AtomicBool>> = None;
    // Streams of this node with the gyro on. A replugged pad comes back on the same path: the old stream's `off` may
    // reach this worker after the new stream's `on`, and must not stop the new stream's reader.
    let mut gyro_streams: u32 = 0;
    // When the playing effect is stopped by this side: a pad behind uinput (Steam Input's virtual pads) leaves the
    // effect's length to the program behind the pad, which may keep the motors running past it.
    let mut stop_at: Option<Instant> = None;
    loop {
        let next = match stop_at {
            Some(t) => rx.recv_timeout(t.saturating_duration_since(Instant::now())),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let c = match next {
            Ok(c) => c,
            Err(RecvTimeoutError::Timeout) => {
                stop_at = None;
                if let Some((_, Some(e))) = ff.as_mut() {
                    let _ = e.stop();
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        match c {
            Cmd::Rumble { low, high, ms, .. } => {
                if ff.is_none() {
                    ff = evdev::Device::open(path).ok().map(|d| (d, None));
                }
                stop_at = None;
                if let Some((d, effect)) = ff.as_mut() {
                    if rumble(d, effect, low, high, ms).is_err() {
                        // The pad went or refuses: open it again on the next command.
                        ff = None;
                    } else if low != 0 || high != 0 {
                        stop_at = Some(Instant::now() + rumble_length(ms));
                    }
                }
            }
            Cmd::Gyro { on: true, .. } => {
                gyro_streams = gyro_streams.saturating_add(1);
                // Always a new reader, on the motion node the scan sees now (the old one may be a replug's gone node).
                if let Some(stop) = gyro.take() {
                    stop.store(true, Ordering::SeqCst);
                }
                let motion = {
                    let all = lock(nodes);
                    let ev = Path::new(path).file_name().and_then(|n| n.to_str());
                    all.iter()
                        .find(|n| Some(n.event.as_str()) == ev)
                        .and_then(|pad| motion_sibling(pad, &all))
                        .map(|m| Path::new(path).with_file_name(&m.event))
                };
                if let Some(m) = motion {
                    let stop = Arc::new(AtomicBool::new(false));
                    let (feed, s, p) = (feed.clone(), Arc::clone(&stop), path.to_string());
                    let _ = std::thread::Builder::new()
                        .name("pad-bridge-gyro".into())
                        .spawn(move || read_gyro(&feed, &m, &p, &s));
                    gyro = Some(stop);
                }
            }
            Cmd::Gyro { on: false, .. } => {
                gyro_streams = gyro_streams.saturating_sub(1);
                if gyro_streams == 0
                    && let Some(stop) = gyro.take()
                {
                    stop.store(true, Ordering::SeqCst);
                }
            }
        }
    }
}

/// A rumble command's length as played (and stopped after by the worker).
fn rumble_length(ms: u32) -> Duration {
    Duration::from_millis(u64::from(ms.clamp(1, super::MAX_RUMBLE_MS)))
}

/// Uploads (or updates in place) the pad's one rumble effect and plays it; all zero stops it.
fn rumble(
    d: &mut evdev::Device,
    effect: &mut Option<evdev::FFEffect>,
    low: u16,
    high: u16,
    ms: u32,
) -> std::io::Result<()> {
    if low == 0 && high == 0 {
        if let Some(e) = effect.as_mut() {
            e.stop()?;
        }
        return Ok(());
    }
    let data = evdev::FFEffectData {
        direction: 0,
        trigger: evdev::FFTrigger::default(),
        replay: evdev::FFReplay {
            length: u16::try_from(rumble_length(ms).as_millis()).unwrap_or(u16::MAX),
            delay: 0,
        },
        kind: evdev::FFEffectKind::Rumble {
            strong_magnitude: low,
            weak_magnitude: high,
        },
    };
    match effect.as_mut() {
        Some(e) => e.update(data)?,
        None => *effect = Some(d.upload_ff_effect(data)?),
    }
    if let Some(e) = effect.as_mut() {
        e.play(1)?;
    }
    Ok(())
}

/// Reads the motion node until `stop` (or the node goes): each report as deg/s to the pad's streams.
fn read_gyro(feed: &Feed, motion: &Path, pad: &str, stop: &AtomicBool) {
    let Ok(mut d) = evdev::Device::open(motion) else {
        return;
    };
    let mut res = [0f32; 3];
    let mut val = [0i32; 3];
    if let Ok(axes) = d.get_absinfo() {
        for (c, a) in axes {
            let i = usize::from(c.0);
            if (ABS_RX..=ABS_RZ).contains(&i) {
                res[i - ABS_RX] = a.resolution() as f32;
                val[i - ABS_RX] = a.value();
            }
        }
    }
    if res.iter().any(|r| *r <= 0.0) {
        return;
    }
    while !stop.load(Ordering::SeqCst) {
        let Ok(events) = d.fetch_events() else {
            return;
        };
        let mut report = false;
        for e in events {
            let (t, code) = (e.event_type(), usize::from(e.code()));
            if t == evdev::EventType::ABSOLUTE && (ABS_RX..=ABS_RZ).contains(&code) {
                val[code - ABS_RX] = e.value();
            } else if t == evdev::EventType::SYNCHRONIZATION && code == 0 {
                report = true;
            }
        }
        if report && !stop.load(Ordering::SeqCst) {
            feed.gyro(pad, gyro_dps(val, res));
        }
    }
}

/// Raw gyro values over their resolutions (units per deg/s): deg/s on the kernel's axes.
pub fn gyro_dps(val: [i32; 3], res: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|i| val[i] as f32 / res[i])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sysfs_bitmaps_read_from_the_last_word() {
        // xpad's key bitmap: BTN_SOUTH (0x130 = word 4 from the right, bit 48).
        let key = "7cdb000000000000 0 0 0 0";
        assert!(bit(key, BTN_SOUTH));
        assert!(!bit(key, 0));
        assert!(bit("3003f", ABS_X) && bit("3003f", ABS_RX) && bit("3003f", 17));
        assert!(!bit("3003f", 6));
        assert!(!bit("", 0) && !bit("zz", 0));
        assert!(is_gamepad(key, "3003f"));
        assert!(!is_gamepad(key, "3"));
        assert!(is_motion("40", "3f") && !is_motion("0", "3f") && !is_motion("40", "7"));
    }

    #[test]
    fn ranges_text_is_what_the_java_8_reader_parses() {
        let r = [
            (17, -1, 1),
            (0, 0, 255),
            (1, 0, 255),
            (2, 0, 255),
            (3, 0, 255),
            (4, 0, 255),
            (5, 0, 255),
            (16, -1, 1),
            (40, 0, 9),
        ];
        assert_eq!(
            abs_spec(&r),
            "0:0:255,1:0:255,2:0:255,3:0:255,4:0:255,5:0:255,16:-1:1,17:-1:1"
        );
        assert_eq!(abs_spec(&[]), "");
    }

    fn node(event: &str, uniq: &str, phys: &str, motion: bool) -> SysNode {
        SysNode {
            event: event.into(),
            name: "n".into(),
            uniq: uniq.into(),
            phys: phys.into(),
            vendor: 0x054c,
            product: 0x0ce6,
            input: format!("input{}", event.trim_start_matches("event")),
            gamepad: !motion,
            motion,
        }
    }

    #[test]
    fn the_motion_node_is_found_by_uniq_then_phys_never_by_number() {
        let pad = node("event5", "aa:bb", "usb-1/input0", false);
        let other = node("event7", "cc:dd", "usb-2/input0", true);
        let mine = node("event6", "aa:bb", "usb-9/input0", true);
        let all = vec![pad.clone(), other.clone(), mine.clone()];
        assert_eq!(motion_sibling(&pad, &all), Some(&mine));
        // Without a uniq: by phys only.
        let bare = node("event8", "", "usb-2/input0", false);
        let all = vec![bare.clone(), other.clone(), mine];
        assert_eq!(motion_sibling(&bare, &all), Some(&other));
        let nothing = node("event9", "", "", false);
        assert_eq!(motion_sibling(&nothing, &all), None);
    }

    #[test]
    fn gyro_rates_are_raw_over_resolution() {
        assert_eq!(
            gyro_dps([102_400, -40_960, 0], [1024.0, 1024.0, 1024.0]),
            [100.0, -40.0, 0.0]
        );
    }

    #[test]
    fn the_scan_reads_a_fake_sysfs() {
        let t = tempfile::tempdir().unwrap();
        let mk = |ev: &str, input: &str, files: &[(&str, &str)]| {
            let dev = t.path().join("devices").join(input);
            std::fs::create_dir_all(dev.join("capabilities")).unwrap();
            std::fs::create_dir_all(dev.join("id")).unwrap();
            for (f, v) in files {
                std::fs::write(dev.join(f), v).unwrap();
            }
            let cls = t.path().join("class").join(ev);
            std::fs::create_dir_all(&cls).unwrap();
            std::os::unix::fs::symlink(&dev, cls.join("device")).unwrap();
        };
        mk(
            "event12",
            "input40",
            &[
                ("name", "DualSense Wireless Controller\n"),
                ("uniq", "aa:bb\n"),
                ("phys", "usb-1/input0\n"),
                ("id/vendor", "054c\n"),
                ("id/product", "0ce6\n"),
                ("capabilities/key", "7fdb000000000000 0 0 0 0\n"),
                ("capabilities/abs", "3003f\n"),
                ("properties", "0\n"),
            ],
        );
        mk(
            "event3",
            "input41",
            &[
                ("name", "DualSense Wireless Controller Motion Sensors\n"),
                ("uniq", "aa:bb\n"),
                ("capabilities/key", "0\n"),
                ("capabilities/abs", "3f\n"),
                ("properties", "40\n"),
            ],
        );
        let all = sys_nodes(&t.path().join("class"));
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].event, "event3");
        assert!(all[0].motion && !all[0].gamepad);
        let pad = &all[1];
        assert!(pad.gamepad && !pad.motion);
        assert_eq!((pad.vendor, pad.product), (0x054c, 0x0ce6));
        assert_eq!(pad.input, "input40");
        assert_eq!(
            motion_sibling(pad, &all).map(|m| m.event.as_str()),
            Some("event3")
        );
    }
}
