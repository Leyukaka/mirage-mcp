//! Wall clock for session timestamps.
//!
//! Decoy text keeps a fixed clock in the composition root. This clock is only
//! for the operator log. It is not a delay, and it is not a source of canaries.

use std::time::{SystemTime, UNIX_EPOCH};

use mirage_core::ports::Clock;

/// Operating-system clock, Unix milliseconds.
///
/// A clock that sits before the Unix epoch reports `0`. The reading can move
/// backwards; request deadlines are not this type's job.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn unix_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_a_current_unix_millisecond() {
        let now = SystemClock.unix_ms();
        let again = SystemClock.unix_ms();
        assert!(now > 1_735_689_600_000, "{now}");
        assert!(again >= now);
        assert!(again - now < 5_000);
    }
}
