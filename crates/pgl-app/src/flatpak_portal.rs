//! The Flatpak's side of updates and GameMode (stage 4b):
//!
//! - [`Portal`], the `UpdateBackend` of a Flatpak install: `org.freedesktop.portal.Flatpak`'s update monitor tells
//!   that a newer build of this app is in the remote it came from (Flathub, or our nightly remote). flatpak-portal
//!   polls the remotes every 30 minutes (`DEFAULT_UPDATE_POLL_TIMEOUT_SEC`, the first poll 30 minutes after the
//!   first monitor), so a check only reads what the monitor said, and the worker reads it every 5 minutes; „Aktualizuj”
//!   asks the portal to deploy it (`Update`, its `Progress` signal drives the banner's bar). Nothing is downloaded
//!   or written by us: Flathub forbids an app replacing its own files, and Flatpak keeps the old deploy until the app
//!   restarts.
//! - [`restart_latest`]: „Uruchom ponownie” starts the newest deploy through the portal (`Spawn` with
//!   `LatestVersion`) and this process stays until that one exits, with its exit code: a Steam shortcut keeps its
//!   game running (the process Steam started never ends early), and the new process gets Steam's variables.
//! - [`register_games`]: GameMode through `org.freedesktop.portal.GameMode`'s `RegisterGameByPIDFd` (the host's
//!   `gamemoderun` is not in the sandbox; `RegisterGame(pid)` failed on SteamOS, flatpak proof).

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ashpd::flatpak::update_monitor::UpdateMonitor;
use ashpd::flatpak::{CreateUpdateMonitorOptions, Flatpak, SpawnFlags, SpawnOptions};
use futures_util::StreamExt;
use pgl_update::backend::{BoxFuture, ProgressFn, UpdateBackend, UpdateError};
use pgl_update::install::Staged;
use pgl_update::manifest::{Changelog, Found, Offer};
use pgl_update::{Channel, InstallKind, Version};

/// The program the restart starts (the newest deploy's, through the portal).
pub const APP_BIN: &str = "/app/bin/playergency-launcher";

/// The newest build the monitor reported: its remote commit.
#[derive(Default)]
struct Seen {
    remote: Option<String>,
    running: Option<String>,
    local: Option<String>,
}

pub struct Portal {
    current: Version,
    /// Steam's Gaming Mode: the portal's `Update` is never called (its one-time Access dialog has no portal backend
    /// there – Bazzite: "Could not activate remote peer org.freedesktop.impl.portal.desktop.gtk"); the
    /// monitor still tells that a build is out, and the system's own updater installs it.
    gaming_mode: bool,
    monitor: tokio::sync::Mutex<Option<Arc<UpdateMonitor>>>,
    seen: Arc<Mutex<Seen>>,
}

impl Portal {
    pub fn new(current: Version, gaming_mode: bool) -> Portal {
        Portal {
            current,
            gaming_mode,
            monitor: tokio::sync::Mutex::new(None),
            seen: Arc::new(Mutex::new(Seen::default())),
        }
    }

    /// The monitor, created once; a task keeps every `UpdateAvailable` it sends.
    async fn monitor(&self) -> Result<(), String> {
        let mut m = self.monitor.lock().await;
        if m.is_some() {
            return Ok(());
        }
        let fp = Flatpak::new().await.map_err(|e| e.to_string())?;
        let mon = fp
            .create_update_monitor(CreateUpdateMonitorOptions::default())
            .await
            .map_err(|e| e.to_string())?;
        let mon = Arc::new(mon);
        let seen = self.seen.clone();
        let watched = mon.clone();
        tokio::spawn(async move {
            let Ok(mut stream) = watched.receive_update_available().await else {
                return;
            };
            while let Some(info) = stream.next().await {
                if let Ok(mut s) = seen.lock() {
                    s.remote = Some(info.remote_commit().to_string());
                    s.running = Some(info.running_commit().to_string());
                    s.local = Some(info.local_commit().to_string());
                }
            }
        });
        *m = Some(mon);
        Ok(())
    }

    fn offer(&self) -> Option<Offer> {
        let s = self.seen.lock().ok()?;
        let remote = s.remote.as_deref()?;
        // Running it already, or deployed and waiting for the restart (`local`): nothing to offer again.
        if s.running.as_deref() == Some(remote) || s.local.as_deref() == Some(remote) {
            return None;
        }
        Some(offer_for(&self.current, remote))
    }
}

/// The offer the banner shows for a new build: the remote commit's first eight characters after the running
/// version (`0.1.1-5d41402a`; the portal names commits, not versions), no changelog, no size.
pub fn offer_for(current: &Version, remote_commit: &str) -> Offer {
    let short: String = remote_commit
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(8)
        .collect();
    let version = format!(
        "{current}-{}",
        if short.is_empty() { "new" } else { &short }
    )
    .parse()
    .unwrap_or_else(|_| current.clone());
    Offer {
        channel: "flatpak".into(),
        version,
        url: String::new(),
        sha256: [0; 32],
        size: 0,
        changelog: Changelog::default(),
        media: Vec::new(),
    }
}

fn portal_error(e: impl std::fmt::Display) -> UpdateError {
    UpdateError::Portal(e.to_string())
}

impl UpdateBackend for Portal {
    fn kind(&self) -> InstallKind {
        InstallKind::Flatpak
    }
    fn can_install(&self) -> bool {
        !self.gaming_mode
    }
    fn check(&self, _: Channel) -> BoxFuture<'_, Result<Found, UpdateError>> {
        Box::pin(async move {
            self.monitor().await.map_err(portal_error)?;
            Ok(self.offer().map_or(Found::UpToDate, Found::Available))
        })
    }
    /// The portal's `Update`: Flatpak downloads and deploys the new build; its progress (per cent) goes to the bar.
    /// A game that starts meanwhile does not pause it (the running deploy is untouched until the restart).
    fn download<'a>(
        &'a self,
        offer: &'a Offer,
        _: &'a AtomicBool,
        progress: &'a ProgressFn<'a>,
    ) -> BoxFuture<'a, Result<Staged, UpdateError>> {
        Box::pin(async move {
            if self.gaming_mode {
                return Err(UpdateError::NotInstallable);
            }
            self.monitor().await.map_err(portal_error)?;
            let guard = self.monitor.lock().await;
            let mon = guard.as_ref().ok_or_else(|| portal_error("no monitor"))?;
            let mut events = mon.receive_progress().await.map_err(portal_error)?;
            mon.update(None, Default::default())
                .await
                .map_err(portal_error)?;
            use ashpd::flatpak::update_monitor::UpdateStatus as S;
            while let Some(p) = events.next().await {
                let (op, n) = (p.op().unwrap_or(0), p.n_ops().unwrap_or(1).max(1));
                let pct = u64::from(p.progress().unwrap_or(0).min(100));
                progress(u64::from(op) * 100 + pct, u64::from(n) * 100);
                match p.status() {
                    Some(S::Done) | Some(S::Empty) => {
                        if let Ok(mut s) = self.seen.lock() {
                            s.local = s.remote.clone();
                        }
                        return Ok(Staged {
                            version: offer.version.clone(),
                            path: PathBuf::from(APP_BIN),
                            media_failed: Vec::new(),
                        });
                    }
                    Some(S::Failed) => {
                        return Err(portal_error(
                            p.error_message().or(p.error()).unwrap_or("update failed"),
                        ));
                    }
                    _ => {}
                }
            }
            Err(portal_error("the portal's progress ended"))
        })
    }
    /// Already deployed by [`Self::download`]: the next start (the restart) runs it.
    fn install(&self, _: &Staged) -> Result<(), UpdateError> {
        Ok(())
    }
    fn restart_exe(&self) -> Option<PathBuf> {
        Some(PathBuf::from(APP_BIN))
    }
}

/// The variables the restarted launcher gets: Steam's (so Steam's overlay and Gaming Mode's window rules find it
/// as the shortcut's game) and the language. The portal starts it with the app's own environment otherwise.
fn carried_env() -> Vec<(String, String)> {
    std::env::vars()
        .filter(|(k, _)| {
            k.starts_with("Steam")
                || k.starts_with("STEAM_")
                || k.starts_with("SteamGame")
                || matches!(
                    k.as_str(),
                    "SteamAppId" | "SteamDeck" | "LANG" | "LC_ALL" | "GAMESCOPE_WAYLAND_DISPLAY"
                )
        })
        .collect()
}

/// „Uruchom ponownie” in the Flatpak: the newest deploy through the portal, then this process waits for it and
/// returns its exit code (see the module's text). `Err` when the portal refused; the caller then just exits.
pub fn restart_latest() -> Result<i32, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(async {
        let fp = Flatpak::new().await.map_err(|e| e.to_string())?;
        let mut exited = fp.receive_spawn_exited().await.map_err(|e| e.to_string())?;
        let env = carried_env();
        let envs: std::collections::HashMap<&str, &str> =
            env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
        let pid = fp
            .spawn(
                &cwd,
                &[APP_BIN],
                std::collections::HashMap::<u32, std::os::fd::OwnedFd>::new(),
                envs,
                SpawnFlags::LatestVersion.into(),
                SpawnOptions::default(),
            )
            .await
            .map_err(|e| e.to_string())?;
        while let Some((p, status)) = exited.next().await {
            if p == pid {
                // A wait status: the exit code in the high byte, or the signal.
                return Ok(i32::try_from((status >> 8) & 0xff).unwrap_or(1));
            }
        }
        Err("the portal stopped reporting".to_string())
    })
}

/// Registers every java under this process with GameMode through the portal, by pidfd, as each appears (a split
/// session's several); runs until aborted (the caller aborts it when the game ends). Without the portal or
/// gamemoded it logs once and stops.
pub async fn register_games(log: impl Fn(&str) + Send) {
    let gm = match ashpd::desktop::game_mode::GameMode::new().await {
        Ok(g) => g,
        Err(e) => {
            log(&format!("gamemode portal: {e}"));
            return;
        }
    };
    let me = match rustix::process::pidfd_open(
        rustix::process::getpid(),
        rustix::process::PidfdFlags::empty(),
    ) {
        Ok(fd) => fd,
        Err(e) => {
            log(&format!("gamemode portal: own pidfd: {e}"));
            return;
        }
    };
    let mut done = std::collections::BTreeSet::new();
    loop {
        let root = std::process::id();
        for java in pgl_core::split::java_under(std::path::Path::new("/proc"), root) {
            if !done.insert(java) {
                continue;
            }
            let Some(pid) = i32::try_from(java)
                .ok()
                .and_then(rustix::process::Pid::from_raw)
            else {
                continue;
            };
            match rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::empty()) {
                Ok(fd) => match gm.register_by_pidfd(&fd, &me).await {
                    Ok(()) => log(&format!("gamemode portal: registered java {java}")),
                    Err(e) => log(&format!("gamemode portal: java {java}: {e}")),
                },
                Err(e) => log(&format!("gamemode portal: java {java} pidfd: {e}")),
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_build_is_named_by_its_commit() {
        let v: Version = "0.1.1".parse().unwrap();
        assert_eq!(
            offer_for(&v, "5d41402abc4b2a76b9719d911017c592")
                .version
                .to_string(),
            "0.1.1-5d41402a"
        );
        assert_eq!(offer_for(&v, "").version.to_string(), "0.1.1-new");
        let o = offer_for(&v, "abc");
        assert_eq!((o.size, o.url.as_str()), (0, ""));
    }
}
