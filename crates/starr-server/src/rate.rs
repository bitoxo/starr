//! How much each sender may send per minute. In memory: one web process
//! serves all requests, and a restart may start over.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, TimeDelta, Utc};

const WINDOW: TimeDelta = TimeDelta::minutes(1);

/// What each sender `K` used of its current window.
#[derive(Debug)]
pub struct RateLimits<K>(Mutex<HashMap<K, Window>>);

#[derive(Debug)]
struct Window {
    since: DateTime<Utc>,
    used: usize,
}

impl<K> Default for RateLimits<K> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<K: Eq + Hash> RateLimits<K> {
    /// Use `amount` of the `limit` per minute; the seconds to wait (at least
    /// one) if that is more than is left.
    pub fn spend(
        &self,
        sender: K,
        amount: usize,
        limit: usize,
        now: DateTime<Utc>,
    ) -> Result<(), u32> {
        let mut windows = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let window = windows.entry(sender).or_insert(Window {
            since: now,
            used: 0,
        });
        // Also starts over when the clock was set back.
        if !(TimeDelta::zero()..WINDOW).contains(&(now - window.since)) {
            *window = Window {
                since: now,
                used: 0,
            };
        }
        if window.used + amount > limit {
            let left = WINDOW - (now - window.since);
            return Err(u32::try_from(left.num_seconds()).unwrap_or(1).max(1));
        }
        window.used += amount;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_starts_over_after_a_minute_or_when_the_clock_was_set_back() {
        let limits = RateLimits::default();
        let start = DateTime::UNIX_EPOCH + TimeDelta::days(20_000);
        let one = |at| limits.spend(1, 1, 300, at);
        assert_eq!(limits.spend(1, 300, 300, start), Ok(()));
        assert_eq!(one(start), Err(60));
        assert_eq!(one(start + TimeDelta::milliseconds(59_900)), Err(1));
        assert_eq!(limits.spend(2, 1, 300, start), Ok(()), "per sender");
        assert_eq!(one(start + WINDOW), Ok(()));

        assert_eq!(limits.spend(3, 300, 300, start), Ok(()));
        let earlier = start - TimeDelta::hours(1);
        assert_eq!(limits.spend(3, 1, 300, earlier), Ok(()));
    }
}
