const WIDTH_BUDGET: usize = 56;
const MAX_COLUMNS: usize = 12;
const MIN_CELL_WIDTH: usize = 3;
const MAX_CELL_WIDTH: usize = 12;
const MAX_GRID_CHARS: usize = 2000;
const EMPTY_CELL: &str = "·";

/// Draws a board as a monospaced grid inside a code block, or `None` when it would not fit.
///
/// `cells` holds one entry per cell, row by row, and `None` marks an empty cell. Names are cut
/// to a width that depends on the number of columns, so five columns get wide cells and twelve
/// get narrow ones. A board with more than twelve columns, or one whose grid would run past
/// two thousand characters, gets no grid, because Discord would wrap it into nonsense.
pub fn render_grid(rows: usize, columns: usize, cells: &[Option<String>]) -> Option<String> {
    if columns == 0 || columns > MAX_COLUMNS || cells.len() != rows * columns {
        return None;
    }
    let width = (WIDTH_BUDGET / columns)
        .saturating_sub(1)
        .clamp(MIN_CELL_WIDTH, MAX_CELL_WIDTH);

    let mut text = String::from("```\n   ");
    for column in 1..=columns {
        text.push_str(&format!("{column:<width$} "));
    }
    text.truncate(text.trim_end().len());
    text.push('\n');
    for (row, line) in cells.chunks(columns).enumerate() {
        text.push_str(&format!("{:>2} ", row + 1));
        let shown: Vec<String> = line
            .iter()
            .map(|cell| fit(cell.as_deref(), width))
            .collect();
        text.push_str(shown.join(" ").trim_end());
        text.push('\n');
    }
    text.push_str("```");

    (text.chars().count() <= MAX_GRID_CHARS).then_some(text)
}

/// Cuts a cell's text to `width` characters, marking a cut with an ellipsis, and pads it.
fn fit(text: Option<&str>, width: usize) -> String {
    let text = text.unwrap_or(EMPTY_CELL);
    let length = text.chars().count();
    let shown: String = if length > width {
        let mut cut: String = text.chars().take(width - 1).collect();
        cut.push('…');
        cut
    } else {
        text.to_string()
    };
    format!("{shown:<width$}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(names: &[Option<&str>]) -> Vec<Option<String>> {
        names.iter().map(|name| name.map(str::to_string)).collect()
    }

    #[test]
    fn a_small_board_is_drawn_with_numbered_rows_and_columns() {
        let grid = render_grid(
            2,
            2,
            &cells(&[Some("Hilt"), None, Some("Core"), Some("Fang")]),
        )
        .unwrap();

        assert_eq!(
            grid,
            "```\n   1            2\n 1 Hilt         ·\n 2 Core         Fang\n```"
        );
    }

    #[test]
    fn long_names_are_cut_with_an_ellipsis_to_the_cell_width() {
        let grid = render_grid(
            1,
            5,
            &cells(&[Some("Armadyl chestplate"), None, None, None, None]),
        )
        .unwrap();

        assert!(grid.contains("Armadyl c…"));
        assert!(!grid.contains("chestplate"));
    }

    #[test]
    fn narrow_cells_are_used_for_wide_boards() {
        let names: Vec<Option<&str>> = vec![Some("Bandos hilt"); 12];

        let grid = render_grid(1, 12, &cells(&names)).unwrap();

        assert!(grid.contains("Ba…"));
        for line in grid.lines() {
            assert!(line.chars().count() <= 60);
        }
    }

    #[test]
    fn a_board_that_is_too_wide_has_no_grid() {
        let names: Vec<Option<&str>> = vec![None; 13];

        assert_eq!(render_grid(1, 13, &cells(&names)), None);
    }

    #[test]
    fn a_board_that_is_too_tall_has_no_grid() {
        let names: Vec<Option<&str>> = vec![Some("x"); 600];

        assert_eq!(render_grid(300, 2, &cells(&names)), None);
    }

    #[test]
    fn a_cell_count_that_does_not_match_the_board_gives_no_grid() {
        assert_eq!(render_grid(2, 2, &cells(&[None])), None);
    }
}
