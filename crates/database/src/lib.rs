//! The global database and a project's database, created and opened as Kangentic 0.74.0 leaves them.
//!
//! - [`open_global`] and [`open_project`] make a database in one step, with every table, index and
//!   trigger and the seven columns, or open the one that is there. A file with other tables than
//!   those of 0.74.0 is refused and left as it is.
//! - [`write_transaction`] is how every change is written. The app and the port can write one file at
//!   the same time, because both take the write lock first and wait for it.
//! - [`DatabaseError`], [`sqlite_code`] and [`is_busy`] give an error the text and the name the app
//!   gives it.

mod connection;
mod error;
mod schema;
mod stamps;
mod transaction;
mod upkeep;

pub use connection::{
    OpenFailure, OpenStage, attach_project, global_database_path, global_in_memory, open_global,
    open_project, project_database_path, project_in_memory, set_wal_auto_checkpoint,
};
pub use error::{DatabaseError, Differences, is_busy, sqlite_code, sqlite_message};
pub use schema::DatabaseKind;
pub use stamps::{Stamps, SystemStamps};
pub use transaction::write_transaction;
pub use upkeep::{DEFAULT_SWIMLANES, DefaultSwimlane, LINEAGE_DELTA_SET_SQL};
