//! The source and the docs on the default branch.

mod indexer;
mod record;
mod status;

pub use indexer::{batches_by_size, indexable_entries};
pub(crate) use indexer::{holds_any, is_head};
pub use record::{
    CODE_MAX_FILE_BYTES, CODE_RECORD_VERSION, code_chunks, is_indexable_code_path,
    names_code_identifier, split_markdown_frontmatter,
};
pub use status::{
    BRANCH_SIZE_TTL_MS, BranchCodeStatus, CODE_BYTES_PER_PASSAGE, branch_size_of, code_status,
};
