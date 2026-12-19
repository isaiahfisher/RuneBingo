use std::fmt::Write;

use crate::db::tile_art::ArtPiece;
use crate::render::layout::{Scene, Shape};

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
            } => {
                let _ = write!(
                    out,
                    r#"<text x="{x:.1}" y="{y:.1}" font-family="{}" font-weight="{}" font-size="{size:.1}" fill="{}" text-anchor="middle">{}</text>"#,
                    face.family(),
                    face.weight(),
                    escape(color),
                    escape(text)
                );
            }
            Shape::Icon { art, rect, smooth } => {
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
                let _ = write!(
                    out,
                    r#"<image x="{:.0}" y="{:.0}" width="{:.0}" height="{:.0}" image-rendering="{rendering}" preserveAspectRatio="none" xlink:href="{ICON_HREF}{index}"/>"#,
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
            shapes,
        }
    }

    fn icon(name: &str) -> Shape {
        Shape::Icon {
            art: ArtPiece::Icon(name.to_string()),
            smooth: false,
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
    fn the_document_has_the_scene_size() {
        let (svg, _) = to_svg(&scene(Vec::new()));

        assert!(svg.starts_with("<svg "));
        assert!(svg.contains(r#"width="100" height="50""#));
        assert!(svg.ends_with("</svg>"));
    }
}
