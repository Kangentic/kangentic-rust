//! Which text of the design guide an agent holds. A conversation gets the guide once, so its copy can be older than
//! the guide in effect. Each copy names its version, a change sends that version back, and one made from an older copy
//! is refused.

use sha2::{Digest, Sha256};

use crate::js;

/// How many characters of the key an agent reads and passes back.
const VERSION_LENGTH: usize = 8;

/// The key a guide's text is recorded under: a SHA-256 of the text as sent.
#[must_use]
pub fn design_guide_key(guide: &str) -> String {
    let digest = Sha256::digest(js::trim(guide));
    let digits = digest.iter().flat_map(|byte| [byte >> 4, byte & 0xf]);
    digits
        .filter_map(|digit| char::from_digit(digit.into(), 16))
        .collect()
}

/// The short form of it, which an agent passes back as `guideVersion`.
#[must_use]
pub fn design_guide_version(guide: &str) -> String {
    let mut key = design_guide_key(guide);
    key.truncate(VERSION_LENGTH);
    key
}
