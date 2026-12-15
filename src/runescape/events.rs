use chrono::{DateTime, Utc};
use serde::Deserialize;

/// The `type` value Adventurer's Log uses for a rare item drop.
pub const ITEM_DROP_TYPE: &str = "rs_plog_item_drop";

/// The `type` value used for a specific item found from a boss, lair or loot source.
pub const ITEM_FOUND_TYPE: &str = "rs_plog_item_found";

/// The `type` value used for a specific item found with no recorded source.
pub const ITEM_FOUND_NOWHERE_TYPE: &str = "rs_plog_item_found_nowhere";

/// The `type` value used when a treasure trail is completed and a rare reward is received.
pub const FINISHED_TRAIL_TYPE: &str = "rs_plog_finished_trail";

/// Top-level body returned by the Player Events endpoint.
///
/// `name` is the canonical display name, which may differ in case from the name requested.
/// `events` holds at most the 20 most recent events, newest first.
#[derive(Debug, Clone, Deserialize)]
pub struct PlayerEventsResponse {
    pub name: String,
    pub events: Vec<PlayerEvent>,
}

/// A single Adventurer's Log entry exactly as the API returns it.
///
/// This is the raw record and is meant to be stored unmodified, so history can be
/// re-processed if the parsing in [`DropEvent`] ever changes. Fields the API adds later
/// are ignored on deserialisation.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PlayerEvent {
    #[serde(rename = "type")]
    pub event_type: String,
    pub date: DateTime<Utc>,
    pub text: String,
    pub details: String,
}

impl PlayerEvent {
    /// Interprets this event as an item drop.
    ///
    /// Returns `None` unless the event is one of the types in [`DropKind`] and the item can
    /// be read from it: from `text` ("I found {item}") for most kinds, or from `details`
    /// ("... I got {item} out of it.") for treasure trails.
    pub fn as_drop(&self) -> Option<DropEvent> {
        DropEvent::from_event(self)
    }
}

/// Which Adventurer's Log event type a [`DropEvent`] was parsed from.
///
/// Kept so the origin of a drop is not lost. `Drop`, `Found` and `FoundNowhere` all carry the
/// item in `text` as "I found {item}". `TreasureTrail` has generic `text` ("Elite treasure
/// trail completed.") and carries the item only in `details`, as
/// "I have completed an elite treasure trail. I got a dragon mask out of it.".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DropKind {
    Drop,
    Found,
    FoundNowhere,
    TreasureTrail,
}

impl DropKind {
    /// Maps an API event type string to a kind, or `None` for any other type.
    pub fn from_event_type(event_type: &str) -> Option<Self> {
        match event_type {
            ITEM_DROP_TYPE => Some(Self::Drop),
            ITEM_FOUND_TYPE => Some(Self::Found),
            ITEM_FOUND_NOWHERE_TYPE => Some(Self::FoundNowhere),
            FINISHED_TRAIL_TYPE => Some(Self::TreasureTrail),
            _ => None,
        }
    }

    /// The API event type string this kind corresponds to, for storing alongside the drop.
    pub fn event_type(self) -> &'static str {
        match self {
            Self::Drop => ITEM_DROP_TYPE,
            Self::Found => ITEM_FOUND_TYPE,
            Self::FoundNowhere => ITEM_FOUND_NOWHERE_TYPE,
            Self::TreasureTrail => FINISHED_TRAIL_TYPE,
        }
    }
}

/// A rare item drop or find parsed from a [`PlayerEvent`].
///
/// `item_name` has its leading article ("a", "an", "some", "the"), a following "pair of",
/// and any trailing full stop removed, so "a pair of fleeting boots" becomes "fleeting
/// boots". It keeps the game's capitalisation, so compare it case-insensitively and run
/// bingo tile names through the same cleaning before comparing.
///
/// The source of the item (which boss or lair it came from) is intentionally not parsed;
/// the raw event keeps it in `details` if it is ever needed.
///
/// `occurred_at` is the time of the batch the item was logged in, so it shares its timestamp
/// with the kill-count event for the same batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropEvent {
    pub kind: DropKind,
    pub occurred_at: DateTime<Utc>,
    pub item_name: String,
}

impl DropEvent {
    /// Builds a `DropEvent` from a raw event, or `None` if it is not a parseable drop.
    pub fn from_event(event: &PlayerEvent) -> Option<Self> {
        let kind = DropKind::from_event_type(&event.event_type)?;
        let raw_item = match kind {
            DropKind::TreasureTrail => trail_reward(&event.details)?,
            _ => event.text.trim().strip_prefix("I found ")?,
        };
        let item_name = clean_item_name(raw_item);

        if item_name.is_empty() {
            return None;
        }

        Some(Self {
            kind,
            occurred_at: event.date,
            item_name,
        })
    }
}

/// Extracts the reward from a treasure trail `details` sentence such as
/// "I have completed an elite treasure trail. I got a dragon mask out of it.".
fn trail_reward(details: &str) -> Option<&str> {
    let (_, after) = details.split_once("I got ")?;
    after
        .trim()
        .trim_end_matches('.')
        .strip_suffix(" out of it")
}

/// Normalises an item name as written by the game or by a bingo tile.
///
/// Collapses repeated whitespace, removes trailing full stops, then removes one leading
/// article followed by an optional "pair of". Use this on both sides of any comparison so
/// "a pair of fleeting boots" and "Fleeting boots" match.
pub fn clean_item_name(raw: &str) -> String {
    let collapsed = raw
        .trim()
        .trim_end_matches('.')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");

    let mut name = collapsed.as_str();
    for article in ["a ", "an ", "some ", "the "] {
        if let Some(rest) = strip_prefix_ignore_case(name, article) {
            name = rest;
            break;
        }
    }
    if let Some(rest) = strip_prefix_ignore_case(name, "pair of ") {
        name = rest;
    }
    name.to_string()
}

/// Removes `prefix` from the start of `text` if it matches, ignoring ASCII case.
fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        Some(&text[prefix.len()..])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "name": "Example",
        "events": [
            {"date":"2026-12-11T18:55:02Z","details":"After killing a K'ril Tsutsaroth, it dropped a garb of subjugation.","text":"I found a garb of subjugation","type":"rs_plog_item_drop"},
            {"date":"2026-12-11T18:55:02Z","details":"I killed 6 servants of the god Zamorak, all called K'ril Tsutsaroth. The gods have little imagination for names.","text":"I killed 6 K'ril Tsutsaroths.","type":"rs_plog_npc_kill_count"},
            {"date":"2026-12-11T18:39:11Z","details":"After killing a K'ril Tsutsaroth, it dropped some gloves of subjugation.","text":"I found some gloves of subjugation","type":"rs_plog_item_drop"},
            {"date":"2026-12-11T17:21:38Z","details":"I now have at least 50000000 experience points in the Strength skill.","text":"50000000XP in Strength","type":"rs_plog_xp_milestone"},
            {"date":"2026-12-11T17:13:24Z","details":"I killed  An ancient experimental dinosaur: a Rex Matriarch.","text":"I killed  a Rex Matriarch.","type":"rs_plog_npc_kill_count"},
            {"date":"2026-12-11T08:48:14Z","details":"After defeating the Arch-Glacor, I found a Glacor core","text":"I found a Glacor core","type":"rs_plog_item_found"},
            {"date":"2026-12-10T08:15:55Z","details":"I found a crystal triskelion fragment.","text":"I found a crystal triskelion fragment.","type":"rs_plog_item_found_nowhere"},
            {"date":"2026-12-12T07:04:40Z","details":"After killing a Raksha, the Shadow Colossus (subdued), it dropped a pair of fleeting boots.","text":"I found a pair of fleeting boots","type":"rs_plog_item_drop"},
            {"date":"2026-12-08T08:47:36Z","details":"While plundering the Pyramids, I looted the Sceptre of the Gods.","text":"I found the Sceptre of the Gods.","type":"rs_plog_item_found"},
            {"date":"2026-12-08T13:24:40Z","details":"I have completed a tetracompass.","text":"Completed a tetracompass.","type":"rs_plog_special_event"},
            {"date":"2026-12-02T13:36:39Z","details":"I have completed an elite treasure trail. I got a dragon mask out of it.","text":"Elite treasure trail completed.","type":"rs_plog_finished_trail"},
            {"date":"2026-12-02T13:36:38Z","details":"I have completed an elite treasure trail. I got a dragon mask out of it.","text":"Elite treasure trail completed.","type":"rs_plog_finished_trail"},
            {"date":"2026-12-02T13:35:54Z","details":"I have completed an elite treasure trail. I got a Shadow dye out of it.","text":"Elite treasure trail completed.","type":"rs_plog_finished_trail"},
            {"date":"2026-12-02T13:11:16Z","details":"I have completed a hard treasure trail. I got a Robin Hood hat out of it.","text":"Hard treasure trail completed.","type":"rs_plog_finished_trail"}
        ]
    }"#;

    fn sample_events() -> Vec<PlayerEvent> {
        serde_json::from_str::<PlayerEventsResponse>(SAMPLE)
            .unwrap()
            .events
    }

    fn event(event_type: &str, text: &str) -> PlayerEvent {
        PlayerEvent {
            event_type: event_type.to_string(),
            date: "2026-12-11T18:55:02Z".parse().unwrap(),
            text: text.to_string(),
            details: String::new(),
        }
    }

    #[test]
    fn deserialises_the_real_response_shape() {
        let response: PlayerEventsResponse = serde_json::from_str(SAMPLE).unwrap();

        assert_eq!(response.name, "Example");
        assert_eq!(response.events.len(), 14);
        assert_eq!(response.events[0].event_type, ITEM_DROP_TYPE);
        assert_eq!(
            response.events[0].date,
            "2026-12-11T18:55:02Z".parse::<DateTime<Utc>>().unwrap()
        );
    }

    #[test]
    fn only_drop_like_events_convert_to_drops() {
        let drops: Vec<DropEvent> = sample_events()
            .iter()
            .filter_map(PlayerEvent::as_drop)
            .collect();

        assert_eq!(drops.len(), 10);
    }

    #[test]
    fn strips_the_a_article() {
        let drop = sample_events()[0].as_drop().unwrap();

        assert_eq!(drop.kind, DropKind::Drop);
        assert_eq!(drop.item_name, "garb of subjugation");
        assert_eq!(
            drop.occurred_at,
            "2026-12-11T18:55:02Z".parse::<DateTime<Utc>>().unwrap()
        );
    }

    #[test]
    fn strips_the_some_article() {
        assert_eq!(
            sample_events()[2].as_drop().unwrap().item_name,
            "gloves of subjugation"
        );
    }

    #[test]
    fn strips_a_pair_of_after_the_article() {
        assert_eq!(
            sample_events()[7].as_drop().unwrap().item_name,
            "fleeting boots"
        );
    }

    #[test]
    fn strips_the_the_article_and_trailing_full_stop() {
        let drop = sample_events()[8].as_drop().unwrap();

        assert_eq!(drop.kind, DropKind::Found);
        assert_eq!(drop.item_name, "Sceptre of the Gods");
    }

    #[test]
    fn parses_an_item_found_after_defeating_a_boss() {
        let drop = sample_events()[5].as_drop().unwrap();

        assert_eq!(drop.kind, DropKind::Found);
        assert_eq!(drop.item_name, "Glacor core");
    }

    #[test]
    fn parses_an_item_found_nowhere() {
        let drop = sample_events()[6].as_drop().unwrap();

        assert_eq!(drop.kind, DropKind::FoundNowhere);
        assert_eq!(drop.item_name, "crystal triskelion fragment");
    }

    #[test]
    fn kill_count_milestone_and_special_events_are_not_drops() {
        let events = sample_events();

        assert!(events[1].as_drop().is_none());
        assert!(events[3].as_drop().is_none());
        assert!(events[4].as_drop().is_none());
        assert!(events[9].as_drop().is_none());
    }

    #[test]
    fn reads_the_treasure_trail_reward_from_details() {
        let drop = sample_events()[10].as_drop().unwrap();

        assert_eq!(drop.kind, DropKind::TreasureTrail);
        assert_eq!(drop.item_name, "dragon mask");
        assert_eq!(
            drop.occurred_at,
            "2026-12-02T13:36:39Z".parse::<DateTime<Utc>>().unwrap()
        );
    }

    #[test]
    fn reads_trail_rewards_from_elite_and_hard_trails() {
        let events = sample_events();

        assert_eq!(events[12].as_drop().unwrap().item_name, "Shadow dye");
        assert_eq!(events[13].as_drop().unwrap().item_name, "Robin Hood hat");
    }

    #[test]
    fn repeated_trail_rewards_stay_separate_drops() {
        let events = sample_events();
        let first = events[10].as_drop().unwrap();
        let second = events[11].as_drop().unwrap();

        assert_eq!(first.item_name, second.item_name);
        assert_ne!(first.occurred_at, second.occurred_at);
    }

    #[test]
    fn a_trail_without_a_reward_sentence_is_not_a_drop() {
        assert!(
            event("rs_plog_finished_trail", "Elite treasure trail completed.")
                .as_drop()
                .is_none()
        );
        assert!(
            event("rs_plog_finished_trail", "I found a pair of boots")
                .as_drop()
                .is_none()
        );
    }

    #[test]
    fn kind_round_trips_through_its_event_type() {
        for kind in [
            DropKind::Drop,
            DropKind::Found,
            DropKind::FoundNowhere,
            DropKind::TreasureTrail,
        ] {
            assert_eq!(DropKind::from_event_type(kind.event_type()), Some(kind));
        }
        assert_eq!(DropKind::from_event_type("rs_plog_quest"), None);
    }

    #[test]
    fn collapses_extra_whitespace() {
        let drop = event(ITEM_DROP_TYPE, "I found  a   Savage spear shaft")
            .as_drop()
            .unwrap();

        assert_eq!(drop.item_name, "Savage spear shaft");
    }

    #[test]
    fn rejects_text_that_is_not_in_the_found_form() {
        assert!(
            event(ITEM_DROP_TYPE, "Something unexpected")
                .as_drop()
                .is_none()
        );
        assert!(event(ITEM_FOUND_TYPE, "I found ").as_drop().is_none());
        assert!(
            event(ITEM_FOUND_NOWHERE_TYPE, "I found a.")
                .as_drop()
                .is_some()
        );
    }

    #[test]
    fn clean_item_name_makes_tile_names_comparable() {
        assert_eq!(clean_item_name("Fleeting boots"), "Fleeting boots");
        assert_eq!(
            clean_item_name("a pair of fleeting boots"),
            "fleeting boots"
        );
        assert_eq!(
            clean_item_name("A pair of Fleeting boots"),
            "Fleeting boots"
        );
        assert_eq!(
            clean_item_name("  The Sceptre of the Gods. "),
            "Sceptre of the Gods"
        );
    }
}
