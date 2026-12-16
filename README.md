# RuneBingo

A PvM bingo bot for Discord that uses the RuneScape 3 Platform API.

This README covers setup and the Discord commands the bot currently has.

## Commands

Every command except `/ping` works only inside a server, not in direct messages. Replies marked private are visible only to the person who ran the command.

Commands marked **Manage Server** need that Discord permission. Discord also lets a server restrict any command to certain roles or channels under Server Settings, Integrations.

### `/ping`

Replies "Pong!" in the channel. Use it to check that the bot is online.

### `/bingo create`

Creates a bingo on this server. Requires **Manage Server**.

| Option | Meaning |
| --- | --- |
| `name` | 1 to 100 characters. Must be unique on this server, ignoring upper and lower case. The same name can be used on different servers. |
| `start` | First day, written `YYYY-MM-DD`, for example `2026-12-03`. |
| `end` | End day, written `YYYY-MM-DD`. |
| `rows` | Number of board rows. At least 1. |
| `columns` | Number of board columns. At least 1. |

How dates work:

- A bingo starts and ends at the RuneScape daily reset, which is **00:00 UTC**. Dates carry no time or timezone.
- The end date is **exclusive**. A bingo from `2026-12-03` to `2027-01-03` starts at 00:00 UTC on December 3 and ends at 00:00 UTC on January 3, so January 2 is its last full day.
- The start date cannot be before today in UTC. Starting today is allowed.
- The end must be after the start.

The reply shows the start and end as Discord timestamps, which each reader sees in their own timezone. Midnight UTC is the evening of the previous day in the Americas, so a bingo starting on "Dec 3" can display as Dec 2.

The board size cannot be changed after creation, and bingos cannot be edited or deleted from Discord. Boards need not be square, and no maximum size is enforced.

Mistakes are reported in a private message, for example a badly formed date, an end before the start, or a name that is already used.

### `/bingo list`

Lists this server's bingos, ten to a page. Anyone can use it, and the reply is private.

| Option | Meaning |
| --- | --- |
| `status` | Optional. Choose Running, Upcoming or Ended to show only those bingos. |

Each line shows the bingo's name, its status, its start and end dates, and its board size as rows x columns, for example `3x5`.

- **Running** means the current time is from the start up to, but not including, the end.
- **Upcoming** means it has not started yet.
- **Ended** means the end time has passed.

The order is running bingos first, then upcoming ones with the soonest first, then ended ones with the most recent first. Dates are Discord timestamps, so each reader sees them in their own timezone. Use the Previous and Next buttons to change pages. Only the person who ran the command can press them, and they stop working after 5 idle minutes.

### `/bingo info`

Shows the details of one bingo on this server. Anyone can use it, and the reply is private.

| Option | Meaning |
| --- | --- |
| `name` | The bingo to show. Suggestions from this server's bingos appear as you type. Ignores case. |

The reply shows the status, the start and end times, the board size and number of cells, how many players have signed up and how many of them have a RuneScape name linked, the number of teams, and how many tiles are placed out of the board's total cells.

### `/itemset list`

Lists the shared item sets, ten to a page, with each set's name and number of items. Anyone can use it, and the reply is private.

| Option | Meaning |
| --- | --- |
| `search` | Optional. Only sets whose name contains this text are listed. Ignores case. |

Use the Previous and Next buttons to change pages. Only the person who ran the command can press them, and they stop working after 5 idle minutes.

### `/itemset show`

Shows the items inside one set, fifteen to a page, with the same Previous and Next buttons. Anyone can use it, and the reply is private.

| Option | Meaning |
| --- | --- |
| `name` | The set to show. Suggestions appear as you type. Ignores case. |

### `/itemset build`

Creates a new item set by picking items. Requires **Manage Server**.

| Option | Meaning |
| --- | --- |
| `name` | 1 to 100 characters. Must not match an existing set, ignoring case. |

Item sets are shared by every server, so a name can only exist once. A set is a named group of items, such as "GWD1 hilts" or the drops of one boss.

The command opens a private message that lists what you have picked so far, with these controls:

- **The item menu** shows 25 items at a time. Tick an item to add it to the set and untick it to remove it. Picks carry across pages and searches.
- **Previous and Next** move through the list.
- **Search** opens a one-box form that narrows the list to items whose name contains your text. Leave the box empty to see everything again. Searching only filters the list, and you cannot type in new items.
- **Review selection** switches the menu to the items you have picked, so you can untick any you no longer want. **Back to all items** returns to the full list.
- **Save set** creates the set with the picked items. It is disabled until you pick at least one.
- **Cancel** discards the draft.

Nothing is stored until you press Save. If the builder is idle for 10 minutes, or the bot restarts, the draft is lost.

Only items already stored in the bot's database can be picked, so the menu is empty until items exist.

Sets cannot be renamed, edited or deleted from Discord. To change a set, build a new one under a new name.

## Setup

You need Rust (a recent stable toolchain), Docker, and a Discord application with a bot token.

1. Copy `.env.example` to `.env` and fill it in:

   | Variable | Meaning |
   | --- | --- |
   | `POSTGRES_USER`, `POSTGRES_PASSWORD`, `POSTGRES_DB`, `POSTGRES_PORT` | Used by `docker-compose.yml` to create the database. Replace `change-me` with a long random password. |
   | `DATABASE_URL` | How the bot connects. The user, password, port and database name must match the values above. |
   | `DISCORD_TOKEN` | The bot token from the Discord Developer Portal. |
   | `DEV_GUILD_ID` | Optional. A server ID for development. See below. |

   `.env` is git-ignored. Never commit it.

2. Start Postgres with `docker compose up -d`.
3. In the Developer Portal, open your application, then OAuth2, then URL Generator. Tick the scopes `bot` and `applications.commands`, open the generated link and add the bot to your server.
4. Run `cargo run`. The bot applies any pending database migrations, logs in, and registers its commands.

### Development server and command registration

Slash commands can be registered in two ways:

- **With `DEV_GUILD_ID` set**, the commands are registered only on that one server. They appear within seconds, which is what you want while developing. To get the ID, turn on Developer Mode in Discord's advanced settings, then copy the server ID from the server's menu.
- **Without it**, the commands are registered globally, on every server the bot is in. Discord can take up to an hour to show global commands.

Leave `DEV_GUILD_ID` blank in production.

## Development

```
cargo build
cargo test
cargo clippy
cargo fmt
```

Tests that use the database create a temporary database for each test, using the `DATABASE_URL` from `.env`, so Postgres must be running.

More detail:

- `CLAUDE.md` describes the code layout and conventions.
- `docs/runescape-platform-api.md` has notes on the RuneScape Platform API.

## License

MIT. See `LICENSE`.
