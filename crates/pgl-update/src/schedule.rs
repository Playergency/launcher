//! When the next check runs: on start, then every 6 hours; after a failed check sooner, doubling from 5 minutes
//! up to the 6 hours again (a server that is down is not asked every minute, nor forgotten for a day).

use std::time::Duration;

pub const EVERY: Duration = Duration::from_secs(6 * 3600);
pub const FIRST_RETRY: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Schedule {
    failures: u32,
}

impl Schedule {
    /// The delay before the next check after a successful one.
    pub fn succeeded(&mut self) -> Duration {
        self.failures = 0;
        EVERY
    }

    /// The delay before the next check after a failed one.
    pub fn failed(&mut self) -> Duration {
        self.failures = self.failures.saturating_add(1);
        let doubled = FIRST_RETRY.saturating_mul(1u32 << (self.failures - 1).min(16));
        doubled.min(EVERY)
    }

    pub fn failures(&self) -> u32 {
        self.failures
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backs_off_and_resets() {
        let mut s = Schedule::default();
        let mins = |d: Duration| d.as_secs() / 60;
        assert_eq!(mins(s.failed()), 5);
        assert_eq!(mins(s.failed()), 10);
        assert_eq!(mins(s.failed()), 20);
        assert_eq!(mins(s.failed()), 40);
        assert_eq!(mins(s.failed()), 80);
        assert_eq!(mins(s.failed()), 160);
        assert_eq!(mins(s.failed()), 320);
        assert_eq!(s.failed(), EVERY);
        for _ in 0..100 {
            assert_eq!(s.failed(), EVERY);
        }
        assert_eq!(s.succeeded(), EVERY);
        assert_eq!(s.failures(), 0);
        assert_eq!(mins(s.failed()), 5);
    }
}
