pub mod decide;
pub mod limiter;
pub mod live;
pub mod schedule;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::future::Future;

use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use poise::futures_util::future::join_all;

use crate::db::drops::{NewDrop, PollTarget};
use crate::poller::decide::{decide, drop_names, may_have_missed_events, newest};
use crate::poller::limiter::{Backoff, RateLimiter};
use crate::poller::schedule::{PlayerState, due_at};
use crate::runescape::events::{DropEvent, PlayerEvent};
use crate::scoring::claims::FINALIZE_AFTER_END;

/// How often the poller wakes to see who is due.
const TICK: std::time::Duration = std::time::Duration::from_secs(1);

/// How often the list of sign-ups to poll is read again, so new sign-ups and bingos are picked up.
const REFRESH_TARGETS: Duration = Duration::seconds(60);

/// How long after a bingo ends its sign-ups stay in the list, which leaves room for the final
/// polls (due within [`schedule::CACHE_LIFETIME`] of the end) even if a backoff delays them.
pub const KEEP_AFTER_END: Duration = Duration::minutes(30);

/// The answer to one fetch of a player's events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fetched {
    Events(Vec<PlayerEvent>),
    NotFound,
}

/// Why a fetch got no answer: the API is throttling us, or anything else went wrong.
#[derive(Debug)]
pub enum FetchError {
    RateLimited(Option<Duration>),
    Failed(anyhow::Error),
}

/// Where the poller gets players' events from. The live version calls the Adventurer's Log;
/// tests use an in-memory one.
pub trait EventSource: Sync {
    /// Fetches the latest events for a RuneScape name.
    fn fetch(&self, name: &str) -> impl Future<Output = Result<Fetched, FetchError>> + Send;
}

/// Where the poller reads sign-ups and items and stores drops. The live version uses Postgres;
/// tests use an in-memory one.
pub trait PollStore: Sync {
    /// The sign-ups that may need polling at `now`.
    fn targets(&self, now: DateTime<Utc>) -> impl Future<Output = Result<Vec<PollTarget>>> + Send;

    /// Stored item ids for drop names, keyed by the lowercased name. Unknown names are left out
    /// and no item is ever created.
    fn item_ids(
        &self,
        names: &[String],
    ) -> impl Future<Output = Result<HashMap<String, i64>>> + Send;

    /// Stores drops, ignoring ones already stored, and returns how many were new.
    fn insert_drops(&self, drops: &[NewDrop]) -> impl Future<Output = Result<u64>> + Send;

    /// Makes the automatic claims for a bingo's banked drops, as
    /// [`crate::scoring::claims::settle`] decides, and returns how many were made. With
    /// `finalize` every banked drop is claimed. Does nothing for a bingo without the Drop counted
    /// only once ruleset.
    fn settle_claims(
        &self,
        bingo_id: i64,
        finalize: bool,
    ) -> impl Future<Output = Result<u64>> + Send;

    /// The bingos with the Drop counted only once ruleset that ended long enough ago to be
    /// finalized, so claims missed while the bot was down are made when it starts.
    fn bingos_to_finalize(
        &self,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<Vec<i64>>> + Send;
}

/// The poller's limits, read from the environment at startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PollerSettings {
    pub max_parallel: usize,
    pub requests_per_window: usize,
    pub window: Duration,
}

impl Default for PollerSettings {
    fn default() -> Self {
        Self {
            max_parallel: 5,
            requests_per_window: 5,
            window: Duration::seconds(10),
        }
    }
}

/// What one tick did, for logging and tests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TickReport {
    pub polled: Vec<String>,
    pub stored: u64,
    pub claimed: u64,
}

/// One RuneScape name due for a poll, with every sign-up that uses it.
struct DuePlayer {
    key: String,
    name: String,
    targets: Vec<PollTarget>,
}

/// Polls the Adventurer's Log of every player in a running bingo and stores the drops that count.
///
/// Each tick reads who is due from [`due_at`], starts up to `max_parallel` fetches at once within
/// the rate limit, then stores the drops [`decide`] picks. A 429 pauses everything through
/// [`Backoff`]. A name shared by several sign-ups is fetched once. All timing comes from the `now`
/// passed to [`Poller::tick`], so tests drive it with a fake clock.
///
/// After storing drops it makes the automatic claims for those bingos. Once a bingo has ended and
/// every one of its players has had the final poll, or [`FINALIZE_AFTER_END`] has passed, it
/// claims every banked drop left, once per bingo.
pub struct Poller<S, E> {
    store: S,
    source: E,
    settings: PollerSettings,
    limiter: RateLimiter,
    backoff: Backoff,
    states: HashMap<String, PlayerState>,
    targets: Vec<PollTarget>,
    targets_read_at: Option<DateTime<Utc>>,
    finalized: HashSet<i64>,
    swept: bool,
}

impl<S: PollStore, E: EventSource> Poller<S, E> {
    /// A poller with no players polled yet, so everyone is due on the first tick.
    pub fn new(store: S, source: E, settings: PollerSettings) -> Self {
        Self {
            store,
            source,
            settings,
            limiter: RateLimiter::new(settings.requests_per_window, settings.window),
            backoff: Backoff::default(),
            states: HashMap::new(),
            targets: Vec::new(),
            targets_read_at: None,
            finalized: HashSet::new(),
            swept: false,
        }
    }

    /// Does one round of polling at `now`.
    ///
    /// # Errors
    /// Returns an error if the store fails. A failed fetch is not an error: it is logged and the
    /// player is retried later.
    pub async fn tick(&mut self, now: DateTime<Utc>) -> Result<TickReport> {
        if self.backoff.is_paused(now) {
            return Ok(TickReport::default());
        }
        if self
            .targets_read_at
            .is_none_or(|read| now - read >= REFRESH_TARGETS)
        {
            self.targets = self.store.targets(now).await?;
            self.targets_read_at = Some(now);
            let keys: Vec<String> = self
                .targets
                .iter()
                .map(|t| key_of(&t.runescape_name))
                .collect();
            self.states.retain(|key, _| keys.contains(key));
        }

        let mut report = TickReport::default();
        if !self.swept {
            self.swept = true;
            for bingo_id in self.store.bingos_to_finalize(now).await? {
                report.claimed += self.finalize(bingo_id).await;
            }
        }

        let allowed = self.limiter.available(now).min(self.settings.max_parallel);
        let batch: Vec<DuePlayer> = self.due_players(now).into_iter().take(allowed).collect();
        if batch.is_empty() {
            report.claimed += self.finalize_ended(now).await;
            return Ok(report);
        }
        self.limiter.record(now, batch.len());

        let source = &self.source;
        let results = join_all(batch.iter().map(|player| source.fetch(&player.name))).await;

        let mut touched: BTreeSet<i64> = BTreeSet::new();
        for (player, result) in batch.into_iter().zip(results) {
            report.polled.push(player.name.clone());
            let bingos: Vec<i64> = player
                .targets
                .iter()
                .map(|target| target.bingo_id)
                .collect();
            let stored = self.handle(player, result, now).await?;
            if stored > 0 {
                touched.extend(bingos);
            }
            report.stored += stored;
        }
        for bingo_id in touched {
            if !self.finalized.contains(&bingo_id) {
                report.claimed += self.settle(bingo_id, false).await;
            }
        }
        report.claimed += self.finalize_ended(now).await;
        Ok(report)
    }

    /// Makes automatic claims for a bingo, logging a failure instead of stopping the tick.
    async fn settle(&self, bingo_id: i64, finalize: bool) -> u64 {
        match self.store.settle_claims(bingo_id, finalize).await {
            Ok(made) => {
                if made > 0 {
                    tracing::info!(
                        bingo_id,
                        made,
                        finalize,
                        "claimed banked drops automatically"
                    );
                }
                made
            }
            Err(error) => {
                tracing::error!(
                    bingo_id,
                    error = format!("{error:#}"),
                    "automatic claiming failed"
                );
                0
            }
        }
    }

    /// Claims every banked drop left in a bingo, once.
    async fn finalize(&mut self, bingo_id: i64) -> u64 {
        if !self.finalized.insert(bingo_id) {
            return 0;
        }
        self.settle(bingo_id, true).await
    }

    /// Finalizes each ended bingo whose players have all had their final poll, or whose grace
    /// period after the end has passed.
    async fn finalize_ended(&mut self, now: DateTime<Utc>) -> u64 {
        let mut ends: BTreeMap<i64, DateTime<Utc>> = BTreeMap::new();
        for target in &self.targets {
            ends.insert(target.bingo_id, target.bingo_ends_at);
        }
        let ready: Vec<i64> = ends
            .into_iter()
            .filter(|(bingo_id, ends_at)| {
                now >= *ends_at
                    && !self.finalized.contains(bingo_id)
                    && (now >= *ends_at + FINALIZE_AFTER_END
                        || self
                            .targets
                            .iter()
                            .filter(|target| target.bingo_id == *bingo_id)
                            .all(|target| {
                                self.states
                                    .get(&key_of(&target.runescape_name))
                                    .and_then(|state| state.last_polled)
                                    .is_some_and(|last| last >= *ends_at)
                            }))
            })
            .map(|(bingo_id, _)| bingo_id)
            .collect();
        let mut made = 0;
        for bingo_id in ready {
            made += self.finalize(bingo_id).await;
        }
        made
    }

    /// The players due at `now`, most overdue first.
    fn due_players(&self, now: DateTime<Utc>) -> Vec<DuePlayer> {
        let mut groups: BTreeMap<String, Vec<PollTarget>> = BTreeMap::new();
        for target in &self.targets {
            groups
                .entry(key_of(&target.runescape_name))
                .or_default()
                .push(target.clone());
        }
        let blank = PlayerState::default();
        let mut due: Vec<(DateTime<Utc>, DuePlayer)> = groups
            .into_iter()
            .filter_map(|(key, targets)| {
                let ends: Vec<DateTime<Utc>> =
                    targets.iter().map(|target| target.bingo_ends_at).collect();
                let at = due_at(self.states.get(&key).unwrap_or(&blank), &ends, now)?;
                let name = targets.first()?.runescape_name.clone();
                (at <= now).then_some((at, DuePlayer { key, name, targets }))
            })
            .collect();
        due.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.key.cmp(&b.1.key)));
        due.into_iter().map(|(_, player)| player).collect()
    }

    /// Applies the answer for one player and returns how many drops were stored.
    async fn handle(
        &mut self,
        player: DuePlayer,
        result: Result<Fetched, FetchError>,
        now: DateTime<Utc>,
    ) -> Result<u64> {
        let state = self.states.entry(player.key.clone()).or_default();
        let events = match result {
            Ok(Fetched::Events(events)) => events,
            Ok(Fetched::NotFound) => {
                state.polled(now);
                self.backoff.succeeded();
                tracing::warn!(
                    player = %player.name,
                    "player not found: the name is wrong or their Adventurer's Log is hidden"
                );
                return Ok(0);
            }
            Err(FetchError::RateLimited(retry_after)) => {
                let until = self.backoff.rate_limited(now, retry_after);
                tracing::warn!(player = %player.name, %until, "rate limited, pausing polling");
                return Ok(0);
            }
            Err(FetchError::Failed(error)) => {
                state.failed(now);
                tracing::warn!(player = %player.name, error = format!("{error:#}"), "poll failed");
                return Ok(0);
            }
        };

        state.polled(now);
        self.backoff.succeeded();
        if may_have_missed_events(state.newest_seen, &events) {
            tracing::warn!(
                player = %player.name,
                "the whole event feed is newer than the last poll, so some events may have been missed"
            );
        }
        state.newest_seen = newest(&events).max(state.newest_seen);

        let drops: Vec<DropEvent> = events.iter().filter_map(PlayerEvent::as_drop).collect();
        tracing::info!(
            player = %player.name,
            events = events.len(),
            drops = drops.len(),
            "polled"
        );
        if drops.is_empty() {
            return Ok(0);
        }
        let item_ids = self.store.item_ids(&drop_names(&drops)).await?;
        let decision = decide(&player.targets, &drops, &item_ids);

        let state = self.states.entry(player.key).or_default();
        for unmatched in decision.unmatched {
            if state.reported_unmatched.insert(unmatched.clone()) {
                tracing::warn!(
                    player = %player.name,
                    item = %unmatched.1,
                    occurred_at = %unmatched.0,
                    "drop matches no stored item, so it was not recorded"
                );
            }
        }
        let stored = self.store.insert_drops(&decision.drops).await?;
        if stored > 0 {
            tracing::info!(player = %player.name, stored, "recorded new drops");
        }
        Ok(stored)
    }
}

/// The key a RuneScape name is grouped and remembered by. Names ignore case, and the game treats
/// a space and an underscore as the same character.
fn key_of(name: &str) -> String {
    name.trim().to_lowercase().replace('_', " ")
}

/// Runs the poller until the bot stops, one tick a second. A failed tick is logged and the next
/// one tries again.
pub async fn run<S: PollStore, E: EventSource>(mut poller: Poller<S, E>) {
    tracing::info!(
        max_parallel = poller.settings.max_parallel,
        requests_per_window = poller.settings.requests_per_window,
        window_secs = poller.settings.window.num_seconds(),
        "drop poller started"
    );
    loop {
        if let Err(error) = poller.tick(Utc::now()).await {
            tracing::error!(error = format!("{error:#}"), "drop poller tick failed");
        }
        tokio::time::sleep(TICK).await;
    }
}

#[cfg(test)]
mod tests;
