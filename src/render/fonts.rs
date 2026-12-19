use resvg::usvg::{Font, FontData, FontFamily, FontKey, FontResolver};
use skrifa::instance::{LocationRef, Size};
use skrifa::{FontRef, MetadataProvider};

use crate::render::text::Measure;

const INTER_REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
const INTER_BOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-Bold.ttf");
const ANTON: &[u8] = include_bytes!("../../assets/fonts/Anton-Regular.ttf");
const CINZEL: &[u8] = include_bytes!("../../assets/fonts/Cinzel.ttf");
const PIRATA_ONE: &[u8] = include_bytes!("../../assets/fonts/PirataOne-Regular.ttf");
const PLAYFAIR_ITALIC: &[u8] = include_bytes!("../../assets/fonts/PlayfairDisplay-Italic.ttf");

/// The width assumed for a character the font has no glyph for, as a share of the font size.
const MISSING_GLYPH_WIDTH: f32 = 0.5;

/// A typeface embedded in the bot. Pictures only ever use these, never fonts installed on the
/// machine, so a board looks the same wherever the bot runs.
///
/// `Regular` and `Bold` are Inter, `Display` is Anton, `Serif` is Cinzel, `Pirate` is Pirata
/// One and `Italic` is Playfair Display Italic. Cinzel and Playfair are variable fonts used at
/// their default (regular) weight, which is the weight both measuring and drawing use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    Regular,
    Bold,
    Display,
    Serif,
    Pirate,
    Italic,
}

impl Face {
    const ALL: [Face; 6] = [
        Face::Regular,
        Face::Bold,
        Face::Display,
        Face::Serif,
        Face::Pirate,
        Face::Italic,
    ];

    /// The family name written into the SVG.
    pub fn family(self) -> &'static str {
        match self {
            Face::Regular | Face::Bold => "Inter",
            Face::Display => "Anton",
            Face::Serif => "Cinzel",
            Face::Pirate => "Pirata One",
            Face::Italic => "Playfair Display",
        }
    }

    /// The weight written into the SVG.
    pub fn weight(self) -> u16 {
        match self {
            Face::Bold => 700,
            Face::Regular | Face::Display | Face::Serif | Face::Pirate | Face::Italic => 400,
        }
    }

    fn bytes(self) -> &'static [u8] {
        match self {
            Face::Regular => INTER_REGULAR,
            Face::Bold => INTER_BOLD,
            Face::Display => ANTON,
            Face::Serif => CINZEL,
            Face::Pirate => PIRATA_ONE,
            Face::Italic => PLAYFAIR_ITALIC,
        }
    }

    fn key(self) -> FontKey {
        FontKey(Face::ALL.iter().position(|face| *face == self).unwrap_or(0) as u64)
    }

    fn from_key(key: FontKey) -> Option<Face> {
        Face::ALL.get(key.0 as usize).copied()
    }
}

/// The embedded fonts. Measures text for layout and hands the same fonts to usvg, so the widths
/// used for wrapping are the widths that get drawn.
#[derive(Debug, Default, Clone, Copy)]
pub struct Fonts;

impl Fonts {
    /// The face usvg asked for: a display face by its family name, otherwise Inter, bold from
    /// weight 600.
    fn face_for(font: &Font) -> Face {
        let named = [Face::Display, Face::Serif, Face::Pirate, Face::Italic]
            .into_iter()
            .find(|face| {
                font.families().iter().any(|family| {
                    matches!(family, FontFamily::Named(name) if name.eq_ignore_ascii_case(face.family()))
                })
            });
        if let Some(face) = named {
            face
        } else if font.weight() >= 600 {
            Face::Bold
        } else {
            Face::Regular
        }
    }

    fn has_glyph(face: Face, character: char) -> bool {
        FontRef::new(face.bytes())
            .ok()
            .and_then(|font| font.charmap().map(character))
            .is_some()
    }
}

impl Measure for Fonts {
    fn width(&self, text: &str, face: Face, size: f32) -> f32 {
        let Ok(font) = FontRef::new(face.bytes()) else {
            return text.chars().count() as f32 * size * MISSING_GLYPH_WIDTH;
        };
        let charmap = font.charmap();
        let metrics = font.glyph_metrics(Size::new(size), LocationRef::default());
        text.chars()
            .map(|character| {
                charmap
                    .map(character)
                    .and_then(|glyph| metrics.advance_width(glyph))
                    .unwrap_or(size * MISSING_GLYPH_WIDTH)
            })
            .sum()
    }
}

impl FontResolver for Fonts {
    fn select_font(&self, font: &Font) -> Option<FontKey> {
        Some(Fonts::face_for(font).key())
    }

    fn select_fallback(&self, character: char, _font: &Font, used: &[FontKey]) -> Option<FontKey> {
        Face::ALL
            .into_iter()
            .map(Face::key)
            .filter(|key| !used.contains(key))
            .find(|key| Face::from_key(*key).is_some_and(|face| Fonts::has_glyph(face, character)))
    }

    fn load(&self, key: FontKey) -> Option<FontData> {
        Face::from_key(key).map(|face| FontData::new(face.bytes(), 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_embedded_font_parses_and_has_latin_glyphs() {
        for face in Face::ALL {
            assert!(Fonts::has_glyph(face, 'A'), "{face:?}");
            assert!(Fonts::has_glyph(face, '\''), "{face:?}");
        }
    }

    #[test]
    fn widths_grow_with_the_text_and_the_size() {
        let fonts = Fonts;
        let short = fonts.width("Bandos", Face::Regular, 20.0);
        let long = fonts.width("Bandos hilt", Face::Regular, 20.0);

        assert!(short > 0.0);
        assert!(long > short);
        assert!(fonts.width("Bandos", Face::Regular, 40.0) > short * 1.9);
        assert!(fonts.width("Bandos", Face::Bold, 20.0) > short);
    }

    #[test]
    fn keys_round_trip_to_their_face() {
        for face in Face::ALL {
            assert_eq!(Face::from_key(face.key()), Some(face));
        }
    }
}
