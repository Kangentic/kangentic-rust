//! The release notes of the version this build is: `lib/baked-release-notes.ts`.

use kangentic_shared_domain::js::trim;

/// Markdown, for when the list of releases cannot be read. Empty when there are no notes.
#[must_use]
pub fn baked_release_notes() -> &'static str {
    trim(include_str!("../../../../../../RELEASE_NOTES.md"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_notes_for_this_version() {
        assert!(!baked_release_notes().is_empty());
    }
}
