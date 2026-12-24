//! The source and the docs on the default branch.

mod record;

pub use record::{
    CODE_MAX_FILE_BYTES, CODE_RECORD_VERSION, code_chunks, is_indexable_code_path, names_code_identifier,
    split_markdown_frontmatter,
};
