use std::fmt::Write;

use crate::db::tile_art::ArtPiece;
use crate::render::layout::{Scene, Shape};
use crate::render::theme::Backdrop;

/// The prefix of the image references written into the SVG. The rasteriser resolves only these,
/// so a document can never make it read a file or a URL.
pub const ICON_HREF: &str = "icon:";

/// Escapes text for use inside an XML element or attribute.
pub fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            other => escaped.push(other),
        }
    }
    escaped
}

/// The parchment texture: blotchy grain from seeded noise tinted brown, then fine fibres. The
/// seeds are fixed, so the same scene always looks the same.
const PARCHMENT_FILTERS: &str = concat!(
    r#"<filter id="grain" x="0" y="0" width="100%" height="100%">"#,
    r#"<feTurbulence type="fractalNoise" baseFrequency="0.006" numOctaves="4" seed="11"/>"#,
    r#"<feColorMatrix type="matrix" values="0 0 0 0 0.42 0 0 0 0 0.27 0 0 0 0 0.10 0 0 0 1.6 -0.62"/>"#,
    r#"</filter>"#,
    r#"<filter id="fibre" x="0" y="0" width="100%" height="100%">"#,
    r#"<feTurbulence type="fractalNoise" baseFrequency="0.9 0.05" numOctaves="2" seed="5"/>"#,
    r#"<feColorMatrix type="matrix" values="0 0 0 0 0.30 0 0 0 0 0.18 0 0 0 0 0.06 0 0 0 1.2 -0.55"/>"#,
    r#"</filter>"#,
);

/// A soft dark shadow under icons, so they stand out from busy background art.
const ICON_SHADOW: &str = concat!(
    r#"<defs><filter id="icon-shadow" x="-30%" y="-30%" width="160%" height="160%">"#,
    r##"<feDropShadow dx="0" dy="3" stdDeviation="3" flood-color="#000000" flood-opacity="0.85"/>"##,
    r#"</filter></defs>"#,
);

/// How thick a text halo is, as a share of the text size.
const HALO_WIDTH: f32 = 0.16;

/// The thickest a text halo gets, so large titles keep their shape.
const MAX_HALO: f32 = 7.0;

/// Darkened edges, used by both textures.
const VIGNETTE: &str = concat!(
    r#"<radialGradient id="vignette" cx="50%" cy="50%" r="72%">"#,
    r##"<stop offset="55%" stop-color="#000000" stop-opacity="0"/>"##,
    r##"<stop offset="100%" stop-color="#1A0E04" stop-opacity="0.6"/>"##,
    r#"</radialGradient>"#,
);

/// Writes a scene as an SVG document, with every picture referenced as `icon:<n>`.
///
/// Returns the document and the pictures in the order of their numbers. Wiki icons are drawn with
/// nearest-neighbour scaling so pixel art stays crisp; smooth pictures use normal filtering.
pub fn to_svg(scene: &Scene) -> (String, Vec<ArtPiece>) {
    let mut icons: Vec<ArtPiece> = Vec::new();
    let mut out = String::new();
    let _ = write!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{w}" height="{h}" viewBox="0 0 {w} {h}">"#,
        w = scene.width,
        h = scene.height
    );
    let _ = write!(
        out,
        r#"<rect width="{}" height="{}" fill="{}"/>"#,
        scene.width,
        scene.height,
        escape(&scene.background)
    );
    if let Some(piece) = &scene.background_image {
        icons.push(piece.clone());
        let _ = write!(
            out,
            r#"<image x="0" y="0" width="{}" height="{}" image-rendering="optimizeQuality" preserveAspectRatio="xMidYMid slice" xlink:href="{ICON_HREF}0"/>"#,
            scene.width, scene.height
        );
    }
    let layers: &[&str] = match scene.backdrop {
        Backdrop::Plain => &[],
        Backdrop::Parchment => &[
            r##"filter="url(#grain)""##,
            r##"filter="url(#fibre)" opacity="0.5""##,
            r##"fill="url(#vignette)""##,
        ],
        Backdrop::Vignette => &[r##"fill="url(#vignette)""##],
    };
    if !layers.is_empty() {
        out.push_str("<defs>");
        if scene.backdrop == Backdrop::Parchment {
            out.push_str(PARCHMENT_FILTERS);
        }
        out.push_str(VIGNETTE);
        out.push_str("</defs>");
        for layer in layers {
            let _ = write!(
                out,
                r#"<rect width="{}" height="{}" {layer}/>"#,
                scene.width, scene.height
            );
        }
    }
    if scene
        .shapes
        .iter()
        .any(|shape| matches!(shape, Shape::Icon { shadow: true, .. }))
    {
        out.push_str(ICON_SHADOW);
    }
    for shape in &scene.shapes {
        match shape {
            Shape::Box { rect, style } => {
                let dash = if style.dashed {
                    r#" stroke-dasharray="10 8""#
                } else {
                    ""
                };
                let _ = write!(
                    out,
                    r#"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="{:.1}" fill="{}" stroke="{}" stroke-width="{:.1}"{dash}/>"#,
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    style.radius,
                    escape(&style.fill),
                    escape(&style.stroke),
                    style.stroke_width
                );
            }
            Shape::Text {
                x,
                y,
                text,
                face,
                size,
                color,
                halo,
            } => {
                let outline = halo
                    .as_deref()
                    .map(|halo| {
                        format!(
                            r#" stroke="{}" stroke-width="{:.1}" stroke-linejoin="round" paint-order="stroke""#,
                            escape(halo),
                            (size * HALO_WIDTH).clamp(2.0, MAX_HALO)
                        )
                    })
                    .unwrap_or_default();
                let _ = write!(
                    out,
                    r#"<text x="{x:.1}" y="{y:.1}" font-family="{}" font-weight="{}" font-size="{size:.1}" fill="{}"{outline} text-anchor="middle">{}</text>"#,
                    face.family(),
                    face.weight(),
                    escape(color),
                    escape(text)
                );
            }
            Shape::Icon {
                art,
                rect,
                smooth,
                shadow,
            } => {
                let index = match icons.iter().position(|known| known == art) {
                    Some(index) => index,
                    None => {
                        icons.push(art.clone());
                        icons.len() - 1
                    }
                };
                let rendering = if *smooth {
                    "optimizeQuality"
                } else {
                    "optimizeSpeed"
                };
                let filter = if *shadow {
                    r##" filter="url(#icon-shadow)""##
                } else {
                    ""
                };
                let _ = write!(
                    out,
                    r#"<image x="{:.0}" y="{:.0}" width="{:.0}" height="{:.0}" image-rendering="{rendering}" preserveAspectRatio="none"{filter} xlink:href="{ICON_HREF}{index}"/>"#,
                    rect.x, rect.y, rect.width, rect.height
                );
            }
        }
    }
    out.push_str("</svg>");
    (out, icons)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::fonts::Face;
    use crate::render::layout::Rect;

    fn scene(shapes: Vec<Shape>) -> Scene {
        Scene {
            width: 100,
            height: 50,
            background: "#000000".to_string(),
            background_image: None,
            backdrop: Backdrop::Plain,
            shapes,
        }
    }

    fn icon(name: &str) -> Shape {
        Shape::Icon {
            art: ArtPiece::Icon(name.to_string()),
            smooth: false,
            shadow: false,
            rect: Rect {
                x: 1.0,
                y: 2.0,
                width: 30.0,
                height: 30.0,
            },
        }
    }

    #[test]
    fn markup_in_text_is_escaped() {
        assert_eq!(
            escape(r#"Ahrim's <b>"book" & staff"#),
            "Ahrim&apos;s &lt;b&gt;&quot;book&quot; &amp; staff"
        );

        let (svg, _) = to_svg(&scene(vec![Shape::Text {
            x: 1.0,
            y: 2.0,
            text: "</text><image xlink:href=\"file:///etc/passwd\"/>".to_string(),
            face: Face::Bold,
            size: 10.0,
            color: "#FFF".to_string(),
            halo: None,
        }]));
        assert!(!svg.contains("<image"));
        assert!(svg.contains("&lt;/text&gt;"));
    }

    #[test]
    fn icons_are_numbered_once_each_in_order() {
        let (svg, icons) = to_svg(&scene(vec![icon("A"), icon("B"), icon("A")]));

        let names: Vec<&str> = icons.iter().map(ArtPiece::name).collect();
        assert_eq!(names, ["A", "B"]);
        assert_eq!(svg.matches("xlink:href=\"icon:0\"").count(), 2);
        assert_eq!(svg.matches("xlink:href=\"icon:1\"").count(), 1);
        assert!(svg.contains("image-rendering=\"optimizeSpeed\""));
    }

    #[test]
    fn backdrops_add_their_texture_and_a_background_image_comes_first() {
        let (plain, _) = to_svg(&scene(Vec::new()));
        let mut aged = scene(vec![icon("A")]);
        aged.backdrop = Backdrop::Parchment;
        aged.background_image = Some(ArtPiece::Image("Sea".to_string()));
        let (aged_svg, pieces) = to_svg(&aged);
        let mut dark = scene(Vec::new());
        dark.backdrop = Backdrop::Vignette;
        let (dark_svg, _) = to_svg(&dark);

        assert!(!plain.contains("<defs>"));
        assert!(aged_svg.contains("feTurbulence"));
        assert!(aged_svg.contains("xMidYMid slice"));
        assert_eq!(pieces[0], ArtPiece::Image("Sea".to_string()));
        assert_eq!(pieces[1], ArtPiece::Icon("A".to_string()));
        assert!(dark_svg.contains("url(#vignette)"));
        assert!(!dark_svg.contains("feTurbulence"));
    }

    #[test]
    fn only_shadowed_icons_get_the_shadow_filter() {
        let (plain, _) = to_svg(&scene(vec![icon("A")]));
        let mut shadowed = icon("B");
        if let Shape::Icon { shadow, .. } = &mut shadowed {
            *shadow = true;
        }
        let (lifted, _) = to_svg(&scene(vec![icon("A"), shadowed]));

        assert!(!plain.contains("icon-shadow"));
        assert_eq!(lifted.matches("url(#icon-shadow)").count(), 1);
        assert!(lifted.contains("feDropShadow"));
    }

    #[test]
    fn the_document_has_the_scene_size() {
        let (svg, _) = to_svg(&scene(Vec::new()));

        assert!(svg.starts_with("<svg "));
        assert!(svg.contains(r#"width="100" height="50""#));
        assert!(svg.ends_with("</svg>"));
    }
}
