pub mod store;

use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, ImageReader, Limits};

/// The largest upload accepted, before it is shrunk.
pub const MAX_UPLOAD_BYTES: u64 = 25 * 1024 * 1024;

/// The widest or tallest upload accepted, before it is shrunk.
pub const MAX_UPLOAD_SIDE: u32 = 8000;

/// The longest side an image is stored at. Larger uploads are shrunk to this.
pub const STORED_SIDE: u32 = 4096;

/// The most bytes of uploads one server may keep.
pub const SERVER_BYTES: i64 = 200 * 1024 * 1024;

/// The most uploaded files one server may keep.
pub const SERVER_FILES: i64 = 100;

/// The longest name an uploaded image may have.
pub const MAX_NAME_CHARS: usize = 40;

/// The quality used for photos stored as JPEG.
const JPEG_QUALITY: u8 = 90;

/// The most memory decoding one upload may use.
const DECODE_MEMORY: u64 = 512 * 1024 * 1024;

/// An uploaded image after checking and shrinking, ready to write to disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedImage {
    pub bytes: Vec<u8>,
    pub kind: StoredKind,
    pub width: u32,
    pub height: u32,
}

/// The format an image is stored in: PNG when it has any transparency, otherwise JPEG.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoredKind {
    Png,
    Jpeg,
}

impl StoredKind {
    /// The file extension used on disk.
    pub fn extension(self) -> &'static str {
        match self {
            StoredKind::Png => "png",
            StoredKind::Jpeg => "jpg",
        }
    }

    /// The MIME type stored with the image.
    pub fn content_type(self) -> &'static str {
        match self {
            StoredKind::Png => "image/png",
            StoredKind::Jpeg => "image/jpeg",
        }
    }

    /// The kind a stored MIME type names, or `None` for anything else.
    pub fn from_content_type(content_type: &str) -> Option<StoredKind> {
        match content_type {
            "image/png" => Some(StoredKind::Png),
            "image/jpeg" => Some(StoredKind::Jpeg),
            _ => None,
        }
    }
}

/// Checks an uploaded image and prepares it for storing.
///
/// PNG, JPEG, WebP and GIF (its first frame) are read. An image wider or taller than
/// [`MAX_UPLOAD_SIDE`] is refused before it is decoded; one larger than [`STORED_SIDE`] is shrunk to
/// fit, keeping its shape. It is stored as PNG if any pixel is see-through, so cut-out art keeps
/// its edges, and as JPEG otherwise, which keeps photos and painted backgrounds small.
///
/// # Errors
/// Returns a message for the admin when the file is not a readable image or is too large.
pub fn prepare_image(bytes: &[u8]) -> Result<PreparedImage, String> {
    if bytes.len() as u64 > MAX_UPLOAD_BYTES {
        return Err(format!(
            "The file is larger than {} MB.",
            MAX_UPLOAD_BYTES / (1024 * 1024)
        ));
    }
    let unreadable = || "The file is not a PNG, JPEG, WebP or GIF image.".to_string();
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| unreadable())?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Gif)
    ) {
        return Err(unreadable());
    }
    let (width, height) = reader.into_dimensions().map_err(|_| unreadable())?;
    if width > MAX_UPLOAD_SIDE || height > MAX_UPLOAD_SIDE {
        return Err(format!(
            "The image is {width}×{height} pixels; at most {MAX_UPLOAD_SIDE} pixels on each side is accepted."
        ));
    }

    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| unreadable())?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_UPLOAD_SIDE);
    limits.max_image_height = Some(MAX_UPLOAD_SIDE);
    limits.max_alloc = Some(DECODE_MEMORY);
    reader.limits(limits);
    let image = reader.decode().map_err(|_| unreadable())?;
    let image = shrink(image);
    encode(&image)
}

/// Shrinks an image so its longest side is at most [`STORED_SIDE`], keeping its shape.
fn shrink(image: DynamicImage) -> DynamicImage {
    if image.width().max(image.height()) <= STORED_SIDE {
        return image;
    }
    image.resize(STORED_SIDE, STORED_SIDE, FilterType::Lanczos3)
}

/// Encodes an image as PNG when it has any see-through pixel, otherwise as JPEG.
fn encode(image: &DynamicImage) -> Result<PreparedImage, String> {
    let failed = |_| "The image could not be saved.".to_string();
    let transparent =
        image.color().has_alpha() && image.to_rgba8().pixels().any(|pixel| pixel[3] < 255);
    let mut bytes = Vec::new();
    let kind = if transparent {
        image
            .to_rgba8()
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .map_err(failed)?;
        StoredKind::Png
    } else {
        image
            .to_rgb8()
            .write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY))
            .map_err(failed)?;
        StoredKind::Jpeg
    };
    Ok(PreparedImage {
        bytes,
        kind,
        width: image.width(),
        height: image.height(),
    })
}

/// Cleans a name for an uploaded image: spaces collapsed, 1 to [`MAX_NAME_CHARS`] characters of
/// letters, digits, spaces, `-`, `_` and `.`.
///
/// # Errors
/// Returns a message for the admin naming the rule that was broken.
pub fn clean_name(name: &str) -> Result<String, String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err("Give the image a name.".to_string());
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(format!(
            "An image name can be at most {MAX_NAME_CHARS} characters."
        ));
    }
    let allowed =
        |character: char| character.is_alphanumeric() || matches!(character, ' ' | '-' | '_' | '.');
    if !name.chars().all(allowed) {
        return Err(
            "An image name can only use letters, digits, spaces, `-`, `_` and `.`.".to_string(),
        );
    }
    Ok(name)
}

/// The name an upload is stored under: `given` when the admin typed one, otherwise the file's
/// own name (see [`name_from_file`]), checked with [`clean_name`].
///
/// # Errors
/// Returns a message for the admin when the name cannot be used.
pub fn upload_name(given: Option<&str>, file_name: &str) -> Result<String, String> {
    match given {
        Some(given) => clean_name(given),
        None => clean_name(&name_from_file(file_name)),
    }
}

/// The name an upload gets when none is given: its file name without the extension, with any
/// character a name cannot use turned into `-`, cut to [`MAX_NAME_CHARS`] characters.
pub fn name_from_file(file_name: &str) -> String {
    let stem = file_name
        .rsplit_once('.')
        .map(|(stem, _)| stem)
        .unwrap_or(file_name);
    let cleaned: String = stem
        .chars()
        .map(|character| {
            if character.is_alphanumeric() || matches!(character, '-' | '_' | '.') {
                character
            } else {
                '-'
            }
        })
        .take(MAX_NAME_CHARS)
        .collect();
    let cleaned = cleaned.trim_matches('-').to_string();
    if cleaned.is_empty() {
        "image".to_string()
    } else {
        cleaned
    }
}

/// What a server's uploads already take up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Usage {
    pub files: i64,
    pub bytes: i64,
}

/// Checks that storing an upload of `new_bytes` keeps a server within [`SERVER_FILES`] and
/// [`SERVER_BYTES`]. `replacing` is the size of the image it replaces under the same name, which is
/// freed, or `None` for a new name.
///
/// # Errors
/// Returns a message for the admin stating the limit and what is used.
pub fn check_quota(usage: Usage, replacing: Option<i64>, new_bytes: i64) -> Result<(), String> {
    let files = usage.files + i64::from(replacing.is_none());
    let bytes = usage.bytes - replacing.unwrap_or(0) + new_bytes;
    let megabytes = |bytes: i64| bytes as f64 / (1024.0 * 1024.0);
    if files > SERVER_FILES {
        return Err(format!(
            "This server already has {} uploaded images, the most it can keep. Delete one with `/tile delete_image` first.",
            usage.files
        ));
    }
    if bytes > SERVER_BYTES {
        return Err(format!(
            "This image would take the server's uploads to {:.1} MB, over the {} MB limit. Delete some with `/tile delete_image` first.",
            megabytes(bytes),
            SERVER_BYTES / (1024 * 1024)
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage, Rgba, RgbaImage};

    fn png(image: DynamicImage) -> Vec<u8> {
        let mut bytes = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn an_opaque_image_is_stored_as_jpeg_and_a_see_through_one_as_png() {
        let opaque = png(DynamicImage::ImageRgba8(RgbaImage::from_pixel(
            20,
            10,
            Rgba([200, 30, 30, 255]),
        )));
        let mut cut_out = RgbaImage::from_pixel(20, 10, Rgba([200, 30, 30, 255]));
        cut_out.put_pixel(0, 0, Rgba([0, 0, 0, 0]));

        let photo = prepare_image(&opaque).unwrap();
        let art = prepare_image(&png(DynamicImage::ImageRgba8(cut_out))).unwrap();

        assert_eq!(photo.kind, StoredKind::Jpeg);
        assert!(photo.bytes.starts_with(&[0xFF, 0xD8]));
        assert_eq!((photo.width, photo.height), (20, 10));
        assert_eq!(art.kind, StoredKind::Png);
    }

    #[test]
    fn a_large_image_is_shrunk_to_the_stored_size_keeping_its_shape() {
        let wide = png(DynamicImage::ImageRgb8(RgbImage::from_pixel(
            5000,
            1000,
            Rgb([10, 20, 30]),
        )));

        let stored = prepare_image(&wide).unwrap();

        assert_eq!((stored.width, stored.height), (4096, 819));
    }

    #[test]
    fn too_large_or_unreadable_files_are_refused() {
        let huge = png(DynamicImage::ImageRgb8(RgbImage::new(8001, 1)));

        assert!(prepare_image(&huge).unwrap_err().contains("8000"));
        assert!(prepare_image(b"not an image").is_err());
        assert!(prepare_image(b"<svg xmlns='http://www.w3.org/2000/svg'/>").is_err());
    }

    #[test]
    fn names_are_cleaned_and_checked() {
        assert_eq!(clean_name("  Black   sails ").unwrap(), "Black sails");
        assert!(clean_name("").is_err());
        assert!(clean_name("a/b").is_err());
        assert!(clean_name(&"x".repeat(41)).is_err());
        assert_eq!(
            name_from_file("Great Amascut bleed.png"),
            "Great-Amascut-bleed"
        );
        assert_eq!(name_from_file("???.jpg"), "image");
    }

    #[test]
    fn an_upload_is_named_as_given_or_after_its_file() {
        assert_eq!(upload_name(Some(" Crest "), "x.png").unwrap(), "Crest");
        assert_eq!(upload_name(None, "Black Sails.png").unwrap(), "Black-Sails");
        assert!(upload_name(Some("a/b"), "x.png").is_err());
    }

    #[test]
    fn the_quota_counts_a_replaced_image_as_freed() {
        let usage = Usage {
            files: SERVER_FILES,
            bytes: SERVER_BYTES - 10,
        };

        assert!(check_quota(usage, None, 1).is_err());
        assert!(check_quota(usage, Some(100), 50).is_ok());
        assert!(check_quota(usage, Some(100), 200).is_err());
        assert!(check_quota(Usage::default(), None, SERVER_BYTES).is_ok());
    }
}
