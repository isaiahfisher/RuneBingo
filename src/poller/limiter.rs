use std::collections::VecDeque;

use chrono::{DateTime, Duration, Utc};

/// The first pause after a 429 when the API gives no `Retry-After`.
pub const BACKOFF_BASE: Duration = Duration::seconds(30);

/// The longest pause the poller chooses itself. A longer `Retry-After` from the API is honoured.
pub const BACKOFF_MAX: Duration = Duration::minutes(10);

/// Caps how many requests start within a sliding window of time, such as 5 per 10 seconds.
#[derive(Debug, Clone)]
pub struct RateLimiter {
    limit: usize,
    window: Duration,
    starts: VecDeque<DateTime<Utc>>,
}

impl RateLimiter {
    /// A limiter allowing `limit` request starts in any `window`.
    pub fn new(limit: usize, window: Duration) -> Self {
        Self {
            limit,
            window,
            starts: VecDeque::new(),
        }
    }

    /// How many requests may start at `now` without going over the limit.
    pub fn available(&mut self, now: DateTime<Utc>) -> usize {
        while self
            .starts
            .front()
            .is_some_and(|start| *start <= now - self.window)
        {
            self.starts.pop_front();
        }
        self.limit.saturating_sub(self.starts.len())
    }

    /// Records that `count` requests started at `now`.
    pub fn record(&mut self, now: DateTime<Utc>, count: usize) {
        self.starts.extend(std::iter::repeat_n(now, count));
    }
}

/// Pauses all polling after the API answers 429 Too Many Requests.
///
/// Each 429 in a row doubles the pause from [`BACKOFF_BASE`] up to [`BACKOFF_MAX`], unless the API
/// said how long to wait, which is used as given. Any successful request resets it.
#[derive(Debug, Clone, Default)]
pub struct Backoff {
    strikes: u32,
    paused_until: Option<DateTime<Utc>>,
}

impl Backoff {
    /// Whether polling is paused at `now`.
    pub fn is_paused(&self, now: DateTime<Utc>) -> bool {
        self.paused_until.is_some_and(|until| now < until)
    }

    /// Starts or lengthens the pause after a 429 and returns when polling may resume.
    pub fn rate_limited(
        &mut self,
        now: DateTime<Utc>,
        retry_after: Option<Duration>,
    ) -> DateTime<Utc> {
        self.strikes = self.strikes.saturating_add(1);
        let doubled = BACKOFF_BASE * 2_i32.saturating_pow(self.strikes.min(16) - 1);
        let wait = retry_after.unwrap_or_else(|| doubled.min(BACKOFF_MAX));
        let until = now + wait;
        self.paused_until = Some(
            self.paused_until
                .map_or(until, |current| current.max(until)),
        );
        until
    }

    /// Clears the pause count after a request the API answered normally.
    pub fn succeeded(&mut self) {
        self.strikes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(timestamp: &str) -> DateTime<Utc> {
        timestamp.parse().unwrap()
    }

    #[test]
    fn five_requests_fit_in_ten_seconds_and_the_window_slides() {
        let mut limiter = RateLimiter::new(5, Duration::seconds(10));
        let start = at("2026-12-05T12:00:00Z");

        assert_eq!(limiter.available(start), 5);
        limiter.record(start, 3);
        assert_eq!(limiter.available(start), 2);
        limiter.record(start + Duration::seconds(4), 2);
        assert_eq!(limiter.available(start + Duration::seconds(9)), 0);
        assert_eq!(limiter.available(start + Duration::seconds(10)), 3);
        assert_eq!(limiter.available(start + Duration::seconds(14)), 5);
    }

    #[test]
    fn each_429_in_a_row_doubles_the_pause_up_to_the_cap() {
        let mut backoff = Backoff::default();
        let now = at("2026-12-05T12:00:00Z");

        let waits: Vec<i64> = (0..7)
            .map(|_| (backoff.rate_limited(now, None) - now).num_seconds())
            .collect();

        assert_eq!(waits, [30, 60, 120, 240, 480, 600, 600]);
    }

    #[test]
    fn the_apis_retry_after_is_used_as_given() {
        let mut backoff = Backoff::default();
        let now = at("2026-12-05T12:00:00Z");

        let until = backoff.rate_limited(now, Some(Duration::minutes(20)));

        assert_eq!(until, now + Duration::minutes(20));
    }

    #[test]
    fn polling_is_paused_until_the_backoff_ends_and_success_resets_it() {
        let mut backoff = Backoff::default();
        let now = at("2026-12-05T12:00:00Z");
        assert!(!backoff.is_paused(now));

        backoff.rate_limited(now, None);
        assert!(backoff.is_paused(now + Duration::seconds(29)));
        assert!(!backoff.is_paused(now + Duration::seconds(30)));

        backoff.succeeded();
        let later = now + Duration::minutes(5);
        assert_eq!(
            backoff.rate_limited(later, None),
            later + Duration::seconds(30)
        );
    }
}
