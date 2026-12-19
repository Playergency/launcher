//! A split session without a compositor: every player's game is a direct child of the
//! launcher, started at once, each placing its own borderless window on its tile (`-Dplayergency.split.tile`, the
//! decision 1) and reading only its own pad (`-Dplayergency.pad`, an XInput slot). What Linux's
//! agent does beside its compositor is done here in the launcher's own process: the players' share files relayed
//! ([`super::relay`], every 250 ms), each player's state written ([`super::write_state`]), a player's share files
//! removed when its game exits, the end when the last game has exited. No exec spec: each plan goes straight to
//! [`crate::launch::spawn_in_group_watching`], so no token touches the disk. A stop asks every game at once
//! (`taskkill /T`: each game's window gets WM_CLOSE, Minecraft saves and quits) and ends a game still there after
//! the grace.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{Phase, PlayerState};
use crate::launch::{self, LaunchPlan, Stop};
use crate::secret::Secret;

/// One player of a direct session.
#[derive(Debug)]
pub struct DirectPlayer {
    pub player: u8,
    /// The game's plan with the session's properties already in it.
    pub plan: LaunchPlan,
    /// Its redacted log (a new file).
    pub log: PathBuf,
    /// Its own share files (`world-<N>.json`, `join-<N>.json`), removed when its game exits.
    pub share_files: Vec<PathBuf>,
}

/// What a direct session tells its caller while it runs.
pub trait Watch: Sync {
    /// A line about the session (`player N exited with 0`), for the session log.
    fn line(&self, text: &str);
    /// Player `n`'s game window is up ([`launch::window_up`]).
    fn window_up(&self, n: u8);
}

/// Every player's plan in `plans` run at once, until the last has exited; their states in `state_dir` (also
/// returned, in player order). `share`: the session's share folder and the player count when the players' share
/// files are relayed (one LAN world for all; off for players on different versions).
pub async fn run(
    players: Vec<DirectPlayer>,
    state_dir: &Path,
    share: Option<(&Path, u8)>,
    secrets: &[&Secret],
    stop: &Stop,
    grace: Duration,
    watch: &dyn Watch,
) -> Vec<PlayerState> {
    let one = |p: DirectPlayer| async move {
        let mut st = PlayerState {
            player: p.player,
            phase: Phase::Starting,
            pid: None,
            code: None,
            pad_lost: false,
            game_log: p.log.clone(),
        };
        let note = |st: &PlayerState| {
            if let Err(e) = super::write_state(state_dir, st) {
                watch.line(&format!("player {}: state: {e}", st.player));
            }
        };
        note(&st);
        watch.line(&format!("player {} started", p.player));
        let n = p.player;
        let mut up = false;
        let mut seen = |line: &str| {
            if !up && launch::window_up(line) {
                up = true;
                watch.window_up(n);
            }
        };
        let status =
            launch::spawn_in_group_watching(p.plan, &p.log, secrets, stop, grace, &mut seen).await;
        for f in &p.share_files {
            let _ = std::fs::remove_file(f);
        }
        st.phase = Phase::Exited;
        match status {
            Ok(s) => {
                st.code = s.code();
                watch.line(&format!("player {n} exited with {:?}", st.code));
            }
            Err(e) => watch.line(&format!("player {n}: {e}")),
        }
        note(&st);
        st
    };
    let all = futures::future::join_all(players.into_iter().map(one));
    tokio::pin!(all);
    loop {
        tokio::select! {
            states = &mut all => {
                if let Some((dir, n)) = share {
                    super::relay(dir, n);
                }
                return states;
            }
            () = tokio::time::sleep(Duration::from_millis(250)) => {
                if let Some((dir, n)) = share {
                    super::relay(dir, n);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::Arg;

    struct Lines(std::sync::Mutex<Vec<String>>);
    impl Watch for Lines {
        fn line(&self, text: &str) {
            self.0.lock().unwrap().push(text.to_string());
        }
        fn window_up(&self, n: u8) {
            self.0.lock().unwrap().push(format!("up {n}"));
        }
    }

    /// Two games at once: each one's state and exit code, its window line seen, its share file relayed to the other
    /// while it runs and removed with its game.
    #[tokio::test]
    async fn every_player_runs_at_once_and_ends_with_its_own_state() {
        let t = tempfile::tempdir().unwrap();
        let (state, share) = (t.path().join("state"), t.path().join("share"));
        for d in [&state, &share.join("p1"), &share.join("p2")] {
            std::fs::create_dir_all(d).unwrap();
        }
        let world1 = share.join("p1").join("world-1.json");
        let seen_by_2 = share.join("p2").join("world-1.json");
        let player = |n: u8, sh: &str, win: &str| {
            let d = t.path().join(format!("prog{n}"));
            std::fs::create_dir_all(&d).unwrap();
            let (program, args) = crate::testing::shell_or_fake(&d, sh, win);
            DirectPlayer {
                player: n,
                plan: LaunchPlan {
                    program,
                    args: args.into_iter().map(Arg::Plain).collect(),
                    cwd: t.path().into(),
                    warnings: Vec::new(),
                    env: Vec::new(),
                    redact: Vec::new(),
                    user_env: Vec::new(),
                },
                log: t.path().join(format!("p{n}.log")),
                share_files: if n == 1 {
                    vec![world1.clone()]
                } else {
                    Vec::new()
                },
            }
        };
        let w1 = world1.display().to_string();
        let s2 = seen_by_2.display().to_string();
        let players = vec![
            // Player 1 offers a world and exits 0 once player 2 has the copy (9 if it never came).
            player(
                1,
                &format!(
                    "echo '[Playergency Pad] window up (first frame)'; echo '{{}}' > '{w1}'; \
                     i=0; while [ ! -f '{s2}' ] && [ $i -lt 100 ]; do sleep 0.05; i=$((i+1)); done; \
                     [ -f '{s2}' ] && exit 0; exit 9"
                ),
                &format!(
                    "out [Playergency Pad] window up (first frame)\nwrite {w1} {{}}\nsleep 1500\niffile {s2} exit 0\nexit 9"
                ),
            ),
            player(2, "sleep 0.3; exit 4", "sleep 300\nexit 4"),
        ];
        let lines = Lines(std::sync::Mutex::new(Vec::new()));
        let states = run(
            players,
            &state,
            Some((&share, 2)),
            &[],
            &Stop::new(),
            Duration::from_secs(5),
            &lines,
        )
        .await;
        assert_eq!(
            states
                .iter()
                .map(|s| (s.player, s.phase, s.code))
                .collect::<Vec<_>>(),
            [(1, Phase::Exited, Some(0)), (2, Phase::Exited, Some(4))]
        );
        let lines = lines.0.lock().unwrap().clone();
        assert!(lines.contains(&"up 1".to_string()), "{lines:?}");
        assert!(!lines.contains(&"up 2".to_string()), "{lines:?}");
        assert!(!world1.exists(), "player 1's share file goes with its game");
        assert!(!seen_by_2.exists(), "and so does the copy");
        let read = super::super::read_states(&state, 2, &[]);
        assert_eq!(read, states);
    }
}
