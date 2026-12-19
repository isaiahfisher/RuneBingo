use crate::render::fonts::Face;
use crate::render::text::SizeRange;

/// How a line of text is drawn: its face, colour, the sizes it may shrink through and how many
/// lines it may wrap onto.
#[derive(Debug, Clone, PartialEq)]
pub struct TextStyle {
    pub face: Face,
    pub color: String,
    pub sizes: SizeRange,
    pub max_lines: usize,
}

/// How a box is drawn: fill, outline, corner radius and whether the outline is dashed.
#[derive(Debug, Clone, PartialEq)]
pub struct BoxStyle {
    pub fill: String,
    pub stroke: String,
    pub stroke_width: f32,
    pub radius: f32,
    pub dashed: bool,
}

/// The look of a board picture. Sizes are in pixels of the finished image.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub background: String,
    pub title: TextStyle,
    pub subtitle: TextStyle,
    pub header: TextStyle,
    pub cell: BoxStyle,
    pub empty_cell: BoxStyle,
    pub cell_title: TextStyle,
    pub cell_detail: TextStyle,
    pub badge: BoxStyle,
    pub badge_text: TextStyle,
    pub done_cell: BoxStyle,
    pub done_badge: BoxStyle,
    pub done_badge_text: TextStyle,
    pub progress_badge: BoxStyle,
    pub progress_badge_text: TextStyle,
    pub progress_track: BoxStyle,
    pub progress_fill: BoxStyle,
    pub missing_icon: BoxStyle,
    pub margin: f32,
    pub gap: f32,
    pub header_gutter: f32,
    pub cell_padding: f32,
    pub min_cell: f32,
    pub max_cell: f32,
    pub grid_width: f32,
    pub icon_max_scale: f32,
}

impl Theme {
    /// The default look: a plain dark card in Discord's colours, with item icons drawn as crisp
    /// pixel art. Chosen for readability at any board size.
    pub fn classic() -> Theme {
        let text = |face: Face, color: &str, max: f32, min: f32, max_lines: usize| TextStyle {
            face,
            color: color.to_string(),
            sizes: SizeRange {
                max,
                min,
                step: 2.0,
            },
            max_lines,
        };
        let boxed =
            |fill: &str, stroke: &str, stroke_width: f32, radius: f32, dashed: bool| BoxStyle {
                fill: fill.to_string(),
                stroke: stroke.to_string(),
                stroke_width,
                radius,
                dashed,
            };
        Theme {
            background: "#1E1F22".to_string(),
            title: text(Face::Display, "#FFFFFF", 84.0, 44.0, 2),
            subtitle: text(Face::Regular, "#B5BAC1", 32.0, 22.0, 1),
            header: text(Face::Bold, "#80848E", 22.0, 16.0, 1),
            cell: boxed("#2B2D31", "#3F4147", 2.0, 14.0, false),
            empty_cell: boxed("#232428", "#3F4147", 2.0, 14.0, true),
            cell_title: text(Face::Bold, "#F2F3F5", 28.0, 17.0, 3),
            cell_detail: text(Face::Regular, "#B5BAC1", 20.0, 14.0, 2),
            badge: boxed("#F0B232", "#F0B232", 0.0, 0.0, false),
            badge_text: text(Face::Bold, "#1E1F22", 18.0, 14.0, 1),
            done_cell: boxed("#1F3327", "#3BA55C", 3.0, 14.0, false),
            done_badge: boxed("#3BA55C", "#3BA55C", 0.0, 0.0, false),
            done_badge_text: text(Face::Bold, "#FFFFFF", 18.0, 14.0, 1),
            progress_badge: boxed("#4E5058", "#4E5058", 0.0, 0.0, false),
            progress_badge_text: text(Face::Bold, "#F2F3F5", 18.0, 14.0, 1),
            progress_track: boxed("#1E1F22", "#1E1F22", 0.0, 3.0, false),
            progress_fill: boxed("#F0B232", "#F0B232", 0.0, 3.0, false),
            missing_icon: boxed("#232428", "#4E5058", 2.0, 8.0, true),
            margin: 48.0,
            gap: 14.0,
            header_gutter: 40.0,
            cell_padding: 14.0,
            min_cell: 200.0,
            max_cell: 300.0,
            grid_width: 1400.0,
            icon_max_scale: 4.0,
        }
    }
}
