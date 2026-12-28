//! The search index over conversations, tasks and code, as `src/main/retrieval/` has it.
//!
//! - [`store`] keeps the index in the project's own database, and [`vec`] adds the search by meaning to it.
//! - [`write_budget`], [`timed_slices`] and [`index_builds`] keep the writes of the background out of the
//!   app's way.
//! - [`query_text`], [`query_vectors`] and [`fusion`] turn a question into a search, and its answers into one
//!   list.
//!
//! - [`memory_search`] and [`related_work`] are the searches themselves.
//! - [`answer_run`] finds the agent that answers a question, [`answer_session_pool`] keeps it ready, and
//!   [`answer_prompt`] and [`answer_tasks`] write what it is told.
//!
//! The search worker reads and writes the index. The app only asks it, through [`calls`] and
//! [`retrieval_queries`].
//!
//! - [`retrieval_client`] runs the worker, and [`worker_messages`] is what the two say.
//! - [`checkpoint_driver`] has the worker copy the write-ahead log, and [`graph_facade`] has it build the map.
//! - [`branch_git`] is the branch the index reads.
//! - [`retrieval_service`] decides when the worker reads what is new, and says how the index is.
//!
//! [`shell_pane_service`] is no part of the search: it starts the shell beside an agent, as
//! `src/main/shell-pane/` has it.

pub mod answer_prompt;
pub mod answer_run;
pub mod answer_session_pool;
pub mod answer_tasks;
pub mod app;
pub mod board_task_facts;
pub mod branch_git;
pub mod calls;
pub mod checkpoint_driver;
pub mod connection;
pub mod corpora;
pub mod fusion;
pub mod graph_facade;
pub mod index_builds;
pub mod index_counts;
pub mod memory_search;
pub mod query_text;
pub mod query_vectors;
pub mod related_work;
pub mod remote_targets;
pub mod retrieval_client;
pub mod retrieval_queries;
pub mod retrieval_service;
pub mod shell_pane_service;
pub mod store;
pub mod task_knowledge;
pub mod timed_slices;
pub mod types;
pub mod vec;
pub mod worker_messages;
pub mod write_budget;
