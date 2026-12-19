//! What keeps a running game from being ended by accident.
//!
//! On the Deck the game ended "by itself" while a player crafted: the launcher took the pad's presses meant for
//! the game's inventory. Now the pad does not reach the launcher at all while a game runs (`input::pad::spawn`);
//! the keyboard's Enter and a click still ask and answer. The question closes by itself when the launcher's window
//! stops being active (`AppState`) or after [`IDLE`] without input (here).

use std::time::{Duration, Instant};

/// The question to end the game closes by itself after this long without input.
pub const IDLE: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Default)]
pub struct StopGuard {
    /// The last input while the question was open (or its opening).
    touched: Option<Instant>,
}

impl StopGuard {
    /// Input reached the open question (or it opened) at `now`.
    pub fn touch(&mut self, now: Instant) {
        self.touched = Some(now);
    }

    /// Whether the open question has had no input for [`IDLE`] at `now`.
    pub fn idle(&self, now: Instant) -> bool {
        self.touched
            .is_some_and(|t| now.saturating_duration_since(t) >= IDLE)
    }

    /// The question closed or the game ended.
    pub fn reset(&mut self) {
        self.touched = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn the_question_is_idle_after_its_time_without_input() {
        let t = Instant::now();
        let mut g = StopGuard::default();
        assert!(!g.idle(t + IDLE * 3), "nothing open");
        g.touch(t);
        assert!(!g.idle(t + IDLE - MS(1)));
        assert!(g.idle(t + IDLE));
        g.reset();
        assert!(!g.idle(t + IDLE * 2));
    }
}
