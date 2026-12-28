//! The names of the branches and worktree folders the app makes.

/// How long a slug is unless the caller says otherwise.
pub const SLUG_LENGTH: usize = 20;

/// The title in small letters and digits, with a `-` for everything else.
#[must_use]
pub fn slugify(text: &str, max_length: usize) -> String {
    let mut slug = String::new();
    for character in text.to_lowercase().chars() {
        if character.is_ascii_lowercase() || character.is_ascii_digit() {
            slug.push(character);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.truncate(max_length);
    slug.truncate(slug.trim_end_matches('-').len());
    slug
}

/// The branch and folder name the app gives a task.
#[must_use]
pub fn compute_auto_branch_name(slug: &str, short_id: &str) -> String {
    format!("{slug}-{short_id}")
}

/// Whether a branch may be one the app named: it ends in `-` and 8 hex digits, one of them a letter.
#[must_use]
pub fn has_auto_branch_shape(name: &str) -> bool {
    let Some((rest, id)) = name.as_bytes().split_last_chunk::<8>() else {
        return false;
    };
    rest.ends_with(b"-")
        && id
            .iter()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        && id.iter().any(u8::is_ascii_lowercase)
}
