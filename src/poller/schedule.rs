use std::collections::HashSet;

use chrono::{DateTime, Duration, Utc};

/// How long after a successful poll a player in a running bingo is due again.
pub const POLL_INTERVAL: Duration = Duration::minutes(15);

/// How long Jagex may serve a cached copy of a player's events. A poll at least this long after
/// the previous one is fresh, so it is used for the final poll when a bingo ends.
pub const CACHE_LIFETIME: Duration = Duration::minutes(10);

/// How long to wait before retrying a player whose fetch failed with a timeout or server error.
pub const RETRY_AFTER_ERROR: Duration = Duration::minutes(2);

/// What the poller remembers about one RuneScape name between polls.
///
/// It lives only in memory. After a restart every player is due at once, which is safe because
/// storing a drop twice is a no-op.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerState {
    pub last_polled: Option<DateTime<Utc>>,
    pub retry_at: Option<DateTime<Utc>>,
    pub newest_seen: Option<DateTime<Utc>>,
    pub reported_unmatched: HashSet<(DateTime<Utc>, String)>,
}

impl PlayerState {
    /// Records a poll that got an answer, which clears any pending retry.
    pub fn polled(&mut self, now: DateTime<Utc>) {
        self.last_polled = Some(now);
        self.retry_at = None;
    }

    /// Records a fetch that failed, so the player is retried after [`RETRY_AFTER_ERROR`]. A failed
    /// fetch does not count as a poll.
    pub fn failed(&mut self, now: DateTime<Utc>) {
        self.retry_at = Some(now + RETRY_AFTER_ERROR);
    }
}

/// When a player is next due, given when each of their bingos ends, or `None` once no bingo
/// needs them any more.
///
/// For a running bingo the player is due [`POLL_INTERVAL`] after their last poll, or at once if
/// they have never been polled. Once a bingo has ended, the player gets one final poll at the
/// later of the end and [`CACHE_LIFETIME`] after their last poll, so it returns fresh data from
/// after the end while landing no more than about ten minutes past it. A poll at or after the end
/// is that final poll, and the ended bingo then stops asking for the player. With several bingos,
/// the earliest due time wins. A pending retry after an error pushes the time back.
pub fn due_at(
    state: &PlayerState,
    bingo_ends: &[DateTime<Utc>],
    now: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    let due = bingo_ends
        .iter()
        .filter_map(|&ends| {
            if now < ends {
                return Some(state.last_polled.map_or(now, |last| last + POLL_INTERVAL));
            }
            match state.last_polled {
                Some(last) if last >= ends => None,
                Some(last) => Some(ends.max(last + CACHE_LIFETIME)),
                None => Some(ends),
            }
        })
        .min()?;
    Some(state.retry_at.map_or(due, |retry| due.max(retry)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(timestamp: &str) -> DateTime<Utc> {
        timestamp.parse().unwrap()
    }

    fn polled_at(timestamp: &str) -> PlayerState {
        PlayerState {
            last_polled: Some(at(timestamp)),
            ..PlayerState::default()
        }
    }

    const ENDS: &str = "2026-12-08T00:00:00Z";

    #[test]
    fn a_player_never_polled_is_due_at_once() {
        let now = at("2026-12-05T12:00:00Z");

        assert_eq!(due_at(&PlayerState::default(), &[at(ENDS)], now), Some(now));
    }

    #[test]
    fn during_a_bingo_a_player_is_due_fifteen_minutes_after_their_last_poll() {
        let state = polled_at("2026-12-05T12:00:00Z");

        assert_eq!(
            due_at(&state, &[at(ENDS)], at("2026-12-05T12:03:00Z")),
            Some(at("2026-12-05T12:15:00Z"))
        );
    }

    #[test]
    fn after_the_end_the_final_poll_waits_for_the_cache_but_no_longer() {
        let recent = polled_at("2026-12-07T23:58:00Z");
        let long_ago = polled_at("2026-12-07T23:40:00Z");
        let now = at("2026-12-08T00:00:30Z");

        assert_eq!(
            due_at(&recent, &[at(ENDS)], now),
            Some(at("2026-12-08T00:08:00Z"))
        );
        assert_eq!(due_at(&long_ago, &[at(ENDS)], now), Some(at(ENDS)));
        assert_eq!(
            due_at(&PlayerState::default(), &[at(ENDS)], now),
            Some(at(ENDS))
        );
    }

    #[test]
    fn a_poll_due_after_the_end_switches_to_the_shorter_final_wait() {
        let state = polled_at("2026-12-07T23:55:00Z");

        assert_eq!(
            due_at(&state, &[at(ENDS)], at("2026-12-07T23:59:00Z")),
            Some(at("2026-12-08T00:10:00Z"))
        );
        assert_eq!(
            due_at(&state, &[at(ENDS)], at("2026-12-08T00:01:00Z")),
            Some(at("2026-12-08T00:05:00Z"))
        );
    }

    #[test]
    fn once_polled_at_or_after_the_end_the_bingo_needs_nobody() {
        let now = at("2026-12-08T00:20:00Z");

        assert_eq!(due_at(&polled_at(ENDS), &[at(ENDS)], now), None);
        assert_eq!(
            due_at(&polled_at("2026-12-08T00:06:00Z"), &[at(ENDS)], now),
            None
        );
    }

    #[test]
    fn with_two_bingos_the_earliest_due_time_wins() {
        let state = polled_at("2026-12-07T23:58:00Z");
        let still_running = at("2026-12-20T00:00:00Z");

        assert_eq!(
            due_at(
                &state,
                &[still_running, at(ENDS)],
                at("2026-12-08T00:01:00Z")
            ),
            Some(at("2026-12-08T00:08:00Z"))
        );
    }

    #[test]
    fn a_failed_fetch_retries_after_two_minutes_without_counting_as_a_poll() {
        let mut state = polled_at("2026-12-05T11:00:00Z");
        state.failed(at("2026-12-05T12:00:00Z"));

        assert_eq!(state.last_polled, Some(at("2026-12-05T11:00:00Z")));
        assert_eq!(
            due_at(&state, &[at(ENDS)], at("2026-12-05T12:00:30Z")),
            Some(at("2026-12-05T12:02:00Z"))
        );

        state.polled(at("2026-12-05T12:02:00Z"));
        assert_eq!(state.retry_at, None);
    }

    #[test]
    fn no_bingos_means_no_poll() {
        assert_eq!(
            due_at(&PlayerState::default(), &[], at("2026-12-05T12:00:00Z")),
            None
        );
    }
}
