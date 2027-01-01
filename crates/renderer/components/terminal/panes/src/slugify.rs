//! A task's title as part of a branch name.

const MAX_SLUG_LENGTH: usize = 18;

#[must_use]
pub fn slugify(title: &str) -> String {
    kangentic_shared_domain::utils::slugify(title, MAX_SLUG_LENGTH)
}
