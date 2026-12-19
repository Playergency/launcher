//! Which frame is due: a pure function of monotonic time, the clip's frame duration and the time spent paused.
//!
//! Frames carry an ever-increasing sequence number across loops (the decoder thread counts them), so there is no
//! frame count, no modulo and no seam here: frame N of a 12-frame clip is simply its frame 0 again. Because the due
//! frame comes from the clock, a slow decoder makes frames skip rather than play in slow motion, and nothing drifts.

use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Pacer {
    frame_ns: u64,
    /// Show every `step`th frame (1 = every frame; 2 = 30 fps from a 60 fps clip).
    step: u64,
    /// When frame 0 was (or would have been) shown, moved forward by every pause; `None` until the first frame.
    origin: Option<Instant>,
    paused_at: Option<Instant>,
}

impl Pacer {
    pub fn new(frame_ns: u64, step: u64) -> Self {
        Self {
            frame_ns: frame_ns.max(1),
            step: step.max(1),
            origin: None,
            paused_at: None,
        }
    }

    /// Starts the clock at `now` (the first frame is on screen); later calls do nothing.
    pub fn start(&mut self, now: Instant) {
        if self.origin.is_none() {
            self.origin = Some(now);
        }
    }

    pub fn started(&self) -> bool {
        self.origin.is_some()
    }

    pub fn paused(&self) -> bool {
        self.paused_at.is_some()
    }

    pub fn pause(&mut self, now: Instant) {
        if self.paused_at.is_none() {
            self.paused_at = Some(now);
        }
    }

    /// Resumes where it paused: the time paused does not count.
    pub fn resume(&mut self, now: Instant) {
        if let (Some(at), Some(origin)) = (self.paused_at.take(), self.origin.as_mut()) {
            *origin += now.saturating_duration_since(at);
        }
    }

    /// Moves the clock so that frame `seq` is due at `now` (the screen fell behind: see `Player::poll`).
    pub fn rebase(&mut self, now: Instant, seq: u64) {
        let back = Duration::from_nanos(seq.saturating_mul(self.frame_ns));
        if let Some(origin) = now.checked_sub(back) {
            self.origin = Some(origin);
            if self.paused_at.is_some() {
                self.paused_at = Some(now);
            }
        }
    }

    /// The sequence number of the frame due at `now` (a multiple of `step`); `None` before the start.
    pub fn due(&self, now: Instant) -> Option<u64> {
        let origin = self.origin?;
        let at = self.paused_at.map_or(now, |p| p.min(now));
        let elapsed = at.saturating_duration_since(origin).as_nanos();
        let frame = u64::try_from(elapsed / u128::from(self.frame_ns)).unwrap_or(u64::MAX);
        Some(frame - frame % self.step)
    }

    /// How long from `now` until the frame after the due one; `None` before the start or while paused.
    pub fn next_in(&self, now: Instant) -> Option<Duration> {
        if self.paused() {
            return None;
        }
        let origin = self.origin?;
        let next = self.due(now)? + self.step;
        let at = origin + Duration::from_nanos(next.saturating_mul(self.frame_ns));
        Some(at.saturating_duration_since(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const F60: u64 = 16_666_667;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn nothing_is_due_before_the_start() {
        let p = Pacer::new(F60, 1);
        assert_eq!(p.due(Instant::now()), None);
        assert_eq!(p.next_in(Instant::now()), None);
    }

    #[test]
    fn frames_follow_the_clock_at_60_fps() {
        let t0 = Instant::now();
        let mut p = Pacer::new(F60, 1);
        p.start(t0);
        p.start(t0 + ms(500)); // a second start changes nothing
        assert_eq!(p.due(t0), Some(0));
        assert_eq!(p.due(t0 + ms(16)), Some(0));
        assert_eq!(p.due(t0 + ms(17)), Some(1));
        assert_eq!(p.due(t0 + ms(1000)), Some(59)); // 1000 ms / 16.666667 ms = 59.99
        assert_eq!(p.due(t0 + ms(1001)), Some(60));
        // 72 s, one loop of a pack clip, and an hour: no drift beyond the rounding of the frame duration.
        assert_eq!(p.due(t0 + Duration::from_secs(72)), Some(4319));
        assert_eq!(p.due(t0 + Duration::from_secs(3600) + ms(1)), Some(216_000));
        let wait = p.next_in(t0 + ms(17)).unwrap();
        assert!(wait > ms(16) && wait <= ms(17), "{wait:?}");
    }

    #[test]
    fn a_pause_freezes_the_frame_and_its_time_does_not_count() {
        let t0 = Instant::now();
        let mut p = Pacer::new(F60, 1);
        p.start(t0);
        p.pause(t0 + ms(100)); // frame 5 or 6 on screen
        let frozen = p.due(t0 + ms(100));
        assert_eq!(p.due(t0 + ms(5000)), frozen, "paused: the same frame");
        assert_eq!(p.next_in(t0 + ms(5000)), None, "paused: no wake-up");
        p.pause(t0 + ms(3000)); // a second pause keeps the first moment
        p.resume(t0 + ms(10_100));
        assert_eq!(p.due(t0 + ms(10_100)), frozen, "resumes where it stopped");
        assert_eq!(p.due(t0 + ms(10_201)), Some(12));
    }

    #[test]
    fn rebase_makes_a_frame_due_now() {
        let t0 = Instant::now();
        let mut p = Pacer::new(F60, 1);
        p.start(t0);
        let later = t0 + Duration::from_secs(60);
        assert_eq!(p.due(later), Some(3599)); // 60 s at 16.666667 ms
        p.rebase(later, 4);
        assert_eq!(p.due(later), Some(4));
        assert_eq!(p.due(later + ms(17)), Some(5));
    }

    #[test]
    fn step_two_shows_every_second_frame() {
        let t0 = Instant::now();
        let mut p = Pacer::new(F60, 2);
        p.start(t0);
        let seq: Vec<u64> = (0..8).map(|i| p.due(t0 + ms(i * 17)).unwrap()).collect();
        assert_eq!(seq, [0, 0, 2, 2, 4, 4, 6, 6]);
        let wait = p.next_in(t0 + ms(17)).unwrap();
        assert!(wait > ms(15) && wait <= ms(17), "{wait:?}");
    }
}
