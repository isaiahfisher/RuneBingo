use std::collections::HashMap;

use crate::db::tile_art::ArtPiece;
use crate::render::fonts::Face;
use crate::render::icon_layout::arrange;
use crate::render::text::{FittedText, Measure, fit};
use crate::render::theme::{Backdrop, BackgroundFit, BoxStyle, LogoPosition, TextStyle, Theme};
use crate::render::view::{BoardView, CellState, CellView};

/// The most rows or columns drawn as a picture. Larger boards are shown as text.
pub const MAX_SIDE: usize = 12;

/// How far below the top of a line its baseline sits, as a share of the font size.
const ASCENT: f32 = 0.9;

/// The distance between baselines, as a share of the font size.
const LINE_HEIGHT: f32 = 1.2;

/// The height of the progress bar along the bottom of an open cell.
const PROGRESS_BAR: f32 = 6.0;

/// The most a logo is enlarged, so a small upload does not turn to mush.
const LOGO_MAX_SCALE: f32 = 2.0;

/// The widest and tallest shapes (width over height) a picture takes from its background image.
/// Art outside this range, such as a thin banner, is cropped instead.
const EXTEND_RATIOS: std::ops::RangeInclusive<f32> = 0.4..=3.0;

/// The most a cell is stretched beyond square to fill a background, so tiles never become
/// slivers.
const MAX_STRETCH: f32 = 1.8;

/// The native size assumed for an icon that is not available yet.
const MISSING_ICON: (f32, f32) = (32.0, 32.0);

/// A rectangle in pixels of the finished image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    fn center_x(&self) -> f32 {
        self.x + self.width / 2.0
    }

    fn bottom(&self) -> f32 {
        self.y + self.height
    }
}

/// One thing to draw, in drawing order. Text positions are baselines, centred on `x`.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Box {
        rect: Rect,
        style: BoxStyle,
    },
    Text {
        x: f32,
        y: f32,
        text: String,
        face: Face,
        size: f32,
        color: String,
        halo: Option<String>,
    },
    Icon {
        art: ArtPiece,
        rect: Rect,
        smooth: bool,
        shadow: bool,
    },
}

/// A board picture laid out: its size, background colour, the image covering the background if
/// any, the texture over it, and every shape to draw.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub width: u32,
    pub height: u32,
    pub background: String,
    pub background_image: Option<ArtPiece>,
    pub backdrop: Backdrop,
    pub shapes: Vec<Shape>,
}

/// Why a board cannot be drawn as a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutError {
    Empty,
    TooLarge,
}

/// Lays out a board picture: the title and dates across the top, row and column headers that
/// match the cells admins type (`R2 C3`), one cell per position with its title, icons and count
/// badge, and the theme's logo and footer.
///
/// `icon_sizes` gives the native size of each picture that is available, including the theme's
/// background and logo. A tile picture that is not available gets a placeholder, so the board
/// still reads while icons are fetched or after an image is deleted; a missing background or logo
/// is left out.
pub fn layout(
    view: &BoardView,
    theme: &Theme,
    measure: &dyn Measure,
    icon_sizes: &HashMap<ArtPiece, (f32, f32)>,
) -> Result<Scene, LayoutError> {
    if view.rows == 0 || view.columns == 0 {
        return Err(LayoutError::Empty);
    }
    if view.rows > MAX_SIDE || view.columns > MAX_SIDE {
        return Err(LayoutError::TooLarge);
    }

    let cell = (theme.grid_width / view.columns as f32).clamp(theme.min_cell, theme.max_cell);
    let square = arrange_board(view, theme, measure, icon_sizes, cell, cell);
    let background_image = theme
        .background_image
        .as_ref()
        .map(|name| ArtPiece::Image(name.clone()))
        .filter(|piece| icon_sizes.contains_key(piece));
    let mut scene = match background_image.as_ref() {
        Some(piece) if theme.background_fit == BackgroundFit::Extend => {
            let (art_width, art_height) = icon_sizes[piece];
            let ratio = art_width / art_height.max(1.0);
            let (cell_width, cell_height) = stretched_cell(
                (square.width as f32, square.height as f32),
                (view.columns, view.rows),
                cell,
                ratio,
            );
            let mut scene = if (cell_width, cell_height) == (cell, cell) {
                square
            } else {
                arrange_board(view, theme, measure, icon_sizes, cell_width, cell_height)
            };
            let (width, height) = (scene.width as f32, scene.height as f32);
            let (canvas_width, canvas_height) = extended(width, height, ratio);
            let dx = ((canvas_width - width) / 2.0).round();
            let dy = ((canvas_height - height) / 2.0).round();
            for shape in &mut scene.shapes {
                shift(shape, dx, dy);
            }
            scene.width = canvas_width as u32;
            scene.height = canvas_height as u32;
            scene
        }
        _ => square,
    };
    scene.background_image = background_image;
    Ok(scene)
}

/// The cell size that makes a board fill a background of shape `ratio` (width over height): the
/// square `cell` widened when the art is wider than the square-celled board, or heightened when
/// it is taller, by at most [`MAX_STRETCH`] so cells keep a sensible shape. `board` is the
/// square-celled picture's size and `grid` its columns and rows.
fn stretched_cell(board: (f32, f32), grid: (usize, usize), cell: f32, ratio: f32) -> (f32, f32) {
    let (width, height) = board;
    let (columns, rows) = grid;
    if !EXTEND_RATIOS.contains(&ratio) {
        return (cell, cell);
    }
    if width / height < ratio {
        let grown = cell + (height * ratio - width) / columns as f32;
        (grown.min(cell * MAX_STRETCH).floor(), cell)
    } else {
        let grown = cell + (width / ratio - height) / rows as f32;
        (cell, grown.min(cell * MAX_STRETCH).floor())
    }
}

/// A theme's logo at the size it is drawn.
struct Logo {
    piece: ArtPiece,
    position: LogoPosition,
    width: f32,
    height: f32,
}

impl Logo {
    /// Whether the logo sits in the footer row rather than beside or above the title.
    fn at_bottom(&self) -> bool {
        matches!(
            self.position,
            LogoPosition::BottomLeft | LogoPosition::BottomRight
        )
    }
}

/// Where the grid of cells sits: its top-left corner, each cell's size and the gap between cells.
struct Grid {
    x: f32,
    y: f32,
    cell_width: f32,
    cell_height: f32,
    gap: f32,
}

impl Grid {
    fn cell(&self, row: usize, column: usize) -> Rect {
        Rect {
            x: self.x + (self.cell_width + self.gap) * column as f32,
            y: self.y + (self.cell_height + self.gap) * row as f32,
            width: self.cell_width,
            height: self.cell_height,
        }
    }
}

/// Lays out the board with cells of the given size, on a canvas that just holds it: the heading,
/// the row and column headers, the cells, then the footer.
fn arrange_board(
    view: &BoardView,
    theme: &Theme,
    measure: &dyn Measure,
    icon_sizes: &HashMap<ArtPiece, (f32, f32)>,
    cell_width: f32,
    cell_height: f32,
) -> Scene {
    let grid_width = cell_width * view.columns as f32 + theme.gap * (view.columns - 1) as f32;
    let grid_height = cell_height * view.rows as f32 + theme.gap * (view.rows - 1) as f32;
    let width = (theme.margin * 2.0 + theme.header_gutter + grid_width).ceil();

    let mut shapes = Vec::new();
    let logo = sized_logo(theme, icon_sizes);
    let top = push_heading(&mut shapes, view, theme, measure, width, logo.as_ref());
    let grid = Grid {
        x: theme.margin + theme.header_gutter,
        y: top + theme.header_gutter,
        cell_width,
        cell_height,
        gap: theme.gap,
    };
    push_headers(&mut shapes, view, theme, &grid, top);
    push_cells(&mut shapes, view, theme, measure, icon_sizes, &grid);
    let bottom = push_footer(
        &mut shapes,
        theme,
        measure,
        width,
        logo.as_ref().filter(|logo| logo.at_bottom()),
        grid.y + grid_height,
    );

    Scene {
        width: width as u32,
        height: (bottom + theme.margin).ceil() as u32,
        background: theme.background.clone(),
        background_image: None,
        backdrop: theme.backdrop,
        shapes,
    }
}

/// The theme's logo scaled to fit its box, enlarged at most [`LOGO_MAX_SCALE`] times, or `None`
/// when the theme has none or its image is not available.
fn sized_logo(theme: &Theme, icon_sizes: &HashMap<ArtPiece, (f32, f32)>) -> Option<Logo> {
    let (name, position) = theme.logo.as_ref()?;
    let piece = ArtPiece::Image(name.clone());
    let (native_width, native_height) = *icon_sizes.get(&piece)?;
    let scale = (theme.logo_max_width / native_width.max(1.0))
        .min(theme.logo_max_height / native_height.max(1.0))
        .min(LOGO_MAX_SCALE);
    Some(Logo {
        piece,
        position: *position,
        width: native_width * scale,
        height: native_height * scale,
    })
}

/// Adds the title, the lines under it and a logo placed at the top, and returns where the column
/// headers start. A logo beside the title narrows the title on both sides so it stays centred; one
/// above the title pushes it down.
fn push_heading(
    shapes: &mut Vec<Shape>,
    view: &BoardView,
    theme: &Theme,
    measure: &dyn Measure,
    width: f32,
    logo: Option<&Logo>,
) -> f32 {
    let mut top = theme.margin;
    let mut text_width = width - theme.margin * 2.0;
    if let Some(logo) = logo.filter(|logo| !logo.at_bottom()) {
        let x = match logo.position {
            LogoPosition::TopLeft => theme.margin,
            LogoPosition::TopRight => width - theme.margin - logo.width,
            _ => (width - logo.width) / 2.0,
        };
        shapes.push(logo_shape(
            &logo.piece,
            x,
            theme.margin,
            logo.width,
            logo.height,
        ));
        if logo.position == LogoPosition::Top {
            top += logo.height + theme.gap;
        } else {
            text_width -= (logo.width + theme.gap) * 2.0;
        }
    }
    let text_width = text_width.max(theme.min_cell);
    let title = fit_style(measure, &view.title, &theme.title, text_width);
    top = push_lines(shapes, &title, &theme.title, width / 2.0, top);
    for subtitle in &view.subtitles {
        top += theme.subtitle.sizes.max * 0.3;
        let fitted = fit_style(measure, subtitle, &theme.subtitle, text_width);
        top = push_lines(shapes, &fitted, &theme.subtitle, width / 2.0, top);
    }
    if let Some(logo) = logo.filter(|logo| {
        matches!(
            logo.position,
            LogoPosition::TopLeft | LogoPosition::TopRight
        )
    }) {
        top = top.max(theme.margin + logo.height);
    }
    top + theme.margin * 0.6
}

/// Adds the `C1`, `C2`… labels above the grid and `R1`, `R2`… beside it, matching the cells
/// admins type. `top` is where the column labels' band starts.
fn push_headers(shapes: &mut Vec<Shape>, view: &BoardView, theme: &Theme, grid: &Grid, top: f32) {
    let size = theme.header.sizes.max;
    for column in 0..view.columns {
        shapes.push(text_shape(
            &format!("C{}", column + 1),
            &theme.header,
            size,
            grid.cell(0, column).center_x(),
            top + (theme.header_gutter - size) / 2.0 + size * ASCENT * 0.85,
        ));
    }
    for row in 0..view.rows {
        let rect = grid.cell(row, 0);
        shapes.push(text_shape(
            &format!("R{}", row + 1),
            &theme.header,
            size,
            theme.margin + theme.header_gutter / 2.0 - theme.gap / 4.0,
            rect.y + rect.height / 2.0 + size * 0.35,
        ));
    }
}

/// Adds every cell: a filled cell's box in its state's style with its contents, or a dashed empty
/// box.
fn push_cells(
    shapes: &mut Vec<Shape>,
    view: &BoardView,
    theme: &Theme,
    measure: &dyn Measure,
    icon_sizes: &HashMap<ArtPiece, (f32, f32)>,
    grid: &Grid,
) {
    for row in 0..view.rows {
        for column in 0..view.columns {
            let rect = grid.cell(row, column);
            match view
                .cells
                .iter()
                .find(|cell| cell.row == row && cell.column == column)
            {
                Some(content) => {
                    let style = match content.state {
                        CellState::Done => theme.done_cell.clone(),
                        _ => theme.cell.clone(),
                    };
                    shapes.push(Shape::Box { rect, style });
                    push_cell(shapes, theme, measure, icon_sizes, rect, content);
                }
                None => shapes.push(Shape::Box {
                    rect,
                    style: theme.empty_cell.clone(),
                }),
            }
        }
    }
}

/// Adds the footer row under the grid, the footer text centred with a bottom logo beside it, and
/// returns where the row ends. Without a footer or a bottom logo nothing is added and
/// `grid_bottom` is returned.
fn push_footer(
    shapes: &mut Vec<Shape>,
    theme: &Theme,
    measure: &dyn Measure,
    width: f32,
    logo: Option<&Logo>,
    grid_bottom: f32,
) -> f32 {
    if theme.footer.is_none() && logo.is_none() {
        return grid_bottom;
    }
    let footer_top = grid_bottom + theme.margin * 0.6;
    let mut footer_width = width - theme.margin * 2.0;
    let mut row_height: f32 = 0.0;
    if let Some(logo) = logo {
        let x = if logo.position == LogoPosition::BottomLeft {
            theme.margin
        } else {
            width - theme.margin - logo.width
        };
        shapes.push(logo_shape(
            &logo.piece,
            x,
            footer_top,
            logo.width,
            logo.height,
        ));
        footer_width -= (logo.width + theme.gap) * 2.0;
        row_height = logo.height;
    }
    if let Some(footer) = &theme.footer {
        let fitted = fit_style(
            measure,
            footer,
            &theme.footer_text,
            footer_width.max(theme.min_cell),
        );
        let text_height = fitted.size * LINE_HEIGHT * fitted.lines.len() as f32;
        let text_top = footer_top + (row_height - text_height).max(0.0) / 2.0;
        push_lines(shapes, &fitted, &theme.footer_text, width / 2.0, text_top);
        row_height = row_height.max(text_height);
    }
    footer_top + row_height
}

/// Lays out the inside of one filled cell: title and detail line at the top, badge at the bottom
/// and pictures in the space between. An open cell with some progress also gets a bar along its
/// bottom edge.
///
/// Wiki icons are pixel art, enlarged in whole steps and drawn without smoothing. A cell holding
/// any uploaded image scales its pictures to fill their slots and draws them smoothly.
fn push_cell(
    shapes: &mut Vec<Shape>,
    theme: &Theme,
    measure: &dyn Measure,
    icon_sizes: &HashMap<ArtPiece, (f32, f32)>,
    rect: Rect,
    content: &CellView,
) {
    let padding = theme.cell_padding;
    let inner_width = rect.width - padding * 2.0;
    let fitted = fit_style(measure, &content.title, &theme.cell_title, inner_width);
    let mut art_top = push_lines(
        shapes,
        &fitted,
        &theme.cell_title,
        rect.center_x(),
        rect.y + padding,
    );
    if let Some(detail) = &content.detail {
        let fitted = fit_style(measure, detail, &theme.cell_detail, inner_width);
        art_top = push_lines(
            shapes,
            &fitted,
            &theme.cell_detail,
            rect.center_x(),
            art_top + padding * 0.2,
        );
    }
    art_top += padding * 0.5;

    if let CellState::Open { have, required } = content.state
        && have > 0
        && required > 0
    {
        let track = Rect {
            x: rect.x + padding,
            y: rect.bottom() - (padding + PROGRESS_BAR) / 2.0,
            width: inner_width,
            height: PROGRESS_BAR,
        };
        let share = (have as f32 / required as f32).min(1.0);
        shapes.push(Shape::Box {
            rect: track,
            style: theme.progress_track.clone(),
        });
        shapes.push(Shape::Box {
            rect: Rect {
                width: (track.width * share).max(PROGRESS_BAR),
                ..track
            },
            style: theme.progress_fill.clone(),
        });
    }

    let (badge_style, badge_text) = match content.state {
        CellState::Plain => (&theme.badge, &theme.badge_text),
        CellState::Open { .. } => (&theme.progress_badge, &theme.progress_badge_text),
        CellState::Done => (&theme.done_badge, &theme.done_badge_text),
    };
    let mut art_bottom = rect.bottom() - padding;
    if let Some(badge) = content.badge.as_deref() {
        let size = badge_text.sizes.max;
        let pill_height = size * 1.55;
        let pill_width =
            (measure.width(badge, badge_text.face, size) + size * 1.2).min(inner_width);
        let pill = Rect {
            x: rect.center_x() - pill_width / 2.0,
            y: rect.bottom() - padding - pill_height,
            width: pill_width,
            height: pill_height,
        };
        let mut style = badge_style.clone();
        style.radius = pill_height / 2.0;
        shapes.push(Shape::Box { rect: pill, style });
        shapes.push(text_shape(
            badge,
            badge_text,
            size,
            pill.center_x(),
            pill.y + pill_height / 2.0 + size * 0.36,
        ));
        art_bottom = pill.y - padding * 0.5;
    }

    let area = Rect {
        x: rect.x + padding,
        y: art_top,
        width: inner_width,
        height: art_bottom - art_top,
    };
    let art = &content.art;
    if art.is_empty() || area.height < MISSING_ICON.1 {
        return;
    }
    let sizes: Vec<(f32, f32)> = art
        .iter()
        .map(|name| icon_sizes.get(name).copied().unwrap_or(MISSING_ICON))
        .collect();
    let pixel_art = art.iter().all(|piece| matches!(piece, ArtPiece::Icon(_)));
    for (piece, placed) in art
        .iter()
        .zip(arrange(area, &sizes, theme.icon_max_scale, pixel_art))
    {
        if icon_sizes.contains_key(piece) {
            shapes.push(Shape::Icon {
                art: piece.clone(),
                rect: placed,
                smooth: !pixel_art,
                shadow: theme.icon_shadow,
            });
        } else {
            shapes.push(Shape::Box {
                rect: placed,
                style: theme.missing_icon.clone(),
            });
        }
    }
}

fn fit_style(measure: &dyn Measure, text: &str, style: &TextStyle, width: f32) -> FittedText {
    fit(
        measure,
        text,
        style.face,
        width,
        style.max_lines,
        style.sizes,
    )
}

/// The canvas size that holds a `width` by `height` board and has the background's shape`ratio`,
/// growing only one side. Outside [`EXTEND_RATIOS`] the board's own size is kept.
fn extended(width: f32, height: f32, ratio: f32) -> (f32, f32) {
    if !EXTEND_RATIOS.contains(&ratio) {
        return (width, height);
    }
    if width / height < ratio {
        ((height * ratio).ceil(), height)
    } else {
        (width, (width / ratio).ceil())
    }
}

/// Moves a shape by whole pixels.
fn shift(shape: &mut Shape, dx: f32, dy: f32) {
    match shape {
        Shape::Box { rect, .. } | Shape::Icon { rect, .. } => {
            rect.x += dx;
            rect.y += dy;
        }
        Shape::Text { x, y, .. } => {
            *x += dx;
            *y += dy;
        }
    }
}

/// A logo drawn smoothly at a position and size, rounded to whole pixels.
fn logo_shape(piece: &ArtPiece, x: f32, y: f32, width: f32, height: f32) -> Shape {
    Shape::Icon {
        art: piece.clone(),
        rect: Rect {
            x: x.round(),
            y: y.round(),
            width: width.round(),
            height: height.round(),
        },
        smooth: true,
        shadow: false,
    }
}

fn text_shape(text: &str, style: &TextStyle, size: f32, x: f32, y: f32) -> Shape {
    Shape::Text {
        x,
        y,
        text: text.to_string(),
        face: style.face,
        size,
        color: style.color.clone(),
        halo: style.halo.clone(),
    }
}

/// Adds wrapped lines centred on `center_x` starting at `top`, and returns where they end.
fn push_lines(
    shapes: &mut Vec<Shape>,
    fitted: &FittedText,
    style: &TextStyle,
    center_x: f32,
    top: f32,
) -> f32 {
    for (index, line) in fitted.lines.iter().enumerate() {
        let baseline = top + fitted.size * (ASCENT + LINE_HEIGHT * index as f32);
        shapes.push(text_shape(line, style, fitted.size, center_x, baseline));
    }
    top + fitted.size * LINE_HEIGHT * fitted.lines.len() as f32
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::render::text::tests::FixedWidth;
    use crate::render::view::CellView;

    pub fn view(rows: usize, columns: usize, cells: Vec<CellView>) -> BoardView {
        BoardView {
            title: "Black Sails Bingo".to_string(),
            subtitles: vec!["Jan 12 – 25, 2027".to_string()],
            rows,
            columns,
            cells,
        }
    }

    pub fn cell(row: usize, column: usize, art: &[&str], badge: Option<&str>) -> CellView {
        CellView {
            row,
            column,
            title: "Full GWD1 set".to_string(),
            detail: None,
            badge: badge.map(str::to_string),
            art: art.iter().map(|name| icon(name)).collect(),
            state: CellState::Plain,
        }
    }

    pub fn icon(name: &str) -> ArtPiece {
        ArtPiece::Icon(name.to_string())
    }

    fn boxes(scene: &Scene) -> Vec<(Rect, bool)> {
        scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Box { rect, style } if rect.width >= 150.0 => Some((*rect, style.dashed)),
                _ => None,
            })
            .collect()
    }

    fn texts(scene: &Scene) -> Vec<String> {
        scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn every_cell_is_drawn_and_empty_ones_are_dashed() {
        let scene = layout(
            &view(3, 3, vec![cell(0, 0, &[], None), cell(2, 2, &[], None)]),
            &Theme::classic(),
            &FixedWidth,
            &HashMap::new(),
        )
        .unwrap();

        let cells = boxes(&scene);
        assert_eq!(cells.len(), 9);
        assert_eq!(cells.iter().filter(|(_, dashed)| *dashed).count(), 7);
    }

    #[test]
    fn headers_match_the_cells_admins_type() {
        let scene = layout(
            &view(2, 3, Vec::new()),
            &Theme::classic(),
            &FixedWidth,
            &HashMap::new(),
        )
        .unwrap();

        let texts = texts(&scene);
        for header in ["C1", "C2", "C3", "R1", "R2"] {
            assert!(texts.contains(&header.to_string()), "{header}");
        }
        assert!(!texts.contains(&"R3".to_string()));
    }

    #[test]
    fn everything_stays_inside_the_canvas_and_cells_do_not_overlap() {
        for (rows, columns) in [(1, 1), (3, 3), (5, 5), (5, 6), (6, 6), (12, 12)] {
            let scene = layout(
                &view(rows, columns, Vec::new()),
                &Theme::classic(),
                &FixedWidth,
                &HashMap::new(),
            )
            .unwrap();
            let cells = boxes(&scene);
            for (rect, _) in &cells {
                assert!(rect.x >= 0.0 && rect.y >= 0.0);
                assert!(rect.x + rect.width <= scene.width as f32);
                assert!(rect.y + rect.height <= scene.height as f32);
            }
            for (index, (a, _)) in cells.iter().enumerate() {
                for (b, _) in &cells[index + 1..] {
                    let apart = a.x + a.width <= b.x
                        || b.x + b.width <= a.x
                        || a.y + a.height <= b.y
                        || b.y + b.height <= a.y;
                    assert!(apart, "{rows}x{columns}: {a:?} overlaps {b:?}");
                }
            }
        }
    }

    #[test]
    fn a_board_larger_than_the_limit_or_without_cells_is_refused() {
        let theme = Theme::classic();
        let sizes = HashMap::new();

        assert_eq!(
            layout(&view(13, 3, Vec::new()), &theme, &FixedWidth, &sizes),
            Err(LayoutError::TooLarge)
        );
        assert_eq!(
            layout(&view(0, 3, Vec::new()), &theme, &FixedWidth, &sizes),
            Err(LayoutError::Empty)
        );
    }

    #[test]
    fn available_icons_are_drawn_and_missing_ones_get_a_placeholder() {
        let sizes = HashMap::from([(icon("Bandos hilt"), (30.0, 26.0))]);
        let scene = layout(
            &view(
                1,
                1,
                vec![cell(0, 0, &["Bandos hilt", "Zaros hilt"], Some("Full set"))],
            ),
            &Theme::classic(),
            &FixedWidth,
            &sizes,
        )
        .unwrap();

        let icons: Vec<(&ArtPiece, bool)> = scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Icon { art, smooth, .. } => Some((art, *smooth)),
                _ => None,
            })
            .collect();
        assert_eq!(icons, [(&icon("Bandos hilt"), false)]);
        let placeholders = scene
            .shapes
            .iter()
            .filter(|shape| matches!(shape, Shape::Box { style, .. } if *style == Theme::classic().missing_icon))
            .count();
        assert_eq!(placeholders, 1);
        assert!(texts(&scene).contains(&"Full set".to_string()));
    }

    #[test]
    fn done_cells_are_marked_and_open_cells_with_progress_get_a_bar() {
        let theme = Theme::classic();
        let mut done = cell(0, 0, &[], Some("Done"));
        done.state = CellState::Done;
        let mut started = cell(0, 1, &[], Some("1/4"));
        started.state = CellState::Open {
            have: 1,
            required: 4,
        };
        let mut untouched = cell(0, 2, &[], Some("0/4"));
        untouched.state = CellState::Open {
            have: 0,
            required: 4,
        };

        let scene = layout(
            &view(1, 3, vec![done, started, untouched]),
            &theme,
            &FixedWidth,
            &HashMap::new(),
        )
        .unwrap();

        let styled = |style: &BoxStyle| -> Vec<Rect> {
            scene
                .shapes
                .iter()
                .filter_map(|shape| match shape {
                    Shape::Box { rect, style: own } if own == style => Some(*rect),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(styled(&theme.done_cell).len(), 1);
        let tracks = styled(&theme.progress_track);
        let fills = styled(&theme.progress_fill);
        assert_eq!((tracks.len(), fills.len()), (1, 1));
        assert!((fills[0].width - tracks[0].width / 4.0).abs() < 0.5);
        assert!(texts(&scene).contains(&"Done".to_string()));
    }

    #[test]
    fn uploaded_images_are_drawn_smoothly_and_the_detail_line_is_shown() {
        let upload = ArtPiece::Image("Bleed".to_string());
        let mut content = cell(0, 0, &[], None);
        content.art = vec![upload.clone()];
        content.detail = Some("Hard mode only".to_string());
        let sizes = HashMap::from([(upload.clone(), (1200.0, 800.0))]);

        let scene = layout(
            &view(1, 1, vec![content]),
            &Theme::classic(),
            &FixedWidth,
            &sizes,
        )
        .unwrap();

        let drawn: Vec<(&ArtPiece, bool, f32)> = scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Icon {
                    art, smooth, rect, ..
                } => Some((art, *smooth, rect.width)),
                _ => None,
            })
            .collect();
        assert_eq!(drawn.len(), 1);
        assert_eq!(drawn[0].0, &upload);
        assert!(drawn[0].1);
        assert!(drawn[0].2 < 300.0);
        assert!(texts(&scene).contains(&"Hard mode only".to_string()));
    }

    #[test]
    fn a_theme_draws_its_logo_footer_and_background_when_the_images_exist() {
        let mut theme = Theme::classic();
        theme.logo = Some(("Crest".to_string(), LogoPosition::TopLeft));
        theme.footer = Some("Hosted by Black Sails".to_string());
        theme.background_image = Some("Sea".to_string());
        theme.background_fit = BackgroundFit::Crop;
        let plain = layout(
            &view(3, 3, Vec::new()),
            &Theme::classic(),
            &FixedWidth,
            &HashMap::new(),
        )
        .unwrap();
        let sizes = HashMap::from([
            (ArtPiece::Image("Crest".to_string()), (600.0, 600.0)),
            (ArtPiece::Image("Sea".to_string()), (1920.0, 1080.0)),
        ]);

        let scene = layout(&view(3, 3, Vec::new()), &theme, &FixedWidth, &sizes).unwrap();
        let without_images = layout(
            &view(3, 3, Vec::new()),
            &theme,
            &FixedWidth,
            &HashMap::new(),
        )
        .unwrap();

        let logo = scene.shapes.iter().find_map(|shape| match shape {
            Shape::Icon {
                art, rect, smooth, ..
            } if art.name() == "Crest" => Some((*rect, *smooth)),
            _ => None,
        });
        let (rect, smooth) = logo.unwrap();
        assert_eq!(
            (rect.x, rect.y, rect.width, rect.height),
            (48.0, 48.0, 150.0, 150.0)
        );
        assert!(smooth);
        assert_eq!(
            scene.background_image,
            Some(ArtPiece::Image("Sea".to_string()))
        );
        assert!(texts(&scene).contains(&"Hosted by Black Sails".to_string()));
        assert!(scene.height > plain.height);
        assert_eq!(without_images.background_image, None);
        assert!(
            !without_images
                .shapes
                .iter()
                .any(|shape| matches!(shape, Shape::Icon { .. }))
        );
    }

    #[test]
    fn a_background_gives_the_picture_its_shape_unless_cropping_is_asked_for() {
        let sizes = HashMap::from([(ArtPiece::Image("Sea".to_string()), (1200.0, 627.0))]);
        let mut theme = Theme::classic();
        theme.background_image = Some("Sea".to_string());
        let plain = layout(
            &view(3, 3, Vec::new()),
            &Theme::classic(),
            &FixedWidth,
            &sizes,
        )
        .unwrap();

        let wide = layout(&view(3, 3, Vec::new()), &theme, &FixedWidth, &sizes).unwrap();
        theme.background_fit = BackgroundFit::Crop;
        let cropped = layout(&view(3, 3, Vec::new()), &theme, &FixedWidth, &sizes).unwrap();

        assert_eq!(wide.height, plain.height);
        let ratio = wide.width as f32 / wide.height as f32;
        assert!((ratio - 1200.0 / 627.0).abs() < 0.01, "{ratio}");
        let (wide_cell, plain_cell) = (boxes(&wide)[0].0, boxes(&plain)[0].0);
        assert!(wide_cell.width > plain_cell.width * 1.3, "{wide_cell:?}");
        assert_eq!(wide_cell.height, plain_cell.height);
        assert_eq!((cropped.width, cropped.height), (plain.width, plain.height));
        assert_eq!(extended(100.0, 100.0, 10.0), (100.0, 100.0));
        assert_eq!(extended(100.0, 100.0, 0.5), (100.0, 200.0));
        assert_eq!(
            stretched_cell((500.0, 500.0), (2, 2), 200.0, 1.0),
            (200.0, 200.0)
        );
        assert_eq!(
            stretched_cell((500.0, 500.0), (2, 2), 200.0, 1.4),
            (300.0, 200.0)
        );
        assert_eq!(
            stretched_cell((500.0, 500.0), (2, 2), 200.0, 3.0),
            (360.0, 200.0)
        );
        assert_eq!(
            stretched_cell((500.0, 500.0), (2, 2), 200.0, 0.5),
            (200.0, 360.0)
        );
    }

    #[test]
    fn every_logo_position_stays_inside_the_canvas() {
        let sizes = HashMap::from([(ArtPiece::Image("Crest".to_string()), (400.0, 200.0))]);
        for position in [
            LogoPosition::TopLeft,
            LogoPosition::TopRight,
            LogoPosition::Top,
            LogoPosition::BottomLeft,
            LogoPosition::BottomRight,
        ] {
            let mut theme = Theme::classic();
            theme.logo = Some(("Crest".to_string(), position));
            let scene = layout(&view(3, 3, Vec::new()), &theme, &FixedWidth, &sizes).unwrap();
            let rect = scene
                .shapes
                .iter()
                .find_map(|shape| match shape {
                    Shape::Icon { rect, .. } => Some(*rect),
                    _ => None,
                })
                .unwrap();
            assert!(rect.x >= 0.0 && rect.y >= 0.0, "{position:?}");
            assert!(rect.x + rect.width <= scene.width as f32, "{position:?}");
            assert!(rect.y + rect.height <= scene.height as f32, "{position:?}");
            let cells = boxes(&scene);
            for (cell, _) in cells {
                let apart = rect.x + rect.width <= cell.x
                    || cell.x + cell.width <= rect.x
                    || rect.y + rect.height <= cell.y
                    || cell.y + cell.height <= rect.y;
                assert!(apart, "{position:?} logo overlaps a cell");
            }
        }
    }

    #[test]
    fn the_same_view_always_gives_the_same_scene() {
        let board = view(3, 3, vec![cell(1, 1, &["A", "B", "C"], Some("Any 3"))]);
        let sizes = HashMap::from([(icon("A"), (30.0, 30.0))]);

        assert_eq!(
            layout(&board, &Theme::classic(), &FixedWidth, &sizes),
            layout(&board, &Theme::classic(), &FixedWidth, &sizes)
        );
    }
}
