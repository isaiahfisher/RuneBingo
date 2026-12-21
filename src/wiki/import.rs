use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::db::item_sets::BOSS_PETS_SET;
use crate::runescape::events::clean_item_name;
use crate::wiki::WikiClient;
use crate::wiki::parse::{self, Section};

/// The wiki page listing every boss.
const BOSSES_PAGE: &str = "Bosses";

/// The tables of [`BOSSES_PAGE`] whose bosses are imported.
const BOSS_TABLES: &[&str] = &["Combat bosses", "Skilling bosses"];

/// The wiki page holding the table of boss pets.
const PETS_PAGE: &str = "Boss pets";

/// The section of [`PETS_PAGE`] listing pets that unlock from an item drop. Pets unlocked any
/// other way have no item for the Adventurer's Log to report, so they are not imported.
const PETS_SECTION: &str = "Boss pets unlocked by item drops";

/// Where the generated seed is written when no path is given.
const DEFAULT_OUTPUT: &str = "seeds/wiki_items.sql";

/// Boss pages whose drops are not read from their unique sections, because they have none or
/// because their drops are configured by hand in [`SECTION_SOURCES`], [`FIXED_SETS`] and
/// [`LOOSE_ITEMS`]. Elite Dungeon bosses are covered by a set for their whole dungeon, and the
/// Shadow Reef's bosses by The Ambassador's set.
const MANUAL_PAGES: &[&str] = &[
    "Dagannoth Kings",
    "Rex Matriarchs",
    "The Barrows Brothers",
    "Legiones",
    "TzKal-Zuk",
    "TzTok-Jad",
    "Har-Aken",
    "Silverquill, the Dreadhog",
    "Astellarn",
    "Black Stone Dragon",
    "Verak Lith",
    "Crassian Leviathan",
    "Taraket the Necromancer",
    "Masuta the Ascended",
    "The Sanctum Guardian",
    "Seiryu the Azure Serpent",
];

/// Set names that would otherwise be derived from the page title by [`set_name_for`], for pages
/// whose shortened name collides with another boss.
const SET_NAME_OVERRIDES: &[(&str, &str)] = &[("Nex, Angel of Death", "Nex: Angel of Death drops")];

/// Items left out even when a boss page lists them as unique: currencies, and items that are
/// not worth a tile. Trophy heads are left out by [`is_trophy`].
const EXCLUDED_ITEMS: &[&str] = &["Teci", "Tokkul", "Numbing root", "Ultra-growth potion (1)"];

/// Adventurer's Log spellings that differ from the wiki's name for the same item, keyed by the
/// cleaned wiki name. Add to this when a logged drop fails to match a seeded item.
const API_NAMES: &[(&str, &str)] = &[
    ("Warrior ring", "Warriors' ring"),
    ("Scripture of Wen", "Scriptures of Wen"),
    ("Devourer's Guard", "Devourer's armguard"),
    ("Devourer's nexus (unattuned)", "Devourer's Nexus"),
];

/// Drops read from named sections of a page, for bosses whose drops are split across
/// sub-boss sections or pages. `set` is `None` when the items are imported without a set.
struct SectionSource {
    set: Option<&'static str>,
    page: &'static str,
    headings: &'static [&'static str],
    keep: fn(&str) -> bool,
}

/// The sections read for bosses in [`MANUAL_PAGES`]. Each Legio's tertiary drops are read only
/// for their Ascension items.
const SECTION_SOURCES: &[SectionSource] = &[
    SectionSource {
        set: Some("Dagannoth Kings drops"),
        page: "Dagannoth Kings",
        headings: &["Dagannoth Prime", "Dagannoth Rex", "Dagannoth Supreme"],
        keep: keep_all,
    },
    SectionSource {
        set: Some("Rex Matriarchs drops"),
        page: "Rex Matriarchs",
        headings: &["Orikalka", "Rathis", "Pthentraken", "Osseous"],
        keep: keep_all,
    },
    SectionSource {
        set: Some("Barrows Brothers drops"),
        page: "The Barrows Brothers",
        headings: &[
            "Linza the Disgraced's equipment",
            "Other Barrows equipment",
            "Miscellaneous rare items",
        ],
        keep: keep_all,
    },
    legio("Legio Primus"),
    legio("Legio Secundus"),
    legio("Legio Tertius"),
    legio("Legio Quartus"),
    legio("Legio Quintus"),
    legio("Legio Sextus"),
];

/// Sets whose items are listed by hand, for groupings the wiki's tables do not provide.
const FIXED_SETS: &[(&str, &[&str])] = &[
    (
        "Dag rings",
        &[
            "Seers' ring",
            "Warrior ring",
            "Archers' ring",
            "Berserker ring",
        ],
    ),
    (
        "Rex Matriarch hearts",
        &[
            "Heart of the Warrior",
            "Heart of the Archer",
            "Heart of the Seer",
            "Heart of the Berserker",
        ],
    ),
    (
        "TzKal-Zuk drops",
        &[
            "Scripture of Ful",
            "Magma Tempest ability codex",
            "Obsidian blade",
            "Magma core",
            "Ancient hilt",
        ],
    ),
    (
        "Dragonkin Laboratory drops",
        &[
            "Greater Flurry ability codex",
            "Greater Fury ability codex",
            "Greater Barge ability codex",
        ],
    ),
    (
        "Temple of Aminishi drops",
        &["Masuta's warspear", "Seiryu's claw"],
    ),
    (
        "Ascension signets",
        &[
            "Ascension signet I",
            "Ascension signet II",
            "Ascension signet III",
            "Ascension signet IV",
            "Ascension signet V",
            "Ascension signet VI",
        ],
    ),
];

/// Items added to a boss's set by hand, for uniques its page lists outside the sections the
/// import reads, such as hard mode drops.
const EXTRA_SET_ITEMS: &[(&str, &str)] = &[("Arch-Glacor drops", "Frozen core of Leng")];

/// Items imported without any set.
const LOOSE_ITEMS: &[&str] = &[
    "Fire cape",
    "TokHaar-Kal-Ket",
    "TokHaar-Kal-Mej",
    "TokHaar-Kal-Mor",
    "TokHaar-Kal-Xil",
    "Ancient scale",
    "Tectonic energy",
    "Draconic visage",
    "Colossal bone",
    "Latent Offering",
];

/// The set a pet joins, besides [`BOSS_PETS_SET`], when the pets table names a boss that is not
/// a page in the boss tables or is one of [`MANUAL_PAGES`], or names a boss differently from its
/// page, such as "Vindicta" for "Vindicta & Gorvek". Bosses missing here and from the boss
/// tables get no boss set for their pet.
const PET_BOSS_SETS: &[(&str, &str)] = &[
    ("Dagannoth Kings", "Dagannoth Kings drops"),
    ("Dagannoth Prime", "Dagannoth Kings drops"),
    ("Dagannoth Rex", "Dagannoth Kings drops"),
    ("Dagannoth Supreme", "Dagannoth Kings drops"),
    ("Rex Matriarchs", "Rex Matriarchs drops"),
    ("Orikalka", "Rex Matriarchs drops"),
    ("Rathis", "Rex Matriarchs drops"),
    ("Pthentraken", "Rex Matriarchs drops"),
    ("TzKal-Zuk", "TzKal-Zuk drops"),
    ("Astellarn", "Dragonkin Laboratory drops"),
    ("Verak Lith", "Dragonkin Laboratory drops"),
    ("Black Stone Dragon", "Dragonkin Laboratory drops"),
    ("Masuta the Ascended", "Temple of Aminishi drops"),
    ("Seiryu the Azure Serpent", "Temple of Aminishi drops"),
    ("The Sanctum Guardian", "Temple of Aminishi drops"),
    ("Araxxor", "Araxxi drops"),
    ("Vindicta", "Vindicta & Gorvek drops"),
    ("Crassian Leviathan", "Ambassador drops"),
    ("Taraket the Necromancer", "Ambassador drops"),
];

/// Bosses from seasonal events, whose pets are not imported at all because they cannot be
/// obtained during most bingos.
const SEASONAL_PET_BOSSES: &[&str] = &["Clawdia", "Snowverload"];

/// Builds a [`SectionSource`] for one Legio's Ascension items.
const fn legio(page: &'static str) -> SectionSource {
    SectionSource {
        set: None,
        page,
        headings: &["Tertiary"],
        keep: is_ascension_item,
    }
}

/// Keeps every item of a section.
fn keep_all(_: &str) -> bool {
    true
}

/// Whether a Legio drop is one of the Ascension items: signets, corrupted signets, keystones
/// and grips.
fn is_ascension_item(name: &str) -> bool {
    name.contains("Ascension")
}

/// Whether an item is a boss's trophy head, which drops for slayer and display, not as loot.
fn is_trophy(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.ends_with(" head") || lower.ends_with(" heads")
}

/// Derives a boss's set name from its wiki page title.
///
/// The title is cut at its first comma and loses a leading "The", so "Amascut, the Devourer"
/// becomes "Amascut drops" and "The Ambassador" becomes "Ambassador drops", unless
/// [`SET_NAME_OVERRIDES`] names the page.
fn set_name_for(page: &str) -> String {
    if let Some((_, name)) = SET_NAME_OVERRIDES.iter().find(|(from, _)| *from == page) {
        return (*name).to_string();
    }
    let short = page.split(',').next().unwrap_or(page).trim();
    let short = short.strip_prefix("The ").unwrap_or(short);
    format!("{short} drops")
}

/// Reduces a page title to lowercase letters and digits, so titles that differ only in case or
/// punctuation, such as "Seiryu, the Azure Serpent" and "Seiryu the Azure Serpent", compare equal.
fn title_key(title: &str) -> String {
    title
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|character| character.to_ascii_lowercase())
        .collect()
}

/// An item as it will be seeded.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CatalogItem {
    name: String,
    api_name: Option<String>,
}

/// The items and item sets an import produces, before they are written out as SQL.
///
/// Items are keyed by their lowercased cleaned name, matching the database's case-insensitive
/// unique index, so the same item found on several pages is stored once with the first
/// spelling seen. Sets refer to items by the same key.
#[derive(Debug, Default)]
struct Catalog {
    items: BTreeMap<String, CatalogItem>,
    sets: BTreeMap<String, BTreeSet<String>>,
    excluded: BTreeSet<String>,
}

impl Catalog {
    /// Adds an item, and adds it to `set` when one is given.
    ///
    /// The name is cleaned like an Adventurer's Log drop, so the seeded name matches what
    /// [`crate::db::items::get_or_create`] resolves. Excluded items and trophies are recorded in
    /// `excluded` instead and never added.
    fn add(&mut self, set: Option<&str>, raw_name: &str) {
        let name = clean_item_name(raw_name);
        if name.is_empty() {
            return;
        }
        if is_trophy(&name)
            || EXCLUDED_ITEMS
                .iter()
                .any(|excluded| excluded.eq_ignore_ascii_case(&name))
        {
            self.excluded.insert(name);
            return;
        }

        let key = name.to_lowercase();
        self.items.entry(key.clone()).or_insert(CatalogItem {
            name,
            api_name: None,
        });
        if let Some(set) = set {
            self.sets.entry(set.to_string()).or_default().insert(key);
        }
    }

    /// Whether an item with this name, cleaned and ignoring case, is in the catalog.
    fn contains(&self, raw_name: &str) -> bool {
        self.items
            .contains_key(&clean_item_name(raw_name).to_lowercase())
    }

    /// Whether `set` holds an item with this name, cleaned and ignoring case.
    fn set_contains(&self, set: &str, raw_name: &str) -> bool {
        self.sets
            .get(set)
            .is_some_and(|items| items.contains(&clean_item_name(raw_name).to_lowercase()))
    }

    /// Applies [`API_NAMES`] and returns the wiki names it lists that are not in the catalog.
    fn apply_api_names(&mut self) -> Vec<&'static str> {
        let mut missing = Vec::new();
        for (wiki_name, api_name) in API_NAMES {
            match self.items.get_mut(&wiki_name.to_lowercase()) {
                Some(item) => item.api_name = Some((*api_name).to_string()),
                None => missing.push(*wiki_name),
            }
        }
        missing
    }
}

/// What an import found that needs a person to look at.
#[derive(Debug, Default)]
struct Report {
    bosses_without_items: Vec<String>,
    pets_without_boss_set: Vec<String>,
    unmatched_special_rewards: Vec<(String, String)>,
    missing_api_names: Vec<&'static str>,
}

/// Runs the import: reads the wiki, builds the catalog, writes the seed and prints a report.
///
/// `output` is the seed file to write, [`DEFAULT_OUTPUT`] relative to the working directory
/// when `None`. Nothing touches the database; load the seed with `psql` afterwards.
///
/// # Errors
/// Returns an error if a wiki request fails, a page has an unexpected shape, two bosses produce
/// the same set name, or the seed cannot be written.
pub async fn run(output: Option<PathBuf>) -> Result<()> {
    let client = WikiClient::new()?;
    let mut catalog = Catalog::default();
    let mut report = Report::default();

    let bosses = boss_rows(&client).await?;
    check_set_names_are_unique(&bosses)?;

    for boss in bosses
        .iter()
        .filter(|boss| !MANUAL_PAGES.contains(&boss.page.as_str()))
    {
        tracing::info!("reading {}", boss.page);
        let set = set_name_for(&boss.page);
        let names = unique_drops(&client, &boss.page).await?;
        if names.is_empty() {
            report.bosses_without_items.push(boss.page.clone());
        }
        for name in names {
            catalog.add(Some(&set), &name);
        }
    }

    for source in SECTION_SOURCES {
        tracing::info!("reading {}", source.page);
        for name in section_drops(&client, source.page, source.headings).await? {
            if (source.keep)(&name) {
                catalog.add(source.set, &name);
            }
        }
    }

    for (set, items) in FIXED_SETS {
        for item in *items {
            catalog.add(Some(set), item);
        }
    }
    for (set, item) in EXTRA_SET_ITEMS {
        catalog.add(Some(set), item);
    }
    for item in LOOSE_ITEMS {
        catalog.add(None, item);
    }

    tracing::info!("reading {PETS_PAGE}");
    for pet in pet_unlocks(&client).await? {
        if is_seasonal_pet(&pet) {
            continue;
        }
        catalog.add(Some(BOSS_PETS_SET), &pet.item);
        match pet_boss_set(&pet.bosses, &bosses) {
            Some(set) => catalog.add(Some(&set), &pet.item),
            None => report.pets_without_boss_set.push(format!(
                "{} ({})",
                pet.item,
                pet.bosses.join(", ")
            )),
        }
    }

    for boss in bosses
        .iter()
        .filter(|boss| !MANUAL_PAGES.contains(&boss.page.as_str()))
    {
        let set = set_name_for(&boss.page);
        for reward in &boss.special_rewards {
            if !catalog.set_contains(&set, reward) {
                report
                    .unmatched_special_rewards
                    .push((set.clone(), reward.clone()));
            }
        }
    }

    report.missing_api_names = catalog.apply_api_names();

    let output = output.unwrap_or_else(|| PathBuf::from(DEFAULT_OUTPUT));
    write_seed(&output, &render_sql(&catalog))?;
    print_report(&catalog, &report, &output);
    Ok(())
}

/// Reads the bosses of every table in [`BOSS_TABLES`].
async fn boss_rows(client: &WikiClient) -> Result<Vec<parse::BossRow>> {
    let sections = client.sections(BOSSES_PAGE).await?;
    let mut bosses = Vec::new();
    for table in BOSS_TABLES {
        let section = find_section(&sections, table)
            .with_context(|| format!("the {BOSSES_PAGE} page has no {table:?} section"))?;
        let wikitext = client.section_wikitext(BOSSES_PAGE, &section.index).await?;
        let rows = parse::boss_rows(&wikitext);
        if rows.is_empty() {
            bail!("no bosses found in the {table:?} table");
        }
        bosses.extend(rows);
    }
    Ok(bosses)
}

/// Fails if two imported bosses would share a set name, which would silently merge their sets.
fn check_set_names_are_unique(bosses: &[parse::BossRow]) -> Result<()> {
    let mut seen = BTreeMap::new();
    for boss in bosses
        .iter()
        .filter(|boss| !MANUAL_PAGES.contains(&boss.page.as_str()))
    {
        if let Some(other) = seen.insert(set_name_for(&boss.page), &boss.page) {
            bail!(
                "{other:?} and {:?} both produce the set name {:?}; add one to SET_NAME_OVERRIDES",
                boss.page,
                set_name_for(&boss.page)
            );
        }
    }
    Ok(())
}

/// Returns the item names in every unique-drops section of a boss page.
async fn unique_drops(client: &WikiClient, page: &str) -> Result<Vec<String>> {
    let sections = client.sections(page).await?;
    let mut names = Vec::new();
    for section in sections
        .iter()
        .filter(|section| parse::is_unique_heading(&section.line))
    {
        let wikitext = client.section_wikitext(page, &section.index).await?;
        names.extend(parse::drop_names(&wikitext));
    }
    Ok(names)
}

/// Returns the item names in the named sections of a page.
///
/// # Errors
/// Returns an error if any heading is missing, so a renamed section is noticed instead of
/// silently dropping its items.
async fn section_drops(client: &WikiClient, page: &str, headings: &[&str]) -> Result<Vec<String>> {
    let sections = client.sections(page).await?;
    let mut names = Vec::new();
    for heading in headings {
        let section = find_section(&sections, heading)
            .with_context(|| format!("{page:?} has no {heading:?} section"))?;
        let wikitext = client.section_wikitext(page, &section.index).await?;
        names.extend(parse::drop_names(&wikitext));
    }
    Ok(names)
}

/// Reads the table of pets that unlock from an item drop.
async fn pet_unlocks(client: &WikiClient) -> Result<Vec<parse::PetUnlock>> {
    let sections = client.sections(PETS_PAGE).await?;
    let section = find_section(&sections, PETS_SECTION)
        .with_context(|| format!("the {PETS_PAGE} page has no {PETS_SECTION:?} section"))?;
    let wikitext = client.section_wikitext(PETS_PAGE, &section.index).await?;
    let pets = parse::pet_unlocks(&wikitext);
    if pets.is_empty() {
        bail!("no pets found in the {PETS_SECTION:?} table");
    }
    Ok(pets)
}

/// Picks the boss set a pet belongs to from the bosses its row links to.
///
/// A boss that is an imported boss page gives that boss's set; any other boss is looked up in
/// [`PET_BOSS_SETS`]. The first boss that resolves wins.
fn pet_boss_set(pet_bosses: &[String], bosses: &[parse::BossRow]) -> Option<String> {
    pet_bosses.iter().find_map(|pet_boss| {
        let key = title_key(pet_boss);
        if let Some((_, set)) = PET_BOSS_SETS
            .iter()
            .find(|(alias, _)| title_key(alias) == key)
        {
            return Some((*set).to_string());
        }
        bosses
            .iter()
            .filter(|boss| !MANUAL_PAGES.contains(&boss.page.as_str()))
            .find(|boss| title_key(&boss.page) == key)
            .map(|boss| set_name_for(&boss.page))
    })
}

/// Whether a pet comes from one of the [`SEASONAL_PET_BOSSES`].
fn is_seasonal_pet(pet: &parse::PetUnlock) -> bool {
    pet.bosses.iter().any(|boss| {
        SEASONAL_PET_BOSSES
            .iter()
            .any(|seasonal| title_key(seasonal) == title_key(boss))
    })
}

/// Finds a section by its heading text.
fn find_section<'a>(sections: &'a [Section], heading: &str) -> Option<&'a Section> {
    sections
        .iter()
        .find(|section| parse::heading_is(&section.line, heading))
}

/// Renders the catalog as an idempotent SQL seed.
///
/// Items are upserted by name, refreshing `api_name`; sets and memberships are inserted only if
/// missing. Running it again changes nothing, and it never deletes, so items or sets created
/// another way are left alone.
fn render_sql(catalog: &Catalog) -> String {
    let mut sql = String::from("BEGIN;\n\n");

    if !catalog.items.is_empty() {
        sql.push_str("INSERT INTO pvm_bingo.items (name, api_name) VALUES\n");
        let rows: Vec<String> = catalog
            .items
            .values()
            .map(|item| {
                let api_name = item
                    .api_name
                    .as_deref()
                    .map_or_else(|| "NULL".to_string(), quote);
                format!("    ({}, {api_name})", quote(&item.name))
            })
            .collect();
        sql.push_str(&rows.join(",\n"));
        sql.push_str(
            "\nON CONFLICT ((LOWER(name))) DO UPDATE SET api_name = EXCLUDED.api_name;\n\n",
        );
    }

    if !catalog.sets.is_empty() {
        sql.push_str("INSERT INTO pvm_bingo.item_sets (name) VALUES\n");
        let rows: Vec<String> = catalog
            .sets
            .keys()
            .map(|set| format!("    ({})", quote(set)))
            .collect();
        sql.push_str(&rows.join(",\n"));
        sql.push_str("\nON CONFLICT ((LOWER(name))) DO NOTHING;\n\n");

        sql.push_str(
            "INSERT INTO pvm_bingo.item_set_items (item_set_id, item_id)\n\
             SELECT s.id, i.id\n\
             FROM (VALUES\n",
        );
        let mut rows = Vec::new();
        for (set, keys) in &catalog.sets {
            for key in keys {
                let item = &catalog.items[key];
                rows.push(format!("    ({}, {})", quote(set), quote(&item.name)));
            }
        }
        sql.push_str(&rows.join(",\n"));
        sql.push_str(
            "\n) AS v (set_name, item_name)\n\
             JOIN pvm_bingo.item_sets s ON LOWER(s.name) = LOWER(v.set_name)\n\
             JOIN pvm_bingo.items i ON LOWER(i.name) = LOWER(v.item_name)\n\
             ON CONFLICT DO NOTHING;\n\n",
        );
    }

    sql.push_str("COMMIT;\n");
    sql
}

/// Quotes a string as a SQL literal.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// Writes the seed, creating its directory if needed.
fn write_seed(path: &Path, sql: &str) -> Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    std::fs::write(path, sql).with_context(|| format!("failed to write {}", path.display()))
}

/// Prints what was written and everything in the report that needs review.
fn print_report(catalog: &Catalog, report: &Report, output: &Path) {
    let mut text = String::new();
    let _ = writeln!(
        text,
        "Wrote {} items and {} sets to {}",
        catalog.items.len(),
        catalog.sets.len(),
        output.display()
    );
    for (set, items) in &catalog.sets {
        let names: Vec<&str> = items
            .iter()
            .map(|key| catalog.items[key].name.as_str())
            .collect();
        let _ = writeln!(text, "  {set} ({}): {}", names.len(), names.join("; "));
    }
    let loose: Vec<&str> = catalog
        .items
        .iter()
        .filter(|(key, _)| !catalog.sets.values().any(|items| items.contains(*key)))
        .map(|(_, item)| item.name.as_str())
        .collect();
    let _ = writeln!(text, "Items in no set: {}", loose.join("; "));
    let excluded: Vec<&str> = catalog.excluded.iter().map(String::as_str).collect();
    let _ = writeln!(text, "Excluded: {}", excluded.join("; "));

    if !report.bosses_without_items.is_empty() {
        let _ = writeln!(
            text,
            "Bosses with no unique drops found: {}",
            report.bosses_without_items.join("; ")
        );
    }
    if !report.pets_without_boss_set.is_empty() {
        let _ = writeln!(
            text,
            "Pets only in {BOSS_PETS_SET}: {}",
            report.pets_without_boss_set.join("; ")
        );
    }
    if !report.missing_api_names.is_empty() {
        let _ = writeln!(
            text,
            "API_NAMES entries with no matching item: {}",
            report.missing_api_names.join("; ")
        );
    }
    if !report.unmatched_special_rewards.is_empty() {
        let _ = writeln!(
            text,
            "Special rewards on the Bosses page missing from the boss's set:"
        );
        for (set, reward) in &report.unmatched_special_rewards {
            let note = if catalog.contains(reward) {
                " (seeded in another set)"
            } else {
                ""
            };
            let _ = writeln!(text, "  {set}: {reward}{note}");
        }
    }
    print!("{text}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::PgPool;

    #[test]
    fn set_names_are_shortened_from_the_page_title() {
        assert_eq!(set_name_for("Amascut, the Devourer"), "Amascut drops");
        assert_eq!(set_name_for("The Ambassador"), "Ambassador drops");
        assert_eq!(set_name_for("Vindicta & Gorvek"), "Vindicta & Gorvek drops");
        assert_eq!(
            set_name_for("The Gate of Elidinis"),
            "Gate of Elidinis drops"
        );
        assert_eq!(
            set_name_for("Nex, Angel of Death"),
            "Nex: Angel of Death drops"
        );
    }

    #[test]
    fn title_keys_ignore_case_and_punctuation() {
        assert_eq!(
            title_key("Seiryu, the Azure Serpent"),
            title_key("Seiryu the Azure Serpent")
        );
        assert_eq!(
            title_key("Black stone dragon"),
            title_key("Black Stone Dragon")
        );
        assert_ne!(title_key("Nex"), title_key("Nex, Angel of Death"));
    }

    #[test]
    fn trophies_currencies_and_unwanted_items_are_excluded() {
        let mut catalog = Catalog::default();
        for name in [
            "Araxxor's head",
            "Dagannoth king heads",
            "Teci",
            "Numbing root",
            "Ultra-growth potion (1)",
            "Araxxi's fang",
        ] {
            catalog.add(Some("Araxxi drops"), name);
        }

        assert_eq!(catalog.items.len(), 1);
        assert!(catalog.contains("Araxxi's fang"));
        assert_eq!(catalog.excluded.len(), 5);
    }

    #[test]
    fn names_are_cleaned_and_merged_ignoring_case() {
        let mut catalog = Catalog::default();
        catalog.add(Some("Amascut drops"), "The Devourer's nexus (unattuned)");
        catalog.add(Some(BOSS_PETS_SET), "the devourer's NEXUS (unattuned)");

        assert_eq!(catalog.items.len(), 1);
        assert_eq!(
            catalog.items["devourer's nexus (unattuned)"].name,
            "Devourer's nexus (unattuned)"
        );
        assert!(catalog.set_contains("Amascut drops", "Devourer's nexus (unattuned)"));
        assert!(catalog.set_contains(BOSS_PETS_SET, "Devourer's nexus (unattuned)"));
    }

    #[test]
    fn api_names_are_applied_and_unknown_ones_reported() {
        let mut catalog = Catalog::default();
        catalog.add(None, "Warrior ring");

        let missing = catalog.apply_api_names();

        assert_eq!(
            catalog.items["warrior ring"].api_name.as_deref(),
            Some("Warriors' ring")
        );
        assert!(missing.contains(&"Devourer's Guard"));
        assert!(!missing.contains(&"Warrior ring"));
    }

    fn row(page: &str) -> parse::BossRow {
        parse::BossRow {
            page: page.to_string(),
            special_rewards: Vec::new(),
        }
    }

    #[test]
    fn a_pet_joins_its_boss_set_through_the_page_or_an_alias() {
        let bosses = [row("Raksha, the Shadow Colossus"), row("Dagannoth Kings")];

        assert_eq!(
            pet_boss_set(&["Raksha, the Shadow Colossus".to_string()], &bosses),
            Some("Raksha drops".to_string())
        );
        assert_eq!(
            pet_boss_set(&["Dagannoth Rex".to_string()], &bosses),
            Some("Dagannoth Kings drops".to_string())
        );
        assert_eq!(
            pet_boss_set(&["Seiryu, the Azure Serpent".to_string()], &bosses),
            Some("Temple of Aminishi drops".to_string())
        );
        assert_eq!(pet_boss_set(&["TzTok-Jad".to_string()], &bosses), None);
    }

    #[test]
    fn pets_from_seasonal_bosses_are_recognised() {
        let pet = |boss: &str| parse::PetUnlock {
            item: "Some pet item".to_string(),
            bosses: vec![boss.to_string()],
        };

        assert!(is_seasonal_pet(&pet("Clawdia")));
        assert!(is_seasonal_pet(&pet("Snowverload")));
        assert!(!is_seasonal_pet(&pet("Kalphite King")));
    }

    #[test]
    fn colliding_set_names_are_rejected() {
        assert!(check_set_names_are_unique(&[row("Nex"), row("Nex, Angel of Death")]).is_ok());
        assert!(check_set_names_are_unique(&[row("Telos, the Warden"), row("Telos")]).is_err());
    }

    #[test]
    fn rendered_sql_quotes_names() {
        let mut catalog = Catalog::default();
        catalog.add(Some("Kree'arra drops"), "Armadyl hilt");

        let sql = render_sql(&catalog);

        assert!(sql.contains("('Kree''arra drops')"));
        assert!(sql.contains("('Armadyl hilt', NULL)"));
    }

    fn sample_catalog() -> Catalog {
        let mut catalog = Catalog::default();
        catalog.add(Some("Amascut drops"), "Devourer's Guard");
        catalog.add(Some("Amascut drops"), "The Devourer's nexus (unattuned)");
        catalog.add(Some(BOSS_PETS_SET), "Amascut's promise");
        catalog.add(Some("Amascut drops"), "Amascut's promise");
        catalog.add(None, "Fire cape");
        catalog.apply_api_names();
        catalog
    }

    #[sqlx::test]
    async fn the_seed_loads_and_can_be_run_twice(pool: PgPool) {
        let sql = render_sql(&sample_catalog());

        sqlx::raw_sql(sqlx::AssertSqlSafe(sql.clone()))
            .execute(&pool)
            .await
            .unwrap();
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql.clone()))
            .execute(&pool)
            .await
            .unwrap();

        let items: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pvm_bingo.items")
            .fetch_one(&pool)
            .await
            .unwrap();
        let members: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM pvm_bingo.item_set_items si
             JOIN pvm_bingo.item_sets s ON s.id = si.item_set_id
             WHERE s.name = 'Amascut drops'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(items, 4);
        assert_eq!(members, 3);
    }

    #[sqlx::test]
    async fn a_seeded_api_name_lets_a_logged_drop_resolve_to_the_wiki_item(pool: PgPool) {
        sqlx::raw_sql(sqlx::AssertSqlSafe(render_sql(&sample_catalog())))
            .execute(&pool)
            .await
            .unwrap();

        let logged = crate::db::items::get_or_create(&pool, "Devourer's Nexus")
            .await
            .unwrap();
        let name: String = sqlx::query_scalar("SELECT name FROM pvm_bingo.items WHERE id = $1")
            .bind(logged)
            .fetch_one(&pool)
            .await
            .unwrap();

        assert_eq!(name, "Devourer's nexus (unattuned)");
    }
}
