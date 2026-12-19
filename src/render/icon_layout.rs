use crate::render::layout::Rect;

/// The share of a slot an icon may fill, leaving a little air between icons.
const SLOT_FILL: f32 = 0.92;

/// The least share of the available enlargement a whole-number scale must keep to be used.
/// Below this, a whole number would leave icons much smaller than their slot, so the exact
/// scale is used instead.
const WHOLE_SCALE_KEEPS: f32 = 0.75;

/// How many icons sit on each row, top to bottom, for one to five icons: one large, two side by
/// side, two over one, a two by two cluster, three over two.
pub fn rows_for(count: usize) -> &'static [usize] {
    match count {
        0 => &[],
        1 => &[1],
        2 => &[2],
        3 => &[2, 1],
        4 => &[2, 2],
        _ => &[3, 2],
    }
}

/// Places icons of the given native sizes inside `area`, one rectangle per icon, up to five.
///
/// Every icon of a tile uses the same scale, so they look alike. With `pixel_art`, icons smaller
/// than their slot are enlarged, at most `max_scale`, by a whole number where that keeps them near
/// the size that fits, so pixel art stays crisp. Otherwise, as for uploaded art, they are scaled to
/// fill their slot exactly. Larger pictures are always shrunk to fit. Positions are rounded to
/// whole pixels.
pub fn arrange(area: Rect, sizes: &[(f32, f32)], max_scale: f32, pixel_art: bool) -> Vec<Rect> {
    let sizes = &sizes[..sizes.len().min(5)];
    let rows = rows_for(sizes.len());
    let widest_row = rows.iter().copied().max().unwrap_or(1) as f32;
    let slot_width = area.width / widest_row;
    let slot_height = area.height / rows.len().max(1) as f32;
    let fit = sizes
        .iter()
        .map(|(width, height)| {
            (slot_width * SLOT_FILL / width.max(1.0)).min(slot_height * SLOT_FILL / height.max(1.0))
        })
        .fold(f32::INFINITY, f32::min);
    let scale = if pixel_art {
        scale_for(fit, max_scale)
    } else {
        fit
    };

    let mut placed = Vec::with_capacity(sizes.len());
    let mut next = sizes.iter();
    for (row, &in_row) in rows.iter().enumerate() {
        let start = area.x + (area.width - slot_width * in_row as f32) / 2.0;
        let center_y = area.y + slot_height * (row as f32 + 0.5);
        for slot in 0..in_row {
            let Some((width, height)) = next.next() else {
                break;
            };
            let center_x = start + slot_width * (slot as f32 + 0.5);
            let (drawn_width, drawn_height) = (width * scale, height * scale);
            placed.push(Rect {
                x: (center_x - drawn_width / 2.0).round(),
                y: (center_y - drawn_height / 2.0).round(),
                width: drawn_width.round(),
                height: drawn_height.round(),
            });
        }
    }
    placed
}

/// The scale to draw at, given the largest one that fits.
fn scale_for(fit: f32, max_scale: f32) -> f32 {
    if fit < 1.0 {
        return fit;
    }
    let exact = fit.min(max_scale.max(1.0));
    let whole = exact.floor();
    if whole / exact >= WHOLE_SCALE_KEEPS {
        whole
    } else {
        exact
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect {
        x: 0.0,
        y: 0.0,
        width: 240.0,
        height: 160.0,
    };

    fn inside(rect: &Rect, area: &Rect) -> bool {
        rect.x >= area.x
            && rect.y >= area.y
            && rect.x + rect.width <= area.x + area.width
            && rect.y + rect.height <= area.y + area.height
    }

    #[test]
    fn the_patterns_match_the_number_of_icons() {
        assert_eq!(rows_for(1), [1]);
        assert_eq!(rows_for(2), [2]);
        assert_eq!(rows_for(3), [2, 1]);
        assert_eq!(rows_for(4), [2, 2]);
        assert_eq!(rows_for(5), [3, 2]);
        assert_eq!(rows_for(9), [3, 2]);
    }

    #[test]
    fn a_single_small_icon_is_enlarged_by_a_whole_number_up_to_the_limit() {
        let placed = arrange(AREA, &[(30.0, 26.0)], 4.0, true);

        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].width, 120.0);
        assert_eq!(placed[0].height, 104.0);
        assert!(inside(&placed[0], &AREA));
    }

    #[test]
    fn whole_scales_are_used_unless_they_waste_a_quarter_of_the_room() {
        assert_eq!(scale_for(3.6, 4.0), 3.0);
        assert_eq!(scale_for(7.0, 4.0), 4.0);
        assert_eq!(scale_for(1.9, 4.0), 1.9);
        assert_eq!(scale_for(1.2, 4.0), 1.0);
        assert_eq!(scale_for(0.5, 4.0), 0.5);
    }

    #[test]
    fn icons_of_one_tile_share_a_scale_and_stay_inside_the_area() {
        let sizes = [
            (30.0, 30.0),
            (20.0, 32.0),
            (32.0, 18.0),
            (28.0, 28.0),
            (31.0, 25.0),
        ];
        for count in 1..=5 {
            let placed = arrange(AREA, &sizes[..count], 4.0, true);

            assert_eq!(placed.len(), count);
            for rect in &placed {
                assert!(inside(rect, &AREA), "{count}: {rect:?}");
            }
            let scale = placed[0].height / sizes[0].1;
            for (rect, size) in placed.iter().zip(&sizes) {
                assert!(
                    (rect.height / size.1 - scale).abs() < 0.1,
                    "{count} icons share a scale"
                );
            }
        }
    }

    #[test]
    fn three_icons_sit_two_over_one_with_the_last_centred() {
        let placed = arrange(AREA, &[(30.0, 30.0); 3], 4.0, true);

        assert_eq!(placed[0].y, placed[1].y);
        assert!(placed[2].y > placed[0].y);
        let centre = placed[2].x + placed[2].width / 2.0;
        assert!((centre - AREA.width / 2.0).abs() <= 1.0);
    }

    #[test]
    fn an_icon_larger_than_its_slot_is_shrunk_to_fit() {
        let placed = arrange(AREA, &[(600.0, 400.0)], 4.0, true);

        assert!(placed[0].width < 600.0);
        assert!(inside(&placed[0], &AREA));
    }

    #[test]
    fn more_than_five_icons_show_the_first_five() {
        assert_eq!(arrange(AREA, &[(30.0, 30.0); 8], 4.0, true).len(), 5);
    }

    #[test]
    fn uploaded_art_fills_its_slot_without_whole_number_steps() {
        let placed = arrange(AREA, &[(100.0, 50.0)], 4.0, false);

        assert!((placed[0].width - AREA.width * SLOT_FILL).abs() <= 1.0);
        assert!((placed[0].height - placed[0].width / 2.0).abs() <= 1.0);
    }
}
