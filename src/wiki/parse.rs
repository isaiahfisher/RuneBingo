use serde::Deserialize;

/// A heading of a wiki page, as the parse API lists it.
///
/// `index` is what a single section is fetched by. `line` is the heading text, which the API
/// returns with HTML entities such as `&amp;` still encoded; compare it with [`heading_is`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Section {
    pub index: String,
    pub line: String,
}

/// One row of a boss table on the wiki's Bosses page.
///
/// `special_rewards` lists every item linked with a `plink`-style template anywhere in the row.
/// That is mostly the "Special rewards" column, but may include an item linked in another column,
/// so treat it as a hint for cross-checking, not as drop data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BossRow {
    pub page: String,
    pub special_rewards: Vec<String>,
}

/// One row of the wiki's table of boss pets that unlock from an item drop.
///
/// `item` is the unlock item, which is what drops and what the Adventurer's Log reports, not the
/// pet itself. `bosses` holds every boss page linked in the row's boss column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PetUnlock {
    pub item: String,
    pub bosses: Vec<String>,
}

/// Whether a heading names a section of a boss's unique drops.
///
/// Boss pages are not consistent: newer ones use "Unique" or "Uniques", older ones list their
/// uniques as a "Pre-roll", and others use "Unique items", "Unique drops (100%+ enrage)",
/// "Unique rewards" or "Signature drops".
pub fn is_unique_heading(line: &str) -> bool {
    let line = decode_entities(line);
    let line = line.trim();
    line.starts_with("Unique") || line.starts_with("Pre-roll") || line == "Signature drops"
}

/// Compares a section heading with plain text, decoding the HTML entities the API leaves in.
pub fn heading_is(line: &str, heading: &str) -> bool {
    decode_entities(line).trim() == heading
}

/// Returns the item names of every `DropsLine` template in some wikitext, in order of appearance.
///
/// Every template whose name starts with `DropsLine` counts, which covers the variants boss pages
/// use, such as `DropsLineReward` and `DropsLineRW`. The item is the template's `name` parameter;
/// a `name` inside a nested template such as `{{DropNote|name=...}}` is ignored.
pub fn drop_names(wikitext: &str) -> Vec<String> {
    templates(wikitext, "DropsLine")
        .into_iter()
        .filter_map(|params| named_param(&params, "name"))
        .collect()
}

/// Reads the boss rows from the wikitext of one table on the Bosses page.
///
/// The boss is the first wiki link in a row that is not a file. Rows without one, such as the
/// header, are skipped.
pub fn boss_rows(table: &str) -> Vec<BossRow> {
    rows(table)
        .filter_map(|row| {
            let page = cells(row)
                .into_iter()
                .find_map(|cell| links(cell).into_iter().next())?;
            let special_rewards = templates(row, "plink")
                .into_iter()
                .filter_map(|params| params.into_iter().nth(1))
                .collect();
            Some(BossRow {
                page,
                special_rewards,
            })
        })
        .collect()
}

/// Reads the table of boss pets that unlock from an item drop.
///
/// Each row starts with the pet, then its boss or bosses, then the unlock item, all as separate
/// cells. Rows without an unlock item are skipped.
pub fn pet_unlocks(table: &str) -> Vec<PetUnlock> {
    rows(table)
        .filter_map(|row| {
            let cells = cells(row);
            let bosses = links(cells.get(1)?);
            let item = templates(cells.get(2)?, "plink")
                .into_iter()
                .find_map(|params| params.into_iter().nth(1))?;
            Some(PetUnlock { item, bosses })
        })
        .collect()
}

/// Splits a wikitable into the text of its rows, which start at lines beginning with `|-`.
fn rows(table: &str) -> impl Iterator<Item = &str> {
    table.split("\n|-").skip(1)
}

/// Returns the cells of one table row: the text of each line that starts a cell with `|`.
fn cells(row: &str) -> Vec<&str> {
    row.lines()
        .filter_map(|line| line.strip_prefix('|'))
        .filter(|cell| !cell.starts_with('-') && !cell.starts_with('}'))
        .map(str::trim)
        .collect()
}

/// Returns the targets of the wiki links in some wikitext, leaving out files and categories.
fn links(text: &str) -> Vec<String> {
    text.split("[[")
        .skip(1)
        .filter_map(|rest| {
            let inner = &rest[..rest.find("]]")?];
            let target = inner.split('|').next()?.trim();
            let lower = target.to_ascii_lowercase();
            if target.is_empty() || lower.starts_with("file:") || lower.starts_with("category:") {
                None
            } else {
                Some(target.to_string())
            }
        })
        .collect()
}

/// Finds every template whose name starts with `prefix` and returns its top-level parameters.
///
/// The first entry of each result is the template's own name. Parameters are split on `|` only
/// outside nested templates and links, so `{{DropNote|name=x}}` stays inside one parameter.
fn templates(text: &str, prefix: &str) -> Vec<Vec<String>> {
    let opener = format!("{{{{{prefix}");
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(&opener) {
        let body = &rest[start + 2..];
        match split_template(body) {
            Some((params, length)) => {
                found.push(params);
                rest = &body[length..];
            }
            None => break,
        }
    }
    found
}

/// Splits the body of a template, starting just after its opening `{{`, into top-level
/// parameters, and returns them with the length consumed up to and including the closing `}}`.
/// Returns `None` if the template is never closed.
fn split_template(body: &str) -> Option<(Vec<String>, usize)> {
    let mut params = Vec::new();
    let mut current = String::new();
    let mut depth = 0usize;
    let mut chars = body.char_indices().peekable();

    while let Some((position, character)) = chars.next() {
        let next = chars.peek().map(|&(_, next)| next);
        match (character, next) {
            ('{', Some('{')) | ('[', Some('[')) => {
                depth += 1;
                current.push(character);
                current.push(character);
                chars.next();
            }
            ('}', Some('}')) if depth == 0 => {
                params.push(current.trim().to_string());
                return Some((params, position + 2));
            }
            ('}', Some('}')) | (']', Some(']')) => {
                depth = depth.saturating_sub(1);
                current.push(character);
                current.push(character);
                chars.next();
            }
            ('|', _) if depth == 0 => params.push(std::mem::take(&mut current).trim().to_string()),
            _ => current.push(character),
        }
    }
    None
}

/// Returns the value of a `key=value` parameter, if present and not empty.
fn named_param(params: &[String], key: &str) -> Option<String> {
    params.iter().skip(1).find_map(|param| {
        let (name, value) = param.split_once('=')?;
        let value = value.trim();
        (name.trim() == key && !value.is_empty()).then(|| value.to_string())
    })
}

/// Decodes the few HTML entities that appear in wiki headings.
fn decode_entities(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&#39;", "'")
        .replace("&#039;", "'")
        .replace("&quot;", "\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_headings_cover_the_variants_boss_pages_use() {
        for heading in [
            "Unique",
            "Uniques",
            "Unique items",
            "Unique drops (100%+ enrage)",
            "Unique (5 mechanics)",
            "Unique rewards",
            "Pre-roll",
            "Pre-rolls",
            "Signature drops",
        ] {
            assert!(is_unique_heading(heading), "{heading}");
        }
        for heading in [
            "Main drop",
            "Tertiary",
            "Commons",
            "Rare drop table",
            "Drops",
        ] {
            assert!(!is_unique_heading(heading), "{heading}");
        }
    }

    #[test]
    fn headings_are_compared_with_entities_decoded() {
        assert!(heading_is("Raksha &amp; Reiniger", "Raksha & Reiniger"));
        assert!(heading_is(
            "Linza the Disgraced&#39;s equipment",
            "Linza the Disgraced's equipment"
        ));
        assert!(!heading_is("Main", "Unique"));
    }

    #[test]
    fn drop_names_reads_every_drops_line_variant_and_ignores_nested_names() {
        let wikitext = "{{DropsTableHead}}\n\
            {{DropsLine|name=Devourer's Guard|quantity=1|rarity=1/4800}}\n\
            {{DropsLineReward|name=Croesus foultorch|quantity=1|raritynotes={{DropNote|name=unique|Needs 60 contribution.}}}}\n\
            {{DropsLineRW|quantity=1|name=Ahrim's hood|rarity=1/2628}}\n\
            {{DropsTableBottom}}";

        assert_eq!(
            drop_names(wikitext),
            ["Devourer's Guard", "Croesus foultorch", "Ahrim's hood"]
        );
    }

    #[test]
    fn drop_names_handles_expressions_and_links_inside_parameters() {
        let wikitext = "{{DropsLine|name=Teci|quantity=1000-1750|rarity=1/{{#expr:1/(19/20) round 2}}|raritynotes=See [[luck|tier 4 luck]].}}\n\
            {{DropsLine|name=Seismic wand|quantity=1}}";

        assert_eq!(drop_names(wikitext), ["Teci", "Seismic wand"]);
    }

    #[test]
    fn drop_names_skips_a_line_without_a_name() {
        assert!(drop_names("{{DropsLine|quantity=1}}").is_empty());
        assert!(drop_names("{{DropsLine|name=|quantity=1}}").is_empty());
    }

    #[test]
    fn an_unclosed_template_is_ignored() {
        assert!(drop_names("{{DropsLine|name=Broken").is_empty());
    }

    const BOSS_TABLE: &str = "==Combat bosses==\n\
        {| class=\"wikitable sortable\"\n\
        ! class=\"unsortable\" |\n\
        ! Name\n\
        ! Special rewards\n\
        \n\
        |-\n\
        | [[File:Amascut, the Devourer.png|64px]]\n\
        | [[Amascut, the Devourer]]\n\
        | 9999\n\
        |\n\
        * Completion of {{QuestIcon|Eclipse of the Heart}}\n\
        | \n\
        * {{plink|Shard of Genesis Essence}}\n\
        * {{plink|Tumeken's resplendence equipment|pic=Mask of Tumeken's resplendence}}\n\
        |-\n\
        | [[File:The Ambassador.png|64px]]\n\
        | [[The Ambassador|Ambassador]]\n\
        | {{NA}}\n\
        |\n\
        * {{plink|Eldritch crossbow}}\n\
        |}";

    #[test]
    fn boss_rows_reads_each_boss_page_and_its_linked_rewards() {
        let rows = boss_rows(BOSS_TABLE);

        assert_eq!(
            rows,
            [
                BossRow {
                    page: "Amascut, the Devourer".to_string(),
                    special_rewards: vec![
                        "Shard of Genesis Essence".to_string(),
                        "Tumeken's resplendence equipment".to_string(),
                    ],
                },
                BossRow {
                    page: "The Ambassador".to_string(),
                    special_rewards: vec!["Eldritch crossbow".to_string()],
                },
            ]
        );
    }

    #[test]
    fn pet_unlocks_reads_the_unlock_item_and_every_boss() {
        let table = "{| class=\"wikitable\"\n\
            ! colspan=\"2\" | Boss pet\n\
            ! Boss\n\
            ! colspan=\"2\" | Unlock item\n\
            |- data-rowid=\"{{Achievement ID|TzRek-Jad (achievement)}}\"\n\
            | {{plinkt|TzRek-Jad}}\n\
            | [[TzTok-Jad]] <br/>[[TokHaar-Jad]]\n\
            | {{plinkt|Tzhaar egg}}\n\
            | \n\
            |- data-rowid=\"x\"\n\
            | {{plinkt|King Black Dragonling}}\n\
            | [[King Black Dragon]]\n\
            | {{plinkt|King black dragon scale}}{{Refn|group=n|name=summoning|Needs 99 [[Summoning]].}}\n\
            | 1,000\n\
            |}";

        assert_eq!(
            pet_unlocks(table),
            [
                PetUnlock {
                    item: "Tzhaar egg".to_string(),
                    bosses: vec!["TzTok-Jad".to_string(), "TokHaar-Jad".to_string()],
                },
                PetUnlock {
                    item: "King black dragon scale".to_string(),
                    bosses: vec!["King Black Dragon".to_string()],
                },
            ]
        );
    }

    #[test]
    fn a_pet_row_without_an_unlock_item_is_skipped() {
        let table = "{|\n|- data-rowid=\"Dave\"\n| {{plinkt|Dave}}\n| [[Araxxi]]\n| Drops when Araxxor is in melee form.\n|}";

        assert!(pet_unlocks(table).is_empty());
    }
}
