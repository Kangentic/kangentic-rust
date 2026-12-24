//! Tells a part of the app that did not load from an error in the app's own code.

const CHUNK_LOAD_ERROR_PATTERNS: [&str; 6] = [
    "failed to fetch dynamically imported module",
    "error loading dynamically imported module",
    "importing a module script failed",
    "failed to load module script",
    "loading chunk",
    "loading css chunk",
];

/// Whether an error with this message means that a part of the app did not load.
#[must_use]
pub fn is_chunk_load_error(message: &str) -> bool {
    let normalized = message.to_lowercase();
    CHUNK_LOAD_ERROR_PATTERNS
        .iter()
        .any(|pattern| normalized.contains(pattern))
}
