# RuneBingo

A PvM bingo bot for Discord that uses the RuneScape 3 Platform API.

This README covers setup and the Discord commands the bot currently has.

## Commands

Every command except `/ping` works only inside a server, not in direct messages. Replies marked private are visible only to the person who ran the command.

Commands marked **Manage Server** need that Discord permission. Discord also lets a server restrict any command to certain roles or channels under Server Settings, Integrations.

### `/ping`

Replies "Pong!" in the channel. Use it to check that the bot is online.

### `/bingo create`

Creates a bingo on this server. Requires **Manage Server**. There are two ways to use it:

- **In one step.** Give `name`, `start`, `end`, `rows` and `columns`, and the bingo is created straight away. The fees are optional extras, and leaving them out means a free bingo.
- **With the guided wizard.** Leave out any of those five and a form opens instead. Whatever you did supply is already filled in. After you submit it, a private summary shows what the bot understood, with the dates as timestamps in your own timezone. The buttons are:
  - **Create** saves the bingo and announces it in the channel. It is disabled while something is wrong.
  - **Edit details** reopens the form with your answers.
  - **Set entry fees** opens a second form for the clan member fee and the guest fee. Leave a box empty for no fee.
  - **Cancel** discards everything.

  A mistake, such as a badly formed date, does not lose your other answers. The summary explains the problem, and **Edit details** reopens the form to fix it. A name that is already used is reported the same way. Nothing is saved until you press Create. The wizard ends after 10 idle minutes, or 14 minutes in total.

Options:

| Option | Meaning |
| --- | --- |
| `name` | 1 to 100 characters. Must be unique on this server, ignoring upper and lower case. The same name can be used on different servers. |
| `start` | First day, written `YYYY-MM-DD`, for example `2026-12-03`. |
| `end` | End day, written `YYYY-MM-DD`. |
| `rows` | Number of board rows. At least 1. |
| `columns` | Number of board columns. At least 1. |
| `member_fee` | Optional. Entry fee for clan members, such as `5m` or `500k`. Leave out for no fee. |
| `guest_fee` | Optional. Entry fee for everyone else, such as `5m` or `500k`. Leave out for no fee. |

How dates work:

- A bingo starts and ends at the RuneScape daily reset, which is **00:00 UTC**. Dates carry no time or timezone.
- The end date is **exclusive**. A bingo from `2026-12-03` to `2027-01-03` starts at 00:00 UTC on December 3 and ends at 00:00 UTC on January 3, so January 2 is its last full day.
- The start date cannot be before today in UTC. Starting today is allowed.
- The end must be after the start.

The reply shows the start and end as Discord timestamps, which each reader sees in their own timezone. Midnight UTC is the evening of the previous day in the Americas, so a bingo starting on "Dec 3" can display as Dec 2.

The board size cannot be changed after creation, and bingos cannot be edited or deleted from Discord. Boards need not be square, and no maximum size is enforced.

Fees are amounts of gold pieces. Write them in full (`5000000` or `5,000,000`) or with the usual suffixes, in either case: `K` for thousand, `M` for million and `B` for billion. Examples: `500k`, `50M`, `1.5m`, `2b`. A decimal point is only accepted with a suffix, and the result must be a whole number of gp, so `1.5k` is 1,500 but `1.2345k` is refused. Fees cannot be negative. The bot only records who has paid. It does not handle any gold itself.

When you give all five options, mistakes are reported in a private message, for example a badly formed date, an end before the start, or a name that is already used.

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

The reply shows the status, the start and end times, the board size and number of cells, how many players have signed up and how many of them have a RuneScape name linked, the number of teams, and how many tiles are placed out of the board's total cells. If the bingo has an entry fee, it also shows both fees, how many players have paid, and how much gold has been collected out of the total expected.

### `/bingo join`

Signs you up to a bingo and tries to link your RuneScape name. Anyone can use it, and the reply is private.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo to join. Suggestions from this server's bingos appear as you type. |
| `rsn` | Optional. Your RuneScape name. If you leave it out, your server name is tried instead: your nickname on this server, or else your Discord display name. |
| `clan_member` | Optional. Whether you are in the clan, which decides your entry fee. Defaults to no. An admin can correct it when they mark you as paid. |

How the name is chosen and checked:

- A typed `rsn` is always used as given. If it cannot be a RuneScape name, nothing is guessed in its place.
- Underscores count as spaces and extra spaces are removed. A name is 1 to 12 characters of letters, digits, spaces and hyphens.
- The name is looked up with the RuneScape API. It is linked **only if that player exists and has a visible Event Log**. A name that fails the check is never stored.
- The lookup can take a few seconds, so the bot shows "thinking" first.

What you see afterwards:

- **A green "You're in!"** when the name was found and linked. If your server name was used, the reply says so.
- **An orange warning** when you are signed up but no name was linked, because the player was not found, the name belongs to someone else in this bingo, the RuneScape API did not answer, or your server name cannot be a RuneScape name. The warning tells you to run `/bingo link` with your exact name, and reminds you that drops will not count until a name is linked. If the API was simply unavailable, it says that, and does not suggest your name was wrong.

Other rules:

- You can join each bingo once. Joining again tells you whether a name is linked.
- A bingo that has already ended cannot be joined.
- Drops are counted from the moment you join, not from the start of the bingo. They are counted whether or not your entry fee is marked as paid.
- If the bingo has an entry fee, the reply states the fee that applies to you. An admin marks you as paid once it has been received.
- You can only sign yourself up.

### `/bingo link`

Links your RuneScape name to a bingo you have joined, or replaces the name you linked before. Anyone who has joined can use it, and the reply is private.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo you joined. Suggestions appear as you type. |
| `name` | Your exact RuneScape name. |

The name is cleaned and checked the same way as in `/bingo join`, and is linked only if the player exists and has a visible Event Log. If the check fails, nothing is changed and your current name stays. Each name can be linked by one person per bingo, ignoring upper and lower case. The command fails with a message if you have not joined the bingo yet or it has ended.

If a name stops working, for example after a RuneScape name change, run `/bingo link` again with the new one. The RuneScape API does not report name changes, so the bot cannot tell on its own.

### `/payment`

Tracks who has paid the entry fee. These commands only record payments, and an unpaid player's drops still count. The commands require **Manage Server** by default and are hidden from everyone else. To let a role, such as a bingo admin role, use them without giving it Manage Server, allow `/payment` for that role under Server Settings, then Integrations. That setting covers all three subcommands together. Every reply is private.

The fee a player owes is the bingo's member fee if they joined as a clan member, and its guest fee otherwise.

#### `/payment verify`

Marks a player's entry fee as paid.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. Suggestions appear as you type. |
| `player` | The Discord user who paid. They must have joined the bingo. |
| `clan_member` | Optional. Corrects whether the player is a clan member, so the fee recorded is the one they owed. |

The bot records who marked the player as paid and when. Marking someone who is already paid changes nothing, and the reply says when they were first marked. This works on a bingo that has ended too.

#### `/payment unverify`

Clears a player's paid mark, for example after a mistake.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `player` | The Discord user to mark as unpaid. |

#### `/payment list`

Lists a bingo's players, ten to a page, with each player's mention, RuneScape name, rate, fee, and whether they have paid and when. Fees here use the compact form, such as `2M gp` or `1.5M gp`. An amount that does not show exactly in that form, such as 1,234,567, is written in full.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `show` | Optional. Choose Paid or Unpaid to show only those players. |

Use the Previous and Next buttons to change pages. Only the person who ran the command can press them, and they stop working after 5 idle minutes.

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
