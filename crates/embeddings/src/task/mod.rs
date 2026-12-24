//! What each task says.

mod record;

pub use record::{
    TASK_RECORD_VERSION, TaskRecordSource, parse_labels, record_changed_ms, task_record_chunks,
};
