use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;

use super::*;
use crate::db::bingos::CountingWindow;
use crate::runescape::events::ITEM_DROP_TYPE;

/// An in-memory store: fixed sign-ups and items, a set of stored drops, a log of every request
/// to settle claims, and the bingos the startup sweep should finalize.
struct FakeStore {
    targets: Vec<PollTarget>,
    items: HashMap<String, i64>,
    stored: Mutex<HashSet<NewDrop>>,
    settled: Mutex<Vec<(i64, bool)>>,
    to_finalize: Vec<i64>,
}

impl PollStore for FakeStore {
    async fn targets(&self, _now: DateTime<Utc>) -> Result<Vec<PollTarget>> {
        Ok(self.targets.clone())
    }

    async fn item_ids(&self, names: &[String]) -> Result<HashMap<String, i64>> {
        Ok(names
            .iter()
            .filter_map(|name| {
                let key = name.to_lowercase();
                self.items.get(&key).map(|id| (key, *id))
            })
            .collect())
    }

    async fn insert_drops(&self, drops: &[NewDrop]) -> Result<u64> {
        let mut stored = self.stored.lock().unwrap();
        Ok(drops.iter().filter(|drop| stored.insert(**drop)).count() as u64)
    }

    async fn settle_claims(&self, bingo_id: i64, finalize: bool) -> Result<u64> {
        self.settled.lock().unwrap().push((bingo_id, finalize));
        Ok(0)
    }

    async fn bingos_to_finalize(&self, _now: DateTime<Utc>) -> Result<Vec<i64>> {
        Ok(self.to_finalize.clone())
    }
}

/// An in-memory Adventurer's Log. Each name answers from its own queue of scripted replies, and
/// an empty feed once the queue runs out. Every request is logged.
#[derive(Default)]
struct FakeSource {
    replies: Mutex<HashMap<String, VecDeque<Result<Fetched, FetchError>>>>,
    calls: Mutex<Vec<String>>,
}

impl FakeSource {
    fn reply(self, name: &str, reply: Result<Fetched, FetchError>) -> Self {
        self.replies
            .lock()
            .unwrap()
            .entry(name.to_lowercase())
            .or_default()
            .push_back(reply);
        self
    }
}

impl EventSource for FakeSource {
    async fn fetch(&self, name: &str) -> Result<Fetched, FetchError> {
        self.calls.lock().unwrap().push(name.to_string());
        self.replies
            .lock()
            .unwrap()
            .get_mut(&name.to_lowercase())
            .and_then(VecDeque::pop_front)
            .unwrap_or(Ok(Fetched::Events(Vec::new())))
    }
}

const BINGO_STARTS: &str = "2026-12-01T00:00:00Z";
const BINGO_ENDS: &str = "2026-12-08T00:00:00Z";

fn at(timestamp: &str) -> DateTime<Utc> {
    timestamp.parse().unwrap()
}

fn t0() -> DateTime<Utc> {
    at("2026-12-05T12:00:00Z")
}

fn target(participant_id: i64, name: &str, ends: &str) -> PollTarget {
    PollTarget {
        participant_id,
        bingo_id: if ends == BINGO_ENDS { 1 } else { 2 },
        runescape_name: name.to_string(),
        window: CountingWindow {
            starts_at: at(BINGO_STARTS),
            ends_at: at(ends),
        },
        bingo_ends_at: at(ends),
    }
}

fn found(item: &str, timestamp: &str) -> PlayerEvent {
    PlayerEvent {
        event_type: ITEM_DROP_TYPE.to_string(),
        date: at(timestamp),
        text: format!("I found a {item}"),
        details: String::new(),
    }
}

fn events(list: Vec<PlayerEvent>) -> Result<Fetched, FetchError> {
    Ok(Fetched::Events(list))
}

fn poller(targets: Vec<PollTarget>, source: FakeSource) -> Poller<FakeStore, FakeSource> {
    let store = FakeStore {
        targets,
        items: HashMap::from([("glacor core".to_string(), 7)]),
        stored: Mutex::new(HashSet::new()),
        settled: Mutex::new(Vec::new()),
        to_finalize: Vec::new(),
    };
    Poller::new(store, source, PollerSettings::default())
}

fn calls(poller: &Poller<FakeStore, FakeSource>) -> usize {
    poller.source.calls.lock().unwrap().len()
}

#[tokio::test]
async fn at_most_five_players_are_polled_per_ten_seconds() {
    let targets = (1..=7)
        .map(|id| target(id, &format!("Player {id}"), BINGO_ENDS))
        .collect();
    let mut poller = poller(targets, FakeSource::default());

    let first = poller.tick(t0()).await.unwrap();
    let blocked = poller.tick(t0() + Duration::seconds(9)).await.unwrap();
    let rest = poller.tick(t0() + Duration::seconds(10)).await.unwrap();

    assert_eq!(first.polled.len(), 5);
    assert!(blocked.polled.is_empty());
    assert_eq!(rest.polled.len(), 2);
    assert_eq!(calls(&poller), 7);
}

#[tokio::test]
async fn a_player_is_polled_again_fifteen_minutes_after_their_last_poll() {
    let mut poller = poller(
        vec![target(1, "Example", BINGO_ENDS)],
        FakeSource::default(),
    );

    poller.tick(t0()).await.unwrap();
    let early = poller
        .tick(t0() + Duration::minutes(15) - Duration::seconds(1))
        .await
        .unwrap();
    let due = poller.tick(t0() + Duration::minutes(15)).await.unwrap();

    assert!(early.polled.is_empty());
    assert_eq!(due.polled, ["Example"]);
}

#[tokio::test]
async fn only_drops_matching_a_stored_item_are_stored() {
    let source = FakeSource::default().reply(
        "Example",
        events(vec![
            found("Glacor core", "2026-12-05T11:50:00Z"),
            found("dragon mask", "2026-12-05T11:51:00Z"),
        ]),
    );
    let mut poller = poller(vec![target(1, "Example", BINGO_ENDS)], source);

    let report = poller.tick(t0()).await.unwrap();

    assert_eq!(report.stored, 1);
    assert_eq!(
        *poller.store.stored.lock().unwrap(),
        HashSet::from([NewDrop {
            participant_id: 1,
            item_id: 7,
            occurred_at: at("2026-12-05T11:50:00Z")
        }])
    );
    let state = &poller.states["example"];
    assert!(
        state
            .reported_unmatched
            .contains(&(at("2026-12-05T11:51:00Z"), "dragon mask".to_string()))
    );
}

#[tokio::test]
async fn reading_the_same_events_again_stores_nothing_new() {
    let feed = || events(vec![found("Glacor core", "2026-12-05T11:50:00Z")]);
    let source = FakeSource::default()
        .reply("Example", feed())
        .reply("Example", feed());
    let mut poller = poller(vec![target(1, "Example", BINGO_ENDS)], source);

    let first = poller.tick(t0()).await.unwrap();
    let again = poller.tick(t0() + Duration::minutes(15)).await.unwrap();

    assert_eq!(first.stored, 1);
    assert_eq!(again.polled, ["Example"]);
    assert_eq!(again.stored, 0);
}

#[tokio::test]
async fn a_429_pauses_every_player_until_the_backoff_ends() {
    let source = FakeSource::default().reply("Alpha", Err(FetchError::RateLimited(None)));
    let targets = vec![
        target(1, "Alpha", BINGO_ENDS),
        target(2, "Bravo", BINGO_ENDS),
    ];
    let mut poller = poller(targets, source);

    let first = poller.tick(t0()).await.unwrap();
    let paused = poller.tick(t0() + Duration::seconds(29)).await.unwrap();
    let resumed = poller.tick(t0() + Duration::seconds(30)).await.unwrap();

    assert_eq!(first.polled.len(), 2);
    assert!(paused.polled.is_empty());
    assert_eq!(resumed.polled, ["Alpha"]);
}

#[tokio::test]
async fn the_apis_retry_after_sets_the_pause() {
    let source = FakeSource::default().reply(
        "Alpha",
        Err(FetchError::RateLimited(Some(Duration::minutes(2)))),
    );
    let mut poller = poller(vec![target(1, "Alpha", BINGO_ENDS)], source);

    poller.tick(t0()).await.unwrap();
    let paused = poller.tick(t0() + Duration::seconds(119)).await.unwrap();
    let resumed = poller.tick(t0() + Duration::seconds(120)).await.unwrap();

    assert!(paused.polled.is_empty());
    assert_eq!(resumed.polled, ["Alpha"]);
}

#[tokio::test]
async fn a_failed_fetch_is_retried_after_two_minutes() {
    let source = FakeSource::default().reply(
        "Example",
        Err(FetchError::Failed(anyhow::anyhow!("timed out"))),
    );
    let mut poller = poller(vec![target(1, "Example", BINGO_ENDS)], source);

    poller.tick(t0()).await.unwrap();
    let early = poller.tick(t0() + Duration::seconds(119)).await.unwrap();
    let retried = poller.tick(t0() + Duration::minutes(2)).await.unwrap();

    assert!(early.polled.is_empty());
    assert_eq!(retried.polled, ["Example"]);
}

#[tokio::test]
async fn a_hidden_or_unknown_player_counts_as_polled() {
    let source = FakeSource::default().reply("Ghost", Ok(Fetched::NotFound));
    let mut poller = poller(vec![target(1, "Ghost", BINGO_ENDS)], source);

    poller.tick(t0()).await.unwrap();
    let soon = poller.tick(t0() + Duration::minutes(5)).await.unwrap();

    assert!(soon.polled.is_empty());
}

#[tokio::test]
async fn the_final_poll_waits_for_fresh_data_then_the_player_is_done() {
    let ends = at(BINGO_ENDS);
    let source = FakeSource::default()
        .reply("Example", events(Vec::new()))
        .reply(
            "Example",
            events(vec![found("Glacor core", "2026-12-07T23:59:30Z")]),
        );
    let mut poller = poller(vec![target(1, "Example", BINGO_ENDS)], source);

    poller.tick(ends - Duration::minutes(3)).await.unwrap();
    let at_end = poller.tick(ends).await.unwrap();
    let cached = poller
        .tick(ends + Duration::minutes(7) - Duration::seconds(1))
        .await
        .unwrap();
    let last = poller.tick(ends + Duration::minutes(7)).await.unwrap();
    let after = poller.tick(ends + Duration::minutes(25)).await.unwrap();

    assert!(at_end.polled.is_empty());
    assert!(cached.polled.is_empty());
    assert_eq!(last.polled, ["Example"]);
    assert_eq!(last.stored, 1);
    assert!(after.polled.is_empty());
    assert_eq!(calls(&poller), 2);
}

#[tokio::test]
async fn a_player_not_polled_for_a_while_gets_the_final_poll_at_the_end() {
    let ends = at(BINGO_ENDS);
    let mut poller = poller(
        vec![target(1, "Example", BINGO_ENDS)],
        FakeSource::default(),
    );

    poller.tick(ends - Duration::minutes(14)).await.unwrap();
    let before = poller.tick(ends - Duration::seconds(1)).await.unwrap();
    let at_end = poller.tick(ends).await.unwrap();

    assert!(before.polled.is_empty());
    assert_eq!(at_end.polled, ["Example"]);
}

#[tokio::test]
async fn a_name_in_two_bingos_is_fetched_once_and_counts_for_both() {
    let source = FakeSource::default().reply(
        "Example",
        events(vec![found("Glacor core", "2026-12-05T11:50:00Z")]),
    );
    let targets = vec![
        target(1, "Example", BINGO_ENDS),
        target(2, "example", "2026-12-20T00:00:00Z"),
    ];
    let mut poller = poller(targets, source);

    let report = poller.tick(t0()).await.unwrap();

    assert_eq!(calls(&poller), 1);
    assert_eq!(report.stored, 2);
}

#[tokio::test]
async fn names_differing_only_by_underscores_are_one_player() {
    let targets = vec![
        target(1, "Some Player", BINGO_ENDS),
        target(2, "some_player", "2026-12-20T00:00:00Z"),
    ];
    let mut poller = poller(targets, FakeSource::default());

    poller.tick(t0()).await.unwrap();

    assert_eq!(calls(&poller), 1);
}

#[tokio::test]
async fn a_drop_from_before_the_window_is_ignored() {
    let source = FakeSource::default().reply(
        "Example",
        events(vec![found("Glacor core", "2026-11-30T23:00:00Z")]),
    );
    let mut poller = poller(vec![target(1, "Example", BINGO_ENDS)], source);

    let report = poller.tick(t0()).await.unwrap();

    assert_eq!(report.stored, 0);
    assert!(poller.states["example"].reported_unmatched.is_empty());
}

fn settled(poller: &Poller<FakeStore, FakeSource>) -> Vec<(i64, bool)> {
    poller.store.settled.lock().unwrap().clone()
}

#[tokio::test]
async fn storing_drops_settles_claims_for_that_bingo_only() {
    let source = FakeSource::default()
        .reply(
            "Example",
            events(vec![found("Glacor core", "2026-12-05T11:50:00Z")]),
        )
        .reply("Other", events(Vec::new()));
    let targets = vec![
        target(1, "Example", BINGO_ENDS),
        target(2, "Other", "2026-12-20T00:00:00Z"),
    ];
    let mut poller = poller(targets, source);

    poller.tick(t0()).await.unwrap();

    assert_eq!(settled(&poller), [(1, false)]);
}

#[tokio::test]
async fn a_bingo_is_finalized_once_after_every_player_has_the_final_poll() {
    let ends = at(BINGO_ENDS);
    let targets = vec![
        target(1, "Alpha", BINGO_ENDS),
        target(2, "Bravo", BINGO_ENDS),
    ];
    let mut poller = poller(targets, FakeSource::default());

    poller.tick(ends - Duration::minutes(1)).await.unwrap();
    assert!(settled(&poller).is_empty());

    poller.tick(ends + Duration::minutes(9)).await.unwrap();
    assert_eq!(settled(&poller), [(1, true)]);

    poller.tick(ends + Duration::minutes(25)).await.unwrap();
    assert_eq!(settled(&poller), [(1, true)]);
}

#[tokio::test]
async fn a_bingo_is_finalized_by_the_deadline_even_if_a_player_keeps_failing() {
    let ends = at(BINGO_ENDS);
    let mut source = FakeSource::default();
    for _ in 0..20 {
        source = source.reply(
            "Broken",
            Err(FetchError::Failed(anyhow::anyhow!("timed out"))),
        );
    }
    let mut poller = poller(vec![target(1, "Broken", BINGO_ENDS)], source);

    poller.tick(ends + Duration::minutes(1)).await.unwrap();
    poller.tick(ends + Duration::minutes(19)).await.unwrap();
    assert!(settled(&poller).is_empty());

    poller.tick(ends + Duration::minutes(20)).await.unwrap();
    assert_eq!(settled(&poller), [(1, true)]);
}

#[tokio::test]
async fn the_first_tick_finalizes_bingos_missed_while_the_bot_was_down() {
    let mut poller = poller(Vec::new(), FakeSource::default());
    poller.store.to_finalize = vec![4, 9];

    let report = poller.tick(t0()).await.unwrap();
    poller.tick(t0() + Duration::seconds(1)).await.unwrap();

    assert_eq!(report.polled.len(), 0);
    assert_eq!(settled(&poller), [(4, true), (9, true)]);
}
