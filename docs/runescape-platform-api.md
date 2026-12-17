# RuneScape Platform API reference

Working notes on the RuneScape Platform API, gathered on 2026-12-15 from https://developer.runescape.com/platform/. This is a summary, not the official documentation. Re-check the source pages before relying on a detail, especially anything marked as unclear. The API is new (docs launched 2026-11-04), so expect change; see https://developer.runescape.com/platform/changelog/2026.html.

Questions and announcements go to the "Platform API" section of the RuneScape Plugin Discord: https://rs.game/RS-Plugin-Discord

## Access and etiquette

- No registration, API key, OAuth or scopes are documented. Endpoints are public.
- Send a descriptive `User-Agent` that says what the application is and ideally how to contact the author. Browser-style agents and default library agents (`curl/x`, `Python-urllib/x`) are listed as bad examples. Jagex's good examples: `my-cool-third-party-project.example.com version 1.23.45` and `Hiscore Analyser (@JagexLykos on Discord)`.
- Rate limits exist on some systems but no numbers are published. Respect them and do not try to bypass them. Stricter limits on Player Data may be introduced later.
- Cache identical requests instead of repeating them in quick succession. No TTLs are prescribed.
- Do not scrape HTML pages. If the data you need is not in an API, ask in the Plugin Discord.

## Players

- A character is an individual player. A Jagex Account can hold several characters, and no API lists them.
- The display name is the only identifier. There is no unique character ID, and a rename breaks any stored link.
- Display names are 1 to 12 characters of letters, numbers, spaces and underscores. They are case-insensitive, and a space and an underscore are treated as the same character.

## Hiscores

Base URL: `https://secure.runescape.com/m=hiscore/`. Old School uses `m=hiscore_oldschool`, which we do not target. Other RuneScape instances replace `hiscore` in the path: `hiscore_ironman`, `hiscore_hardcore_ironman`, `hiscore_leagues`.

Index Lite: `GET https://secure.runescape.com/m=hiscore/index_lite.json?player=NAME`

- `name` (string): as supplied, so its case may differ from the real name.
- `skills` (array): `id` (0 is Overall), `name`, `rank` (-1 if unranked), `level`, `xp`. Overall's `level` and `xp` are totals. Hardcore Ironman instances may add a `death` object for dead players.
- `activities` (array): `id`, `name`, `rank` (-1 if unranked), `score`. For boss activities the score is the kill count.
- Activity `id` values are not stable because new activities are inserted in the middle. Always key on `name`.
- `-1` for `level`, `xp` or `score` in older records means no data. Before a November 2025 update, values were stored only for ranked players, so old records can have gaps.
- Only the top 2,000,000 players per table receive a rank.
- A missing player returns HTTP 404. Internal errors return HTTP 500.
- Updates appear within a couple of seconds of logout or world hop.
- The page does not list activity names, so discover them from a real response.

## Adventurer's Log

Base URL: `https://secure.runescape.com/m=adventurers-log/`. Main RuneScape only (not Leagues or Old School). Players are identified by display name in the path.

Errors are always JSON, for example HTTP 404 with `{"error":"PLAYER_NOT_FOUND"}`:

- `PLAYER_NOT_FOUND`: the player does not exist or is hidden from public view.
  Confirmed live on 2026-12-15: a nonexistent name returns HTTP 404 with exactly this JSON body. The bot treats only that body as "player not found", so a 404 from a wrong URL is still reported as an error.
- `PLAYER_NOT_MEMBER`: no longer returned since 2026-11-06.
- `NO_DATA_TYPES_SPECIFIED`: Player Data was called without any `include*` flag.
- `INTERNAL_ERROR`: server error.

### Player Events

`GET /api/v1/playerEvents/NAME`

- Returns the 20 most recent events, newest first. Responses are cached for up to 10 minutes.
- Response: `name` and `events[]`, where each event has `type`, `date` (ISO 8601), `text` and `details`. No event ID is listed.
- Recording requires the in-game setting Settings > Gameplay > Chat & Social > RuneMetrics Event Log. It is not retroactive.
- Since 2026-11-06 an active membership is no longer required. Free players get events logged while they were members.
- NPC kills and level-ups are batched, so 30 kills appear as one event.
- Event types relevant to drops and PvM:
  - `rs_plog_item_drop`: a specific rare drop.
  - `rs_plog_item_found`: an item from a loot chest or similar.
  - `rs_plog_item_found_nowhere`: an item not tied to a source.
  - `rs_plog_npc_kill_count`: one or more kills of an NPC.
  - `rs_plog_npc_defeat`: one or more kills of specific bosses.
  - `rs_plog_dungeons_boss_kills`, `rs_plog_champions_challenge`, `rs_plog_finished_trail`.
- Deprecated types: `rs_plog_levelup`, `rs_plog_npc_kill`, `rs_plog_pvp_kill`, `rs_plog_events`, `rs_plog_wof_drop`.
- The page does not say which items or NPCs are covered.

### Player Data

`GET /api/v1/playerData/NAME?includeSkills=true&includeQuests=true`

- At least one `include*` flag is required. Cached for up to 10 minutes.
- `skills` maps a skill name to `{ fine_xp, level }`. `fine_xp` is XP multiplied by 10.
- `quests` maps an internal quest ID to `{ title, difficulty, members, qp, eligible, status }`, where `status` is `NOT_STARTED`, `STARTED` or `COMPLETED`. `qp` and `qp_max` are quest points.
- No PvM data.

### Player Quests

`/api/v1/playerQuests` is mentioned but was not read. The changelog calls it short-lived and says Player Data replaces it.

## RuneMetrics

The `apps.runescape.com/runemetrics/...` endpoints were scheduled to go offline on 2026-11-10. Do not build against them. The migration guide is at https://developer.runescape.com/platform/modules/adventurers-log/migrating-from-runemetrics.html.

## Observed drop event text (from real responses, 2026-12-15)

- `text` is the reliable field. All three drop-like types use "I found {item}" with an article in front of the item: "a", "an", "some" or "the". `rs_plog_item_found_nowhere` adds a trailing full stop, and so did one `rs_plog_item_found` ("I found the Sceptre of the Gods.").
- Some items are phrased as "a pair of {item}", for example "a pair of fleeting boots" for the item Fleeting boots. Strip "pair of" as well as the article.
- `details` wording differs by type and is not parsed by the bot. Seen so far:
  - `rs_plog_item_drop`: "After killing a {npc}, it dropped {item}." The NPC may be a minion rather than the boss and may include a comma or a suffix such as "(subdued)".
  - `rs_plog_item_found`: "After defeating the {boss}, I found {item}", "After surviving {boss}'s lair, I found {item}" and "While plundering the Pyramids, I looted {item}.".
  - `rs_plog_item_found_nowhere`: identical to `text`.
- A drop shares its timestamp with the kill-count event for the same batch. Kill-count `text` can say "many" instead of a number, and can contain a double space.
- No quantities and no repeated items have been observed. How multiple identical drops in one batch appear is still unknown.
- `rs_plog_finished_trail` is the exception to "`text` is reliable": `text` is generic ("Elite treasure trail completed.") and the reward is only in `details`: "I have completed an elite treasure trail. I got a dragon mask out of it." Seen for elite and hard trails.
- Repeats of the same item arrive as separate events with different timestamps, seconds to about a minute apart (three crystal triskelion fragments, two dragon masks one second apart). A count has not been seen.
- Item and event verbs in `details` vary ("I found", "I looted", "I won", "I got"), another reason the bot reads `text` where it can.

## PvM strength data (checked 2026-12-17)

- The Platform API has no boss kill count endpoint and nothing for combat mastery. The documented modules are Adventurer's Log (Player Data, Player Events) and Hiscores (Instances, Index Lite). Player Data only supports skills and quests.
- A live Index Lite response from the main hiscores listed 32 activities and no boss kill counts. They were minigames, Dominion Tower, Conquest, RuneScore and clue scroll counts by tier. This contradicts the note above that boss activities carry a kill count, so do not rely on that.
- Skill levels are available, including the combat skills (Attack, Strength, Defence, Hitpoints, Ranged, Prayer, Magic, Summoning, Necromancy), plus Slayer, Invention and Dungeoneering.
- Kill counts only appear as Player Events (`rs_plog_npc_kill_count`) in the latest 20 events, so they are partial and batched.
- Combat mastery would need a source Jagex has not published. Do not scrape HTML pages.

## Unclear or untested

- The migration guide says Adventurer's Log privacy options are not enforced by the new API, while the Player Events page says hidden players return `PLAYER_NOT_FOUND`. Test against a real account.
- Actual rate-limit behaviour and the response to being throttled.
- Which items and NPCs produce Player Events, and whether events carry any stable identifier.

## Implications for drop-tile bingo

- Player Events is the only source of drops. It exposes just the 20 latest events per player, cached for up to 10 minutes, so polling must be frequent enough that a burst of activity cannot push events out of the window unseen.
- With no event ID, de-duplicate on a composite such as `(type, date, text)` and treat batching as a possible source of coarse counts.
- Every participant needs the in-game RuneMetrics Event Log setting enabled, or their feed will be empty or `PLAYER_NOT_FOUND`. The bot should tell players this when they sign up.
- Matching a drop to a tile means parsing the human-readable `text` or `details`, since there is no structured item field.
- Hiscores kill counts are a more reliable cross-check where a tile is tied to a boss.
