//! The search index over conversations, tasks and code, as `src/main/retrieval/` has it.
//!
//! - [`store`] keeps the index in the project's own database, and [`store::vec`] adds the search by meaning to it.
//! - [`store::write_budget`], [`store::timed_slices`] and [`store::index_builds`] keep the writes of the background out of the
//!   app's way.
//! - [`search::query_text`], [`search::query_vectors`] and [`search::fusion`] turn a question into a search, and its answers into one
//!   list.
//!
//! - [`search::memory_search`] and [`search::related_work`] are the searches themselves.
//! - [`answer::answer_run`] finds the agent that answers a question, [`answer::answer_session_pool`] keeps it ready, and
//!   [`answer::answer_prompt`] and [`answer::answer_tasks`] write what it is told.
//!
//! The search worker reads and writes the index. The app only asks it, through [`worker::calls`] and
//! [`search::retrieval_queries`].
//!
//! - [`worker::retrieval_client`] runs the worker, and [`worker::worker_messages`] is what the two say.
//! - [`store::checkpoint_driver`] has the worker copy the write-ahead log, and [`worker::graph_facade`] has it build the map.
//! - [`branch_git`] is the branch the index reads.
//! - [`retrieval_service`] decides when the worker reads what is new, and says how the index is.
//!
//! [`shell_pane_service`] is no part of the search: it starts the shell beside an agent, as
//! `src/main/shell-pane/` has it.

pub mod answer;
pub mod app;
pub mod branch_git;
pub mod remote_targets;
pub mod retrieval_service;
pub mod search;
pub mod shell_pane_service;
pub mod store;
pub mod types;
pub mod worker;
