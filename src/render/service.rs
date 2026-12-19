use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use tokio::sync::Semaphore;

use crate::db::tile_art::ArtPiece;
use crate::icons::live::IconService;
use crate::render::fonts::Fonts;
use crate::render::images::ArtImage;
use crate::render::layout::{LayoutError, layout};
use crate::render::raster::rasterize;
use crate::render::svg::to_svg;
use crate::render::theme::Theme;
use crate::render::view::{BoardView, icon_names};

/// How long a picture waits for icons that are not cached yet before drawing placeholders.
const ICON_WAIT: Duration = Duration::from_secs(5);

/// The most pictures drawn at the same time, so drawing never starves the rest of the bot.
const PARALLEL_RENDERS: usize = 2;

/// The most missing icons a wiki search is run for at once, to suggest a file to use instead.
const MAX_SUGGESTIONS: usize = 10;

/// Draws a board view as a PNG with the given pictures.
///
/// # Errors
/// Returns an error if the board cannot be laid out as a picture (no cells, or larger than the
/// picture limit) or drawing fails.
pub fn render_png(
    view: &BoardView,
    theme: &Theme,
    images: &HashMap<ArtPiece, ArtImage>,
) -> Result<Vec<u8>> {
    let sizes: HashMap<ArtPiece, (f32, f32)> = images
        .iter()
        .map(|(piece, image)| (piece.clone(), (image.width as f32, image.height as f32)))
        .collect();
    let scene = layout(view, theme, &Fonts, &sizes).map_err(|error| match error {
        LayoutError::Empty => anyhow!("the board has no cells"),
        LayoutError::TooLarge => anyhow!("the board is too large for a picture"),
    })?;
    let (svg, pieces) = to_svg(&scene);
    let drawn: Vec<ArtImage> = pieces
        .iter()
        .map(|piece| {
            images.get(piece).cloned().unwrap_or(ArtImage {
                data: Arc::default(),
                jpeg: false,
                width: 1,
                height: 1,
            })
        })
        .collect();
    rasterize(&svg, &Fonts, &drawn)
}

/// Draws board pictures for commands, with icons when an icon service is configured.
pub struct BoardRenderer {
    icons: Option<Arc<IconService>>,
    permits: Arc<Semaphore>,
}

impl BoardRenderer {
    /// A renderer that draws icons from `icons`, or placeholders when it is `None`.
    pub fn new(icons: Option<Arc<IconService>>) -> Self {
        Self {
            icons,
            permits: Arc::new(Semaphore::new(PARALLEL_RENDERS)),
        }
    }

    /// Draws a board view in a theme, off the async runtime's threads.
    ///
    /// Wiki icons come from the icon service. `uploads` are the uploaded images the view and the
    /// theme use, already read by the caller; a tile image missing from it is drawn as a
    /// placeholder, and a missing theme background or logo is left out.
    ///
    /// # Errors
    /// Returns an error if the board cannot be drawn as a picture.
    pub async fn render(
        &self,
        view: BoardView,
        theme: Theme,
        uploads: HashMap<ArtPiece, ArtImage>,
    ) -> Result<Vec<u8>> {
        let mut images = uploads;
        if let Some(service) = &self.icons {
            for (name, icon) in service.icons(&icon_names(&view), ICON_WAIT).await {
                images.insert(ArtPiece::Icon(name), ArtImage::from(icon));
            }
        }
        let _permit = Arc::clone(&self.permits)
            .acquire_owned()
            .await
            .context("the renderer was shut down")?;
        tokio::task::spawn_blocking(move || render_png(&view, &theme, &images))
            .await
            .context("the board renderer stopped unexpectedly")?
    }

    /// The icons of a view the wiki has no file for, each with the closest wiki file to use
    /// instead when a search finds one. Searches run for at most [`MAX_SUGGESTIONS`] icons.
    /// Without an icon service nothing is reported.
    pub async fn missing_icons(&self, view: &BoardView) -> Vec<(String, Option<String>)> {
        let Some(service) = &self.icons else {
            return Vec::new();
        };
        let mut missing = Vec::new();
        for (index, name) in service.missing(&icon_names(view)).into_iter().enumerate() {
            let suggestion = if index < MAX_SUGGESTIONS {
                service.suggest(&name).await
            } else {
                None
            };
            missing.push((name, suggestion));
        }
        missing
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons::png_size;
    use crate::render::layout::tests::{cell, view};
    use crate::render::raster::tests::square_png;

    fn icon(side: u32) -> ArtImage {
        ArtImage {
            data: Arc::new(square_png(side, [200, 40, 40, 255])),
            jpeg: false,
            width: side,
            height: side,
        }
    }

    #[test]
    fn a_board_is_drawn_at_its_layout_size() {
        let board = view(
            3,
            3,
            vec![
                cell(0, 0, &["Glacor core"], None),
                cell(1, 1, &["A", "B", "C", "D"], Some("Full set")),
                cell(2, 2, &["Missing"], Some("×100")),
            ],
        );
        let icons = HashMap::from([
            (ArtPiece::Icon("Glacor core".to_string()), icon(30)),
            (ArtPiece::Icon("A".to_string()), icon(28)),
            (ArtPiece::Icon("B".to_string()), icon(28)),
            (ArtPiece::Icon("C".to_string()), icon(28)),
            (ArtPiece::Icon("D".to_string()), icon(28)),
        ]);

        let png = render_png(&board, &Theme::classic(), &icons).unwrap();

        let (width, height) = png_size(&png).unwrap();
        assert!(width > 900 && height > 900, "{width}x{height}");
    }

    #[test]
    fn a_board_too_large_for_a_picture_is_an_error() {
        assert!(
            render_png(
                &view(13, 13, Vec::new()),
                &Theme::classic(),
                &HashMap::new()
            )
            .is_err()
        );
    }
}
