use std::sync::Arc;

use crate::icons::IconImage;

/// A picture ready to draw in a tile: its encoded file, whether that is a JPEG (otherwise a PNG),
/// and its size in pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtImage {
    pub data: Arc<Vec<u8>>,
    pub jpeg: bool,
    pub width: u32,
    pub height: u32,
}

impl From<IconImage> for ArtImage {
    fn from(icon: IconImage) -> Self {
        ArtImage {
            data: icon.png,
            jpeg: false,
            width: icon.width,
            height: icon.height,
        }
    }
}
