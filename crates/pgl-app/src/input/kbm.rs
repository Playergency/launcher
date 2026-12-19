//! Each keyboard and mouse by its own device in the split setup (splitall step 2, `pgl_core::split::seats`): while
//! the setup is open and every keyboard and mouse can be read ([`OPEN`]), this thread reads them all and sends a
//! keyboard's Enter, Esc, arrows and Tab as [`PadEvent::KeysOf`] (its card, as a pad's `NavOf`) and a mouse's left
//! click as [`PadEvent::ClickOf`] (the mouse goes to the keyboard card waiting for one). Nothing is grabbed; closed
//! again when the setup closes.

use super::{Dir, NavInput, PadEvent};
use pgl_core::split::seats::{self, DevKind, Ev};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Set by the shell while the split setup is open with every keyboard and mouse readable.
pub static OPEN: AtomicBool = AtomicBool::new(false);

/// What a keyboard's key is to the setup: the launcher's own key bindings (`shell::bind_keys`) by evdev code.
pub fn nav_of(code: u16) -> Option<NavInput> {
    Some(match code {
        28 | 96 | 57 => NavInput::Accept,
        1 | 14 => NavInput::Back,
        103 => NavInput::Move(Dir::Up),
        108 | 15 => NavInput::Move(Dir::Down),
        105 => NavInput::Move(Dir::Left),
        106 => NavInput::Move(Dir::Right),
        111 => NavInput::Options,
        _ => return None,
    })
}

/// Starts the thread; it ends when the receiver is gone.
pub fn spawn(tx: async_channel::Sender<PadEvent>) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name("split-kbm".into())
        .spawn(move || run(&tx))
}

fn run(tx: &async_channel::Sender<PadEvent>) {
    use pgl_core::os::fs::OpenOptionsExt;
    use std::io::Read;
    let mut open: Vec<(String, DevKind, std::fs::File)> = Vec::new();
    let mut looked = std::time::Instant::now() - Duration::from_secs(5);
    while !tx.is_closed() {
        if !OPEN.load(Ordering::Relaxed) {
            open.clear();
            std::thread::sleep(Duration::from_millis(250));
            continue;
        }
        // New devices (a keyboard plugged in while the setup is open) every second.
        if looked.elapsed() > Duration::from_secs(1) {
            looked = std::time::Instant::now();
            let devs = seats::kbm_devices(Path::new("/sys/class/input"));
            open.retain(|(n, _, _)| devs.iter().any(|d| d.node.as_os_str() == n.as_str()));
            for d in devs {
                let node = d.node.display().to_string();
                if open.iter().any(|(n, _, _)| *n == node) {
                    continue;
                }
                // An evdev reader sees only what comes after its open: an earlier press is not one for us.
                if let Ok(f) = std::fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(pgl_core::os::libc::O_NONBLOCK | pgl_core::os::libc::O_CLOEXEC)
                    .open(&d.node)
                {
                    open.push((node, d.kind, f));
                }
            }
        }
        let mut fds: Vec<rustix::event::PollFd<'_>> = open
            .iter()
            .map(|(_, _, f)| rustix::event::PollFd::new(f, rustix::event::PollFlags::IN))
            .collect();
        let timeout = rustix::time::Timespec {
            tv_sec: 0,
            tv_nsec: 200_000_000,
        };
        let _ = rustix::event::poll(&mut fds, Some(&timeout));
        drop(fds);
        let mut out = Vec::new();
        for (node, kind, f) in &mut open {
            let mut buf = [0u8; 24 * 64];
            while let Ok(k) = f.read(&mut buf) {
                if k == 0 {
                    break;
                }
                for c in buf[..k].as_chunks::<24>().0 {
                    if let Some(Ev::Key { code, down: true }) = seats::decode(c) {
                        match kind {
                            DevKind::Keyboard => {
                                if let Some(nav) = nav_of(code) {
                                    out.push(PadEvent::KeysOf(node.clone(), nav));
                                }
                            }
                            DevKind::Mouse if code == seats::BTN_LEFT => {
                                out.push(PadEvent::ClickOf(node.clone()));
                            }
                            DevKind::Mouse => {}
                        }
                    }
                }
            }
        }
        if !OPEN.load(Ordering::Relaxed) {
            continue;
        }
        for e in out {
            if tx.send_blocking(e).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_of_the_setup() {
        assert_eq!(nav_of(28), Some(NavInput::Accept));
        assert_eq!(nav_of(96), Some(NavInput::Accept), "the keypad's Enter");
        assert_eq!(nav_of(1), Some(NavInput::Back));
        assert_eq!(nav_of(103), Some(NavInput::Move(Dir::Up)));
        assert_eq!(
            nav_of(57),
            Some(NavInput::Accept),
            "Space, as the launcher's binding"
        );
        assert_eq!(nav_of(17), None, "W is no setup key");
    }
}
