//! The files each conversation changed.

mod indexer;
mod record;

pub use indexer::{ChangeReader, FileChangeToolsFor};
pub use record::{
    CHANGE_HEADER, CHANGE_RECORD_VERSION, ChangedFile, change_record_chunks, changed_files_from_chunk_texts,
    path_words, repo_relative_path,
};
