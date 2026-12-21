# RuneBingo

A PvM bingo bot for Discord that uses the RuneScape 3 Platform API.

This README covers setup and the Discord commands the bot currently has.

## Commands

Every command except `/ping` works only inside a server, not in direct messages. Replies marked private are visible only to the person who ran the command.

Commands marked **Bingo admin** are for people with the **Manage Server** permission or a server role named `bingo_admin` (upper and lower case do not matter). To let a non-admin player run a bingo, create a role with that name and give it to them; it needs no other permissions. Anyone else who tries one of these commands gets a private message saying what is required. Discord also lets a server restrict any command to certain roles or channels under Server Settings, Integrations, but that is not needed for this.

### `/ping`

Replies "Pong!" in the channel. Use it to check that the bot is online.

### `/help`

Explains how to use the bot, in private pages with **Previous** and **Next** buttons: what the bot does, the steps for running a bingo, the steps for taking part, how scoring works, and a list of every command.

| Option | Meaning |
| --- | --- |
| `topic` | Optional. **How to use the bot** (the default) or **Board JSON format**, which explains the JSON that `/board create` accepts. |

Every command group also has its own help: `/bingo help`, `/board help`, `/tile help`, `/team help`, `/payment help`, `/itemset help` and `/drop help`. Each starts with an overview of that area, then explains every subcommand, says whether it is for everyone or for bingo admins, and lists its options. The details come from the commands' own definitions, so they stay in step with the bot. `/payment help` is for bingo admins, like the rest of `/payment`.

### `/bingo create`

Creates a bingo on this server. **Bingo admin** only. There are two ways to use it:

- **In one step.** Give `name`, `start`, `end`, `rows` and `columns`, and the bingo is created straight away. The fees and the team size are optional extras. Leaving the fees out means a free bingo, and leaving the team size out means teams have no limit.
- **With the guided wizard.** Leave out any of those five and a form opens instead. Whatever you did supply is already filled in. After you submit it, a private summary shows what the bot understood, with the dates as timestamps in your own timezone. The buttons are:
  - **Create** saves the bingo and announces it in the channel. It is disabled while something is wrong.
  - **Edit details** reopens the form with your answers.
  - **Fees and team size** opens a second form for the clan member fee, the guest fee and the team size. Leave a fee box empty for no fee, and the team size box empty for no limit.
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
| `team_size` | Optional. The most players a team may hold, at least 1. Leave out for no limit. It can be changed later with `/team size`. |

How dates work:

- A bingo starts and ends at the RuneScape daily reset, which is **00:00 UTC**. Dates carry no time or timezone.
- The end date is **exclusive**. A bingo from `2026-12-03` to `2027-01-03` starts at 00:00 UTC on December 3 and ends at 00:00 UTC on January 3, so January 2 is its last full day.
- The start date cannot be before today in UTC. Starting today is allowed.
- The end must be after the start.

The reply shows the start and end as Discord timestamps, which each reader sees in their own timezone. Midnight UTC is the evening of the previous day in the Americas, so a bingo starting on "Dec 3" can display as Dec 2.

The board size can be changed with `/board resize` (in testing) until the bingo starts or anyone signs up, and bingos cannot be deleted from Discord. An end date can be moved later with `/bingo extend`, and an ended bingo can be put away with `/bingo archive` (both in testing). Boards need not be square, and no maximum size is enforced.

Fees are amounts of gold pieces. Write them in full (`5000000` or `5,000,000`) or with the usual suffixes, in either case: `K` for thousand, `M` for million and `B` for billion. Examples: `500k`, `50M`, `1.5m`, `2b`. A decimal point is only accepted with a suffix, and the result must be a whole number of gp, so `1.5k` is 1,500 but `1.2345k` is refused. Fees cannot be negative. The bot only records who has paid. It does not handle any gold itself.

When you give all five options, mistakes are reported in a private message, for example a badly formed date, an end before the start, or a name that is already used.

### `/bingo list`

Lists this server's bingos, ten to a page. Anyone can use it, and the reply is private.

| Option | Meaning |
| --- | --- |
| `status` | Optional. Choose Running, Upcoming or Ended to show only those bingos, or Archived to show archived ones. |

Each line shows the bingo's name, its status, its start and end dates, and its board size as rows x columns, for example `3x5`.

- **Running** means the current time is from the start up to, but not including, the end.
- **Upcoming** means it has not started yet.
- **Ended** means the end time has passed.
- **Archived** bingos have been put away with `/bingo archive`. They only appear when you choose Archived.

The order is running bingos first, then upcoming ones with the soonest first, then ended ones with the most recent first. Dates are Discord timestamps, so each reader sees them in their own timezone. Use the Previous and Next buttons to change pages. Only the person who ran the command can press them, and they stop working after 5 idle minutes.

### `/bingo info`

Shows the details of one bingo on this server. Anyone can use it, and the reply is private.

| Option | Meaning |
| --- | --- |
| `name` | The bingo to show. Suggestions from this server's bingos appear as you type. Ignores case. |

The reply shows the status, the start and end times, the board size and number of cells, how many players have signed up and how many of them have a RuneScape name linked, the number of teams with the team size if one is set, how many tiles are placed out of the board's total cells, and the scoring rulesets switched on (see `/bingo ruleset`). If the bingo has an entry fee, it also shows both fees, how many players have paid, and how much gold has been collected out of the total expected. Removed players are left out of the player count and the expected total, but if they are still marked as paid they count in the paid players and the collected total until an admin clears the mark with `/payment unverify`. This means the paid count can exceed the player count. If the bingo has donations, a separate line shows the donations total and the total of fees plus donations.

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
- A player removed by an admin cannot join again unless an admin restores them with `/bingo restore`.
- Drops are counted from the moment you join, not from the start of the bingo. They are counted whether or not your entry fee is marked as paid.
- If the bingo has an entry fee, the reply states the fee that applies to you. An admin marks you as paid once it has been received.
- You can only sign yourself up.

### `/bingo link`

Links your RuneScape name to a bingo you have joined, or asks to change the name you linked before. Anyone who has joined can use it, and the reply is private.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo you joined. Suggestions appear as you type. |
| `name` | Your exact RuneScape name. |

The name is cleaned and checked the same way as in `/bingo join`, and is accepted only if the player exists and has a visible Event Log. If the check fails, nothing is changed and your current name stays. Each name can be linked by one person per bingo, ignoring upper and lower case. The command fails with a message if you have not joined the bingo yet, it has ended, or you were removed from it.

**The first time**, a name that passes the check is linked straight away.

**Changing a name that is already linked** needs a bingo admin's approval. If a name stops working, for example after a RuneScape name change, run `/bingo link` with the new one. It is checked the same way and refused straight away if the player is not found or another player has it, and otherwise the reply says your request is waiting. Your current name stays linked until an admin approves. You can have one open request at a time, and running `/bingo link` again replaces it. Asking for the name you already have changes nothing. You are not notified of the decision, but running `/bingo join` for the same bingo shows the name that is linked. The RuneScape API does not report name changes, so the bot cannot tell on its own.

### `/bingo relink`

Reviews requests to change a linked name. **Bingo admin** only, and every reply is private. Players are not notified of your decision, so tell them yourself.

#### `/bingo relink list`

Lists the requests waiting for a decision, oldest first, 10 per page. Each line shows the player, the old and new name and when it was requested. Requests from removed players are left out.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. Suggestions appear as you type. |

#### `/bingo relink approve`

Approves a player's request. The new name is checked with the RuneScape API again, since it may have changed since the request. If the player cannot be found or the API does not answer, nothing changes and the request stays open. If someone else has linked the name in the meantime, nothing changes either, and the reply tells you to deny the request.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `player` | The Discord user whose request to approve. |

#### `/bingo relink deny`

Denies a player's request. Their current name stays linked and they can ask again.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `player` | The Discord user whose request to deny. |

### `/bingo remove`

Removes a player from a bingo. **Bingo admin** only. The reply is private.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. Suggestions appear as you type. |
| `player` | The Discord user to remove. They must have joined the bingo. |
| `delete_drops` | Optional, defaults to no. Set it to yes to also delete the drops recorded for them. If they have any, you are asked to confirm first. |

What removal does:

- **Without `delete_drops`**, the drops recorded for the player so far **still count**. Drops after the moment of removal are never counted, and their activity is no longer checked.
- **With `delete_drops`**, their recorded drops are **deleted for good**, and there is no way to undo it. Because of that, the bot first shows how many drops would go and asks you to press **Delete and remove** or **Cancel**. Cancelling, or not answering for two minutes, leaves everything unchanged. Nothing else changes for other players. If they have no recorded drops there is nothing to confirm and the removal happens straight away.
- The player cannot join the bingo again or change their name until an admin runs `/bingo restore`. The bot records who removed them and when.
- Their RuneScape name becomes free for someone else in the same bingo to link.
- They no longer appear in the player and payment counts shown by `/bingo info`.
- If they had been marked as paid, the mark stays and the reply reminds you. Refund them if that is right, then clear the mark with `/payment unverify`; some removals, such as for breaking the rules, are not refunded. Money from removed players who are still marked as paid stays in the collected total shown by `/bingo info`. `/payment list` still shows removed players, marked **Removed**, so money they paid does not disappear from view.
- Removing someone who is already removed changes nothing, except that `delete_drops` still deletes their drops. This works on a bingo that has already ended.

### `/bingo restore`

Lets a removed player take part again. **Bingo admin** only. The reply is private.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. Suggestions appear as you type. |
| `player` | The Discord user to restore. They must have joined the bingo and been removed. |

What restoring does:

- The player is active again and can use `/bingo link`. Counting restarts from the moment you run it: drops made while they were removed are **not** counted, and drops from now on are.
- Drops recorded before the removal are kept, unless they were deleted when the player was removed. Their payment record is untouched.
- Their RuneScape name stays linked. If someone else linked it while they were removed, it is unlinked from the restored player and the reply tells you they must run `/bingo link` again.
- A player can be removed and restored any number of times. Restoring someone who is not removed changes nothing.

### `/bingo extend` (in testing)

Pushes a bingo's end out to a later day. **Bingo admin** only. While in testing it is `/beta bingo extend` on the development server.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. Suggestions appear as you type. |
| `end` | The new end day, as `YYYY-MM-DD`. Like `/bingo create`, it means 00:00 UTC, so the bingo ends at the start of that day. |

The rules:

- Only an upcoming or running bingo can be extended. Once a bingo has ended it cannot be, because drops made after the end were never read and the Adventurer's Log only keeps a player's last 20 entries.
- The new end must be later than the current end. An end can only move later, never earlier.
- Drops keep counting until the new end, and the day the bingo can be archived moves with it.

The new end is posted in the channel, so players see it. Mistakes, such as a date that is not later, are replied privately.

### `/bingo archive` (in testing)

Archives a bingo that has ended. **Bingo admin** only. While in testing it is `/beta bingo archive` on the development server.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. Suggestions appear as you type. |

The rules:

- A bingo can be archived from **10 days after it ends**, which leaves time for the last polls, claims, disputes and payouts. Before then the reply says when it becomes possible.
- The bot asks you to confirm with a button. Cancelling, or two minutes without an answer, archives nothing.
- Archiving cannot be undone.

What archiving does:

- The bingo leaves `/bingo list`, autocomplete, and every command that takes a bingo name.
- Its name becomes free, so a new bingo can use it.
- Nothing is deleted. Its board, drops, teams, payments and donations stay stored, and `/bingo list status:Archived` still lists it.

### `/bingo leaderboard`

Posts the teams of a bingo in rank order in the channel. Each line gives the rank, team, points, tiles done out of the board's tiles, and when the team reached its score. Teams with the same points are ordered by who reached that score first, and teams still level share a rank, marked with `=`. See [Scoring](#scoring).

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |

### `/bingo drops`

Lists the drops recorded in a bingo, newest first, ten to a page. Each line gives when the drop happened, the item, the player, and which cells it counted for. It can also say **no tile** (it fits none), **not on a team** (the player has no team, so it scores for nobody) or **banked** (it fits more than one tile and is waiting for `/drop claim`). A drop an admin added with `/drop add` ends with **added by** and the admin, and drops removed with `/drop remove` are not listed. The reply is private.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `player` | Optional. The Discord user whose drops to show. |
| `team` | Optional. The team whose drops to show. Give a `player` or a `team`, not both. With neither, you see your own drops. |

### `/bingo ruleset`

Rulesets change how a bingo is scored. Any number can be switched on together, at most one of each kind. They can only change **before the bingo starts**; once it starts they are locked. `/bingo ruleset list` is open to everyone and `add` and `remove` are **Bingo admin** only. Every reply is private. `/bingo info` lists a bingo's rulesets too.

| Ruleset | What it does |
| --- | --- |
| **Row bonus** | Bonus points for each row whose tiles are all done. Empty cells do not count against a row, but a row needs at least one tile. |
| **Column bonus** | The same for each column. |
| **Blackout bonus** | Bonus points for finishing every tile on the board. |
| **Drop counted only once** | A drop that fits more than one tile counts for only one of them. See [`/drop claim`](#drop-claim). |
| **Pets only on pet tiles** | A boss pet counts only toward a tile asking for that pet, or for a set made only of pets such as `Boss pets`. It no longer counts toward its boss's drop set, so "3 drops from Telos drops" means 3 uniques. A different-items tile asking for a whole boss set asks for every item but the pet. Pets are the items in the `Boss pets` set. |

#### `/bingo ruleset add`

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. It must not have started. |
| `ruleset` | The ruleset to switch on. |
| `points` | Optional, bonuses only. The bonus points, 1 to 100000. Default 1. Giving points to **Drop counted only once** or **Pets only on pet tiles** is refused. |

Adding a ruleset that is already on replaces its points.

#### `/bingo ruleset remove`

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. It must not have started. |
| `ruleset` | The ruleset to switch off. |

#### `/bingo ruleset list`

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |

### `/drop claim`

Only for bingos with the **Drop counted only once** ruleset. A drop that fits more than one tile on the board (for example an Armadyl hilt on both a `GWD1 Hilts` tile and an `Armadyl drops` tile) is **banked**: it counts for nothing until it is claimed for one of those tiles. A claim can never be changed. The reply is private.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `drop` | The banked drop. Suggestions list your banked drops, oldest first. |
| `tile` | The tile it should count for. Suggestions list the tiles that drop fits. |
| `player` | Optional, **Bingo admin** only. Claim one of this player's drops for them, for example when they are not in Discord. |

The bot also claims drops by itself:

- After every poll that records drops, a banked drop that can still move its team forward on **only one** of its tiles is claimed for that tile. A tile that is already done, or a different-items tile that already has that item, does not count as moving forward.
- When the bingo ends, once every player has had their final poll (or 20 minutes after the end, whichever comes first), every drop still banked is claimed: first for a tile it would finish, otherwise for the unfinished tile closest to done. Claiming by hand closes at that point.

### `/drop add` (in testing)

Records drops for a player by hand, for drops the Adventurer's Log missed. **Bingo admin** only, and the reply is private. While in testing it is `/beta drop add` on the development server.

The Adventurer's Log only lists some drops, and a hidden profile or an outage can miss others. A drop added by hand counts exactly like one the bot found, for the team the player is on.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. Suggestions appear as you type. |
| `player` | The Discord user who got the drop. They must have joined the bingo. |
| `item` | The item. Suggestions appear as you type. |
| `count` | Optional. How many of the item, 1 to 1000. Default 1. |
| `when` | Optional. When it dropped, as `YYYY-MM-DD HH:MM` in UTC, such as `2026-12-05 18:30`. Default now. |

The rules:

- The time cannot be in the future, and it must fall while the player's drops count: from when they joined (or the bingo started, if later) to the end of the bingo, or their removal if that came first. A drop outside that period would never score, so it is refused.
- The bot shows which cells the drop fits, or warns that it fits none, and asks you to confirm. Cancelling, or two minutes without an answer, adds nothing.
- `/bingo drops` marks each drop added this way with the admin who added it.

### `/drop remove` (in testing)

Removes a player's recorded drops, such as a drop matched to the wrong item or added by mistake. **Bingo admin** only, and the reply is private. While in testing it is `/beta drop remove` on the development server.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. Suggestions appear as you type. |
| `player` | The Discord user whose drops to remove. |
| `item` | Optional. Only list drops of this item. |

The bot lists the player's 25 most recent drops (or only those of `item`) in a menu, each with its time and whether the bot found it or an admin added it. Pick one or more, then confirm.

What removing does:

- The drops stop counting straight away, for tiles, points and claims.
- They stay stored, so nothing is lost, and the bot will not record the same drop again from the Adventurer's Log.
### `/payment`

Tracks who has paid the entry fee, and records donations. These commands only record payments, and an unpaid player's drops still count. **Bingo admin** only, and every reply is private.

The fee a player owes is the bingo's member fee if they joined as a clan member, and its guest fee otherwise.

#### `/payment verify`

Marks a player's entry fee as paid.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. Suggestions appear as you type. |
| `player` | The Discord user who paid. They must have joined the bingo. |
| `clan_member` | Optional. Corrects whether the player is a clan member, so the fee recorded is the one they owed. |

The bot records who marked the player as paid and when. Marking someone who is already paid changes nothing, and the reply says when they were first marked. This works on a bingo that has ended too. Removed players can be marked as paid too, since a removal does not always come with a refund.

#### `/payment unverify`

Clears a player's paid mark, for example after a mistake.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `player` | The Discord user to mark as unpaid. |

#### `/payment donation`

Records a donation to the bingo's pool, on top of entry fees.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. Suggestions appear as you type. |
| `amount` | The gold given, such as `5m` or `250k`. It must be more than zero. |
| `donor` | Optional. The Discord user who donated. Leave it out for an anonymous donation. |

The donor does not need to have joined the bingo, and the same person can donate more than once. A donation never changes anyone's paid status. It works on a bingo that has ended too. The reply gives the donation's id, which you need if you have to delete it. `/bingo info` shows the donations total and the grand total of fees plus donations, and shows them even when the bingo has no entry fee.

#### `/payment donations`

Lists a bingo's donations, newest first, 10 per page. Each line shows the id, amount, donor, date and who recorded it.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |

#### `/payment donation_remove`

Deletes a donation that was entered by mistake. The deletion is permanent.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `id` | The donation id shown by `/payment donations`. It must belong to that bingo. |

#### `/payment list`

Lists a bingo's players, ten to a page, with each player's mention, RuneScape name, rate, fee, and whether they have paid and when. Fees here use the compact form, such as `2M gp` or `1.5M gp`. An amount that does not show exactly in that form, such as 1,234,567, is written in full.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `show` | Optional. Choose Paid or Unpaid to show only those players. |

Use the Previous and Next buttons to change pages. Only the person who ran the command can press them, and they stop working after 5 idle minutes.

### `/payout` (in testing)

Sets how a bingo's prize pool is paid out, and shows what it pays. While in testing it is registered only on the development server. `/payout estimate` is open to everyone; the other commands are **Bingo admin** only. Every reply is private except the lottery draw.

The **pot** is the entry fees of everyone signed up plus every donation. Each bingo has at most one payout style:

| Style | How it pays |
| --- | --- |
| **Winner take all** | The winning team takes the whole pot, split evenly between its players. |
| **Top 3** | 1st place takes 50% of the pot, 2nd 30% and 3rd 20%, each split evenly between the team's players. |
| **Lottery** | Teams earn tickets: 1 per completed tile, 1 more per completed row and per completed column, and 5 for a blackout, whatever scoring rulesets the bingo uses. After the bingo, a set number of winners is drawn at random, weighted by tickets, and they split the pot evenly. Whole teams can be drawn (a team's share is split between its players), or each player on their own, holding as many tickets as their team earned. Nobody is drawn twice, and entries without tickets cannot win. |
| **Item payout** | Prizes such as cosmetics for each place, for example an Aurora dye for each player on the winning team. |

Teams are placed as on the leaderboard: by points, then by who reached their score first. Teams still tied share the places they cover, so two teams tied for 1st under Top 3 each take 40%. Amounts round down to whole gp, and any gold that cannot be split evenly is shown as left over. A team's players are its active players; removed players do not share.

#### `/payout style`

Sets the payout style. **Bingo admin** only. The style locks when the bingo starts.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `style` | Winner take all, Top 3, Lottery, Item payout, or None to remove it. |
| `winners` | Lottery only. How many winners are drawn, 1 to 25. Default 1. |
| `draw` | Lottery only. **Whole teams** (the default) or **Each player**. |

#### `/payout prize` and `/payout prize_remove`

Set or remove the item prize for a place, for bingos using Item payout. **Bingo admin** only. Prizes can change until the bingo ends.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `place` | The place, 1 to 25. |
| `prize` | `/payout prize` only. The prize, up to 200 characters, such as `Aurora dye`. |
| `per_player` | `/payout prize` only. Whether each player on the team gets one. Default yes; set no for one prize the team shares. |

#### `/payout estimate`

Shows what you would win if your team won. Anyone can use it. Gold is split between the players on your team now, or the bingo's team size if you are on no team (only team amounts are shown if there is no limit either). For a lottery it shows your tickets so far, their share of all tickets, and what a draw pays. The pot grows as players join, so the amounts can change.

#### `/payout standings`

Shows what each team would be paid if the bingo ended now. **Bingo admin** only. Gold styles list each paid team with its place, share, amount and amount per player. A lottery lists each team's tickets and chance, or the winners once drawn. Item payout lists each prize and the teams in that place.

#### `/payout draw`

Draws the lottery. **Bingo admin** only. It is allowed from an hour after the bingo ends, so the last drops and automatic claims are in, and asks you to confirm. Winners are picked with the operating system's secure random generator. The draw is stored and can never be redone, and the winners and their amounts are posted in the channel.
### `/team`

Teams within a bingo. Each team belongs to one bingo, and a player is on at most one team per bingo. A bingo can have a team size, which is the most active players any of its teams may hold. It is the same for every team in that bingo, and by default there is no limit. Team names are unique within a bingo, ignoring upper and lower case, and the same name can be used in different bingos. `/team list` is open to everyone, and the other subcommands are **Bingo admin** only. Every reply is private, and these commands work on a bingo that has ended too.

In `/team assign`, `/team rename` and `/team delete`, the `team` option suggests the teams of the bingo you picked first, so choose `bingo` before `team`.

#### `/team create`

Creates a team.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. Suggestions appear as you type. |
| `name` | The team name, 1 to 100 characters. Extra spaces are tidied. |

#### `/team assign`

Puts a player on a team, or moves them if they were on another.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `player` | The Discord user. They must have joined the bingo and must not be removed. |
| `team` | The team. |

If the team already has as many active players as the team size, nobody is moved and the reply says so. Removed players do not take a place. Assigning a player to the team they are already on changes nothing. The reply says how many active players the team has afterwards.

#### `/team unassign`

Takes a player off their team. Nothing changes if they were not on one.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `player` | The Discord user. |

#### `/team rename`

Renames a team. A name another team in the bingo already uses is refused.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `team` | The team to rename. |
| `new_name` | The new name. |

#### `/team delete`

Deletes a team. A team that still has members is refused, and that includes players who were removed from the bingo. Move them off the team first.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `team` | The team to delete. |

#### `/team size`

Sets the team size for a bingo.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `size` | Players per team, from 1 up. Use `0` for no limit. |

Changing the size never moves anyone. If some teams already hold more players than the new size, they are left as they are, no more players can be added to them until they shrink, and the reply says how many there are. `/bingo info` shows the size next to the number of teams.

#### `/team list`

Shows a bingo's teams alphabetically, five to a page, with each team's members. A member is shown as a mention with their RuneScape name when one is linked, and removed players are marked **Removed**. The footer gives the number of teams and how many active players are not on a team.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |

### `/board`

The board of a bingo: a grid of tiles, each asking the team to collect a number of drops of one item, or from an item set. Every completed tile is worth 1 point; see [Scoring](#scoring). `/board show`, `/board status` and `/board export` are open to everyone, and `/board create` and `/board edit` are **Bingo admin** only. Tiles are made from the items and item sets the bot already stores, so build sets with `/itemset build` first. Changing a board never affects drops already recorded.

#### When a board can change

A board's **contents** are its size and each tile's cell, drop, count and counting mode. They can only change **before the bingo starts and while nobody has signed up**, so nobody joins one board and plays another. Players an admin removed do not count as signed up. Once either happens, `/board create`, `/board edit`, `/board resize` and `/tile set` are refused, and `/tile edit` only accepts `label` and `detail`.

How the board looks can always change: tile labels and details with `/tile edit`, pictures with `/tile art`, and the theme with `/theme use`.

#### `/board create` and `/board edit`

Both open the same private editor, which works through the board one cell at a time. `/board create` can also build the whole board from JSON instead; see [Building a board from JSON](#building-a-board-from-json). `/board create` is for a bingo with no tiles yet and starts on the first cell, and it refuses a bingo that already has tiles. `/board edit` opens the editor on the current board and starts on the first empty cell, so a half-built board carries on where it stopped. If every cell is filled, it starts on the first cell.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. Suggestions appear as you type. |

The message shows the board as the same picture `/board show` posts, then the cell you are on and what it holds. The picture is drawn again after each **Save** or **Clear**, so it always shows the stored board; moving between cells and picking a drop only change the text under it. Pictures the bot cannot find are listed by cell, as in `/board create`. When the board cannot be drawn (larger than 12 rows or columns, or a drawing failure), the message shows a text grid instead, with a `>` marking the cell you are on. For each cell:

1. **Pick the drop** with the menus, which narrow it down in steps:
   - The first menu, **Where is the drop from?**, chooses a group: the boss sets, split alphabetically into groups that fit one menu (for example *Bosses: Amascut to Kalphite Queen*), **Other item sets** (sets that are not one boss's drops, such as ring, heart and pet sets and sets made with `/itemset build`), and **Other items** (items in no boss set). A boss set is an item set whose name ends in "drops".
   - The second menu lists what is in that group. Picking an item there picks the drop.
   - Picking an item set opens a third menu with **Any drop from** the set, which makes the tile count the whole set, followed by each of its items.
   - **Search** opens a form, and the results (items and sets whose names contain your text) appear as their own group in the first menu. Search with a blank box to stop searching.
   - A list longer than Discord's 25-option limit is split into pages, with **Previous page** and **Next page** entries inside the menu.
2. **Amount, label and detail** opens a form with how many drops are needed, an optional label, and an optional detail line shown under the name. A filled cell's form starts with its current label and detail; empty a field and save to remove it. A new cell starts with the amount of the last tile you saved, so a board of similar tiles goes quickly.
3. For an item set, **Counting** switches between total drops and different items. A different-items count cannot ask for more than the set holds.
4. **Save and next** stores the tile at once and moves to the next cell. On the last cell the button is **Save**.

Other buttons: **Previous cell** moves back, **Jump to cell** asks for a row and column (counting from 1), **Clear cell** removes the tile in the cell, and **Done** closes the editor. Moving to another cell drops unsaved changes to the current one, and the message shows **unsaved changes** while there are any.

Every tile is written to the database when you save it, so nothing is lost if you close the editor, if it times out after 15 idle minutes, or if the bot restarts. Resume with `/board edit`.

#### Building a board from JSON

`/board create` can build the whole board in one go instead of opening the editor. **Bingo admin** only, and every reply is private.

| Option | Meaning |
| --- | --- |
| `json` | The board as JSON, pasted into the option. Discord allows up to 6,000 characters. |
| `json_file` | The board as an attached `.json` file, up to 64 KB, for boards too long to paste. Give `json` or `json_file`, not both. |

What happens:

1. The bot reads the JSON and checks every tile against the board size and the stored items and sets.
2. If anything is wrong, **nothing is saved**. The reply lists every problem with the tile it is in (up to 15, then a count of the rest), so you can fix them all at once.
3. Otherwise you get a private preview of the board as the same picture `/board show` posts. **Save** stores every tile together and keeps the picture as a record; **Cancel**, or ten minutes without an answer, stores nothing and removes the preview.
4. Pictures the bot cannot find do not stop the save. A wiki icon with no file, or an `image` this server has not uploaded, is drawn as a placeholder, and the preview names each one by cell, with the closest wiki file as a suggestion when a search finds one. After **Save**, the reply lists a ready-to-copy `/tile art` command for each of those cells (up to 8): attach an image as `file`, or use the suggested icon.
5. A board that already has tiles is never replaced. `/board create` refuses it, and if someone adds tiles while your preview is open, Save stores nothing and says so. Change an existing board with `/board edit` or `/tile set`.

`/help topic:Board JSON format` explains the format inside Discord too, and `/board help` ends with the same pages.

##### Board JSON format

```json
{
  "version": 1,
  "tiles": [
    { "cell": "R1 C1", "item": "Glacor core", "label": "Frozen Core" },
    { "cell": "R1 C2", "item": "Ancient scale", "count": 100 },
    { "cell": "R2 C1", "set": "GWD1 Hilts", "count": 4, "mode": "distinct" },
    { "cell": "R2 C2", "set": "Telos drops", "count": 2,
      "detail": "Enrage 1000%+", "art": ["Zaros godsword", { "image": "Telos banner" }] }
  ]
}
```

The file is one object with a `tiles` list. `version` is optional; if given it must be `1`. Each tile is an object with these fields:

| Field | Required | Meaning |
| --- | --- | --- |
| `cell` | yes | The cell, in any form `/tile set` accepts: `"R2 C3"`, `"r2c3"`, `"2,3"` or `"2 3"`. Rows and columns count from 1 at the top left and must fit the board size the bingo was created with. Each cell can appear once. Cells left out stay empty. |
| `item` | one of `item` or `set` | The name of a stored item. Case and extra spaces are ignored, and an item also matches its Adventurer's Log spelling (for example `"Devourer's armguard"` finds Devourer's Guard). |
| `set` | one of `item` or `set` | The name of an item set, matched the same way. Browse sets with `/itemset list` and `/itemset show`. |
| `count` | no | How many drops are needed, 1 to 100000. Default 1. |
| `mode` | no | Sets only. `"total"` (the default) counts every drop from the set. `"distinct"` counts each different item once, so `count` cannot be more than the set holds. A single item always counts the total. |
| `label` | no | A short name shown for the tile, up to 100 characters. |
| `detail` | no | A second, smaller line under the name, such as `Hard mode only`, up to 100 characters. |
| `art` | no | Up to 5 pictures shown instead of the default icons, in order. A plain string is a RuneScape Wiki icon by file name, so `Bandos hilt` is `File:Bandos hilt.png` (`{"icon": "Bandos hilt"}` means the same). `{"image": "name"}` is an image uploaded to this server with [`/tile art`](#tile-art). |

Any other field is refused, so a misspelt key such as `"cuont"` is reported instead of silently ignored. Common problems and what they mean:

| Message | Cause |
| --- | --- |
| *The JSON could not be read … at line 3 column 41* | A syntax slip near that spot, usually a missing or extra comma, quote or bracket. |
| *unknown field `cuont`* | A key that is not one of the fields above. |
| *no item is called "Glacor cor". Did you mean "Glacor core"?* | The name is not stored. The suggestion appears when a stored name is close. Use `set` if it names a set. |
| *R1 C1 is already used by tile 1* | Two tiles name the same cell. |
| *The board has 3 rows and 3 columns …* | The cell is off the board. |

`/board export` writes any board in this format, so a quick way to start is to export a board, edit the file, and pass it to `/board create json_file:`.
#### `/board show`

Posts the board in the channel as a picture, which is the board's full record:

- The bingo's name and dates across the top. The dates run from the start to the last day of the bingo, the day before its end reset.
- Row and column numbers (`R1`, `C1` …) that match the cells you type in `/tile set`.
- In each filled cell: the tile's label, or its item or set name; its detail line, if it has one; its pictures; and a badge with the count it asks for, such as `×100`, `Any 2`, `3 different` or `Full set`.
- Pictures are the tile's art chosen with [`/tile art`](#tile-art), or by default its item icons: a single item asked for up to four times shows its icon that many times, and a set shows its first four items. Wiki icons are pixel art, enlarged in whole steps so they stay crisp; uploaded images are scaled smoothly to fill the cell.
- Empty cells are drawn with a dashed outline.

Icons come from the [RuneScape Wiki](#item-icons). An icon the bot has not fetched yet, an icon the wiki has no file for, or a deleted upload shows as a dashed placeholder. A board larger than 12 rows or columns, or a picture that fails to draw, is shown as text instead: a grid plus one line per tile. If the board has no tiles, the reply is private and points to `/board create`.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |

#### `/board status`

Posts a team's board in the channel as a picture, the same board `/board show` draws with the team's progress on it:

- Under the title: the team, its points, tiles done and rank, then the bingo's dates.
- A completed tile is outlined and tinted green, with a green `Done` badge.
- Every other tile's badge gives its progress in place of the count it asks for, such as `37/100` or `2/4`, and a bar along its bottom fills as drops come in.

Below the picture: the team's points, tiles done and rank, any bonuses it has earned, how many of its drops are banked waiting for `/drop claim`, and one line for each tile someone contributed to, with the count so far and who contributed. If the picture cannot be drawn, the board is shown as text instead: a grid with a tick on every completed tile and the progress on the rest (for example `1/4 GWD1 Hilts`), then a line for every tile. A count can run past what is needed, such as `2/1` when two teammates got the same item; the tile still scores once.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `team` | Optional. The team to show. Leave it out to see your own team. If you are not on a team, the reply is private and asks you to pick one. |

#### `/board export`

Sends a bingo's board as a `.json` file in the [board JSON format](#board-json-format), leaving out default values. Use it to copy a board to another bingo (pass the file to `/board create json_file:`), or as a template to edit. Anyone can use it, and the reply is private. A bingo with no tiles has nothing to export.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |

#### `/board resize` (in testing)

Changes the number of rows and columns of a board. **Bingo admin** only, and the reply is private. While in testing it is `/beta board resize` on the development server.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. Suggestions appear as you type. |
| `rows` | The new number of rows, 1 to 100. |
| `columns` | The new number of columns, 1 to 100. |

The rules:

- Only allowed before the bingo starts and while nobody has signed up; see [When a board can change](#when-a-board-can-change).
- A smaller board that would lose tiles asks first. The private prompt lists each tile that falls outside the new size by cell and name (up to 12, then a count), with a picture of the board after the resize. **Resize and delete** deletes those tiles, with their labels, details and pictures, and resizes the board; **Cancel**, or two minutes without an answer, changes nothing. If the board changes or someone signs up while the prompt is open, nothing is resized or deleted.
- A bigger board adds empty cells. Existing tiles keep their cells.

### `/tile set`

Fills one cell of a board in a single command, for admins who know what they want. **Bingo admin** only, and the reply is private. Whatever the cell held before is replaced, and options you leave out take their defaults. Art chosen with `/tile art` stays if the cell keeps the same item or set, and goes back to the default icons if the drop changes. Use `/tile edit` to change some values and keep the rest. Only allowed before the bingo starts and while nobody has signed up; see [When a board can change](#when-a-board-can-change).

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. Suggestions appear as you type. |
| `cell` | The cell, such as `R2 C3`. Once a bingo is chosen, suggestions list every cell with what it holds, empty cells first, and typing filters them (`r2c` finds row 2). `2,3` and `2 3` work too. |
| `drop` | The item or item set to collect. Suggestions search every item and set as you type, and sets show their size. |
| `required_count` | How many drops are needed, 1 to 100000. Default 1. |
| `mode` | For item sets only: **Total drops** (the default) or **Different items**. |
| `label` | A short name for the tile, up to 100 characters. Default none. |
| `detail` | A second, smaller line under the name, such as `Hard mode only`, up to 100 characters. Default none. |

If the options match what the tile already has, nothing is changed and the reply says so.

### `/tile edit`

Changes one tile of a board, or places a tile in an empty cell. **Bingo admin** only, and the reply is private. Row and column count from 1, starting at the top left, and are checked against the board size the bingo was created with.

Only the options you give change. Everything else stays as it was. In an empty cell, give an `item` or an `item_set`, and the count starts at 1 unless you give it.

Once the bingo starts or anyone signs up, only `label` and `detail` can change; see [When a board can change](#when-a-board-can-change).

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `row` | The row, from 1. |
| `column` | The column, from 1. |
| `item` | A single item to collect instead. Suggestions appear as you type. The item must already exist. |
| `item_set` | An item set to collect from instead. Give either `item` or `item_set`, not both. |
| `required_count` | How many drops are needed, 1 to 100000. |
| `mode` | For item sets only. **Total drops** counts every matching drop. **Different items** counts each item of the set once, so it cannot ask for more than the set holds. A set tile keeps its mode when you edit something else. A single item is always counted in total. |
| `label` | A short name for the tile, up to 100 characters. Give a blank label to remove it. |
| `detail` | A second, smaller line under the name, up to 100 characters. Give a blank detail to remove it. |

If the options match what the tile already has, nothing is changed and the reply says so.

### `/tile art`

Chooses the pictures one tile shows, in place of the icons of its item or set. **Bingo admin** only, and the reply is private. The cell must already hold a tile. Give exactly one of `file`, `image`, `icons` or `reset`.

| Option | Meaning |
| --- | --- |
| `bingo` | The bingo. |
| `cell` | The cell, such as `R2 C3`. Suggestions list every cell with what it holds. |
| `file` | An image to upload and show: PNG, JPEG, WebP or GIF (first frame), up to 25 MB and 8000 pixels on a side. |
| `name` | With `file` only. The name to store the image under, up to 40 letters, digits, spaces, `-`, `_` or `.`. Default: the file's name without its extension. Uploading again under a name already used replaces that image on every tile that shows it. |
| `image` | An image already uploaded to this server. Suggestions list them as you type. |
| `icons` | Up to 5 RuneScape Wiki icon names separated by commas, such as `Bandos hilt, Zaros hilt`. Each is a wiki file name without `File:` and `.png`, so any icon on the wiki can be used, not only stored items. |
| `reset` | Go back to the default icons. |

Uploads are stored on the bot's disk in `UPLOAD_DIR`; the database only records each image's name and file. An image larger than 4096 pixels on its longest side is shrunk to fit. It is kept as PNG if any part of it is see-through, so cut-out art keeps its edges, and as JPEG otherwise. Each server can keep up to 100 images and 200 MB; replacing an image frees the old one. The wiki icon cache does not count toward this.

### `/tile images`

Lists the images uploaded to this server, with each one's size in pixels and megabytes and how much of the server's 100 images and 200 MB they use. **Bingo admin** only, and the reply is private.

### `/tile delete_image`

Deletes an uploaded image and its file, freeing its space. **Bingo admin** only, and the reply is private. Tiles that showed it draw a placeholder until they get other art, or until an image is uploaded again under the same name.

| Option | Meaning |
| --- | --- |
| `name` | The image to delete. Suggestions list this server's images. |

### `/theme`

A theme sets how a bingo's board pictures look, in `/board show`, `/board status` and board previews. The bot comes with four, which every server can use: **classic** (the default dark look), **parchment** (aged paper, dark ink and a Cinzel title), **panels** (navy and gold with an italic serif title) and **pirate** (dark wood, a blackletter title and blood-red badges). Admins can make up to 25 of the server's own. `list` and `preview` are open to everyone; the rest are **bingo admin** only. Every reply is private.

#### `/theme list`

Lists the bot's themes and this server's own. Give `bingo` to also see which theme that bingo uses.

#### `/theme use`

Picks the theme a bingo's pictures use. Options: `bingo` and `theme` (suggestions list every theme this server can use). Picking `classic` goes back to the default.

#### `/theme preview`

Draws a bingo's board in a theme without changing the bingo. Options: `bingo` and, optionally, `theme` (default: the theme the bingo uses now).

#### `/theme save`

Makes a theme for this server, or changes one. When changing a theme, what you leave out is kept, unless you give `json` or `json_file`, which start over from that JSON. The quick options then go on top:

| Option | Meaning |
| --- | --- |
| `name` | The theme's name, up to 40 characters. It cannot be one of the bot's theme names. |
| `json`, `json_file` | The theme as JSON (see below). |
| `base` | A bot theme to start from. |
| `title_font` | Inter, Anton, Cinzel, Pirata One or Playfair Display (italic). |
| `background` | An image uploaded with `/theme upload`, drawn over the whole picture behind the board (see `background_fit`). Type `none` to remove it. |
| `logo` | An uploaded image used as a logo, at most 300×150 pixels. Type `none` to remove it. |
| `logo_position` | Top left (default), top right, above the title, bottom left or bottom right. |
| `footer` | A line of up to 120 characters under the board, such as who hosts it. Type `none` to remove it. |
| `show_dates` | Whether the bingo's dates appear under the title. |
| `tile_style` | `Solid` (filled boxes) or `Outline` (tiles float over the background as outlines, with light text outlined in black so it reads over any art). The default is outline when the theme has a background image, and solid otherwise. |
| `background_fit` | `Extend` (default): the picture takes the background's shape, so the whole image shows and the board sits centred on it, as on hand-made posters. A wide image gives a wide picture. `Crop`: the picture keeps the board's shape and the image is scaled to cover it, cutting off what spills over. Very thin or very tall images (wider than 3:1 or taller than 1:2.5) are always cropped. |
| `bingo` | A bingo to preview the result on. |

A background or logo this server has no image for is allowed and left out of pictures, with a warning, so a theme can be saved before its images are uploaded. Changing a theme changes every bingo using it.

Theme JSON uses the same fields, every one optional, and refuses fields it does not know:

```json
{
  "base": "pirate",
  "title_font": "cinzel",
  "background_image": "Black Sails sea",
  "logo": "Black Sails crest",
  "logo_position": "top_left",
  "footer": "Hosted by Black Sails",
  "show_dates": true,
  "tile_style": "outline",
  "background_fit": "extend",
  "colors": { "cell": "rgba(20, 14, 8, 0.75)", "badge": "#9E2B22" }
}
```

`colors` can set `background`, `title`, `subtitle`, `headers`, `cell`, `cell_border`, `empty_cell`, `cell_text`, `detail`, `badge`, `badge_text`, `done`, `done_border`, `progress` and `footer`, each as `#RGB`, `#RRGGBB`, `#RRGGBBAA`, `rgb(r, g, b)` or `rgba(r, g, b, a)`. See-through cells (`rgba` with an alpha below 1) let a background image show through.

#### `/theme show`

Shows a theme's JSON, to copy and change, and lists every field.

#### `/theme upload`

Uploads an image for themes to use as a background or logo. Options: `file` and an optional `name` (default: the file's name). Images join the same uploads `/tile art` uses, with the same limits, and are listed by `/tile images`.

#### `/theme delete`

Deletes one of this server's themes. Bingos using it go back to classic. Its images stay uploaded.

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

Creates a new item set in one command, from the drops you name. **Bingo admin** only, and the reply is private.

| Option | Meaning |
| --- | --- |
| `name` | 1 to 100 characters. Must not match an existing set, ignoring case. |
| `include_set` | Optional. Starts the new set with every item of an existing set, for example to combine two bosses. Suggestions appear as you type. |
| `item_1` to `item_22` | Optional. One drop each. Suggestions search every stored item as you type. |
| `more_items` | Optional. Any number of further drops, separated by commas, such as `Bandos hilt, Armadyl hilt`. |

Item sets are shared by every server, so a name can only exist once. A set is a named group of items, such as "GWD1 hilts" or the drops of one boss.

Give at least one drop. Names match an item's name or its Adventurer's Log spelling, ignoring case, and an item named twice is stored once. Only items already stored in the bot's database can be used: if any name is not one, nothing is saved and the reply lists the names to fix. Otherwise the set is created at once and the reply lists what it holds.

### `/itemset subset`

Creates a new set from some of the items of an existing set, such as *Araxxi Hilts* from *Araxxi drops*. **Bingo admin** only, and the reply is private.

| Option | Meaning |
| --- | --- |
| `name` | Name for the new set, 1 to 100 characters. Must not match an existing set, ignoring case. |
| `from_set` | The set to pick from. Suggestions appear as you type. |

The picker lists the source set's items as tick boxes, in one menu per 25 items, so even *Boss pets* fits on one screen. Tick the items to keep and press **Save set**. Nothing is saved until then, and the picker closes after 10 idle minutes. A source set with more than 100 items is too big for the picker; use `/itemset build` for those.

Sets cannot be renamed, edited or deleted from Discord. To change a set, build a new one under a new name.

## Setup

You need Rust (a recent stable toolchain), Docker, and a Discord application with a bot token.

1. Copy `.env.example` to `.env` and fill it in:

   | Variable | Meaning |
   | --- | --- |
   | `POSTGRES_USER`, `POSTGRES_PASSWORD`, `POSTGRES_DB`, `POSTGRES_PORT` | Used by `docker-compose.yml` to create the database. Replace `change-me` with a long random password. |
   | `DATABASE_URL` | How the bot connects. The user, password, port and database name must match the values above. Use `127.0.0.1` rather than `localhost`: on Windows, `localhost` costs about two seconds per new connection. |
   | `DISCORD_TOKEN` | The bot token from the Discord Developer Portal. |
   | `DEV_GUILD_ID` | Optional. The development server, where commands still in testing appear. See below. |
   | `POLLER_ENABLED` | Optional, default `true`. Set to `false` to stop the bot polling the Adventurer's Log, for example while testing commands. |
   | `POLLER_MAX_PARALLEL` | Optional, default 5. How many players are fetched at once, 1 to 5. |
   | `POLLER_REQUESTS_PER_10S` | Optional, default 5. The most requests the bot starts in any 10 seconds, 1 to 5. |
   | `ICONS_ENABLED` | Optional, default `true`. Set to `false` to draw board pictures without item icons and never contact the RuneScape Wiki. |
   | `ICON_CACHE_DIR` | Optional, default `cache/icons`. Where fetched item icons are kept. It is created if missing, and is git-ignored. |
   | `UPLOAD_DIR` | Optional, default `uploads`. Where images uploaded with `/tile art` are kept, in a folder per server. It is created if missing, and is git-ignored. Back it up with the database: the database records each image, and the file is only here. |

   `.env` is git-ignored. Never commit it.

2. Start Postgres with `docker compose up -d`.
3. In the Developer Portal, open your application, then OAuth2, then URL Generator. Tick the scopes `bot` and `applications.commands`, open the generated link and add the bot to your server.
4. Run `cargo run`. The bot applies any pending database migrations, logs in, and registers its commands.

### Development server and command registration

Commands come in two lists in `src/commands/mod.rs`:

- **Released** (`released()`): registered globally, on every server the bot is in. Discord can take up to an hour to show a change to global commands.
- **In testing** (`in_testing()`): registered only on the server named by `DEV_GUILD_ID`, where they appear within seconds. `/help` lists them under their own heading on that server only. To release one, move it to `released()`.

A new subcommand of a released group, such as `/bingo archive`, cannot be registered on one server only, because Discord gives each server one command per name. These are tried out under `/beta`, which is in testing, in a nested group named after their real group: `/beta bingo archive` is the future `/bingo archive`. To release one, move it from that nested group's `subcommands` list in `src/commands/beta.rs` to its real group's list. Its code does not change.

To get a server ID, turn on Developer Mode in Discord's advanced settings, then copy the ID from the server's menu. Without `DEV_GUILD_ID`, commands in testing are not registered anywhere. Set it in production too, to try commands in testing with the live bot on your own server.

The bot registers both lists every time it starts, and the token decides which Discord application they belong to. Starting a development copy with the production token re-registers that copy's released commands for everyone, so test unreleased work under `in_testing()` or with a separate application.

### Scoring

- Every completed tile is worth **1 point**. A tile is done when the team has the number of drops it asks for, or the number of different items for a different-items tile. Drops from every player on the team add up.
- Drops count for the team the player is on **now**, so a player moved to another team takes their drops with them. A player on no team scores for nobody. Drops recorded before a player was removed still count.
- Without the **Drop counted only once** ruleset, a drop counts for every tile it fits.
- A boss pet fits its boss's drop set too, unless the bingo uses **Pets only on pet tiles**.
- Rulesets can add bonus points for rows, columns and a blackout; see [`/bingo ruleset`](#bingo-ruleset).
- Teams are ranked by points, then by who reached their score first: the time of the drop that earned their latest point.
- Scores are worked out from the recorded drops each time a command runs, so a changed tile or a removed player shows up straight away.

### Drop polling

While a bingo runs, the bot reads each signed-up player's Adventurer's Log and records the drops that count for them. Players need the in-game setting Settings > Gameplay > Chat & Social > RuneMetrics Event Log turned on.

- Each player is polled every 15 minutes. Jagex caches a player's log for up to 10 minutes, so polling faster would only return the same data.
- At most `POLLER_MAX_PARALLEL` players are fetched at once and at most `POLLER_REQUESTS_PER_10S` requests start in any 10 seconds. If Jagex answers 429 Too Many Requests, all polling pauses: for as long as Jagex asks, or else 30 seconds, doubling on each 429 in a row up to 10 minutes.
- When a bingo ends, every player gets one final poll at the later of the end and 10 minutes after their last poll, so it sees fresh data from after the end. It always lands within about 10 minutes of the end, and then the bingo's players are no longer polled.
- A drop is recorded only if it falls in the player's counting window (from the later of the bingo start and their signup or restore, to the end or their removal) and its name matches a stored item, by wiki name or `api_name`, ignoring case. The bot never creates items from drops. Names that match nothing are logged once each, to be checked by hand.
- Also logged: players the API cannot find (a wrong name or a hidden log), failed requests (retried after 2 minutes), and polls whose whole 20-event feed is newer than the last poll, which means some events may have scrolled out unseen.
- What the poller remembers between polls is held in memory. After a restart everyone is polled again at once, which is safe because a drop is never stored twice.

### Item icons

Board pictures show each item's inventory icon from the RuneScape Wiki, fetched through the wiki's API and kept on disk in `ICON_CACHE_DIR`.

- At startup, and then once a day, the bot checks every stored item. It fetches icons it has never fetched, icons older than three weeks (so each is refreshed about once or twice a month), and names the wiki had no image for more than 12 hours ago.
- Requests go one at a time with a short pause between them, identifying the bot as `RuneBingo/<version> wiki client`. A cold cache takes a few minutes to fill; each icon is about 1 KB.
- A picture never waits more than 5 seconds for icons. Anything still missing is drawn as a placeholder, and the fetch carries on in the background.
- An item whose wiki file is not named after it (`File:<item name>.png`) has no icon; it shows the placeholder. Give that tile the right wiki file with `/tile art icons:`, or upload an image with `/tile art file:`. The JSON preview suggests the closest wiki file.

## Development

```
cargo build
cargo test
cargo clippy
cargo fmt
```

Tests that use the database create a temporary database for each test, using the `DATABASE_URL` from `.env`, so Postgres must be running.

`seeds/wiki_items.sql` loads the unique drops and pets of every combat and skilling boss on the RuneScape Wiki, with an item set per boss (for example `Amascut drops`), plus `Boss pets`, `Dag rings`, `Rex Matriarch hearts` and `Ascension signets`. It can be run repeatedly without creating duplicates:

```
docker compose exec -T postgres sh -c 'psql -U "$POSTGRES_USER" -d "$POSTGRES_DB"' < seeds/wiki_items.sql
```

The seed is generated from the wiki's API. Regenerate it after new bosses or drops are released, review the diff, then load it again:

```
cargo run -- import-wiki-items
```

The importer prints every set it built and anything that needs a look: bosses with no unique drops found, pets with no boss set, and items the wiki's Bosses page lists as special rewards that are missing from that boss's set. Hand-picked groupings, exclusions and Adventurer's Log spellings (`items.api_name`) are configured at the top of `src/wiki/import.rs`.

More detail:

- `CLAUDE.md` describes the code layout and conventions.
- `docs/runescape-platform-api.md` has notes on the RuneScape Platform API.

## Credits

- Item icons are from the [RuneScape Wiki](https://runescape.wiki), fetched at runtime and never stored in this repository. RuneScape and its game art are © Jagex Ltd. This project is not affiliated with or endorsed by Jagex.
- Board pictures use the [Inter](https://github.com/rsms/inter), [Anton](https://github.com/googlefonts/AntonFont), [Cinzel](https://github.com/NDISCOVER/Cinzel), [Pirata One](https://fonts.google.com/specimen/Pirata+One) and [Playfair Display](https://github.com/clauseggers/Playfair-Display) fonts, all under the SIL Open Font License 1.1. The licences are in `assets/fonts`.

## License

MIT. See `LICENSE`. The fonts in `assets/fonts` keep their own licence (SIL OFL 1.1).
