//! The launcher's answer to SIGTERM, SIGINT and SIGHUP, tested with the real signals.
//!
//! In a test binary of its own on purpose: the signals are sent to this very process, and no
//! other test should be running in it when they arrive.
//! Unix only: Windows has no such signals (its console handler, `signals.rs`, is not tested here).
#![cfg(unix)]

use std::process::Command;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pgl_app::signals::{EXIT_AFTER_SIGNAL, Shutdown, watch};

/// Each of the three signals shuts the backend down first and only then ends the process.
/// Once `watch` has returned, the default action (die) is replaced, so the test survives the
/// signal it sends itself.
#[test]
fn term_int_and_hup_shut_down_before_exiting() {
    assert_eq!(EXIT_AFTER_SIGNAL, 0);
    for name in ["TERM", "INT", "HUP"] {
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let (done_tx, done_rx) = mpsc::channel();
        let shutdown: Shutdown = {
            let seen = seen.clone();
            Arc::new(move || {
                // A slow shutdown: the exit must still come after it.
                std::thread::sleep(Duration::from_millis(50));
                seen.lock().unwrap().push("shutdown".into());
            })
        };
        let exit = {
            let seen = seen.clone();
            move |code: i32| {
                seen.lock().unwrap().push(format!("exit {code}"));
                let _ = done_tx.send(());
            }
        };
        watch(shutdown, exit).unwrap();
        assert!(seen.lock().unwrap().is_empty(), "nothing before a signal");

        // The shell's own `kill`: no extra program has to be installed.
        let sent = Command::new("sh")
            .arg("-c")
            .arg(format!("kill -{name} {}", std::process::id()))
            .status()
            .unwrap();
        assert!(sent.success());
        done_rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap_or_else(|_| panic!("SIG{name} was not handled"));
        assert_eq!(*seen.lock().unwrap(), ["shutdown", "exit 0"], "SIG{name}");
    }
}
