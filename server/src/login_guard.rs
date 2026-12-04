//! F1: in-process login throttle for the panel (:2087) and domain (:2083)
//! login endpoints. No Redis client is linked into this binary, so the store
//! is in-memory; the semantics (progressive delay then lockout, reset on a
//! successful login) are the same on both surfaces.
//!
//! ponytail: per-process store, entries pruned on write when the map grows
//! past MAX_ENTRIES. Add a Redis-backed store if multiple backend instances
//! ever share the login surface.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Failures allowed before a key is locked out.
pub const MAX_FAILURES: u32 = 5;
/// How long a key stays locked after MAX_FAILURES.
pub const LOCKOUT: Duration = Duration::from_secs(15 * 60);
/// Failures older than this are forgotten (a fresh window).
pub const WINDOW: Duration = Duration::from_secs(15 * 60);
/// Delay added per failure once throttling starts.
const DELAY_STEP_MS: u64 = 250;
const DELAY_CAP_MS: u64 = 2000;
const MAX_ENTRIES: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// Login may proceed; sleep `delay_ms` first.
    Allow { delay_ms: u64 },
    /// Locked out; retry after `retry_after_secs`.
    Locked { retry_after_secs: u64 },
}

#[derive(Default)]
struct Entry {
    failures: u32,
    first_failure: Option<Instant>,
    locked_until: Option<Instant>,
}

#[derive(Default)]
pub struct LoginThrottle {
    entries: Mutex<HashMap<String, Entry>>,
}

impl LoginThrottle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Decide whether this key may attempt a login right now.
    pub fn check(&self, key: &str) -> Gate {
        let mut map = self.entries.lock().unwrap();
        let now = Instant::now();
        let Some(e) = map.get_mut(key) else {
            return Gate::Allow { delay_ms: 0 };
        };
        if let Some(until) = e.locked_until {
            if until > now {
                return Gate::Locked {
                    retry_after_secs: (until - now).as_secs().max(1),
                };
            }
            map.remove(key);
            return Gate::Allow { delay_ms: 0 };
        }
        if let Some(first) = e.first_failure {
            if now.duration_since(first) > WINDOW {
                map.remove(key);
                return Gate::Allow { delay_ms: 0 };
            }
        }
        let delay_ms = if e.failures > 2 {
            ((e.failures - 2) as u64 * DELAY_STEP_MS).min(DELAY_CAP_MS)
        } else {
            0
        };
        Gate::Allow { delay_ms }
    }

    /// Record a failed login attempt, locking the key at MAX_FAILURES.
    pub fn record_failure(&self, key: &str) {
        let mut map = self.entries.lock().unwrap();
        let now = Instant::now();
        if map.len() >= MAX_ENTRIES {
            map.retain(|_, e| {
                e.locked_until.map(|u| u > now).unwrap_or(false)
                    || e
                        .first_failure
                        .map(|f| now.duration_since(f) <= WINDOW)
                        .unwrap_or(false)
            });
        }
        let e = map.entry(key.to_string()).or_default();
        if let Some(first) = e.first_failure {
            if now.duration_since(first) > WINDOW {
                e.failures = 0;
                e.locked_until = None;
                e.first_failure = Some(now);
            }
        } else {
            e.first_failure = Some(now);
        }
        e.failures += 1;
        if e.failures >= MAX_FAILURES {
            e.locked_until = Some(now + LOCKOUT);
        }
    }

    /// Clear the key after a successful login.
    pub fn record_success(&self, key: &str) {
        self.entries.lock().unwrap().remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locks_after_five_failures_and_resets_on_success() {
        let t = LoginThrottle::new();
        let key = "203.0.113.9|admin";
        for _ in 0..MAX_FAILURES {
            assert!(matches!(t.check(key), Gate::Allow { .. }));
            t.record_failure(key);
        }
        assert!(matches!(t.check(key), Gate::Locked { .. }));

        t.record_success(key);
        assert!(matches!(t.check(key), Gate::Allow { delay_ms: 0 }));
    }

    #[test]
    fn delay_is_progressive_before_lockout() {
        let t = LoginThrottle::new();
        let key = "203.0.113.10|admin";
        t.record_failure(key);
        t.record_failure(key);
        t.record_failure(key);
        match t.check(key) {
            Gate::Allow { delay_ms } => assert!(delay_ms > 0),
            other => panic!("expected allow with delay, got {other:?}"),
        }
    }

    #[test]
    fn keys_are_independent() {
        let t = LoginThrottle::new();
        for _ in 0..MAX_FAILURES {
            t.record_failure("ip1|a");
        }
        assert!(matches!(t.check("ip1|a"), Gate::Locked { .. }));
        assert!(matches!(t.check("ip1|b"), Gate::Allow { .. }));
    }
}
