//! Stick-to-direction conversion with hysteresis, and key repeat for held directions.

use super::Dir;
use std::time::{Duration, Instant};

/// Press above this on the dominant axis.
pub const PRESS: f32 = 0.6;
/// Release below this on the held direction.
pub const RELEASE: f32 = 0.35;

/// A stick direction became held or let go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StickEdge {
    Pressed(Dir),
    Released(Dir),
}

/// One stick as a four-way button. gilrs reports `LeftStickY` as +1 up (it flips evdev's Y on
/// Linux, `IS_Y_AXIS_REVERSED`), so positive y is `Up`.
#[derive(Debug, Default)]
pub struct Stick {
    held: Option<Dir>,
}

impl Stick {
    /// Feeds the stick position and returns the edges it caused, in order. A flick from one
    /// direction to another gives `Released(old)` then `Pressed(new)`.
    pub fn on_axis(&mut self, x: f32, y: f32) -> Vec<StickEdge> {
        let candidate = if x.abs() >= y.abs() {
            (x.abs() > PRESS).then_some(if x > 0.0 { Dir::Right } else { Dir::Left })
        } else {
            (y.abs() > PRESS).then_some(if y > 0.0 { Dir::Up } else { Dir::Down })
        };
        let mut edges = Vec::new();
        if let Some(d) = self.held {
            let along = match d {
                Dir::Right => x,
                Dir::Left => -x,
                Dir::Up => y,
                Dir::Down => -y,
            };
            if along < RELEASE || candidate.is_some_and(|c| c != d) {
                edges.push(StickEdge::Released(d));
                self.held = None;
            }
        }
        if self.held.is_none()
            && let Some(c) = candidate
        {
            edges.push(StickEdge::Pressed(c));
            self.held = Some(c);
        }
        edges
    }
}

/// Key repeat for held directions: the newest held direction repeats after `first`, then
/// every `every`.
#[derive(Debug)]
pub struct Repeat {
    first: Duration,
    every: Duration,
    held: Vec<Dir>,
    next: Option<Instant>,
}

impl Repeat {
    pub fn new(first: Duration, every: Duration) -> Self {
        Self {
            first,
            every,
            held: Vec::new(),
            next: None,
        }
    }

    pub fn press(&mut self, d: Dir, now: Instant) {
        self.held.retain(|h| *h != d);
        self.held.push(d);
        self.next = Some(now + self.first);
    }

    pub fn release(&mut self, d: Dir) {
        self.held.retain(|h| *h != d);
        if self.held.is_empty() {
            self.next = None;
        }
    }

    pub fn release_all(&mut self) {
        self.held.clear();
        self.next = None;
    }

    /// The direction to repeat now, if its time has come.
    pub fn due(&mut self, now: Instant) -> Option<Dir> {
        let d = *self.held.last()?;
        if now >= self.next? {
            self.next = Some(now + self.every);
            Some(d)
        } else {
            None
        }
    }

    /// When `due` next returns something; `None` while nothing is held.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn stick_hysteresis() {
        let mut s = Stick::default();
        assert!(s.on_axis(0.5, 0.0).is_empty());
        assert_eq!(s.on_axis(0.7, 0.0), vec![StickEdge::Pressed(Dir::Right)]);
        assert!(s.on_axis(0.4, 0.0).is_empty());
        assert_eq!(s.on_axis(0.3, 0.0), vec![StickEdge::Released(Dir::Right)]);
        assert_eq!(s.on_axis(0.7, 0.8), vec![StickEdge::Pressed(Dir::Up)]);
        assert_eq!(
            s.on_axis(0.0, -0.9),
            vec![StickEdge::Released(Dir::Up), StickEdge::Pressed(Dir::Down)]
        );
    }

    #[test]
    fn right_to_up_flick_releases_then_presses() {
        let mut s = Stick::default();
        s.on_axis(0.9, 0.0);
        assert_eq!(
            s.on_axis(0.1, 0.9),
            vec![StickEdge::Released(Dir::Right), StickEdge::Pressed(Dir::Up)]
        );
        // A held direction stays while its own axis is above the release line.
        let mut s = Stick::default();
        s.on_axis(0.9, 0.0);
        assert!(s.on_axis(0.5, 0.4).is_empty());
    }

    #[test]
    fn repeat_timing() {
        let t0 = Instant::now();
        let mut r = Repeat::new(MS(400), MS(120));
        assert_eq!(r.next_deadline(), None);
        r.press(Dir::Down, t0);
        assert_eq!(r.next_deadline(), Some(t0 + MS(400)));
        assert_eq!(r.due(t0 + MS(399)), None);
        assert_eq!(r.due(t0 + MS(400)), Some(Dir::Down));
        assert_eq!(r.next_deadline(), Some(t0 + MS(520)));
        assert_eq!(r.due(t0 + MS(519)), None);
        assert_eq!(r.due(t0 + MS(520)), Some(Dir::Down));
    }

    #[test]
    fn repeat_stops_on_release() {
        let t0 = Instant::now();
        let mut r = Repeat::new(MS(400), MS(120));
        r.press(Dir::Left, t0);
        r.release(Dir::Left);
        assert_eq!(r.next_deadline(), None);
        assert_eq!(r.due(t0 + MS(1000)), None);
        r.press(Dir::Left, t0);
        r.press(Dir::Up, t0);
        r.release(Dir::Up);
        assert!(r.next_deadline().is_some());
        r.release_all();
        assert_eq!(r.next_deadline(), None);
        assert_eq!(r.due(t0 + MS(1000)), None);
    }
}
