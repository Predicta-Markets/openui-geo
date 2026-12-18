//! Per-host rate limits (OUG-19). Off by default: every limit is 0 and nothing is refused.
//!
//! Three buckets, each kept per host (the host of the verified token, never a header the client
//! sends):
//! - **API requests** (`GEO_RATE_LIMIT_RPM`): every request except tiles and `/health`.
//! - **Tile requests** (`GEO_RATE_LIMIT_TILE_RPM`): `/v1/tiles/...`. Its own bucket, so a map
//!   pulling tiles does not use up the API bucket.
//! - **Query seconds** (`GEO_RATE_LIMIT_QUERY_SECONDS`): wall-clock seconds the guarded query path
//!   spends per minute. It is charged after each query returns, in `query::run_guarded`, which every
//!   query route shares. A host whose bucket is empty is refused before its query runs.
//!
//! Each bucket is a token bucket: its capacity is the per-minute limit, refilled evenly over the
//! minute. A refusal is a 429 with `Retry-After`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::config::Config;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Bucket {
    Api,
    Tile,
    Query,
}

#[derive(Debug)]
struct Level {
    tokens: f64,
    at: Instant,
}

/// The limits and their per-host state. `Default` is all limits off.
#[derive(Debug, Default)]
pub struct Limits {
    api_rpm: u32,
    tile_rpm: u32,
    query_seconds: u32,
    levels: Mutex<HashMap<(Bucket, String), Level>>,
}

impl Limits {
    pub fn new(api_rpm: u32, tile_rpm: u32, query_seconds: u32) -> Self {
        Self {
            api_rpm,
            tile_rpm,
            query_seconds,
            levels: Mutex::new(HashMap::new()),
        }
    }

    pub fn from_config(c: &Config) -> Self {
        Self::new(
            c.rate_limit_rpm,
            c.rate_limit_tile_rpm,
            c.rate_limit_query_seconds,
        )
    }

    /// Capacity per minute of a bucket; 0 means the bucket is off.
    fn per_minute(&self, bucket: Bucket) -> u32 {
        match bucket {
            Bucket::Api => self.api_rpm,
            Bucket::Tile => self.tile_rpm,
            Bucket::Query => self.query_seconds,
        }
    }

    /// Refill `level` to `now` and return the rate per second.
    fn refill(level: &mut Level, capacity: f64, rate: f64, now: Instant) {
        let elapsed = now.saturating_duration_since(level.at).as_secs_f64();
        level.tokens = (level.tokens + rate * elapsed).min(capacity);
        level.at = now;
    }

    /// Spend one request from `bucket`. `Err` carries the seconds until one more is allowed.
    pub fn request(&self, bucket: Bucket, host: &str, now: Instant) -> Result<(), u64> {
        let per_minute = self.per_minute(bucket);
        if per_minute == 0 {
            return Ok(());
        }
        let capacity = per_minute as f64;
        let rate = capacity / 60.0;
        let mut levels = self.levels.lock().unwrap_or_else(|e| e.into_inner());
        let level = levels.entry((bucket, host.to_string())).or_insert(Level {
            tokens: capacity,
            at: now,
        });
        Self::refill(level, capacity, rate, now);
        if level.tokens >= 1.0 {
            level.tokens -= 1.0;
            Ok(())
        } else {
            Err(wait_secs(1.0 - level.tokens, rate))
        }
    }

    /// Before a query runs: refuse when the host has no query seconds left.
    pub fn query_allowed(&self, host: &str, now: Instant) -> Result<(), u64> {
        let per_minute = self.per_minute(Bucket::Query);
        if per_minute == 0 {
            return Ok(());
        }
        let capacity = per_minute as f64;
        let rate = capacity / 60.0;
        let mut levels = self.levels.lock().unwrap_or_else(|e| e.into_inner());
        let level = levels
            .entry((Bucket::Query, host.to_string()))
            .or_insert(Level {
                tokens: capacity,
                at: now,
            });
        Self::refill(level, capacity, rate, now);
        if level.tokens > 0.0 {
            Ok(())
        } else {
            Err(wait_secs(-level.tokens + f64::EPSILON, rate))
        }
    }

    /// After a query returns: charge the wall-clock time it took to the host's query bucket.
    pub fn charge_query(&self, host: &str, took: Duration, now: Instant) {
        let per_minute = self.per_minute(Bucket::Query);
        if per_minute == 0 {
            return;
        }
        let capacity = per_minute as f64;
        let rate = capacity / 60.0;
        let mut levels = self.levels.lock().unwrap_or_else(|e| e.into_inner());
        let level = levels
            .entry((Bucket::Query, host.to_string()))
            .or_insert(Level {
                tokens: capacity,
                at: now,
            });
        Self::refill(level, capacity, rate, now);
        level.tokens -= took.as_secs_f64();
    }
}

/// Whole seconds, at least 1, until `deficit` tokens have refilled at `rate` per second.
fn wait_secs(deficit: f64, rate: f64) -> u64 {
    ((deficit / rate).ceil() as u64).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_by_default_nothing_is_refused() {
        let l = Limits::default();
        let now = Instant::now();
        for _ in 0..1000 {
            assert!(l.request(Bucket::Api, "levdex", now).is_ok());
        }
        assert!(l.query_allowed("levdex", now).is_ok());
    }

    #[test]
    fn a_burst_past_the_limit_is_refused_with_a_wait() {
        let l = Limits::new(60, 0, 0);
        let now = Instant::now();
        for _ in 0..60 {
            assert!(l.request(Bucket::Api, "levdex", now).is_ok());
        }
        let wait = l.request(Bucket::Api, "levdex", now).unwrap_err();
        // One token refills every second at 60 per minute.
        assert_eq!(wait, 1);
    }

    #[test]
    fn buckets_and_hosts_are_separate() {
        let l = Limits::new(2, 2, 0);
        let now = Instant::now();
        assert!(l.request(Bucket::Api, "levdex", now).is_ok());
        assert!(l.request(Bucket::Api, "levdex", now).is_ok());
        assert!(l.request(Bucket::Api, "levdex", now).is_err());
        // Another host has its own bucket.
        assert!(l.request(Bucket::Api, "other", now).is_ok());
        // Tile requests do not use the API bucket.
        for _ in 0..2 {
            assert!(l.request(Bucket::Tile, "levdex", now).is_ok());
        }
        assert!(l.request(Bucket::Api, "levdex", now).is_err());
    }

    #[test]
    fn query_seconds_are_charged_and_an_empty_bucket_refuses_before_the_query() {
        let l = Limits::new(0, 0, 10);
        let now = Instant::now();
        assert!(l.query_allowed("levdex", now).is_ok());
        l.charge_query("levdex", Duration::from_secs(12), now);
        let wait = l.query_allowed("levdex", now).unwrap_err();
        assert!(wait >= 1, "{wait}");
        // The bucket refills: after the wait, a query may run again.
        let later = now + Duration::from_secs(60);
        assert!(l.query_allowed("levdex", later).is_ok());
        // Another host was not charged.
        assert!(l.query_allowed("other", now).is_ok());
    }

    #[test]
    fn a_zero_limit_is_off_for_that_bucket_only() {
        let l = Limits::new(0, 0, 5);
        let now = Instant::now();
        for _ in 0..100 {
            assert!(l.request(Bucket::Tile, "levdex", now).is_ok());
        }
    }
}
