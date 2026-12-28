//! The open databases (`src/main/db/` of the original, apart from its migrations and repositories).

mod dialog;
mod errors;
mod lent;
mod lock_probe;
mod open;
mod small;
mod soft;

pub use dialog::{DialogWindows, GlobalDatabaseDialog, MessageBox};
pub use errors::{OpenError, OpenStep, describe_failure};
pub use lent::{GlobalWork, LentGlobal};
pub use lock_probe::write_lock_held_elsewhere;
pub use open::{
    ConnectionClosed, DatabaseConnection, DatabaseHandle, Databases, GlobalWhenNeeded,
    OpenFailureNotifier, ProjectAccess, ProjectInitializer, debug_assert_none_held,
};
pub use small::{recorded_pty_grid, table_exists};
pub use soft::{GlobalDatabaseFailureNotifier, SoftDatabase, SoftlyOptions};

// `string-list.ts` and `attachment-filename.ts`. The repositories need them, so they are written there.
pub use kangentic_db_repositories::{
    attachment_disk_name, parse_string_list, sanitize_attachment_filename,
};
