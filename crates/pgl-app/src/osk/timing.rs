//! When held controls repeat on the keyboard (`docs/on-screen-keyboard.md`, "Timings"): the
//! D-pad once on press, then every 225 ms; the left stick by Bedrock's measured menu curve; B
//! and LB/RB as a held PC key. A port of the pad mod's `StickNav` (Java) for the stick.

use crate::input::Dir;
use std::time::{Duration, Instant};

/// The D-pad held: a step every 225 ms after the press (Bedrock, measured).
pub const DPAD_EVERY: Duration = Duration::from_millis(225);
/// B and LB/RB held: after 400 ms, then every 80 ms.
pub const KEY_FIRST: Duration = Duration::from_millis(400);
pub const KEY_EVERY: Duration = Duration::from_millis(80);

/// The stick moves at this push along its dominant axis…
pub const STICK_MOVE: f32 = 0.5;
/// …lets go under this…
pub const STICK_RELEASE: f32 = 0.35;
/// …and repeats only at this or more: 256 ms after reaching it, 160 ms later, then every 80 ms.
pub const STICK_REPEAT: f32 = 0.85;
pub const STICK_FIRST: Duration = Duration::from_millis(256);
pub const STICK_SECOND: Duration = Duration::from_millis(160);
pub const STICK_EVERY: Duration = Duration::from_millis(80);

/// Repeats due `e` after the stick reached [`STICK_REPEAT`]: at 256, 416, 496, 576 … ms.
fn stick_due(e: Duration) -> u32 {
    if e < STICK_FIRST {
        0
    } else if e < STICK_FIRST + STICK_SECOND {
        1
    } else {
        let after = (e - STICK_FIRST - STICK_SECOND).as_millis() / STICK_EVERY.as_millis();
        2 + u32::try_from(after).unwrap_or(u32::MAX - 2)
    }
}

/// When the `n`-th repeat (1-based) is due after reaching the repeat push.
fn stick_at(n: u32) -> Duration {
    match n {
        0 => Duration::ZERO,
        1 => STICK_FIRST,
        n => STICK_FIRST + STICK_SECOND + STICK_EVERY * (n - 2),
    }
}

/// The left stick as key-focus steps. One direction at a time: a diagonal moves along its larger
/// axis only. Positions are gilrs's (x right, y up).
#[derive(Debug, Clone, Default)]
pub struct StickNav {
    dir: Option<Dir>,
    repeat_from: Option<Instant>,
    repeats_seen: u32,
    presses: u32,
    carried: bool,
}

fn along(d: Dir, x: f32, y: f32) -> f32 {
    match d {
        Dir::Right => x,
        Dir::Left => -x,
        Dir::Up => y,
        Dir::Down => -y,
    }
}

impl StickNav {
    /// A sample: the stick at `(x, y)` from `now` on.
    pub fn set(&mut self, now: Instant, x: f32, y: f32) {
        let (want, push) = if x.abs() >= y.abs() {
            (if x < 0.0 { Dir::Left } else { Dir::Right }, x.abs())
        } else {
            (if y < 0.0 { Dir::Down } else { Dir::Up }, y.abs())
        };
        if let Some(d) = self.dir
            && (want != d || push < STICK_RELEASE)
        {
            // Let go, or turned: a new direction must reach the move push again.
            if along(d, x, y) < STICK_RELEASE || (want != d && push >= STICK_MOVE) {
                self.dir = None;
                self.repeat_from = None;
                self.carried = false;
            }
        }
        if self.dir.is_none() && push >= STICK_MOVE {
            self.dir = Some(want);
            self.presses += 1;
            self.repeat_from = None;
        }
        if let Some(d) = self.dir {
            if along(d, x, y) >= STICK_REPEAT {
                if self.repeat_from.is_none() {
                    self.repeat_from = Some(now);
                    self.repeats_seen = 0;
                }
            } else {
                self.repeat_from = None;
            }
        }
    }

    /// A push held since before the keyboard opened moves nothing until it is let go.
    pub fn carry(&mut self) {
        self.carried = self.dir.is_some();
        self.presses = 0;
    }

    /// Forgets the stick (its pad went away).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The steps due up to `now` since the last call (presses and repeats), all in one direction.
    pub fn take(&mut self, now: Instant) -> Option<(Dir, u32)> {
        let mut n = std::mem::take(&mut self.presses);
        let dir = self.dir?;
        if let Some(from) = self.repeat_from {
            let due = stick_due(now.saturating_duration_since(from));
            n += due.saturating_sub(self.repeats_seen);
            self.repeats_seen = due;
        }
        (!self.carried && n > 0).then_some((dir, n))
    }

    /// When the next repeat is due; `None` while none will come.
    pub fn next_deadline(&self) -> Option<Instant> {
        if self.carried {
            return None;
        }
        Some(self.repeat_from? + stick_at(self.repeats_seen + 1))
    }
}

/// One held control that repeats at fixed times: the first after `first`, then every `every`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Repeating<T> {
    pub what: T,
    pub next: Instant,
    pub every: Duration,
}

impl<T: Copy> Repeating<T> {
    pub fn new(what: T, now: Instant, first: Duration, every: Duration) -> Self {
        Self {
            what,
            next: now + first,
            every,
        }
    }

    /// The repeats due up to `now` (one per missed interval, as a held key would give).
    pub fn due(&mut self, now: Instant) -> u32 {
        let mut n = 0;
        while now >= self.next && n < 16 {
            self.next += self.every;
            n += 1;
        }
        if now >= self.next {
            // Far behind (a stalled thread): no burst, start again from now.
            self.next = now + self.every;
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn the_stick_moves_at_half_and_repeats_only_from_085() {
        let t0 = Instant::now();
        let mut s = StickNav::default();
        s.set(t0, 0.45, 0.0);
        assert_eq!(s.take(t0), None, "under 0.5 nothing");
        s.set(t0, 0.6, 0.0);
        assert_eq!(s.take(t0), Some((Dir::Right, 1)));
        assert_eq!(s.take(t0 + MS(2000)), None, "0.6 never repeats");
        assert_eq!(s.next_deadline(), None);
        let t1 = t0 + MS(2000);
        s.set(t1, 0.9, 0.0);
        assert_eq!(s.next_deadline(), Some(t1 + MS(256)));
        assert_eq!(s.take(t1 + MS(255)), None);
        assert_eq!(s.take(t1 + MS(256)), Some((Dir::Right, 1)));
        assert_eq!(s.next_deadline(), Some(t1 + MS(416)));
        assert_eq!(s.take(t1 + MS(416)), Some((Dir::Right, 1)));
        assert_eq!(s.take(t1 + MS(496)), Some((Dir::Right, 1)));
        assert_eq!(s.take(t1 + MS(656)), Some((Dir::Right, 2)), "576 and 656");
    }

    #[test]
    fn the_stick_lets_go_under_035_and_a_diagonal_takes_its_larger_axis() {
        let t0 = Instant::now();
        let mut s = StickNav::default();
        s.set(t0, 0.0, -0.7);
        assert_eq!(
            s.take(t0),
            Some((Dir::Down, 1)),
            "gilrs y is up: negative is down"
        );
        s.set(t0, 0.0, -0.4);
        assert_eq!(s.take(t0), None, "between the lines it stays held");
        s.set(t0, 0.0, -0.3);
        s.set(t0, 0.6, -0.4);
        assert_eq!(s.take(t0), Some((Dir::Right, 1)));
        s.set(t0, 0.55, 0.7);
        assert_eq!(s.take(t0), Some((Dir::Up, 1)), "turned to a stronger axis");
    }

    #[test]
    fn a_push_held_when_the_keyboard_opens_moves_nothing_until_let_go() {
        let t0 = Instant::now();
        let mut s = StickNav::default();
        s.set(t0, 1.0, 0.0);
        s.carry();
        assert_eq!(s.take(t0 + MS(1000)), None);
        assert_eq!(s.next_deadline(), None);
        s.set(t0 + MS(1000), 0.0, 0.0);
        s.set(t0 + MS(1100), 0.7, 0.0);
        assert_eq!(s.take(t0 + MS(1100)), Some((Dir::Right, 1)));
    }

    #[test]
    fn a_held_key_repeats_after_400_then_every_80() {
        let t0 = Instant::now();
        let mut r = Repeating::new((), t0, KEY_FIRST, KEY_EVERY);
        assert_eq!(r.due(t0 + MS(399)), 0);
        assert_eq!(r.due(t0 + MS(400)), 1);
        assert_eq!(r.due(t0 + MS(479)), 0);
        assert_eq!(r.due(t0 + MS(560)), 2);
        let mut d = Repeating::new((), t0, DPAD_EVERY, DPAD_EVERY);
        assert_eq!(d.due(t0 + MS(224)), 0);
        assert_eq!(d.due(t0 + MS(450)), 2);
        assert_eq!(
            d.due(t0 + MS(60_000)),
            16,
            "a stalled thread gets no burst past 16"
        );
        assert_eq!(d.next, t0 + MS(60_000) + DPAD_EVERY);
    }
}
