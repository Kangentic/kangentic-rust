//! The name of a note the owner sent on an artifact.

use std::fmt::Write as _;

use kangentic_shared_domain::js;
use sha2::{Digest, Sha256};

/// The first eight hex digits of the SHA-256 of the artifact's id and the note's text.
#[must_use]
pub fn note_id_of(artifact_id: &str, text: &str) -> String {
    let digest = Sha256::digest(format!("{artifact_id}\n{}", js::trim(text)));
    digest.iter().take(4).fold(String::new(), |mut id, byte| {
        let _ = write!(id, "{byte:02x}");
        id
    })
}
