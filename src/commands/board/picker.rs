use std::collections::{HashMap, HashSet};

use crate::commands::common::{plural, truncate_label};
use crate::db::catalog::Catalog;
use crate::db::tiles::Target;

pub const BROWSE: &str = "board-browse";
pub const SOURCE: &str = "board-source";
pub const DROP: &str = "board-drop";

const MENU_LIMIT: usize = 25;
const PAGE_SIZE: usize = 23;
const BOSS_SET_SUFFIX: &str = " drops";
const ANY_VALUE: &str = "any";
const OTHER_SETS_VALUE: &str = "other-sets";
const OTHER_ITEMS_VALUE: &str = "other-items";
const SEARCH_VALUE: &str = "search";
const BOSSES_PREFIX: &str = "bosses:";
const PAGE_PREFIX: &str = "page:";

/// Where the picker looks for drops: one group of boss sets, the sets that are not a boss's drops,
/// the items in no boss set, or the results of a typed search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Browse {
    Bosses(usize),
    OtherSets,
    OtherItems,
    Search(String),
}

/// One option of a picker menu, ready to become a Discord select option.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuOption {
    pub label: String,
    pub value: String,
    pub description: String,
    pub selected: bool,
}

/// A picker menu ready to render. At most one of its options is selected, because Discord refuses
/// more default selections than a menu's maximum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Menu {
    pub custom_id: &'static str,
    pub placeholder: String,
    pub options: Vec<MenuOption>,
}

/// A row of a picker menu: an item set, an item, or "any drop" from a set. Indexes point into the
/// catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entry {
    Set(usize),
    Item(usize),
    Any(usize),
}

/// What a menu value asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    Page(usize),
    Set(i64),
    Item(i64),
    Any,
}

/// The board editor's drop picker: up to three menus that narrow the catalog down to one drop.
///
/// The first menu chooses where to look: a group of boss sets (an item set whose name ends in
/// " drops"), the other item sets, the items that are in no boss set, or the latest search. The
/// second lists what is there. Choosing an item set from it opens a third menu with "any drop from
/// the set" and each of its items. Any list longer than Discord's 25 options is split into pages,
/// with previous and next entries inside the menu itself. Everything is answered from the catalog
/// in memory.
pub struct Picker {
    catalog: Catalog,
    item_index: HashMap<i64, usize>,
    set_index: HashMap<i64, usize>,
    boss_groups: Vec<Vec<usize>>,
    other_sets: Vec<usize>,
    other_items: Vec<usize>,
    browse: Browse,
    source_page: usize,
    open_set: Option<usize>,
    drop_page: usize,
}

impl Picker {
    /// Sorts the catalog into boss groups, other sets and other items.
    ///
    /// Boss sets are split into as few groups as fit in one menu each, with the groups kept close
    /// in size so the alphabet splits evenly.
    pub fn new(catalog: Catalog) -> Self {
        let item_index = catalog
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| (item.id, index))
            .collect();
        let set_index = catalog
            .sets
            .iter()
            .enumerate()
            .map(|(index, set)| (set.id, index))
            .collect();
        let (boss_sets, other_sets): (Vec<usize>, Vec<usize>) =
            (0..catalog.sets.len()).partition(|&index| is_boss_set(&catalog.sets[index].name));
        let in_boss_set: HashSet<i64> = boss_sets
            .iter()
            .flat_map(|&index| catalog.sets[index].item_ids.iter().copied())
            .collect();
        let other_items = (0..catalog.items.len())
            .filter(|&index| !in_boss_set.contains(&catalog.items[index].id))
            .collect();
        let mut picker = Self {
            catalog,
            item_index,
            set_index,
            boss_groups: balanced_groups(&boss_sets, MENU_LIMIT),
            other_sets,
            other_items,
            browse: Browse::OtherItems,
            source_page: 0,
            open_set: None,
            drop_page: 0,
        };
        picker.browse = picker.default_browse();
        picker
    }

    /// Shows the items and sets whose names contain `text`, ignoring case. A blank search goes
    /// back to the first group.
    pub fn search(&mut self, text: &str) {
        let text = text.trim();
        self.browse = if text.is_empty() {
            self.default_browse()
        } else {
            Browse::Search(text.to_string())
        };
        self.reset_view();
    }

    /// The current search text, or an empty string when the picker is not showing a search.
    pub fn search_text(&self) -> &str {
        match &self.browse {
            Browse::Search(text) => text,
            _ => "",
        }
    }

    /// Applies a choice made in one of the picker's menus.
    ///
    /// Returns the drop when the choice picked one: an item, or "any drop" from an item set.
    /// Choices that only move around, such as opening a set or turning a page, return `None`, as
    /// do values the picker did not write.
    pub fn handle(&mut self, custom_id: &str, value: &str) -> Option<Target> {
        match custom_id {
            BROWSE => {
                if let Some(browse) = self.parse_browse(value) {
                    self.browse = browse;
                    self.reset_view();
                }
                None
            }
            SOURCE => match parse_choice(value)? {
                Choice::Page(page) => {
                    self.source_page = page;
                    None
                }
                Choice::Set(id) => {
                    self.open_set = self.set_index.get(&id).copied();
                    self.drop_page = 0;
                    None
                }
                Choice::Item(id) => {
                    self.open_set = None;
                    self.item_target(id)
                }
                Choice::Any => None,
            },
            DROP => match parse_choice(value)? {
                Choice::Page(page) => {
                    self.drop_page = page;
                    None
                }
                Choice::Any => self.open_set.map(|index| self.set_target(index)),
                Choice::Item(id) => self.item_target(id),
                Choice::Set(_) => None,
            },
            _ => None,
        }
    }

    /// The menus to show, marking the options that match `current`, the drop already chosen for
    /// the cell.
    ///
    /// A menu with nothing to list is left out, since Discord refuses an empty menu, and the third
    /// menu is only shown while an item set is open.
    pub fn menus(&self, current: Option<&Target>) -> Vec<Menu> {
        let mut menus = Vec::with_capacity(3);
        let browse = self.browse_menu();
        if !browse.options.is_empty() {
            menus.push(browse);
        }
        let source = self.source_entries();
        if !source.is_empty() {
            menus.push(self.paged_menu(
                SOURCE,
                self.source_placeholder(),
                &source,
                self.source_page,
                current,
            ));
        }
        if let Some(set) = self.open_set {
            let drops = self.drop_entries(set);
            menus.push(self.paged_menu(
                DROP,
                "Pick the drop".to_string(),
                &drops,
                self.drop_page,
                current,
            ));
        }
        menus
    }

    /// A line explaining why the second menu is missing, or `None` when it is shown.
    pub fn empty_message(&self) -> Option<String> {
        if !self.source_entries().is_empty() {
            return None;
        }
        Some(match &self.browse {
            Browse::Search(text) => format!("Nothing matches \"{text}\". Try another search."),
            _ if self.catalog.items.is_empty() => {
                "No items are stored yet, so there is nothing to pick.".to_string()
            }
            _ => "There is nothing to pick here.".to_string(),
        })
    }

    fn default_browse(&self) -> Browse {
        if !self.boss_groups.is_empty() {
            Browse::Bosses(0)
        } else if !self.other_sets.is_empty() {
            Browse::OtherSets
        } else {
            Browse::OtherItems
        }
    }

    fn reset_view(&mut self) {
        self.source_page = 0;
        self.open_set = None;
        self.drop_page = 0;
    }

    fn parse_browse(&self, value: &str) -> Option<Browse> {
        if let Some(group) = value.strip_prefix(BOSSES_PREFIX) {
            let group = group.parse().ok()?;
            return (group < self.boss_groups.len()).then_some(Browse::Bosses(group));
        }
        match value {
            OTHER_SETS_VALUE => Some(Browse::OtherSets),
            OTHER_ITEMS_VALUE => Some(Browse::OtherItems),
            SEARCH_VALUE => matches!(self.browse, Browse::Search(_)).then(|| self.browse.clone()),
            _ => None,
        }
    }

    fn source_entries(&self) -> Vec<Entry> {
        match &self.browse {
            Browse::Bosses(group) => self
                .boss_groups
                .get(*group)
                .map(|sets| sets.iter().copied().map(Entry::Set).collect())
                .unwrap_or_default(),
            Browse::OtherSets => self.other_sets.iter().copied().map(Entry::Set).collect(),
            Browse::OtherItems => self.other_items.iter().copied().map(Entry::Item).collect(),
            Browse::Search(text) => self.search_entries(text),
        }
    }

    fn search_entries(&self, text: &str) -> Vec<Entry> {
        let needle = text.to_lowercase();
        let sets = self
            .catalog
            .sets
            .iter()
            .enumerate()
            .filter(|(_, set)| set.name.to_lowercase().contains(&needle))
            .map(|(index, _)| Entry::Set(index));
        let items = self
            .catalog
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.name.to_lowercase().contains(&needle))
            .map(|(index, _)| Entry::Item(index));
        let mut found: Vec<Entry> = items.chain(sets).collect();
        found.sort_by_key(|entry| self.entry_name(*entry).to_lowercase());
        found
    }

    fn drop_entries(&self, set: usize) -> Vec<Entry> {
        let members = self.catalog.sets[set]
            .item_ids
            .iter()
            .filter_map(|id| self.item_index.get(id).copied())
            .map(Entry::Item);
        std::iter::once(Entry::Any(set)).chain(members).collect()
    }

    fn browse_menu(&self) -> Menu {
        let mut options: Vec<MenuOption> = self
            .boss_groups
            .iter()
            .enumerate()
            .map(|(group, sets)| MenuOption {
                label: truncate_label(&self.boss_group_label(sets)),
                value: format!("{BOSSES_PREFIX}{group}"),
                description: if sets.len() == 1 {
                    "1 boss".to_string()
                } else {
                    format!("{} bosses", sets.len())
                },
                selected: self.browse == Browse::Bosses(group),
            })
            .collect();
        if !self.other_sets.is_empty() {
            options.push(MenuOption {
                label: "Other item sets".to_string(),
                value: OTHER_SETS_VALUE.to_string(),
                description: format!(
                    "{} that are not one boss's drops",
                    plural(self.other_sets.len() as i64, "set")
                ),
                selected: self.browse == Browse::OtherSets,
            });
        }
        if !self.other_items.is_empty() {
            options.push(MenuOption {
                label: "Other items".to_string(),
                value: OTHER_ITEMS_VALUE.to_string(),
                description: format!(
                    "{} in no boss set",
                    plural(self.other_items.len() as i64, "item")
                ),
                selected: self.browse == Browse::OtherItems,
            });
        }
        if let Browse::Search(text) = &self.browse {
            options.push(MenuOption {
                label: truncate_label(&format!("Search: {text}")),
                value: SEARCH_VALUE.to_string(),
                description: plural(self.search_entries(text).len() as i64, "result"),
                selected: true,
            });
        }
        Menu {
            custom_id: BROWSE,
            placeholder: "Where is the drop from?".to_string(),
            options,
        }
    }

    fn boss_group_label(&self, sets: &[usize]) -> String {
        let name = |index: usize| strip_boss_suffix(&self.catalog.sets[index].name);
        match (sets.first(), sets.last()) {
            (Some(&first), Some(&last)) if first != last => {
                format!("Bosses: {} to {}", name(first), name(last))
            }
            (Some(&first), _) => format!("Bosses: {}", name(first)),
            _ => "Bosses".to_string(),
        }
    }

    fn source_placeholder(&self) -> String {
        match self.browse {
            Browse::Bosses(_) => "Pick a boss",
            Browse::OtherSets => "Pick an item set",
            Browse::OtherItems => "Pick an item",
            Browse::Search(_) => "Pick a result",
        }
        .to_string()
    }

    fn paged_menu(
        &self,
        custom_id: &'static str,
        placeholder: String,
        entries: &[Entry],
        page: usize,
        current: Option<&Target>,
    ) -> Menu {
        let pages = page_total(entries.len());
        let page = page.min(pages - 1);
        let shown = if pages == 1 {
            entries
        } else {
            let start = page * PAGE_SIZE;
            &entries[start..(start + PAGE_SIZE).min(entries.len())]
        };

        let mut options = Vec::with_capacity(MENU_LIMIT);
        if page > 0 {
            options.push(page_option("← Previous page", page - 1, pages));
        }
        options.extend(shown.iter().map(|entry| self.entry_option(*entry, current)));
        if page + 1 < pages {
            options.push(page_option("Next page →", page + 1, pages));
        }
        let mut seen_selected = false;
        for option in &mut options {
            option.selected &= !seen_selected;
            seen_selected |= option.selected;
        }

        let placeholder = if pages > 1 {
            format!("{placeholder} (page {} of {pages})", page + 1)
        } else {
            placeholder
        };
        Menu {
            custom_id,
            placeholder,
            options,
        }
    }

    fn entry_option(&self, entry: Entry, current: Option<&Target>) -> MenuOption {
        match entry {
            Entry::Set(index) => {
                let set = &self.catalog.sets[index];
                MenuOption {
                    label: truncate_label(&set.name),
                    value: format!("s:{}", set.id),
                    description: format!(
                        "Item set · {}",
                        plural(set.item_ids.len() as i64, "item")
                    ),
                    selected: self.open_set == Some(index),
                }
            }
            Entry::Item(index) => {
                let item = &self.catalog.items[index];
                MenuOption {
                    label: truncate_label(&item.name),
                    value: format!("i:{}", item.id),
                    description: "Single item".to_string(),
                    selected: matches!(current, Some(Target::Item { id, .. }) if *id == item.id),
                }
            }
            Entry::Any(index) => {
                let set = &self.catalog.sets[index];
                MenuOption {
                    label: truncate_label(&format!("Any drop from {}", set.name)),
                    value: ANY_VALUE.to_string(),
                    description: format!(
                        "Counts drops of all {}",
                        plural(set.item_ids.len() as i64, "item")
                    ),
                    selected: matches!(current, Some(Target::Set { id, .. }) if *id == set.id),
                }
            }
        }
    }

    fn entry_name(&self, entry: Entry) -> &str {
        match entry {
            Entry::Set(index) | Entry::Any(index) => &self.catalog.sets[index].name,
            Entry::Item(index) => &self.catalog.items[index].name,
        }
    }

    fn item_target(&self, id: i64) -> Option<Target> {
        let item = &self.catalog.items[*self.item_index.get(&id)?];
        Some(Target::Item {
            id: item.id,
            name: item.name.clone(),
        })
    }

    fn set_target(&self, index: usize) -> Target {
        let set = &self.catalog.sets[index];
        Target::Set {
            id: set.id,
            name: set.name.clone(),
            size: set.item_ids.len() as i64,
        }
    }
}

/// A set's name without the " drops" ending that marks a boss set, compared ignoring case.
fn strip_boss_suffix(name: &str) -> &str {
    let cut = name.len().saturating_sub(BOSS_SET_SUFFIX.len());
    match name.get(cut..) {
        Some(tail) if tail.eq_ignore_ascii_case(BOSS_SET_SUFFIX) => &name[..cut],
        _ => name,
    }
}

/// Whether an item set holds one boss's drops, which the wiki import names "<boss> drops".
fn is_boss_set(name: &str) -> bool {
    let stripped = strip_boss_suffix(name);
    stripped.len() < name.len() && !stripped.trim().is_empty()
}

/// Splits `entries` into the fewest groups of at most `limit`, keeping the groups close in size.
fn balanced_groups(entries: &[usize], limit: usize) -> Vec<Vec<usize>> {
    if entries.is_empty() {
        return Vec::new();
    }
    let groups = entries.len().div_ceil(limit);
    let size = entries.len().div_ceil(groups);
    entries.chunks(size).map(<[usize]>::to_vec).collect()
}

/// How many pages a menu of `entries` options needs. A list that fits in one menu is one page;
/// longer lists show [`PAGE_SIZE`] entries a page, leaving room for the previous and next options.
fn page_total(entries: usize) -> usize {
    if entries <= MENU_LIMIT {
        1
    } else {
        entries.div_ceil(PAGE_SIZE)
    }
}

/// The in-menu option that turns to `page` (zero-based) of `pages`.
fn page_option(label: &str, page: usize, pages: usize) -> MenuOption {
    MenuOption {
        label: label.to_string(),
        value: format!("{PAGE_PREFIX}{page}"),
        description: format!("Show page {} of {pages}", page + 1),
        selected: false,
    }
}

/// Reads a value written by the picker's second or third menu.
fn parse_choice(value: &str) -> Option<Choice> {
    if value == ANY_VALUE {
        return Some(Choice::Any);
    }
    if let Some(page) = value.strip_prefix(PAGE_PREFIX) {
        return page.parse().ok().map(Choice::Page);
    }
    let (kind, id) = value.split_once(':')?;
    let id = id.parse().ok()?;
    match kind {
        "s" => Some(Choice::Set(id)),
        "i" => Some(Choice::Item(id)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::catalog::{CatalogItem, CatalogSet};

    fn item(id: i64, name: &str) -> CatalogItem {
        CatalogItem {
            id,
            name: name.to_string(),
            api_name: None,
        }
    }

    fn set(id: i64, name: &str, item_ids: &[i64]) -> CatalogSet {
        CatalogSet {
            id,
            name: name.to_string(),
            item_ids: item_ids.to_vec(),
        }
    }

    fn sample() -> Picker {
        Picker::new(Catalog {
            items: vec![
                item(1, "Armadyl hilt"),
                item(2, "Bandos hilt"),
                item(3, "Fire cape"),
                item(4, "Seers' ring"),
                item(5, "Zamorak hilt"),
            ],
            sets: vec![
                set(10, "Commander Zilyana drops", &[1]),
                set(11, "Dag rings", &[4]),
                set(12, "General Graardor drops", &[2, 5]),
            ],
        })
    }

    fn values(menu: &Menu) -> Vec<&str> {
        menu.options
            .iter()
            .map(|option| option.value.as_str())
            .collect()
    }

    fn many_items(count: i64) -> Picker {
        Picker::new(Catalog {
            items: (1..=count)
                .map(|id| item(id, &format!("Item {id:03}")))
                .collect(),
            sets: vec![],
        })
    }

    #[test]
    fn boss_sets_are_named_drops_and_everything_else_is_other() {
        assert!(is_boss_set("General Graardor drops"));
        assert!(is_boss_set("Nex: Angel of Death DROPS"));
        assert!(!is_boss_set("Dag rings"));
        assert!(!is_boss_set(" drops"));
        assert_eq!(strip_boss_suffix("Kree'arra drops"), "Kree'arra");
        assert_eq!(strip_boss_suffix("Boss pets"), "Boss pets");
    }

    #[test]
    fn the_first_menu_offers_boss_groups_other_sets_and_other_items() {
        let picker = sample();

        let menus = picker.menus(None);

        assert_eq!(picker.browse, Browse::Bosses(0));
        assert_eq!(menus[0].custom_id, BROWSE);
        assert_eq!(values(&menus[0]), ["bosses:0", "other-sets", "other-items"]);
        assert_eq!(
            menus[0].options[0].label,
            "Bosses: Commander Zilyana to General Graardor"
        );
        assert!(menus[0].options[0].selected);
        assert_eq!(menus[0].options[2].description, "2 items in no boss set");
        assert_eq!(values(&menus[1]), ["s:10", "s:12"]);
        assert_eq!(menus.len(), 2);
    }

    #[test]
    fn other_items_are_the_items_in_no_boss_set() {
        let mut picker = sample();

        assert_eq!(picker.handle(BROWSE, "other-items"), None);
        let menus = picker.menus(None);

        assert_eq!(values(&menus[1]), ["i:3", "i:4"]);
        assert_eq!(menus[1].placeholder, "Pick an item");
    }

    #[test]
    fn opening_a_set_offers_any_drop_and_each_item() {
        let mut picker = sample();

        assert_eq!(picker.handle(SOURCE, "s:12"), None);
        let menus = picker.menus(None);

        assert_eq!(menus.len(), 3);
        assert_eq!(values(&menus[2]), ["any", "i:2", "i:5"]);
        assert_eq!(
            menus[2].options[0].label,
            "Any drop from General Graardor drops"
        );
        assert!(menus[1].options[1].selected);
    }

    #[test]
    fn any_drop_picks_the_set_and_an_item_picks_the_item() {
        let mut picker = sample();
        picker.handle(SOURCE, "s:12");

        assert_eq!(
            picker.handle(DROP, "any"),
            Some(Target::Set {
                id: 12,
                name: "General Graardor drops".to_string(),
                size: 2
            })
        );
        assert_eq!(
            picker.handle(DROP, "i:5"),
            Some(Target::Item {
                id: 5,
                name: "Zamorak hilt".to_string()
            })
        );
    }

    #[test]
    fn the_current_drop_is_marked_in_the_menus() {
        let mut picker = sample();
        picker.handle(SOURCE, "s:12");
        let chosen = Target::Item {
            id: 5,
            name: "Zamorak hilt".to_string(),
        };

        let menus = picker.menus(Some(&chosen));

        let selected: Vec<&str> = menus[2]
            .options
            .iter()
            .filter(|option| option.selected)
            .map(|option| option.value.as_str())
            .collect();
        assert_eq!(selected, ["i:5"]);
    }

    #[test]
    fn search_finds_items_and_sets_ignoring_case_and_a_blank_search_goes_back() {
        let mut picker = sample();

        picker.search("  HILT ");
        let menus = picker.menus(None);
        assert_eq!(picker.search_text(), "HILT");
        assert_eq!(values(&menus[1]), ["i:1", "i:2", "i:5"]);
        assert_eq!(menus[0].options.last().unwrap().label, "Search: HILT");
        assert_eq!(menus[0].options.last().unwrap().description, "3 results");

        picker.search("rings");
        assert_eq!(values(&picker.menus(None)[1]), ["s:11"]);

        picker.search("nothing like this");
        assert_eq!(picker.menus(None).len(), 1);
        assert!(picker.empty_message().unwrap().contains("Nothing matches"));

        picker.search("");
        assert_eq!(picker.browse, Browse::Bosses(0));
        assert_eq!(picker.empty_message(), None);
    }

    #[test]
    fn choosing_another_group_closes_the_open_set() {
        let mut picker = sample();
        picker.handle(SOURCE, "s:12");

        picker.handle(BROWSE, "other-sets");

        assert_eq!(picker.menus(None).len(), 2);
        assert_eq!(values(&picker.menus(None)[1]), ["s:11"]);
    }

    #[test]
    fn long_lists_page_inside_the_menu() {
        let mut picker = many_items(60);

        let first = &picker.menus(None)[1];
        assert_eq!(first.options.len(), 24);
        assert_eq!(first.options.last().unwrap().value, "page:1");
        assert_eq!(first.placeholder, "Pick an item (page 1 of 3)");

        picker.handle(SOURCE, "page:1");
        let middle = &picker.menus(None)[1];
        assert_eq!(middle.options.len(), 25);
        assert_eq!(middle.options[0].value, "page:0");
        assert_eq!(middle.options[1].value, "i:24");

        picker.handle(SOURCE, "page:2");
        let last = &picker.menus(None)[1];
        assert_eq!(last.options.len(), 15);
        assert_eq!(last.options.last().unwrap().value, "i:60");
    }

    #[test]
    fn a_list_that_fits_has_no_page_options() {
        let picker = many_items(25);

        assert_eq!(picker.menus(None)[1].options.len(), 25);
        assert!(
            !values(&picker.menus(None)[1])
                .iter()
                .any(|value| value.starts_with("page:"))
        );
    }

    #[test]
    fn boss_groups_split_evenly_into_menus_that_fit() {
        let groups = balanced_groups(&(0..47).collect::<Vec<_>>(), 25);
        assert_eq!(groups.iter().map(Vec::len).collect::<Vec<_>>(), [24, 23]);
        assert_eq!(balanced_groups(&(0..25).collect::<Vec<_>>(), 25).len(), 1);
        assert!(balanced_groups(&[], 25).is_empty());
    }

    #[test]
    fn values_the_picker_did_not_write_are_ignored() {
        let mut picker = sample();

        for value in ["", "x:1", "i:999", "s:abc", "page:x", "bosses:9"] {
            assert_eq!(picker.handle(SOURCE, value), None, "{value}");
            assert_eq!(picker.handle(BROWSE, value), None, "{value}");
        }
        assert_eq!(picker.handle(BROWSE, "search"), None);
        assert_eq!(picker.browse, Browse::Bosses(0));
        assert_eq!(picker.handle(DROP, "any"), None);
    }

    #[test]
    fn an_empty_catalog_explains_itself() {
        let picker = Picker::new(Catalog::default());

        assert!(picker.menus(None).is_empty());
        assert!(picker.empty_message().unwrap().contains("No items"));
    }
}
