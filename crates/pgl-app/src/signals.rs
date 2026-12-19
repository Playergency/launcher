//! What happens when the launcher is told to stop from outside: SIGTERM (Steam's "Exit game",
//! a session ending), SIGINT (Ctrl+C) and SIGHUP (the terminal went away).
//!
//! A game runs in a process group of its own, so the signal that ends the launcher does not
//! reach it. Without this the game would be left running with no launcher to close it; with
//! it, the backend is shut down first (which asks the game to close and waits for it), on this
//! module's own thread, never on the UI thread, and only then does the process end.

use std::sync::Arc;
use std::sync::mpsc;

#[cfg(unix)]
use tokio::signal::unix::{SignalKind, signal};

/// Stops the backend and waits for it (`Backend::shutdown`); safe to call from any thread and
/// more than once.
pub type Shutdown = Arc<dyn Fn() + Send + Sync>;

/// The exit status after a signal was handled: the launcher did what it was asked.
pub const EXIT_AFTER_SIGNAL: i32 = 0;

/// Starts the thread that waits for SIGTERM, SIGINT or SIGHUP. On the first one it runs
/// `shutdown`, then `exit(EXIT_AFTER_SIGNAL)`: the app's `exit` asks the UI thread to quit so
/// that `main` returns, and ends the process itself only if that does not happen. Further
/// signals during the shutdown change nothing: the game is never left behind for impatience.
///
/// Returns once the handlers are in place, so a signal that arrives right after is not the
/// default "die at once".
#[cfg(unix)]
pub fn watch(shutdown: Shutdown, exit: impl FnOnce(i32) + Send + 'static) -> std::io::Result<()> {
    let (ready_tx, ready_rx) = mpsc::channel::<std::io::Result<()>>();
    std::thread::Builder::new()
        .name("signals".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_io()
                .build();
            let runtime = match runtime {
                Ok(runtime) => runtime,
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            runtime.block_on(async move {
                let installed = (|| {
                    Ok::<_, std::io::Error>((
                        signal(SignalKind::terminate())?,
                        signal(SignalKind::interrupt())?,
                        signal(SignalKind::hangup())?,
                    ))
                })();
                let (mut term, mut int, mut hup) = match installed {
                    Ok(signals) => signals,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                let _ = ready_tx.send(Ok(()));
                tokio::select! {
                    _ = term.recv() => {}
                    _ = int.recv() => {}
                    _ = hup.recv() => {}
                }
                shutdown();
                exit(EXIT_AFTER_SIGNAL);
            });
        })?;
    ready_rx
        .recv()
        .unwrap_or_else(|_| Err(std::io::Error::other("the signal thread ended early")))
}

/// Where a scenario demo reads the next scenario's name on SIGUSR1; only the test rig sets it.
pub const SCENARIO_FILE_ENV: &str = "PGL_RIG_SCENARIO_FILE";

/// Starts a thread that runs `on_signal` on every SIGUSR1 (a scenario demo switching
/// scenarios for the test rig). Only a scenario demo with [`SCENARIO_FILE_ENV`] set installs
/// it; everywhere else SIGUSR1 keeps its default. Returns once the handler is in place.
#[cfg(unix)]
pub fn watch_user1(on_signal: impl Fn() + Send + 'static) -> std::io::Result<()> {
    let (ready_tx, ready_rx) = mpsc::channel::<std::io::Result<()>>();
    std::thread::Builder::new()
        .name("sigusr1".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_io()
                .build()
            {
                Ok(runtime) => runtime,
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            runtime.block_on(async move {
                let mut usr1 = match signal(SignalKind::user_defined1()) {
                    Ok(usr1) => usr1,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                let _ = ready_tx.send(Ok(()));
                while usr1.recv().await.is_some() {
                    on_signal();
                }
            });
        })?;
    ready_rx
        .recv()
        .unwrap_or_else(|_| Err(std::io::Error::other("the SIGUSR1 thread ended early")))
}

/// Windows: Ctrl+C or Ctrl+Break in the console, the console window closed, the user logging off or the system
/// shutting down – the same "told to stop from outside" as SIGTERM/SIGINT/SIGHUP, handled the same way.
#[cfg(windows)]
pub fn watch(shutdown: Shutdown, exit: impl FnOnce(i32) + Send + 'static) -> std::io::Result<()> {
    use tokio::signal::windows;
    let (ready_tx, ready_rx) = mpsc::channel::<std::io::Result<()>>();
    std::thread::Builder::new()
        .name("signals".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_io()
                .build()
            {
                Ok(runtime) => runtime,
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            runtime.block_on(async move {
                let installed = (|| {
                    Ok::<_, std::io::Error>((
                        windows::ctrl_c()?,
                        windows::ctrl_break()?,
                        windows::ctrl_close()?,
                        windows::ctrl_logoff()?,
                        windows::ctrl_shutdown()?,
                    ))
                })();
                let (mut c, mut brk, mut close, mut logoff, mut down) = match installed {
                    Ok(signals) => signals,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                let _ = ready_tx.send(Ok(()));
                tokio::select! {
                    _ = c.recv() => {}
                    _ = brk.recv() => {}
                    _ = close.recv() => {}
                    _ = logoff.recv() => {}
                    _ = down.recv() => {}
                }
                shutdown();
                exit(EXIT_AFTER_SIGNAL);
            });
        })?;
    ready_rx
        .recv()
        .unwrap_or_else(|_| Err(std::io::Error::other("the signal thread ended early")))
}

/// Windows has no SIGUSR1: the rig's scenario switching is a Linux rig path (not built for Windows yet).
#[cfg(windows)]
pub fn watch_user1(_on_signal: impl Fn() + Send + 'static) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "scenario switching by SIGUSR1 is Linux only",
    ))
}
