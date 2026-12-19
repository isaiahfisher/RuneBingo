use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// The most pictures one tile shows.
pub const MAX_ART: usize = 5;

/// One picture chosen for a tile, stored in `tiles.art` as `{"icon": "…"}` or `{"image": "…"}`.
///
/// `Icon` names a RuneScape Wiki file without its `File:` prefix and `.png` ending, which for an
/// item is its own name, so `Icon("Bandos hilt")` is `File:Bandos hilt.png`. `Image` names an
/// image uploaded to the bingo's server with `/tile art`. Both are looked up when a picture is
/// drawn, so an image uploaded again under the same name replaces it on every tile using it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArtPiece {
    Icon(String),
    Image(String),
}

impl ArtPiece {
    /// The name the piece refers to, whichever kind it is.
    pub fn name(&self) -> &str {
        match self {
            ArtPiece::Icon(name) | ArtPiece::Image(name) => name,
        }
    }
}

/// Writes a tile's art as the JSON stored in `tiles.art`.
pub fn to_json(art: &[ArtPiece]) -> String {
    serde_json::to_string(art).unwrap_or_else(|_| "[]".to_string())
}

/// Reads the JSON stored in `tiles.art`.
///
/// # Errors
/// Returns an error if the text is not a list of art pieces.
pub fn from_json(text: &str) -> Result<Vec<ArtPiece>> {
    serde_json::from_str(text).context("tile art is not a list of icons and images")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn art_round_trips_through_its_stored_json() {
        let art = vec![
            ArtPiece::Icon("Bandos hilt".to_string()),
            ArtPiece::Image("black-sails".to_string()),
        ];

        let json = to_json(&art);

        assert_eq!(json, r#"[{"icon":"Bandos hilt"},{"image":"black-sails"}]"#);
        assert_eq!(from_json(&json).unwrap(), art);
        assert!(from_json(r#"[{"file":"x"}]"#).is_err());
    }
}
