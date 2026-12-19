use anyhow::{Context, Result};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{ImageHrefResolver, ImageKind, Options, Resolvers, Tree};

use crate::render::fonts::{Face, Fonts};
use crate::render::images::ArtImage;
use crate::render::svg::ICON_HREF;

/// Draws an SVG document as a PNG.
///
/// `icons` are the pictures referenced as `icon:<n>` by position, each a PNG or JPEG already in
/// memory. Nothing else is resolved: no files, no URLs, no data embedded in the document. Text
/// only uses the embedded fonts.
///
/// # Errors
/// Returns an error if the document cannot be parsed, has no area, or the PNG cannot be encoded.
pub fn rasterize(svg: &str, fonts: &Fonts, icons: &[ArtImage]) -> Result<Vec<u8>> {
    let options = Options {
        font_family: Face::Regular.family().to_string(),
        ..Options::default()
    };
    let resolvers = Resolvers {
        image_href: ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|href, _, _| {
                let index: usize = href.strip_prefix(ICON_HREF)?.parse().ok()?;
                icons.get(index).map(|image| {
                    if image.jpeg {
                        ImageKind::JPEG(image.data.clone())
                    } else {
                        ImageKind::PNG(image.data.clone())
                    }
                })
            }),
        },
        font: fonts,
    };
    let tree = Tree::from_str(svg, &options, &resolvers).context("failed to read the board SVG")?;
    let size = tree.size().to_int_size();
    let mut pixmap = Pixmap::new(size.width(), size.height())
        .context("the board picture has no area or is too large")?;
    resvg::render(&tree, Transform::default(), &mut pixmap.as_mut());
    pixmap
        .encode_png()
        .context("failed to encode the board picture")
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A solid square PNG, standing in for a wiki icon.
    pub fn square_png(side: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut pixmap = Pixmap::new(side, side).unwrap();
        pixmap.fill(resvg::tiny_skia::Color::from_rgba8(
            rgba[0], rgba[1], rgba[2], rgba[3],
        ));
        pixmap.encode_png().unwrap()
    }

    fn pixel(png: &[u8], x: u32, y: u32) -> [u8; 4] {
        let pixmap = Pixmap::decode_png(png).unwrap();
        let color = pixmap.pixel(x, y).unwrap().demultiply();
        [color.red(), color.green(), color.blue(), color.alpha()]
    }

    #[test]
    fn an_icon_reference_is_drawn_and_a_file_reference_is_not() {
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="40" height="20">
<rect width="40" height="20" fill="#000000"/>
<image x="0" y="0" width="20" height="20" image-rendering="optimizeSpeed" xlink:href="{ICON_HREF}0"/>
<image x="20" y="0" width="20" height="20" xlink:href="Cargo.toml"/></svg>"##
        );

        let red = ArtImage {
            data: std::sync::Arc::new(square_png(4, [255, 0, 0, 255])),
            jpeg: false,
            width: 4,
            height: 4,
        };
        let png = rasterize(&svg, &Fonts, &[red]).unwrap();

        assert_eq!(pixel(&png, 10, 10), [255, 0, 0, 255]);
        assert_eq!(pixel(&png, 30, 10), [0, 0, 0, 255]);
    }

    #[test]
    fn text_is_drawn_with_the_embedded_fonts() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="60">
<rect width="200" height="60" fill="#000000"/>
<text x="100" y="45" font-family="Inter" font-weight="700" font-size="40" fill="#FFFFFF" text-anchor="middle">HHH</text></svg>"##;

        let png = rasterize(svg, &Fonts, &[]).unwrap();

        let decoded = Pixmap::decode_png(&png).unwrap();
        let white = decoded
            .pixels()
            .iter()
            .filter(|pixel| pixel.demultiply().red() > 200)
            .count();
        assert!(white > 200, "only {white} lit pixels");
    }

    #[test]
    fn the_same_document_gives_the_same_bytes() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="40"><text x="40" y="30" font-size="20" fill="#FFFFFF" text-anchor="middle">Bingo</text></svg>"##;

        assert_eq!(
            rasterize(svg, &Fonts, &[]).unwrap(),
            rasterize(svg, &Fonts, &[]).unwrap()
        );
    }
}
