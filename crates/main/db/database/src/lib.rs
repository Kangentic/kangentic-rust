//! The global database and a project's database, created and opened as Kangentic 0.77.0 leaves them.
//!
//! - [`open_global`] and [`open_project`] make a database in one step, with every table, index and
//!   trigger and the seven columns, or open the one that is there. A file of 0.74.0 gets the
//!   boards that came later. One with other tables is refused and left as it is.
//! - [`write_transaction`] is how every change is written. The app and the port can write one file at
//!   the same time, because both take the write lock first and wait for it.
//!   [`set_after_commit_hook`], [`set_write_hold_observer`] and [`set_transaction_timer`] are told of it.
//! - [`DatabaseError`], [`sqlite_code`] and [`is_busy`] give an error the text and the name the app
//!   gives it. [`is_statement_defect`] tells our mistakes from the failures of the machine.

mod connection;
mod error;
mod schema;
mod stamps;
mod transaction;
mod upkeep;

pub use connection::{
    OpenFailure, OpenStage, attach_project, global_database_path, global_in_memory, open_global,
    open_project, project_database_path, project_in_memory, project_in_memory_of_0_74_0,
    set_wal_auto_checkpoint,
};
pub use error::{
    DatabaseError, Differences, is_busy, is_busy_below, is_statement_defect, sqlite_code,
    sqlite_message,
};
pub use schema::DatabaseKind;
pub use stamps::{Stamps, SystemStamps};
pub use transaction::{
    AfterCommitHook, TransactionSpan, TransactionTimer, WriteHoldObserver, set_after_commit_hook,
    set_transaction_timer, set_write_hold_observer, write_transaction,
};
pub use upkeep::{DEFAULT_SWIMLANES, DefaultSwimlane, LINEAGE_DELTA_SET_SQL};
