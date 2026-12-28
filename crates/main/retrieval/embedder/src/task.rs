//! What each task says.

mod indexer;
mod record;

pub use indexer::{BACKLOG_DOC_PREFIX, read_task_record_sources};
pub use record::{
    TASK_RECORD_VERSION, TaskRecordSource, parse_labels, record_changed_ms, task_record_chunks,
};
