//! Finds the little that a logic edit changes in a page.
//!
//! `dx` 0.7.10 makes a patch of every crate that changed since it started and of all crates that use one, whole. For an edit
//! in `ui-board` that is a third of the page. This names the object files that a patch needs, and says when the crates that use an
//! edited one need no new compile.

mod archive;
mod files;
mod first_build;
mod object;
mod outline;
mod reach;

use std::io;
use std::path::PathBuf;

pub use archive::Archive;
pub use files::Files;
pub use first_build::FirstBuild;
pub use outline::outline;
pub use reach::{Needed, needed};

#[derive(Debug, thiserror::Error)]
pub enum PatchError {
    #[error("cannot read {file}: {source}", file = file.display())]
    Read { file: PathBuf, source: io::Error },
    #[error("an archive of a crate cannot be read")]
    Archive,
    #[error("an object file cannot be read: {0}")]
    Object(#[from] wasmparser::BinaryReaderError),
}

/// A module with no data and a section that says nothing, for where only a file has to be. `dx` 0.7.10 looks for assets in it,
/// and takes less than 16 bytes for no module.
pub const EMPTY_MODULE: &[u8] = b"\0asm\x01\0\0\0\x0b\x01\0\0\x04\x03app";

#[cfg(test)]
mod tests {
    use wasmparser::{Parser, Payload};

    use super::EMPTY_MODULE;

    #[test]
    fn the_empty_module_is_one() {
        assert!(EMPTY_MODULE.len() >= 16);
        let parts: Result<Vec<_>, _> = Parser::new(0).parse_all(EMPTY_MODULE).collect();
        let parts = parts.unwrap();
        assert!(
            parts
                .iter()
                .any(|part| matches!(part, Payload::DataSection(data) if data.count() == 0))
        );
        assert!(matches!(parts.last(), Some(Payload::End(_))));
    }
}
