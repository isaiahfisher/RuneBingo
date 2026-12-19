use serde::{Deserialize, Serialize};

use crate::assets::clean_name;
use crate::render::fonts::Face;
use crate::render::text::SizeRange;

/// The longest footer a theme may print under the board.
pub const MAX_FOOTER_CHARS: usize = 120;

/// How a line of text is drawn: its face, colour, the sizes it may shrink through and how many
/// lines it may wrap onto.
#[derive(Debug, Clone, PartialEq)]
pub struct TextStyle {
    pub face: Face,
    pub color: String,
    pub sizes: SizeRange,
    pub max_lines: usize,
    pub halo: Option<String>,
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

/// What is drawn over the background, behind everything else. Both textures are generated in the
/// picture itself from fixed seeds, never loaded from a file, so a board always looks the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backdrop {
    /// The background alone.
    Plain,
    /// Aged paper: a brown grain, fine fibres and darkened edges.
    Parchment,
    /// Darkened edges only.
    Vignette,
}

/// Where a theme's logo sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, poise::ChoiceParameter)]
#[serde(rename_all = "snake_case")]
pub enum LogoPosition {
    #[name = "Top left"]
    TopLeft,
    #[name = "Top right"]
    TopRight,
    #[name = "Above the title"]
    Top,
    #[name = "Bottom left"]
    BottomLeft,
    #[name = "Bottom right"]
    BottomRight,
}

/// The look of a board picture. Sizes are in pixels of the finished image.
///
/// Colours are anything [`is_color`] accepts, including `rgba(…)` for see-through fills over a
/// background image. `background_image` and `logo` name images uploaded to the bingo's server.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub background: String,
    pub backdrop: Backdrop,
    pub background_image: Option<String>,
    pub background_fit: BackgroundFit,
    pub logo: Option<(String, LogoPosition)>,
    pub footer: Option<String>,
    pub show_dates: bool,
    pub title: TextStyle,
    pub subtitle: TextStyle,
    pub header: TextStyle,
    pub footer_text: TextStyle,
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
    pub icon_shadow: bool,
    pub logo_max_height: f32,
    pub logo_max_width: f32,
}

/// A theme the bot ships with, which every server can use and build on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, poise::ChoiceParameter)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    #[name = "Classic (dark, Discord colours)"]
    Classic,
    #[name = "Parchment (aged paper)"]
    Parchment,
    #[name = "Panels (navy and gold)"]
    Panels,
    #[name = "Pirate (dark wood, blood red)"]
    Pirate,
}

impl Preset {
    /// Every preset, in the order they are listed.
    pub const ALL: [Preset; 4] = [
        Preset::Classic,
        Preset::Parchment,
        Preset::Panels,
        Preset::Pirate,
    ];

    /// The preset's name, as stored and typed.
    pub fn name(self) -> &'static str {
        match self {
            Preset::Classic => "classic",
            Preset::Parchment => "parchment",
            Preset::Panels => "panels",
            Preset::Pirate => "pirate",
        }
    }

    /// The preset's look.
    pub fn theme(self) -> Theme {
        match self {
            Preset::Classic => Theme::classic(),
            Preset::Parchment => Theme::parchment(),
            Preset::Panels => Theme::panels(),
            Preset::Pirate => Theme::pirate(),
        }
    }
}

/// How a background image meets the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, poise::ChoiceParameter)]
#[serde(rename_all = "lowercase")]
pub enum BackgroundFit {
    #[name = "Extend (picture takes the art's shape)"]
    Extend,
    #[name = "Crop (art is cut to the board's shape)"]
    Crop,
}

/// How tiles are drawn over the background.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, poise::ChoiceParameter)]
#[serde(rename_all = "lowercase")]
pub enum TileStyle {
    #[name = "Solid (filled boxes)"]
    Solid,
    #[name = "Outline (art shows through)"]
    Outline,
}

/// A title font a theme can pick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, poise::ChoiceParameter)]
#[serde(rename_all = "lowercase")]
pub enum FontChoice {
    #[name = "Inter (plain)"]
    Inter,
    #[name = "Anton (tall, bold)"]
    Anton,
    #[name = "Cinzel (carved capitals)"]
    Cinzel,
    #[name = "Pirata One (blackletter)"]
    Pirata,
    #[name = "Playfair Display (italic serif)"]
    Playfair,
}

impl FontChoice {
    fn face(self) -> Face {
        match self {
            FontChoice::Inter => Face::Bold,
            FontChoice::Anton => Face::Display,
            FontChoice::Cinzel => Face::Serif,
            FontChoice::Pirata => Face::Pirate,
            FontChoice::Playfair => Face::Italic,
        }
    }
}

/// The settings a server theme stores as JSON: a preset to start from and what to change.
///
/// Everything is optional; an empty object is the classic look. Unknown fields are refused, so a
/// misspelt key is reported instead of silently ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<Preset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo_position: Option<LogoPosition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_font: Option<FontChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_dates: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tile_style: Option<TileStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_fit: Option<BackgroundFit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colors: Option<Colors>,
}

/// Colours a theme can change, each replacing the preset's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Colors {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headers: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell_border: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_cell: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done_border: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footer: Option<String>,
}

/// Reads theme settings from JSON. A syntax or shape error keeps serde's line and column.
pub fn parse_settings(text: &str) -> Result<ThemeSettings, String> {
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("The theme JSON could not be read: {error}."))
}

/// Builds the look of a theme from its stored JSON, as [`resolve`] does from settings. A JSON
/// error becomes the only problem listed.
pub fn resolve_stored(json: &str) -> Result<Theme, Vec<String>> {
    parse_settings(json)
        .map_err(|error| vec![error])
        .and_then(|settings| resolve(&settings))
}

/// Writes theme settings as the JSON stored and exported.
pub fn settings_json(settings: &ThemeSettings, pretty: bool) -> String {
    let written = if pretty {
        serde_json::to_string_pretty(settings)
    } else {
        serde_json::to_string(settings)
    };
    written.unwrap_or_else(|_| "{}".to_string())
}

/// Whether text is a colour a theme may use: `#RGB`, `#RRGGBB`, `#RRGGBBAA`, `rgb(r, g, b)` or
/// `rgba(r, g, b, a)` with channels 0 to 255 and alpha 0 to 1.
///
/// Only these forms are accepted, so a colour can never carry anything else into the picture.
pub fn is_color(text: &str) -> bool {
    let text = text.trim();
    if let Some(hex) = text.strip_prefix('#') {
        return matches!(hex.len(), 3 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit());
    }
    let (inner, with_alpha) = if let Some(inner) = text
        .strip_prefix("rgba(")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        (inner, true)
    } else if let Some(inner) = text
        .strip_prefix("rgb(")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        (inner, false)
    } else {
        return false;
    };
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() != if with_alpha { 4 } else { 3 } {
        return false;
    }
    let channels_ok = parts[..3]
        .iter()
        .all(|part| part.parse::<u16>().is_ok_and(|value| value <= 255));
    let alpha_ok = !with_alpha
        || parts[3]
            .parse::<f32>()
            .is_ok_and(|alpha| (0.0..=1.0).contains(&alpha));
    channels_ok && alpha_ok
}

/// Builds a theme's look from its settings: the preset, then every change on top.
///
/// Tiles are drawn as outlines over a background image unless `tile_style` says `solid`;
/// colours given in `colors` still win over the outline look.
///
/// Every problem is collected, each naming its field, so one reply can list everything to fix.
/// Image names are only checked for their form; whether the server has them is known when a
/// picture is drawn, and a missing one is simply left out.
pub fn resolve(settings: &ThemeSettings) -> Result<Theme, Vec<String>> {
    let mut theme = settings.base.unwrap_or(Preset::Classic).theme();
    let mut problems = Vec::new();

    let mut image = |field: &str, name: &Option<String>| -> Option<String> {
        let name = name.as_deref()?;
        match clean_name(name) {
            Ok(name) => Some(name),
            Err(message) => {
                problems.push(format!("`{field}`: {message}"));
                None
            }
        }
    };
    theme.background_image = image("background_image", &settings.background_image);
    let logo = image("logo", &settings.logo);
    theme.logo = logo.map(|name| {
        (
            name,
            settings.logo_position.unwrap_or(LogoPosition::TopLeft),
        )
    });
    if settings.logo_position.is_some() && settings.logo.is_none() {
        problems.push("`logo_position` needs a `logo`.".to_string());
    }
    if let Some(font) = settings.title_font {
        theme.title.face = font.face();
    }
    if let Some(footer) = &settings.footer {
        let footer = footer.split_whitespace().collect::<Vec<_>>().join(" ");
        if footer.chars().count() > MAX_FOOTER_CHARS {
            problems.push(format!(
                "`footer` can be at most {MAX_FOOTER_CHARS} characters."
            ));
        } else if !footer.is_empty() {
            theme.footer = Some(footer);
        }
    }
    if let Some(show) = settings.show_dates {
        theme.show_dates = show;
    }
    if let Some(fit) = settings.background_fit {
        theme.background_fit = fit;
    }
    let outline = match settings.tile_style {
        Some(style) => style == TileStyle::Outline,
        None => theme.background_image.is_some(),
    };
    if outline {
        theme.float_tiles();
    }
    if let Some(colors) = &settings.colors {
        apply_colors(&mut theme, colors, &mut problems);
    }

    if problems.is_empty() {
        Ok(theme)
    } else {
        Err(problems)
    }
}

/// Applies each colour given, collecting a problem for any that is not a colour.
fn apply_colors(theme: &mut Theme, colors: &Colors, problems: &mut Vec<String>) {
    let mut set = |field: &str, value: &Option<String>, targets: &mut [&mut String]| {
        let Some(value) = value else {
            return;
        };
        if !is_color(value) {
            problems.push(format!(
                "`colors.{field}` must be a colour like `#1E1F22` or `rgba(0, 0, 0, 0.6)`."
            ));
            return;
        }
        for target in targets.iter_mut() {
            **target = value.trim().to_string();
        }
    };
    set(
        "background",
        &colors.background,
        &mut [&mut theme.background],
    );
    set("title", &colors.title, &mut [&mut theme.title.color]);
    set(
        "subtitle",
        &colors.subtitle,
        &mut [&mut theme.subtitle.color],
    );
    set("headers", &colors.headers, &mut [&mut theme.header.color]);
    set("cell", &colors.cell, &mut [&mut theme.cell.fill]);
    set(
        "cell_border",
        &colors.cell_border,
        &mut [&mut theme.cell.stroke, &mut theme.empty_cell.stroke],
    );
    set(
        "empty_cell",
        &colors.empty_cell,
        &mut [&mut theme.empty_cell.fill],
    );
    set(
        "cell_text",
        &colors.cell_text,
        &mut [&mut theme.cell_title.color],
    );
    set(
        "detail",
        &colors.detail,
        &mut [&mut theme.cell_detail.color],
    );
    set(
        "badge",
        &colors.badge,
        &mut [&mut theme.badge.fill, &mut theme.badge.stroke],
    );
    set(
        "badge_text",
        &colors.badge_text,
        &mut [&mut theme.badge_text.color],
    );
    set("done", &colors.done, &mut [&mut theme.done_cell.fill]);
    set(
        "done_border",
        &colors.done_border,
        &mut [
            &mut theme.done_cell.stroke,
            &mut theme.done_badge.fill,
            &mut theme.done_badge.stroke,
        ],
    );
    set(
        "progress",
        &colors.progress,
        &mut [
            &mut theme.progress_fill.fill,
            &mut theme.progress_fill.stroke,
        ],
    );
    set(
        "footer",
        &colors.footer,
        &mut [&mut theme.footer_text.color],
    );
}

fn text(face: Face, color: &str, max: f32, min: f32, max_lines: usize) -> TextStyle {
    TextStyle {
        face,
        color: color.to_string(),
        sizes: SizeRange {
            max,
            min,
            step: 2.0,
        },
        max_lines,
        halo: None,
    }
}

fn boxed(fill: &str, stroke: &str, stroke_width: f32, radius: f32, dashed: bool) -> BoxStyle {
    BoxStyle {
        fill: fill.to_string(),
        stroke: stroke.to_string(),
        stroke_width,
        radius,
        dashed,
    }
}

impl Theme {
    /// The default look: a plain dark card in Discord's colours, with item icons drawn as crisp
    /// pixel art. Chosen for readability at any board size.
    pub fn classic() -> Theme {
        Theme {
            background: "#1E1F22".to_string(),
            backdrop: Backdrop::Plain,
            background_image: None,
            background_fit: BackgroundFit::Extend,
            logo: None,
            footer: None,
            show_dates: true,
            title: text(Face::Display, "#FFFFFF", 84.0, 44.0, 2),
            subtitle: text(Face::Regular, "#B5BAC1", 32.0, 22.0, 1),
            header: text(Face::Bold, "#80848E", 22.0, 16.0, 1),
            footer_text: text(Face::Regular, "#949BA4", 22.0, 16.0, 2),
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
            icon_shadow: false,
            logo_max_height: 150.0,
            logo_max_width: 300.0,
        }
    }

    /// Turns tiles into see-through panels floating over the background: a dark translucent fill
    /// that lets the art show while giving icons and text a calm surface, soft light borders, a
    /// shadow under each icon, and light text with a dark halo. Badges stay solid.
    pub fn float_tiles(&mut self) {
        let halo = Some("rgba(0,0,0,0.85)".to_string());
        self.cell.fill = "rgba(12,10,18,0.55)".to_string();
        self.cell.stroke = "rgba(255,255,255,0.30)".to_string();
        self.cell.stroke_width = 2.0;
        self.empty_cell.fill = "rgba(12,10,18,0.28)".to_string();
        self.empty_cell.stroke = "rgba(255,255,255,0.30)".to_string();
        self.done_cell.fill = "rgba(24,84,46,0.62)".to_string();
        self.done_cell.stroke = "#57F287".to_string();
        self.done_cell.stroke_width = 3.0;
        self.icon_shadow = true;
        self.missing_icon.fill = "none".to_string();
        self.missing_icon.stroke = "rgba(255,255,255,0.5)".to_string();
        self.progress_track.fill = "rgba(0,0,0,0.55)".to_string();
        self.progress_track.stroke = self.progress_track.fill.clone();
        for (style, color) in [
            (&mut self.title, None),
            (&mut self.subtitle, Some("#F2F3F5")),
            (&mut self.header, Some("#FFFFFF")),
            (&mut self.cell_title, Some("#FFFFFF")),
            (&mut self.cell_detail, Some("#E3E5E8")),
            (&mut self.footer_text, Some("#F2F3F5")),
        ] {
            style.halo = halo.clone();
            if let Some(color) = color {
                style.color = color.to_string();
            }
        }
    }

    /// Aged paper with dark ink: a Cinzel title, see-through cells so the grain shows, wax-red
    /// badges and moss-green finished tiles.
    pub fn parchment() -> Theme {
        let classic = Theme::classic();
        let ink = "#3B2412";
        Theme {
            background: "#E6D2A8".to_string(),
            backdrop: Backdrop::Parchment,
            title: TextStyle {
                face: Face::Serif,
                color: ink.to_string(),
                ..classic.title.clone()
            },
            subtitle: text(Face::Regular, "#5C3F22", 32.0, 22.0, 1),
            header: text(Face::Bold, "#7A5A3A", 22.0, 16.0, 1),
            footer_text: text(Face::Regular, "#5C3F22", 22.0, 16.0, 2),
            cell: boxed("rgba(255,246,222,0.55)", "#7A5A36", 2.0, 6.0, false),
            empty_cell: boxed("rgba(255,246,222,0.18)", "#A0825A", 2.0, 6.0, true),
            cell_title: text(Face::Bold, ink, 28.0, 17.0, 3),
            cell_detail: text(Face::Regular, "#5C3F22", 20.0, 14.0, 2),
            badge: boxed("#7A2E1C", "#7A2E1C", 0.0, 0.0, false),
            badge_text: text(Face::Bold, "#F6E7C8", 18.0, 14.0, 1),
            done_cell: boxed("rgba(98,128,58,0.30)", "#4E6B2A", 3.0, 6.0, false),
            done_badge: boxed("#4E6B2A", "#4E6B2A", 0.0, 0.0, false),
            done_badge_text: text(Face::Bold, "#F6E7C8", 18.0, 14.0, 1),
            progress_badge: boxed("#8A6A42", "#8A6A42", 0.0, 0.0, false),
            progress_badge_text: text(Face::Bold, "#FBF1DC", 18.0, 14.0, 1),
            progress_track: boxed(
                "rgba(59,36,18,0.18)",
                "rgba(59,36,18,0.18)",
                0.0,
                3.0,
                false,
            ),
            progress_fill: boxed("#7A2E1C", "#7A2E1C", 0.0, 3.0, false),
            missing_icon: boxed("rgba(255,246,222,0.35)", "#A0825A", 2.0, 6.0, true),
            ..classic
        }
    }

    /// Deep navy panels with gold lettering and an italic serif title, for a formal poster.
    pub fn panels() -> Theme {
        let classic = Theme::classic();
        Theme {
            background: "#0F1724".to_string(),
            title: text(Face::Italic, "#E8C872", 88.0, 44.0, 2),
            subtitle: text(Face::Regular, "#AAB4C8", 32.0, 22.0, 1),
            header: text(Face::Bold, "#6F7D96", 22.0, 16.0, 1),
            footer_text: text(Face::Regular, "#8A96AD", 22.0, 16.0, 2),
            cell: boxed("#17233A", "#33476E", 2.0, 4.0, false),
            empty_cell: boxed("#121C2E", "#26365A", 2.0, 4.0, true),
            cell_title: text(Face::Bold, "#EEF2F8", 28.0, 17.0, 3),
            cell_detail: text(Face::Regular, "#9AA8C0", 20.0, 14.0, 2),
            badge: boxed("#E8C872", "#E8C872", 0.0, 0.0, false),
            badge_text: text(Face::Bold, "#0F1724", 18.0, 14.0, 1),
            done_cell: boxed("#173328", "#4FA36A", 3.0, 4.0, false),
            done_badge: boxed("#4FA36A", "#4FA36A", 0.0, 0.0, false),
            done_badge_text: text(Face::Bold, "#FFFFFF", 18.0, 14.0, 1),
            progress_badge: boxed("#33476E", "#33476E", 0.0, 0.0, false),
            progress_badge_text: text(Face::Bold, "#EEF2F8", 18.0, 14.0, 1),
            progress_track: boxed("#0B111C", "#0B111C", 0.0, 3.0, false),
            progress_fill: boxed("#E8C872", "#E8C872", 0.0, 3.0, false),
            missing_icon: boxed("#121C2E", "#3A4C6E", 2.0, 4.0, true),
            ..classic
        }
    }

    /// Dark wood and old brass under darkened edges, with a blackletter title and blood-red
    /// badges, in the spirit of a pirate poster.
    pub fn pirate() -> Theme {
        let classic = Theme::classic();
        Theme {
            background: "#16110C".to_string(),
            backdrop: Backdrop::Vignette,
            title: text(Face::Pirate, "#EAD9B0", 100.0, 50.0, 2),
            subtitle: text(Face::Regular, "#BFA77A", 32.0, 22.0, 1),
            header: text(Face::Bold, "#8C7A5A", 22.0, 16.0, 1),
            footer_text: text(Face::Regular, "#A8916A", 22.0, 16.0, 2),
            cell: boxed("rgba(44,32,21,0.92)", "#7A5C33", 2.0, 4.0, false),
            empty_cell: boxed("rgba(44,32,21,0.40)", "#4E3B22", 2.0, 4.0, true),
            cell_title: text(Face::Bold, "#F1E4C4", 28.0, 17.0, 3),
            cell_detail: text(Face::Regular, "#C9B48A", 20.0, 14.0, 2),
            badge: boxed("#9E2B22", "#9E2B22", 0.0, 0.0, false),
            badge_text: text(Face::Bold, "#F6E7C8", 18.0, 14.0, 1),
            done_cell: boxed("rgba(110,138,46,0.28)", "#8DA34A", 3.0, 4.0, false),
            done_badge: boxed("#6E8A2E", "#6E8A2E", 0.0, 0.0, false),
            done_badge_text: text(Face::Bold, "#F6E7C8", 18.0, 14.0, 1),
            progress_badge: boxed("#5A4428", "#5A4428", 0.0, 0.0, false),
            progress_badge_text: text(Face::Bold, "#F1E4C4", 18.0, 14.0, 1),
            progress_track: boxed("rgba(0,0,0,0.45)", "rgba(0,0,0,0.45)", 0.0, 3.0, false),
            progress_fill: boxed("#C9A24A", "#C9A24A", 0.0, 3.0, false),
            missing_icon: boxed("rgba(44,32,21,0.6)", "#6A5232", 2.0, 4.0, true),
            ..classic
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_colour_forms_are_accepted() {
        for good in [
            "#fff",
            "#1E1F22",
            "#1E1F2280",
            "rgb(0, 128, 255)",
            "rgba(0,0,0,0.6)",
            " #abc ",
        ] {
            assert!(is_color(good), "{good}");
        }
        for bad in [
            "red",
            "#12",
            "#GGGGGG",
            "rgb(256,0,0)",
            "rgba(0,0,0,2)",
            "rgb(0,0)",
            "url(#grain)",
            "#fff\" onload=\"x",
            "rgba(0,0,0,0.5) ; x",
        ] {
            assert!(!is_color(bad), "{bad}");
        }
    }

    #[test]
    fn a_background_floats_the_tiles_unless_solid_is_asked_for() {
        let floating = resolve(&parse_settings(r#"{"background_image": "Sea"}"#).unwrap()).unwrap();
        let solid = resolve(
            &parse_settings(r#"{"background_image": "Sea", "tile_style": "solid"}"#).unwrap(),
        )
        .unwrap();
        let chosen = resolve(
            &parse_settings(r#"{"tile_style": "outline", "colors": {"cell": "rgba(0,0,0,0.3)"}}"#)
                .unwrap(),
        )
        .unwrap();

        assert!(floating.cell.fill.starts_with("rgba("));
        assert!(floating.icon_shadow);
        assert!(!solid.icon_shadow);
        assert!(floating.header.halo.is_some());
        assert_eq!(floating.badge, Theme::classic().badge);
        assert_eq!(solid.cell, Theme::classic().cell);
        assert_eq!(chosen.cell.fill, "rgba(0,0,0,0.3)");
        assert!(chosen.cell_title.halo.is_some());
    }

    #[test]
    fn empty_settings_are_the_classic_look() {
        assert_eq!(
            resolve(&ThemeSettings::default()).unwrap(),
            Theme::classic()
        );
    }

    #[test]
    fn settings_change_the_preset_they_start_from() {
        let settings = parse_settings(
            r##"{"base": "pirate", "title_font": "cinzel", "logo": "Clan crest",
                 "footer": "  Hosted by   Black Sails ", "show_dates": false,
                 "colors": {"cell": "rgba(0,0,0,0.5)", "cell_border": "#C9A24A"}}"##,
        )
        .unwrap();

        let theme = resolve(&settings).unwrap();

        assert_eq!(theme.backdrop, Backdrop::Vignette);
        assert_eq!(theme.title.face, Face::Serif);
        assert_eq!(
            theme.logo,
            Some(("Clan crest".to_string(), LogoPosition::TopLeft))
        );
        assert_eq!(theme.footer.as_deref(), Some("Hosted by Black Sails"));
        assert!(!theme.show_dates);
        assert_eq!(theme.cell.fill, "rgba(0,0,0,0.5)");
        assert_eq!(theme.empty_cell.stroke, "#C9A24A");
        assert_eq!(theme.badge, Theme::pirate().badge);
    }

    #[test]
    fn every_problem_is_listed_and_unknown_fields_are_refused() {
        let settings = parse_settings(
            r##"{"logo_position": "top", "background_image": "a/b",
                "colors": {"title": "gold", "badge": "#zzz"}}"##,
        )
        .unwrap();

        let problems = resolve(&settings).unwrap_err();

        assert_eq!(problems.len(), 4, "{problems:?}");
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("colors.title"))
        );
        assert!(parse_settings(r#"{"colours": {}}"#).is_err());
    }

    #[test]
    fn settings_round_trip_through_their_json() {
        let settings = ThemeSettings {
            base: Some(Preset::Parchment),
            logo: Some("Crest".to_string()),
            logo_position: Some(LogoPosition::BottomRight),
            ..ThemeSettings::default()
        };

        let json = settings_json(&settings, false);

        assert_eq!(
            json,
            r#"{"base":"parchment","logo":"Crest","logo_position":"bottom_right"}"#
        );
        assert_eq!(parse_settings(&json).unwrap(), settings);
    }
}
