//! Which changed files the app can show as a picture.

use kangentic_shared_types::text_enum;

text_enum! {
    pub enum ImageKind {
        Raster = "raster",
        Svg = "svg",
    }
}

/// The largest picture to show.
pub const IMAGE_PREVIEW_MAX_BYTES: u64 = 10 * 1024 * 1024;

const SVG_MIME_TYPE: &str = "image/svg+xml";
const GIT_LFS_POINTER_PREFIX: &[u8] = b"version https://git-lfs.github.com/spec/";
const GIT_LFS_POINTER_MAX_BYTES: usize = 1024;

/// The MIME type of a picture's file, by its extension.
#[must_use]
pub fn image_mime_type_for_path(file_path: &str) -> Option<&'static str> {
    let base_name = file_path.rsplit(['/', '\\']).next()?;
    // A name that starts with its only dot has no extension.
    let (_, extension) = base_name
        .rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())?;
    match extension.to_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        "ico" => Some("image/x-icon"),
        "avif" => Some("image/avif"),
        "svg" => Some(SVG_MIME_TYPE),
        _ => None,
    }
}

#[must_use]
pub fn image_kind_for_path(file_path: &str) -> Option<ImageKind> {
    match image_mime_type_for_path(file_path)? {
        SVG_MIME_TYPE => Some(ImageKind::Svg),
        _ => Some(ImageKind::Raster),
    }
}

/// Whether the file is what Git LFS leaves in place of a file it has not downloaded.
#[must_use]
pub fn is_git_lfs_pointer(bytes: &[u8]) -> bool {
    bytes.len() <= GIT_LFS_POINTER_MAX_BYTES && bytes.starts_with(GIT_LFS_POINTER_PREFIX)
}
