# RuneBingo

Discord bot, written in Rust, for managing RuneScape 3 PvM bingo events. It talks to the RS3 Platform API (https://developer.runescape.com/platform/).

## Tech stack
- Discord: `serenity` (gateway and HTTP) with `poise` (slash-command framework).
- Runtime: `tokio` with the `full` feature set.
- HTTP and JSON: `reqwest` (json feature), `serde`, `serde_json`.
- Database: PostgreSQL in Docker (`docker-compose.yml`), accessed through `sqlx` with SQL migrations in `migrations/`.
- Support crates: `dotenvy`, `tracing`, `tracing-subscriber`, `anyhow`.

## Layout
- `src/main.rs`: startup, config, DB connection, migrations, bot launch.
- `src/config.rs`: environment variable loading.
- `src/state.rs`: shared `Data` struct (DB pool and `reqwest::Client`) passed to every command.
- `src/commands/`: slash commands.
- `src/runescape/`: Platform API client. It builds its own `reqwest::Client` with the project `User-Agent` set; never create a separate client for RuneScape requests.
- `docs/runescape-platform-api.md`: notes on the Platform API (endpoints, limits, caveats). Read it before writing API code.
- `src/wiki/`: RuneScape Wiki importer, run with `cargo run -- import-wiki-items`. It reads the wiki's MediaWiki API (never HTML) and generates `seeds/wiki_items.sql`; it never touches the database. Its configuration (manual boss groupings, exclusions, `api_name` spellings) is at the top of `src/wiki/import.rs`.
- `src/poller/`: the drop poller, started from `main.rs`. Decisions are pure functions (`schedule.rs`, `limiter.rs`, `decide.rs`) and all I/O goes through the `EventSource` and `PollStore` traits, implemented for Jagex and Postgres in `live.rs`. Poller tests use in-memory fakes and an explicit `now`, never the database or the network.
- `src/scoring/`: scoring as pure functions over a `ScoringInput` loaded by `db::scoring::load`. Every completed tile is worth 1 point; `tiles.points` is not used. Rulesets (`scoring/rulesets.rs`) are per-bingo, combinable, stored as a kind plus JSON settings in `pvm_bingo.bingo_rulesets`, and hook into fixed steps: the items each tile counts (`PetsOnlyOnPetTiles`, applied by `Board::exclude_pets` when `db::scoring::load` builds the board, with pets read from the `Boss pets` set), drop assignment (`DropCountedOnlyOnce`) and bonus awards (row, column, blackout). Add a ruleset as a new enum variant handled in the step it changes. Automatic claims (`scoring/claims.rs`) are made by the poller and stored in `pvm_bingo.drop_claims`; a claim never changes.
- `src/payout/`: payout styles as pure functions: the pot (expected fees plus donations), gold shares by place with ties sharing the places they cover, lottery tickets and the weighted draw (`lottery.rs`, randomness passed in). The style is stored in `pvm_bingo.bingo_rulesets` as a `payout_` kind (at most one per bingo, kept out of `db::rulesets::list`), item prizes in `pvm_bingo.special_payouts`, and a lottery's winners on `bingos`; `db::payouts` reads and writes them.
- `src/render/`: board pictures. A pure pipeline: `view.rs` (what each cell says and its default icons), `layout.rs` and `icon_layout.rs` (exact positions; text measured by `text.rs` against the embedded fonts), `svg.rs` (an SVG document whose images are only `icon:<n>` references), then `raster.rs` draws it with resvg. Only the fonts in `assets/fonts` are used, never system fonts, and the image resolver never reads files or URLs. Looks come from `theme.rs`: a few presets plus per-server settings stored as JSON in `pvm_bingo.themes` (`bingos.theme_id`, none means classic), resolved and checked by `resolve`; colours pass `is_color` before reaching the SVG. `service.rs` holds the `BoardRenderer` in `Data`; drawing runs in `spawn_blocking` behind a semaphore. Commands attach pictures through `commands/board/picture.rs` and fall back to text when drawing fails.
- `src/icons/`: item icons from the RuneScape Wiki, cached on disk (`ICON_CACHE_DIR`), refreshed after three weeks. Fetch decisions and the `fetch` round are pure over the `IconSource` and `IconStore` traits and tested with fakes; `live.rs` implements them for `WikiClient` and runs the daily warm-up. Renders never fetch: they wait up to 5 seconds and draw placeholders.
- `src/assets/`: images uploaded with `/tile art`. `prepare_image` (checks, shrinks to 4096 px, picks PNG or JPEG) and `check_quota` are pure and tested; `store.rs` keeps files on disk under `UPLOAD_DIR` with names it makes itself, and `db::assets` records them (the database never holds image bytes). Tile art (`db::tile_art::ArtPiece`) names a wiki icon or an uploaded image; pictures read uploads through `commands/board/picture.rs` and hand them to the renderer.
- `src/db/`: query functions.
- `migrations/`: sqlx SQL migrations.

## Commands
- `docker compose up -d`: start Postgres.
- `cargo build`, `cargo run`, `cargo test`.
- `cargo clippy` and `cargo fmt`: run before finishing a change.
- `sqlx migrate add <name>`: create a migration.

## Conventions
- Comments: docblocks (`///`) on structs, enums, traits and functions only. No inline, block or section comments, TODOs or "why" notes. Docblocks must say something the signature doesn't.
- Imports: use absolute `crate::` paths (`use crate::db::status::Status;`), not relative `super::` or `self::` paths. The one exception is `use super::*;` inside a `#[cfg(test)]` module, which reaches the code under test.
- Shared types, such as enums used by more than one layer, live in their own module and are imported from there. Do not re-export them from another module with `pub use`.
- Return `anyhow::Result` in application code. Avoid `unwrap()` and `expect()` outside tests and startup.
- Bingo management commands are gated with `check = "crate::commands::access::bingo_admin"` (Manage Server, Administrator, or a role named `bingo_admin`). Never combine it with `required_permissions` or `default_member_permissions`, which would hide the command from role holders. Poise runs a parent command's check for its subcommands, so put it on the highest command whose subcommands are all admin-only (`/payment`); for mixed groups such as `/bingo` and `/itemset`, put it on each admin subcommand.
- Secrets live in `.env`, which is git-ignored. Keep `.env.example` up to date.
- Slash commands live in two lists in `src/commands/mod.rs`: `released()` is registered globally, `in_testing()` only on the `DEV_GUILD_ID` server (and listed by `/help` only there). New commands start in `in_testing()`; move one to `released()` to ship it. A new subcommand of a released group goes under `/beta` (`src/commands/beta.rs`, created when needed and deleted once empty), in the nested group named after its real group (`/beta bingo archive` was the future `/bingo archive`), and ships by moving it into the real group's `subcommands` list. Confirmation buttons use `commands::confirm::confirm`.
- Discord IDs are stored as `bigint`.
- The database is `rune_bingo`. Each content type gets its own Postgres schema; PvM bingo tables live in `pvm_bingo` and must be schema-qualified (`pvm_bingo.bingo_participants`). Add a new schema, not new tables in `public`, if other content types are added later.
- Migrations run automatically at bot startup and are embedded with `sqlx::migrate!`.
- Postgres is published on `127.0.0.1:${POSTGRES_PORT}` (default 5434) because 5432/5433 are commonly taken by other local projects.
- The bingo data model is defined by the existing migrations in `migrations/`. Ask before creating any new table.
- `items.name` is the wiki's name, cleaned with `clean_item_name`. `items.api_name` holds the Adventurer's Log spelling only where it differs (for example "Devourer's armguard" for "Devourer's Guard"); item lookups match either, preferring `name`.
