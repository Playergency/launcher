//! A player who leaves a running split session gets his tile back (roadmap row 7): his freed tile
//! offers the game again for the same pad, and the new game joins the same world the same way the first one did.
//!
//! The rules, as pure code the agent drives (`pgl_app::split_agent`):
//!
//! - **Who is offered:** a player whose game exits while at least one other game still runs, and who was not
//!   offering the shared world (his own `world-<N>.json` share file was there when his game exited: the LAN host,
//!   player 1 with „Świat” or whoever opened a world to LAN from „Menu gry”). The host's leaving takes the world
//!   with it, so his tile stays dark as before. A server session has no host: every player is offered.
//! - **The session's end:** when no game runs and none is being started again. A tile that is only asking keeps
//!   nothing alive, so the last player to quit never gets a pick screen; tiles still asking then are closed.
//! - **Asking:** the agent writes `state/rejoin-<N>` and the launcher answers with `rejoin-<N>.go` (a fresh exec
//!   spec is at the player's spec path) or `rejoin-<N>.no`; no answer in [`ASK_TIMEOUT`] closes the tile.
//! - **On by default**: the freed tile shows the pick screen with one line, „Graj dalej” (the same
//!   pack and account), driven only by that player's pad; an unanswered card closes after [`ASK_TIMEOUT`] and the
//!   tile stays dark. `PGL_SPLIT_REJOIN=off` is the off switch (the rig, Zaawansowane); `auto` answers every ask
//!   with the same pack and account at once.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// A game started again that exits sooner than this is not offered again (a start that fails at once would loop).
pub const MIN_RUN: Duration = Duration::from_secs(20);

/// How long a tile asks before it goes dark.
pub const ASK_TIMEOUT: Duration = Duration::from_secs(180);

/// The variable that picks the mode: unset or `pick` the pick screen, `auto` the launcher answers every ask with the
/// same pack and account at once, `off` (also `0`, `no`, `false`) no rejoin.
pub const ENV: &str = "PGL_SPLIT_REJOIN";

/// Where one player is in its tile's life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Life {
    /// Its game (or its gamescope) runs.
    Running,
    /// Its game exited and the tile asks the launcher for a new start (since the given moment).
    Asking { since: Duration },
    /// The launcher said yes: the tile's game starts again.
    Restarting,
    /// Started again at the given moment (a [`MIN_RUN`] guard against a start that fails at once).
    Rerun { since: Duration },
    /// Gone for good: the tile is dark.
    Exited,
}

/// What the agent does after an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Write the ask file for this player.
    Ask(u8),
    /// Start this player's gamescope again (its argv, its tile).
    Restart(u8),
    /// Mark this player exited (its tile dark, the summary's line).
    Close(u8),
    /// Every player is gone: the session ends.
    End,
}

/// The launcher's answer to an ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Go,
    No,
}

/// Every tile's life in one session.
#[derive(Debug, Clone)]
pub struct Rejoin {
    enabled: bool,
    players: Vec<(u8, Life)>,
}

impl Rejoin {
    pub fn new(enabled: bool, players: &[u8]) -> Self {
        Self {
            enabled,
            players: players.iter().map(|&p| (p, Life::Running)).collect(),
        }
    }

    pub fn life(&self, player: u8) -> Option<Life> {
        self.players
            .iter()
            .find(|(p, _)| *p == player)
            .map(|(_, l)| *l)
    }

    fn set(&mut self, player: u8, life: Life) {
        if let Some(e) = self.players.iter_mut().find(|(p, _)| *p == player) {
            e.1 = life;
        }
    }

    /// A game somewhere runs or is being started again.
    fn alive(&self) -> bool {
        self.players
            .iter()
            .any(|(_, l)| matches!(l, Life::Running | Life::Restarting | Life::Rerun { .. }))
    }

    /// Closes every asking tile and ends the session when nothing is alive any more.
    fn settle(&mut self, out: &mut Vec<Action>) {
        if self.alive() {
            return;
        }
        for (p, l) in &mut self.players {
            if matches!(l, Life::Asking { .. }) {
                *l = Life::Exited;
                out.push(Action::Close(*p));
            }
        }
        out.push(Action::End);
    }

    /// `player`'s game exited; `hosted`: it was offering the shared world when it did.
    pub fn exited(&mut self, player: u8, hosted: bool, at: Duration) -> Vec<Action> {
        let mut out = Vec::new();
        let quick = match self.life(player) {
            Some(Life::Running | Life::Restarting) => false,
            Some(Life::Rerun { since }) => at.saturating_sub(since) < MIN_RUN,
            _ => return out,
        };
        let others = self.players.iter().any(|(p, l)| {
            *p != player && matches!(l, Life::Running | Life::Restarting | Life::Rerun { .. })
        });
        if self.enabled && !hosted && others && !quick {
            self.set(player, Life::Asking { since: at });
            out.push(Action::Ask(player));
        } else {
            self.set(player, Life::Exited);
            out.push(Action::Close(player));
        }
        self.settle(&mut out);
        out
    }

    /// The launcher answered `player`'s ask.
    pub fn answered(&mut self, player: u8, answer: Answer) -> Vec<Action> {
        let mut out = Vec::new();
        if !matches!(self.life(player), Some(Life::Asking { .. })) {
            return out;
        }
        match answer {
            Answer::Go => {
                self.set(player, Life::Restarting);
                out.push(Action::Restart(player));
            }
            Answer::No => {
                self.set(player, Life::Exited);
                out.push(Action::Close(player));
                self.settle(&mut out);
            }
        }
        out
    }

    /// The restarted game's gamescope is up again.
    pub fn restarted(&mut self, player: u8, at: Duration) {
        if self.life(player) == Some(Life::Restarting) {
            self.set(player, Life::Rerun { since: at });
        }
    }

    /// Asks older than [`ASK_TIMEOUT`] are closed.
    pub fn tick(&mut self, at: Duration) -> Vec<Action> {
        let mut out = Vec::new();
        let stale: Vec<u8> = (self.players.iter())
            .filter_map(|(p, l)| match l {
                Life::Asking { since } if at.saturating_sub(*since) >= ASK_TIMEOUT => Some(*p),
                _ => None,
            })
            .collect();
        for p in stale {
            self.set(p, Life::Exited);
            out.push(Action::Close(p));
        }
        if !out.is_empty() {
            self.settle(&mut out);
        }
        out
    }

    /// Every tile is dark.
    pub fn over(&self) -> bool {
        self.players.iter().all(|(_, l)| *l == Life::Exited)
    }
}

/// How a leaving player's ask is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// No rejoin: a leaving player's tile goes dark (`PGL_SPLIT_REJOIN=off`).
    Off,
    /// The launcher answers at once: the same pack and account.
    Auto,
    /// The tile shows the pick screen (`--split-pick`), driven by the player's own pad; its choice is the answer.
    Pick,
}

/// The mode the variable's value asks for: the pick screen unless it says `auto` or an off word.
pub fn mode(value: Option<&str>) -> Mode {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("auto") => Mode::Auto,
        Some("off" | "0" | "no" | "false") => Mode::Off,
        _ => Mode::Pick,
    }
}

/// Whether rejoin is on (the variable's value).
pub fn enabled(value: Option<&str>) -> bool {
    mode(value) != Mode::Off
}

/// What the pick screen gets (`state/pick-<N>.json`, written by the agent; no token in it).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PickSpec {
    pub player: u8,
    /// The player's pad file (`<node> <inputN>` or `none`): the only pad the pick screen reads.
    pub pad_file: Option<PathBuf>,
    /// Where the choice goes ([`choice_file`]).
    pub choice: PathBuf,
    /// The player's tile (width, height) in px: the screen's size. The X server's own size is not trusted at the
    /// window's start: sway sizes the tile's window a moment after it maps, and a window opened at the size from
    /// before that kept the old size on its second use (the content centred past the tile's bottom edge).
    #[serde(default)]
    pub tile: Option<(u32, u32)>,
    /// The launcher's language code (`pl`, `en`; [`super::seats::KeyLayout::lang`]); empty (an older file): Polish.
    #[serde(default)]
    pub lang: String,
}

/// What the player chose on the pick screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// „Graj dalej”: the same pack and account again. (No „Zakończ”: an unanswered card times out.)
    Play,
}

impl Choice {
    pub fn word(self) -> &'static str {
        match self {
            Choice::Play => "play",
        }
    }
    pub fn parse(text: &str) -> Option<Choice> {
        match text.trim() {
            "play" => Some(Choice::Play),
            _ => None,
        }
    }
}

/// One press on the pick screen's pad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Accept,
}

/// The pick screen's lines, top to bottom.
pub const PICK_LINES: [Choice; 1] = [Choice::Play];

/// The pick screen's focus: up and down move it (no wrap), A takes the focused line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PickFocus(pub usize);

impl PickFocus {
    pub fn press(&mut self, key: Key) -> Option<Choice> {
        match key {
            Key::Up => self.0 = self.0.saturating_sub(1),
            Key::Down => self.0 = (self.0 + 1).min(PICK_LINES.len() - 1),
            Key::Accept => return PICK_LINES.get(self.0).copied(),
        }
        None
    }
}

/// The pick screen's spec of `player`.
pub fn pick_file(state: &Path, player: u8) -> PathBuf {
    state.join(format!("pick-{player}.json"))
}

/// The pick screen's choice of `player` (`play` or `stop`).
pub fn choice_file(state: &Path, player: u8) -> PathBuf {
    state.join(format!("pick-{player}.choice"))
}

/// Writes the pick screen's spec (0600, atomically).
pub fn write_pick(path: &Path, spec: &PickSpec) -> Result<(), String> {
    let b = serde_json::to_vec(spec).map_err(|e| e.to_string())?;
    crate::fsutil::write_atomic(path, &b, 0o600).map_err(|e| e.to_string())
}

/// Writes the choice atomically.
pub fn write_choice(path: &Path, c: Choice) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, c.word())?;
    std::fs::rename(&tmp, path)
}

/// The choice waiting for `player`, taken (removed) when there is one.
pub fn take_choice(state: &Path, player: u8) -> Option<Choice> {
    let f = choice_file(state, player);
    let c = Choice::parse(&std::fs::read_to_string(&f).ok()?);
    let _ = std::fs::remove_file(&f);
    c
}

/// The argv that shows the pick screen on a tile: the player's gamescope argv with its exec step swapped for the
/// pick screen (`--split-exec <spec>` → `--split-pick <pick file>`), so the window gets the same size and tile.
pub fn pick_argv(argv: &[String], pick: &Path) -> Option<Vec<String>> {
    let at = argv.iter().position(|a| a == "--split-exec")?;
    let mut out = argv[..at].to_vec();
    out.push("--split-pick".into());
    out.push(pick.to_string_lossy().into_owned());
    Some(out)
}

/// The ask file of `player` in the state folder.
pub fn ask_file(state: &Path, player: u8) -> PathBuf {
    state.join(format!("rejoin-{player}"))
}

/// The answer file of `player` (`.go` or `.no`).
pub fn answer_file(state: &Path, player: u8, answer: Answer) -> PathBuf {
    state.join(format!(
        "rejoin-{player}.{}",
        match answer {
            Answer::Go => "go",
            Answer::No => "no",
        }
    ))
}

/// The answer waiting for `player`, taken (both files removed) when there is one.
pub fn take_answer(state: &Path, player: u8) -> Option<Answer> {
    for a in [Answer::Go, Answer::No] {
        let f = answer_file(state, player, a);
        if f.is_file() {
            // The ask first: the launcher, polling between the two, must not take the ask for a new one.
            let _ = std::fs::remove_file(ask_file(state, player));
            let _ = std::fs::remove_file(&f);
            return Some(a);
        }
    }
    None
}

/// Players whose ask is waiting for the launcher (an ask file without an answer), in player order.
pub fn pending_asks(state: &Path, players: u8) -> Vec<u8> {
    (1..=players)
        .filter(|&n| {
            ask_file(state, n).is_file()
                && !answer_file(state, n, Answer::Go).exists()
                && !answer_file(state, n, Answer::No).exists()
        })
        .collect()
}

/// Writes the answer for `player` (atomically: the agent never sees half a file).
pub fn answer(state: &Path, player: u8, a: Answer) -> std::io::Result<()> {
    let f = answer_file(state, player, a);
    let tmp = f.with_extension("tmp");
    std::fs::write(&tmp, b"")?;
    std::fs::rename(&tmp, &f)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: Duration = Duration::ZERO;

    #[test]
    fn a_guest_who_leaves_is_offered_and_restarts() {
        let mut r = Rejoin::new(true, &[1, 2]);
        assert_eq!(r.exited(2, false, T0), vec![Action::Ask(2)]);
        assert!(matches!(r.life(2), Some(Life::Asking { .. })));
        assert_eq!(r.answered(2, Answer::Go), vec![Action::Restart(2)]);
        r.restarted(2, T0);
        assert_eq!(r.life(2), Some(Life::Rerun { since: T0 }));
        // And he can leave again, after a real game.
        assert_eq!(r.exited(2, false, MIN_RUN), vec![Action::Ask(2)]);
    }

    #[test]
    fn a_start_that_fails_at_once_is_not_offered_again() {
        let mut r = Rejoin::new(true, &[1, 2]);
        r.exited(2, false, T0);
        r.answered(2, Answer::Go);
        r.restarted(2, Duration::from_secs(1));
        assert_eq!(
            r.exited(2, false, Duration::from_secs(3)),
            vec![Action::Close(2)]
        );
        assert_eq!(r.life(1), Some(Life::Running));
    }

    #[test]
    fn the_host_leaving_keeps_todays_dark_tile() {
        let mut r = Rejoin::new(true, &[1, 2]);
        assert_eq!(r.exited(1, true, T0), vec![Action::Close(1)]);
        assert_eq!(r.exited(2, false, T0), vec![Action::Close(2), Action::End]);
        assert!(r.over());
    }

    #[test]
    fn the_last_player_to_quit_ends_the_session_and_closes_asking_tiles() {
        let mut r = Rejoin::new(true, &[1, 2, 3]);
        assert_eq!(r.exited(3, false, T0), vec![Action::Ask(3)]);
        // Player 2 leaves while 1 still plays: asked too.
        assert_eq!(r.exited(2, false, T0), vec![Action::Ask(2)]);
        // The last game goes: nobody to join, every asking tile closes, the session ends.
        assert_eq!(
            r.exited(1, false, T0),
            vec![
                Action::Close(1),
                Action::Close(2),
                Action::Close(3),
                Action::End
            ]
        );
        assert!(r.over());
    }

    #[test]
    fn a_restarting_tile_keeps_the_session_alive() {
        let mut r = Rejoin::new(true, &[1, 2]);
        r.exited(2, false, T0);
        r.answered(2, Answer::Go);
        // Player 1 (not hosting: a server session) quits while 2's game starts again: 2 counts as a game, so 1 is
        // asked and the session goes on.
        assert_eq!(r.exited(1, false, T0), vec![Action::Ask(1)]);
        r.restarted(2, T0);
        assert_eq!(
            r.exited(2, false, T0),
            vec![Action::Close(2), Action::Close(1), Action::End]
        );
    }

    #[test]
    fn a_no_or_a_timeout_closes_the_tile() {
        let mut r = Rejoin::new(true, &[1, 2, 3]);
        r.exited(2, false, T0);
        assert_eq!(r.answered(2, Answer::No), vec![Action::Close(2)]);
        r.exited(3, false, Duration::from_secs(10));
        assert!(r.tick(Duration::from_secs(100)).is_empty());
        assert_eq!(
            r.tick(Duration::from_secs(10) + ASK_TIMEOUT),
            vec![Action::Close(3)]
        );
        assert_eq!(r.life(1), Some(Life::Running));
    }

    #[test]
    fn the_last_player_leaving_never_waits_on_a_card() {
        // Player 2 leaves (a card on its tile), then player 1 (not the host: a server session, or any later leave):
        // the session ends in the same step, the card's tile is closed with it.
        let mut r = Rejoin::new(true, &[1, 2]);
        assert_eq!(r.exited(2, false, T0), vec![Action::Ask(2)]);
        assert_eq!(
            r.exited(1, false, T0),
            vec![Action::Close(1), Action::Close(2), Action::End]
        );
        assert!(r.over());
        // The host leaving last (it offered the world) ends it as well.
        let mut r = Rejoin::new(true, &[1, 2]);
        assert_eq!(r.exited(2, false, T0), vec![Action::Ask(2)]);
        assert_eq!(
            r.exited(1, true, T0),
            vec![Action::Close(1), Action::Close(2), Action::End]
        );
        assert!(r.over());
    }

    #[test]
    fn off_means_todays_behaviour() {
        let mut r = Rejoin::new(false, &[1, 2]);
        assert_eq!(r.exited(2, false, T0), vec![Action::Close(2)]);
        assert_eq!(r.exited(1, false, T0), vec![Action::Close(1), Action::End]);
    }

    #[test]
    fn late_or_repeated_events_change_nothing() {
        let mut r = Rejoin::new(true, &[1, 2]);
        assert!(r.answered(2, Answer::Go).is_empty());
        r.exited(2, false, T0);
        assert!(r.exited(2, false, T0).is_empty());
        r.exited(1, true, T0);
        assert!(r.answered(2, Answer::Go).is_empty());
        assert!(r.over());
    }

    #[test]
    fn the_pick_screen_focus_and_its_argv() {
        let mut f = PickFocus::default();
        assert_eq!(f.press(Key::Up), None);
        assert_eq!(f.press(Key::Accept), Some(Choice::Play));
        // One line: the focus has nowhere to go.
        f.press(Key::Down);
        f.press(Key::Down);
        assert_eq!(f, PickFocus(0));
        assert_eq!(f.press(Key::Accept), Some(Choice::Play));
        let argv: Vec<String> = [
            "gamescope",
            "-W",
            "1280",
            "--",
            "/x/launcher",
            "--split-exec",
            "/s/spec.json",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            pick_argv(&argv, Path::new("/s/pick-2.json")).unwrap(),
            [
                "gamescope",
                "-W",
                "1280",
                "--",
                "/x/launcher",
                "--split-pick",
                "/s/pick-2.json"
            ]
        );
        assert_eq!(pick_argv(&argv[..4], Path::new("/p")), None);
        let d = tempfile::tempdir().unwrap();
        write_choice(&choice_file(d.path(), 2), Choice::Play).unwrap();
        assert_eq!(take_choice(d.path(), 2), Some(Choice::Play));
        assert_eq!(take_choice(d.path(), 2), None);
        assert_eq!(mode(Some("pick")), Mode::Pick);
        assert_eq!(mode(Some("auto")), Mode::Auto);
        assert_eq!(mode(Some("off")), Mode::Off);
        assert_eq!(mode(Some(" OFF ")), Mode::Off);
        assert_eq!(mode(Some("0")), Mode::Off);
        // On by default: unset, empty and anything else is the pick screen.
        assert_eq!(mode(None), Mode::Pick);
        assert_eq!(mode(Some("")), Mode::Pick);
    }

    #[test]
    fn the_variable_and_the_files() {
        assert!(enabled(Some("auto")));
        assert!(enabled(Some("")));
        assert!(enabled(None));
        assert!(!enabled(Some("off")));
        let d = tempfile::tempdir().unwrap();
        std::fs::write(ask_file(d.path(), 2), b"").unwrap();
        assert_eq!(pending_asks(d.path(), 3), vec![2]);
        assert_eq!(take_answer(d.path(), 2), None);
        answer(d.path(), 2, Answer::Go).unwrap();
        assert!(pending_asks(d.path(), 3).is_empty());
        assert_eq!(take_answer(d.path(), 2), Some(Answer::Go));
        assert!(!ask_file(d.path(), 2).exists());
        assert_eq!(take_answer(d.path(), 2), None);
    }
}
