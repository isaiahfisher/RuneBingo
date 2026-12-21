use poise::serenity_prelude as serenity;
use serenity::{CreateEmbed, CreateEmbedFooter};

use crate::commands::pagination::{PageView, paged_reply};
use crate::state::{Context, Data, Error};

const PAGE_CHARS: usize = 3800;
const HELP_NAME: &str = "help";

/// A slash command as the help shows it: its full name, who may use it, what it does, the longer
/// explanation from its documentation, and its options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelpEntry {
    pub path: String,
    pub admin: bool,
    pub description: String,
    pub details: Option<String>,
    pub options: Vec<HelpOption>,
}

/// One option of a command: its name, whether it must be given, and what it is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelpOption {
    pub name: String,
    pub required: bool,
    pub description: String,
}

/// The overview shown first in `/<group> help`, written for the people using the bot.
fn overview(group: &str) -> &'static str {
    match group {
        "bingo" => {
            "Everything about a bingo event itself: creating it, signing up, linking a RuneScape name, its details, the leaderboard and recorded drops, removing and restoring players, name change requests, and scoring rulesets.\n\n\
             **Running one:** an admin creates it with `/bingo create`, adds teams with `/team`, builds the board with `/board create`, and can switch on scoring rulesets with `/bingo ruleset add` before it starts.\n\
             **Taking part:** players run `/bingo join`, then `/bingo link` with their RuneScape name. Their Adventurer's Log must be visible (RuneMetrics Event Log turned on in game).\n\
             **While it runs:** the bot reads every linked player's Adventurer's Log about every 15 minutes and records the drops that count. Follow along with `/board status` and `/bingo leaderboard`. `/bingo extend` pushes the end out to a later day; a bingo that has ended cannot be extended, because drops after its end were never read.\n\
             **Afterwards:** `/bingo archive` puts a bingo away from 10 days after it ends, which leaves time for the last polls, claims, disputes and payouts. It cannot be undone. An archived bingo leaves `/bingo list`, autocomplete and every command that takes a bingo name, and its name can be used again. Nothing is deleted: `/bingo list status:Archived` still shows it."
        }
        "board" => {
            "The board is a grid of tiles. Each tile asks a team to collect a number of drops of one item, or from an item set, either in total or as different items. Every completed tile is worth 1 point, plus any ruleset bonuses.\n\n\
             Admins build the board with `/board create` (or carry on with `/board edit`), or fill single cells with `/tile`. Everyone can see the board as a picture with `/board show`, with item icons from the RuneScape Wiki and a badge giving each tile's count, and a team's progress with `/board status`, which marks done tiles in green and shows progress such as `37/100` on the rest.\n\n\
             A board's contents (its tiles and size) can only change before the bingo starts and while nobody has signed up; labels, details, art and themes stay editable. `/board resize` changes the rows and columns, and a smaller board that would lose tiles lists them with a preview of the new board, then deletes them only if you confirm."
        }
        "tile" => {
            "Power-user commands for changing one cell of a board without opening the board editor. `/tile set` fills a cell in one go, replacing what was there. `/tile edit` changes only the options you give and keeps the rest. `/tile art` picks the pictures a tile shows: an uploaded image, wiki icons, or the defaults again. `/tile images` lists this server's uploads and `/tile delete_image` removes one. All are for bingo admins."
        }
        "theme" => {
            "A theme sets how a bingo's board pictures look. The bot comes with **classic** (the default), **parchment**, **panels** and **pirate**, and admins can make up to 25 of the server's own with `/theme save`: start from one of the bot's themes, pick a title font, add a background image and a logo uploaded with `/theme upload`, a footer line, and change any colour. Try a theme on a board with `/theme preview`, then pick it with `/theme use`. `/theme show` gives a theme's JSON and every field it can set."
        }
        "team" => {
            "Teams are created per bingo, and players are put on them by admins. Drops count for the team a player is on now, and a player on no team scores for nobody. A bingo can have a team size limit, set when it is created or with `/team size`. Anyone can see the teams with `/team list`."
        }
        "payment" => {
            "Tracks who has paid their entry fee, and donations to the prize pool. The bot never handles gold: admins mark payments by hand. Every `/payment` command is for bingo admins only."
        }
        "itemset" => {
            "Item sets are shared lists of items that tiles can ask for, such as all of a boss's drops. The bot comes with a set for each boss from the RuneScape Wiki. Admins can build new sets, including a set made of part of another set, and everyone can browse them."
        }
        "drop" => {
            "**Claiming** (`/drop claim`): only matters in bingos using the **Drop counted only once** ruleset. A drop that fits more than one tile is banked until it is claimed for one of them, and a claim can never be changed. The bot claims a banked drop by itself when only one of its tiles can still use it, and claims everything left once the bingo is over, preferring tiles the drop would finish.\n\n\
             **Manual drops** (`/drop add` and `/drop remove`, admins): add drops the Adventurer's Log missed, or remove ones matched by mistake. Both ask you to confirm. An added drop must fall while the player's drops count. A removed drop stops counting, stays stored, and is never recorded again by the bot. `/bingo drops` marks added drops with the admin who added them."
        }
        "payout" => {
            "How a bingo's prize pool is paid out. The **pot** is the entry fees of everyone signed up plus every donation. An admin picks one style before the bingo starts with `/payout style`:\n\
             • **Winner take all**: the winning team takes the pot, split evenly between its players.\n\
             • **Top 3**: 1st takes 50%, 2nd 30% and 3rd 20%, each split between the team's players.\n\
             • **Lottery**: a ticket per completed tile, a bonus ticket per completed row and column, and 5 for a blackout. An hour after the end, `/payout draw` draws the set number of winners, who split the pot evenly. Whole teams can be drawn, or each player on their own holding their team's tickets.\n\
             • **Item payout**: prizes such as an Aurora dye for each player, set per place with `/payout prize`.\n\n\
             Tied teams share the places they cover. Amounts round down to whole gp. `/payout estimate` shows anyone what they would win, and admins see the current payouts with `/payout standings`."
        }
        _ => "",
    }
}

/// The pages of the top-level `/help`, before the generated list of commands.
const GUIDE: [&str; 4] = [
    "**RuneBingo** runs RuneScape 3 PvM bingo events on this server. Teams race to collect the drops on a board of tiles, and the bot records drops by reading each player's Adventurer's Log, so nobody has to post screenshots.\n\n\
     **Bingo admins** are members with Manage Server or Administrator, or with a role named `bingo_admin`. Commands marked *admin* below need that.\n\n\
     Every main command has its own detailed help, such as `/bingo help` or `/board help`. Use the buttons to read on.",
    "**Running a bingo (admins)**\n\
     1. `/bingo create` sets the name, dates, board size, optional entry fees and team size.\n\
     2. `/team create` adds teams, and `/team assign` puts players on them once they have joined.\n\
     3. `/itemset build` or `/itemset subset` makes any item sets the board needs that the bot does not have yet.\n\
     4. `/board create` builds the board cell by cell, or all at once from JSON (`/help topic:Board JSON format`), and `/tile set` fills single cells.\n\
     5. `/bingo ruleset add` switches on bonuses or the one-tile-per-drop rule. Rulesets lock when the bingo starts.\n\
     6. `/payout style` picks how the prize pool is paid out, and `/payment verify` marks entry fees as paid. `/bingo info` shows how the setup is going.\n\
     7. While it runs, `/bingo relink list` shows name change requests, `/bingo remove` takes a player out, and `/drop add` records a drop the Adventurer's Log missed.\n\
     8. Afterwards, `/payout standings` shows who is owed what, and `/bingo archive` puts the bingo away once 10 days have passed.",
    "**Taking part (players)**\n\
     1. `/bingo join` signs you up.\n\
     2. `/bingo link` sets your RuneScape name. In game, turn on Settings > Gameplay > Chat & Social > RuneMetrics Event Log so the bot can see your drops.\n\
     3. An admin puts you on a team.\n\
     4. Play. Your drops are picked up about every 15 minutes, and a drop counts if it happened while you were signed up and the bingo was running.\n\
     5. `/board status` shows your team's board, `/bingo leaderboard` the ranking, and `/bingo drops` what was recorded for you.\n\
     6. If the bingo counts each drop only once, `/drop claim` picks the tile for a drop that fits several.\n\n\
     Changed your name? `/bingo relink` asks an admin to approve the new one.",
    "**Scoring**\n\
     - Every completed tile is worth 1 point. Drops from everyone on the team add up.\n\
     - A drop counts for every tile it fits, unless the bingo uses **Drop counted only once**.\n\
     - A boss pet also counts toward its boss's drop set, unless the bingo uses **Pets only on pet tiles**; then it counts only on tiles asking for pets.\n\
     - Rulesets can add bonus points for every completed row, every completed column, and finishing the whole board.\n\
     - Teams are ranked by points, then by who reached their score first.\n\
     - When a bingo ends, every player is polled one last time within about 10 minutes, so late drops still count.",
];

/// Joins a documentation paragraph's wrapped lines into one line and turns rustdoc links such as
/// ``[`Picker`]`` into plain code, keeping blank lines between paragraphs.
pub fn clean_doc(text: &str) -> String {
    let paragraphs: Vec<String> = text
        .split("\n\n")
        .map(|paragraph| {
            paragraph
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
                .replace("[`", "`")
                .replace("`]", "`")
        })
        .filter(|paragraph| !paragraph.is_empty())
        .collect();
    paragraphs.join("\n\n")
}

/// The help entries for a command's subcommands, nested groups included, in the order they are
/// registered. The help commands themselves are left out.
///
/// A command is marked for admins when it, or a group above it, carries a check, since the only
/// check the bot uses is the bingo admin check.
pub fn entries(command: &poise::Command<Data, Error>, prefix: &str, admin: bool) -> Vec<HelpEntry> {
    let mut found = Vec::new();
    for sub in &command.subcommands {
        if sub.name == HELP_NAME {
            continue;
        }
        let path = format!("{prefix} {}", sub.name);
        let sub_admin = admin || !sub.checks.is_empty();
        if !sub.subcommands.is_empty() {
            found.extend(entries(sub, &path, sub_admin));
            continue;
        }
        found.push(HelpEntry {
            path,
            admin: sub_admin,
            description: sub.description.as_deref().unwrap_or_default().to_string(),
            details: sub.help_text.as_deref().map(clean_doc),
            options: sub
                .parameters
                .iter()
                .map(|parameter| HelpOption {
                    name: parameter.name.to_string(),
                    required: parameter.required,
                    description: parameter
                        .description
                        .as_deref()
                        .unwrap_or_default()
                        .to_string(),
                })
                .collect(),
        });
    }
    found
}

/// One command's section of a help page.
pub fn entry_text(entry: &HelpEntry) -> String {
    let who = if entry.admin { "admin" } else { "everyone" };
    let mut text = format!("**{}** · *{who}*\n{}", entry.path, entry.description);
    if let Some(details) = &entry.details {
        text.push('\n');
        text.push_str(details);
    }
    for run in entry
        .options
        .chunk_by(|a, b| a.description == b.description && a.required == b.required)
    {
        let first = &run[0];
        let names = match run {
            [_] => format!("`{}`", first.name),
            [.., last] => format!("`{}` to `{}`", first.name, last.name),
            [] => continue,
        };
        let required = if first.required { " (required)" } else { "" };
        text.push_str(&format!("\n• {names}{required}: {}", first.description));
    }
    text
}

/// Packs sections into pages that fit an embed, never splitting a section unless it alone is too
/// long, in which case it is cut.
pub fn paginate(sections: &[String]) -> Vec<String> {
    let mut pages: Vec<String> = Vec::new();
    let mut current = String::new();
    for section in sections {
        let section: String = section.chars().take(PAGE_CHARS).collect();
        if !current.is_empty() && current.chars().count() + section.chars().count() + 2 > PAGE_CHARS
        {
            pages.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push_str("\n\n");
        }
        current.push_str(&section);
    }
    if !current.is_empty() || pages.is_empty() {
        pages.push(current);
    }
    pages
}

/// The pages of `/<group> help`: the group's overview, then every subcommand in detail.
pub fn group_pages(group: &poise::Command<Data, Error>) -> Vec<String> {
    let prefix = format!("/{}", group.name);
    let mut sections = vec![overview(&group.name).to_string()];
    sections.extend(
        entries(group, &prefix, !group.checks.is_empty())
            .iter()
            .map(entry_text),
    );
    sections.retain(|section| !section.is_empty());
    let mut pages = paginate(&sections);
    if group.name == "board" {
        pages.extend(board_json_pages());
    }
    pages
}

/// One line of the guide's command list: the command, what it does, and where to read more.
fn command_line(command: &poise::Command<Data, Error>) -> String {
    let more = if command.subcommands.is_empty() {
        String::new()
    } else {
        format!(" · `/{} help`", command.name)
    };
    format!(
        "\n`/{}`: {}{more}",
        command.name,
        command.description.clone().unwrap_or_default()
    )
}

/// The pages of the top-level `/help`: the guide, then one line per command saying where to read
/// more.
///
/// Commands in testing are only listed, under their own heading, when `show_testing` is set,
/// which is on the development server where they are registered.
pub fn guide_pages(commands: &[poise::Command<Data, Error>], show_testing: bool) -> Vec<String> {
    let listed = || commands.iter().filter(|command| command.name != HELP_NAME);
    let mut list = String::from("**Commands**");
    for command in listed().filter(|command| !crate::commands::is_testing(command)) {
        list.push_str(&command_line(command));
    }
    if show_testing {
        let testing: String = listed()
            .filter(|command| crate::commands::is_testing(command))
            .map(command_line)
            .collect();
        if !testing.is_empty() {
            list.push_str("\n\n**In testing (this server only)**");
            list.push_str(&testing);
        }
    }
    let mut pages: Vec<String> = GUIDE.iter().map(|page| page.to_string()).collect();
    pages.push(list);
    pages
}

/// Shows prepared help pages privately, one at a time, with Previous and Next buttons.
async fn show_pages(ctx: Context<'_>, title: String, pages: Vec<String>) -> Result<(), Error> {
    let total = pages.len() as i64;
    paged_reply(ctx, |page| {
        let index = page.clamp(0, total - 1) as usize;
        let view = PageView {
            embed: CreateEmbed::new()
                .title(title.clone())
                .description(pages[index].clone())
                .footer(CreateEmbedFooter::new(format!(
                    "Page {} of {total}",
                    index + 1
                ))),
            total_pages: total,
        };
        async move { Ok(view) }
    })
    .await
}

/// The example board shown in the JSON format help. A test checks that it parses.
const BOARD_JSON_EXAMPLE: &str = r#"{
  "version": 1,
  "tiles": [
    { "cell": "R1 C1", "item": "Glacor core", "label": "Frozen Core" },
    { "cell": "R1 C2", "item": "Ancient scale", "count": 100 },
    { "cell": "R2 C1", "set": "GWD1 Hilts", "count": 4, "mode": "distinct" },
    { "cell": "R2 C2", "set": "Telos drops", "count": 2,
      "detail": "Enrage 1000%+", "art": ["Zaros godsword", { "image": "Telos banner" }] }
  ]
}"#;

/// The pages explaining the board JSON format, shown by `/help topic:Board JSON format` and at
/// the end of `/board help`.
fn board_json_pages() -> Vec<String> {
    vec![
        format!(
            "**Board JSON format**\n\
             `/board create` can build a whole board in one go instead of opening the editor. Give the board as JSON in the `json` option, or attach it as a `.json` file with `json_file` when it is too long to paste (Discord allows 6,000 characters in an option; files can be up to 64 KB).\n\n\
             The bot checks every tile, shows a private preview of the board, and saves it all only when you press **Save**. **Cancel**, or ten minutes without an answer, saves nothing. If anything is wrong, nothing is saved and the reply lists every problem with its tile. A board that already has tiles is never replaced: use `/board edit` or `/tile set` for those.\n\n\
             `/board export` sends any board in this format, so the easiest start is often to export a board, edit it, and create from it.\n\n\
             **Example**\n```json\n{BOARD_JSON_EXAMPLE}\n```"
        ),
        "**Fields**\n\
         The file is an object with a `tiles` list and an optional `\"version\": 1`. Each tile is an object with:\n\
         • `cell` (required): the cell, such as `\"R2 C3\"`, `\"2,3\"` or `\"2 3\"`. Rows and columns count from 1 at the top left and must fit the bingo's board size. Each cell can be used once, and cells you leave out stay empty.\n\
         • `item` or `set` (exactly one): the name of a stored item, or of an item set. Case and extra spaces do not matter, and an item also matches its Adventurer's Log spelling. Browse names with `/itemset list` and `/itemset show`.\n\
         • `count` (optional): how many drops are needed, 1 to 100000. Default 1.\n\
         • `mode` (optional, sets only): `\"total\"` counts every drop from the set (the default); `\"distinct\"` counts each different item once, so `count` cannot be more than the set holds.\n\
         • `label` (optional): a short name shown for the tile, up to 100 characters.\n\
         • `detail` (optional): a second, smaller line under the name, up to 100 characters.\n\
         • `art` (optional): up to 5 pictures shown instead of the default icons. A plain name is a RuneScape Wiki icon (`\"Bandos hilt\"` is `File:Bandos hilt.png`); `{\"image\": \"name\"}` is an image uploaded with `/tile art`. A picture that cannot be found is a warning in the preview, not a problem: you can still save, and the reply lists the `/tile art` commands that add each one.\n\n\
         **Common problems**\n\
         • *The JSON could not be read … at line 3 column 41*: a syntax slip near that spot, often a missing or extra comma or quote.\n\
         • *unknown field `cuont`*: a misspelt key. Only the fields above are allowed.\n\
         • *no item is called \"…\". Did you mean \"…\"?*: the name is not stored; check the spelling or use `set` if it is a set.\n\
         • *… is already used by tile N*: two tiles name the same cell.".to_string(),
    ]
}

/// The topics `/help` can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, poise::ChoiceParameter)]
pub enum HelpTopic {
    #[name = "How to use the bot"]
    Guide,
    #[name = "Board JSON format"]
    BoardJson,
}

/// Explains how to use the bot: running a bingo, taking part, scoring, and every command.
///
/// Each main command also has its own detailed help, such as `/bingo help`, and `topic` opens the
/// board JSON format. The reply is private.
#[poise::command(slash_command, guild_only)]
pub async fn help(
    ctx: Context<'_>,
    #[description = "What to read about (default: how to use the bot)"] topic: Option<HelpTopic>,
) -> Result<(), Error> {
    match topic.unwrap_or(HelpTopic::Guide) {
        HelpTopic::Guide => show_guide(ctx).await,
        HelpTopic::BoardJson => {
            show_pages(
                ctx,
                "Help · Board JSON format".to_string(),
                board_json_pages(),
            )
            .await
        }
    }
}

/// Explains this command and each of its subcommands in detail, with every option.
///
/// The reply is private.
#[poise::command(slash_command, guild_only, rename = "help")]
pub async fn group_help(ctx: Context<'_>) -> Result<(), Error> {
    let Some(group) = ctx.parent_commands().last().copied() else {
        return show_guide(ctx).await;
    };
    show_pages(ctx, format!("Help · /{}", group.name), group_pages(group)).await
}

/// Shows the top-level guide, listing commands in testing only on the development server.
async fn show_guide(ctx: Context<'_>) -> Result<(), Error> {
    let show_testing = ctx.guild_id().is_some() && ctx.guild_id() == ctx.data().dev_guild_id;
    let pages = guide_pages(&ctx.framework().options().commands, show_testing);
    show_pages(ctx, "RuneBingo help".to_string(), pages).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documentation_is_reflowed_and_links_become_code() {
        assert_eq!(
            clean_doc("Picks with the [`Picker`]\nmenus.\n\nSecond   para."),
            "Picks with the `Picker` menus.\n\nSecond   para."
        );
    }

    #[test]
    fn sections_are_packed_into_pages_without_splitting() {
        let sections = vec!["a".repeat(2000), "b".repeat(2000), "c".repeat(100)];

        let pages = paginate(&sections);

        assert_eq!(pages.len(), 2);
        assert!(pages[0].starts_with('a'));
        assert!(pages[1].starts_with('b') && pages[1].ends_with('c'));
    }

    #[test]
    fn an_entry_names_who_may_use_it_and_lists_its_options() {
        let entry = HelpEntry {
            path: "/bingo join".to_string(),
            admin: false,
            description: "Signs you up.".to_string(),
            details: Some("More.".to_string()),
            options: vec![
                HelpOption {
                    name: "bingo".to_string(),
                    required: true,
                    description: "The bingo".to_string(),
                },
                HelpOption {
                    name: "team".to_string(),
                    required: false,
                    description: "A team".to_string(),
                },
            ],
        };

        assert_eq!(
            entry_text(&entry),
            "**/bingo join** · *everyone*\nSigns you up.\nMore.\n• `bingo` (required): The bingo\n• `team`: A team"
        );
    }

    #[test]
    fn options_with_the_same_description_share_one_line() {
        let option = |name: &str, description: &str| HelpOption {
            name: name.to_string(),
            required: false,
            description: description.to_string(),
        };
        let entry = HelpEntry {
            path: "/itemset build".to_string(),
            admin: true,
            description: "Builds a set.".to_string(),
            details: None,
            options: vec![
                option("item_1", "A drop"),
                option("item_2", "A drop"),
                option("item_3", "A drop"),
                option("more_items", "More drops"),
            ],
        };

        assert_eq!(
            entry_text(&entry),
            "**/itemset build** · *admin*\nBuilds a set.\n• `item_1` to `item_3`: A drop\n• `more_items`: More drops"
        );
    }

    #[test]
    fn the_board_json_help_example_parses_and_its_pages_fit_discord() {
        let file = crate::commands::board::json::parse(BOARD_JSON_EXAMPLE).unwrap();

        assert_eq!(file.tiles.len(), 4);
        for page in board_json_pages() {
            assert!(page.chars().count() <= 4096);
        }
        let all = crate::commands::all();
        let board = all.iter().find(|command| command.name == "board").unwrap();
        assert!(group_pages(board).last().unwrap().starts_with("**Fields**"));
    }

    #[test]
    fn every_group_has_an_overview_and_pages_that_fit_discord() {
        for command in crate::commands::all() {
            if command.subcommands.is_empty() {
                continue;
            }
            assert!(
                !overview(&command.name).is_empty(),
                "/{} has no overview",
                command.name
            );
            assert!(
                command.subcommands.iter().any(|sub| sub.name == HELP_NAME),
                "/{} has no help subcommand",
                command.name
            );
            for page in group_pages(&command) {
                assert!(
                    page.chars().count() <= 4096,
                    "/{} page too long",
                    command.name
                );
            }
        }
    }

    #[test]
    fn admin_commands_are_marked_through_their_own_or_a_parents_check() {
        let all = crate::commands::all();
        let find = |name: &str| all.iter().find(|command| command.name == name).unwrap();

        let bingo = entries(find("bingo"), "/bingo", false);
        let marked = |path: &str| bingo.iter().find(|entry| entry.path == path).unwrap().admin;
        assert!(!marked("/bingo join"));
        assert!(marked("/bingo create"));
        assert!(marked("/bingo relink list"));
        assert!(marked("/bingo ruleset add"));
        assert!(!marked("/bingo ruleset list"));

        let payment = entries(
            find("payment"),
            "/payment",
            !find("payment").checks.is_empty(),
        );
        assert!(payment.iter().all(|entry| entry.admin));
    }

    #[test]
    fn the_guide_ends_with_every_command_and_where_to_read_more() {
        let pages = guide_pages(&crate::commands::all(), false);
        let list = pages.last().unwrap();

        assert!(list.contains("`/bingo`"));
        assert!(list.contains("`/bingo help`"));
        assert!(list.contains("`/ping`"));
        assert!(!list.contains("`/help`:"));
    }

    #[test]
    fn the_guide_lists_commands_in_testing_only_where_they_are_shown() {
        let mut commands = crate::commands::all();
        let payout = commands
            .iter_mut()
            .find(|command| command.name == "payout")
            .unwrap();
        payout.category = Some(crate::commands::TESTING.into());

        let everywhere = guide_pages(&commands, false);
        let list = everywhere.last().unwrap();
        assert!(!list.contains("`/payout`:"));
        assert!(!list.contains("In testing"));
        assert!(list.contains("`/bingo`:"));

        let dev = guide_pages(&commands, true);
        let list = dev.last().unwrap();
        let (released, testing) = list
            .split_once("**In testing (this server only)**")
            .unwrap();
        assert!(released.contains("`/bingo`:"));
        assert!(!released.contains("`/payout`:"));
        assert!(testing.contains("`/payout`:"));
    }

    #[test]
    fn released_commands_include_the_former_beta_subcommands() {
        let all = crate::commands::all();
        assert!(!all.iter().any(crate::commands::is_testing));
        let paths: Vec<String> = all
            .iter()
            .flat_map(|command| entries(command, &format!("/{}", command.name), false))
            .map(|entry| entry.path)
            .collect();
        for path in [
            "/bingo archive",
            "/bingo extend",
            "/board resize",
            "/drop add",
            "/drop remove",
            "/payout style",
        ] {
            assert!(paths.iter().any(|found| found == path), "{path} missing");
        }
    }
}
