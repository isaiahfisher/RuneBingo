use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Utc};

use crate::db::drops::{NewDrop, PollTarget};
use crate::runescape::events::{DropEvent, PlayerEvent};

/// How many events the Player Events endpoint returns at most.
pub const FEED_SIZE: usize = 20;

/// What to do with the drops found in one player's events.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Decision {
    pub drops: Vec<NewDrop>,
    pub unmatched: Vec<(DateTime<Utc>, String)>,
}

/// The distinct item names in a list of drops, for looking them up in one go.
pub fn drop_names(drops: &[DropEvent]) -> Vec<String> {
    drops
        .iter()
        .map(|drop| drop.item_name.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Decides which drops to store for a player's sign-ups and which names matched no item.
///
/// `targets` are the sign-ups sharing this RuneScape name and `item_ids` maps lowercased drop
/// names to stored items. A drop is stored for every sign-up whose counting window holds its time.
/// A drop inside some window whose name matches no item is reported as unmatched, once per name
/// and time. Drops that fall in no window are ignored entirely, so old events are never reported.
pub fn decide(
    targets: &[PollTarget],
    drops: &[DropEvent],
    item_ids: &HashMap<String, i64>,
) -> Decision {
    let mut decision = Decision::default();
    for drop in drops {
        let counting: Vec<&PollTarget> = targets
            .iter()
            .filter(|target| target.window.contains(drop.occurred_at))
            .collect();
        if counting.is_empty() {
            continue;
        }
        match item_ids.get(&drop.item_name.to_lowercase()) {
            Some(&item_id) => decision.drops.extend(counting.iter().map(|target| NewDrop {
                participant_id: target.participant_id,
                item_id,
                occurred_at: drop.occurred_at,
            })),
            None => {
                let entry = (drop.occurred_at, drop.item_name.clone());
                if !decision.unmatched.contains(&entry) {
                    decision.unmatched.push(entry);
                }
            }
        }
    }
    decision
}

/// The time of the newest event in a response.
pub fn newest(events: &[PlayerEvent]) -> Option<DateTime<Utc>> {
    events.iter().map(|event| event.date).max()
}

/// Whether events may have been missed since the last poll.
///
/// The feed holds only the latest [`FEED_SIZE`] events. When it is full and even its oldest event
/// is newer than the newest one seen last time, anything in between has scrolled out unseen. A
/// first poll has nothing to compare against, so it never reports a gap.
pub fn may_have_missed_events(newest_seen: Option<DateTime<Utc>>, events: &[PlayerEvent]) -> bool {
    let Some(seen) = newest_seen else {
        return false;
    };
    events.len() >= FEED_SIZE && events.iter().all(|event| event.date > seen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::bingos::CountingWindow;
    use crate::runescape::events::DropKind;

    fn at(timestamp: &str) -> DateTime<Utc> {
        timestamp.parse().unwrap()
    }

    fn target(participant_id: i64, starts: &str, ends: &str) -> PollTarget {
        PollTarget {
            participant_id,
            bingo_id: 1,
            runescape_name: "Example".to_string(),
            window: CountingWindow {
                starts_at: at(starts),
                ends_at: at(ends),
            },
            bingo_ends_at: at(ends),
        }
    }

    fn drop_of(item: &str, timestamp: &str) -> DropEvent {
        DropEvent {
            kind: DropKind::Drop,
            occurred_at: at(timestamp),
            item_name: item.to_string(),
        }
    }

    fn event_at(timestamp: &str) -> PlayerEvent {
        PlayerEvent {
            event_type: "rs_plog_npc_kill_count".to_string(),
            date: at(timestamp),
            text: "I killed 3 Rakshas.".to_string(),
            details: String::new(),
        }
    }

    fn items() -> HashMap<String, i64> {
        HashMap::from([
            ("glacor core".to_string(), 7),
            ("zamorak hilt".to_string(), 9),
        ])
    }

    #[test]
    fn a_matched_drop_inside_the_window_is_stored() {
        let targets = [target(1, "2026-12-01T00:00:00Z", "2026-12-08T00:00:00Z")];

        let decision = decide(
            &targets,
            &[drop_of("Glacor core", "2026-12-02T10:00:00Z")],
            &items(),
        );

        assert_eq!(
            decision.drops,
            [NewDrop {
                participant_id: 1,
                item_id: 7,
                occurred_at: at("2026-12-02T10:00:00Z")
            }]
        );
        assert!(decision.unmatched.is_empty());
    }

    #[test]
    fn drops_outside_every_window_are_ignored_and_not_reported() {
        let targets = [target(1, "2026-12-01T00:00:00Z", "2026-12-08T00:00:00Z")];

        let decision = decide(
            &targets,
            &[
                drop_of("Glacor core", "2026-11-30T23:59:59Z"),
                drop_of("Dragon mask", "2026-12-08T00:00:01Z"),
            ],
            &items(),
        );

        assert_eq!(decision, Decision::default());
    }

    #[test]
    fn an_unknown_name_inside_a_window_is_reported_once_and_not_stored() {
        let targets = [target(1, "2026-12-01T00:00:00Z", "2026-12-08T00:00:00Z")];

        let decision = decide(
            &targets,
            &[
                drop_of("dragon mask", "2026-12-02T10:00:00Z"),
                drop_of("dragon mask", "2026-12-02T10:00:00Z"),
                drop_of("dragon mask", "2026-12-02T10:00:01Z"),
            ],
            &items(),
        );

        assert!(decision.drops.is_empty());
        assert_eq!(
            decision.unmatched,
            [
                (at("2026-12-02T10:00:00Z"), "dragon mask".to_string()),
                (at("2026-12-02T10:00:01Z"), "dragon mask".to_string()),
            ]
        );
    }

    #[test]
    fn a_drop_counts_for_every_sign_up_whose_window_holds_it() {
        let targets = [
            target(1, "2026-12-01T00:00:00Z", "2026-12-08T00:00:00Z"),
            target(2, "2026-12-05T00:00:00Z", "2026-12-20T00:00:00Z"),
        ];

        let decision = decide(
            &targets,
            &[
                drop_of("Zamorak hilt", "2026-12-06T00:00:00Z"),
                drop_of("Glacor core", "2026-12-03T00:00:00Z"),
            ],
            &items(),
        );

        let stored: Vec<(i64, i64)> = decision
            .drops
            .iter()
            .map(|drop| (drop.participant_id, drop.item_id))
            .collect();
        assert_eq!(stored, [(1, 9), (2, 9), (1, 7)]);
    }

    #[test]
    fn names_are_listed_once_for_the_lookup() {
        let drops = [
            drop_of("Glacor core", "2026-12-02T10:00:00Z"),
            drop_of("Glacor core", "2026-12-02T11:00:00Z"),
            drop_of("Zamorak hilt", "2026-12-02T12:00:00Z"),
        ];

        assert_eq!(drop_names(&drops), ["Glacor core", "Zamorak hilt"]);
    }

    #[test]
    fn a_full_feed_newer_than_what_was_seen_may_have_gaps() {
        let full: Vec<PlayerEvent> = (0..20)
            .map(|minute| event_at(&format!("2026-12-05T12:{minute:02}:00Z")))
            .collect();
        let short = &full[..5];

        assert!(may_have_missed_events(
            Some(at("2026-12-05T11:59:00Z")),
            &full
        ));
        assert!(!may_have_missed_events(
            Some(at("2026-12-05T12:00:00Z")),
            &full
        ));
        assert!(!may_have_missed_events(
            Some(at("2026-12-05T11:00:00Z")),
            short
        ));
        assert!(!may_have_missed_events(None, &full));
        assert_eq!(newest(&full), Some(at("2026-12-05T12:19:00Z")));
    }
}
