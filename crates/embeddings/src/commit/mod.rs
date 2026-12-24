//! The commits of the default branch.

mod record;

pub use record::{
    COMMIT_LOG_FORMAT, COMMIT_RECORD_VERSION, CommitEntry, LINK_GRACE_MS, LINK_PHRASE_WORDS, commit_chunks,
    commit_link_phrase, commit_subject_of, parse_commit_log, subject_for_agents, without_trailers,
};
