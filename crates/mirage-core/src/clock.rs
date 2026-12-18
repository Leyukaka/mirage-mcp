//! Injectable clock for fabricated timestamps.
//!
//! The operating-system clock is an adapter. [`FixedClock`] is the only clock
//! in this crate, so decoy text can be pinned. [`FixedClock`] does not sleep.
//! Wall-clock timestamps for the session log are read by the telemetry adapter.

use crate::ports::Clock;

/// Clock that always reports the same Unix millisecond instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedClock {
    unix_ms: u64,
}

impl FixedClock {
    /// Builds a clock stuck at `unix_ms`.
    #[must_use]
    pub fn new(unix_ms: u64) -> Self {
        Self { unix_ms }
    }
}

impl Clock for FixedClock {
    fn unix_ms(&self) -> u64 {
        self.unix_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_the_injected_instant() {
        let clock = FixedClock::new(1_700_000_000_123);
        assert_eq!(Clock::unix_ms(&clock), 1_700_000_000_123);
    }
}
