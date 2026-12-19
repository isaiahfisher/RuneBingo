use crate::render::fonts::Face;

const ELLIPSIS: char = '…';

/// Measures how wide a line of text is drawn. Implemented by the embedded fonts, and by a fixed
/// width fake in tests.
pub trait Measure {
    fn width(&self, text: &str, face: Face, size: f32) -> f32;
}

/// Text wrapped into lines at the size it fits at.
#[derive(Debug, Clone, PartialEq)]
pub struct FittedText {
    pub size: f32,
    pub lines: Vec<String>,
}

/// The sizes to try, from largest to smallest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SizeRange {
    pub max: f32,
    pub min: f32,
    pub step: f32,
}

/// Wraps text into at most `max_lines` lines no wider than `max_width`, at the largest size in
/// `sizes` where it fits.
///
/// Lines break between words, and a single word too wide for a line is broken between letters.
/// If the text does not fit even at the smallest size, it is cut after `max_lines` lines and the
/// last line ends with an ellipsis.
pub fn fit(
    measure: &dyn Measure,
    text: &str,
    face: Face,
    max_width: f32,
    max_lines: usize,
    sizes: SizeRange,
) -> FittedText {
    let max_lines = max_lines.max(1);
    let mut size = sizes.max;
    loop {
        let lines = wrap(measure, text, face, size, max_width);
        if lines.len() <= max_lines {
            return FittedText { size, lines };
        }
        let next = size - sizes.step;
        if next < sizes.min || sizes.step <= 0.0 {
            return FittedText {
                size,
                lines: cut(measure, lines, face, size, max_width, max_lines),
            };
        }
        size = next;
    }
}

/// Breaks text into lines no wider than `max_width`, greedily, word by word.
pub fn wrap(
    measure: &dyn Measure,
    text: &str,
    face: Face,
    size: f32,
    max_width: f32,
) -> Vec<String> {
    let fits = |line: &str| measure.width(line, face, size) <= max_width;
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        if fits(&candidate) {
            current = candidate;
            continue;
        }
        if !current.is_empty() {
            lines.push(std::mem::take(&mut current));
        }
        if fits(word) {
            current = word.to_string();
            continue;
        }
        for character in word.chars() {
            let longer = format!("{current}{character}");
            if !current.is_empty() && !fits(&longer) {
                lines.push(std::mem::take(&mut current));
                current.push(character);
            } else {
                current = longer;
            }
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Keeps the first `max_lines` lines and ends the last one with an ellipsis that fits.
fn cut(
    measure: &dyn Measure,
    mut lines: Vec<String>,
    face: Face,
    size: f32,
    max_width: f32,
    max_lines: usize,
) -> Vec<String> {
    lines.truncate(max_lines);
    if let Some(last) = lines.last_mut() {
        let mut kept: Vec<char> = last.chars().collect();
        loop {
            let candidate: String =
                kept.iter().collect::<String>().trim_end().to_string() + &ELLIPSIS.to_string();
            if kept.is_empty() || measure.width(&candidate, face, size) <= max_width {
                *last = candidate;
                break;
            }
            kept.pop();
        }
    }
    lines
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Measures every character as half the font size wide.
    pub struct FixedWidth;

    impl Measure for FixedWidth {
        fn width(&self, text: &str, _face: Face, size: f32) -> f32 {
            text.chars().count() as f32 * size * 0.5
        }
    }

    const SIZES: SizeRange = SizeRange {
        max: 20.0,
        min: 10.0,
        step: 2.0,
    };

    #[test]
    fn short_text_stays_on_one_line_at_the_largest_size() {
        let fitted = fit(&FixedWidth, "Bandos hilt", Face::Bold, 200.0, 3, SIZES);

        assert_eq!(fitted.size, 20.0);
        assert_eq!(fitted.lines, ["Bandos hilt"]);
    }

    #[test]
    fn text_wraps_between_words() {
        let lines = wrap(&FixedWidth, "Ahrim's book of magic", Face::Bold, 10.0, 60.0);

        assert_eq!(lines, ["Ahrim's book", "of magic"]);
    }

    #[test]
    fn text_shrinks_before_it_is_cut() {
        let fitted = fit(
            &FixedWidth,
            "Any three Telos drops",
            Face::Bold,
            100.0,
            2,
            SIZES,
        );

        assert!(fitted.size < 20.0);
        assert!(fitted.lines.len() <= 2);
        assert!(!fitted.lines.concat().contains(ELLIPSIS));
    }

    #[test]
    fn text_too_long_even_at_the_smallest_size_ends_with_an_ellipsis() {
        let fitted = fit(
            &FixedWidth,
            "one two three four five six seven eight nine ten eleven twelve",
            Face::Bold,
            50.0,
            2,
            SIZES,
        );

        assert_eq!(fitted.size, 10.0);
        assert_eq!(fitted.lines.len(), 2);
        assert!(fitted.lines[1].ends_with(ELLIPSIS));
        assert!(FixedWidth.width(&fitted.lines[1], Face::Bold, 10.0) <= 50.0);
    }

    #[test]
    fn a_word_wider_than_the_line_is_broken_between_letters() {
        let lines = wrap(&FixedWidth, "Supercalifragilistic", Face::Bold, 10.0, 40.0);

        assert_eq!(lines, ["Supercal", "ifragili", "stic"]);
    }

    #[test]
    fn empty_text_has_no_lines() {
        assert!(
            fit(&FixedWidth, "   ", Face::Bold, 100.0, 2, SIZES)
                .lines
                .is_empty()
        );
    }
}
