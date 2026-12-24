//! Search by meaning: the `SQLite` extension for it, and the tables it keeps vectors in (`vec-extension.ts`,
//! `vec-support.ts`, `vec-layout.ts`, `vec-load-cause.ts`).
//!
//! The original looks for the extension's library beside the app, takes its suffix off and loads it. Here
//! `sqlite-vec` is part of the program, so there is no file to find: `resolveVecLoadablePath` and
//! `withoutLibrarySuffix` have no counterpart. [`VecLoadCause`] stays, because the app's reports are sorted by
//! it.

use std::sync::LazyLock;
use std::sync::atomic::Ordering;

use kangentic_agent_common::js_regex::JsRegex;
use rusqlite::{Connection, OptionalExtension};

use crate::connection::{lock, state_of};

/// The one call into the extension.
mod extension {
    use std::ffi::{CStr, c_char, c_int};
    use std::ptr;

    use rusqlite::{Connection, ffi};

    type EntryPoint =
        unsafe extern "C" fn(*mut ffi::sqlite3, *mut *mut c_char, *const ffi::sqlite3_api_routines) -> c_int;

    /// Adds `vec0` and its functions to this connection, and to no other.
    pub(super) fn load(connection: &Connection) -> rusqlite::Result<()> {
        let mut message: *mut c_char = ptr::null_mut();
        // SAFETY: `sqlite3_vec_init` is the entry point `sqlite-vec` documents, and its C declaration has this
        // signature. The crate declares it without the arguments.
        let entry_point = unsafe {
            std::mem::transmute::<unsafe extern "C" fn(), EntryPoint>(sqlite_vec::sqlite3_vec_init)
        };
        // SAFETY: the handle is open for as long as the borrow lasts. `sqlite-vec` is built with `SQLITE_CORE`,
        // so it calls SQLite directly and never reads the third argument.
        let code = unsafe { entry_point(connection.handle(), &raw mut message, ptr::null()) };
        let text = (!message.is_null()).then(|| {
            // SAFETY: SQLite's own allocator made this text and ended it with a zero.
            let text = unsafe { CStr::from_ptr(message) }.to_string_lossy().into_owned();
            // SAFETY: it is the caller's to free, once, and is not read again.
            unsafe { ffi::sqlite3_free(message.cast()) };
            text
        });
        if code == ffi::SQLITE_OK {
            Ok(())
        } else {
            Err(rusqlite::Error::SqliteFailure(ffi::Error::new(code), text))
        }
    }
}

/// Makes this connection able to read and write vectors. Only the search worker does so: any other
/// connection that touches such a table fails with `no such module: vec0`, which is meant to show it.
///
/// # Errors
/// When the extension does not start.
pub fn load_vec_extension(connection: &Connection) -> rusqlite::Result<()> {
    if has_vec_support(connection) {
        return Ok(());
    }
    extension::load(connection)?;
    mark_vec_capable(connection);
    Ok(())
}

/// Says that the connection can open the tables of vectors.
pub fn mark_vec_capable(connection: &Connection) {
    state_of(connection).vec_capable.store(true, Ordering::Relaxed);
}

#[must_use]
pub fn has_vec_support(connection: &Connection) -> bool {
    state_of(connection).vec_capable.load(Ordering::Relaxed)
}

/// Where conversations kept their vectors before the table with smaller blocks.
pub const LEGACY_CONVERSATION_VEC_TABLE: &str = "memory_chunks_vec";
pub const LEGACY_CONVERSATION_VEC_BLOCKS: &str = "memory_chunks_vec_vector_chunks00";
pub const CONVERSATION_VEC_TABLE: &str = "memory_vec_conversation";
/// The row of `memory_meta` that says how far the vectors were copied from the old table to the new.
pub const CONVERSATION_VEC_COPY_KEY: &str = "vec_conversation_copy_through";

/// Which table has the vectors of conversations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VecLayout {
    pub conversation_table: &'static str,
    /// The new table, while the vectors are copied to it. Every write goes to both.
    pub copy_target: Option<&'static str>,
}

impl VecLayout {
    pub const CURRENT: Self = Self {
        conversation_table: CONVERSATION_VEC_TABLE,
        copy_target: None,
    };
}

pub(crate) fn table_exists(connection: &Connection, name: &str) -> rusqlite::Result<bool> {
    let mut statement =
        connection.prepare_cached("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?")?;
    statement.exists([name])
}

/// The layout, read the first time and remembered with the connection.
#[must_use]
pub fn vec_layout(connection: &Connection) -> VecLayout {
    let state = state_of(connection);
    if let Some(known) = *lock(&state.vec_layout) {
        return known;
    }
    // A file with no index tables yet reads as the new layout.
    let layout = read_layout(connection).unwrap_or(VecLayout::CURRENT);
    *lock(&state.vec_layout) = Some(layout);
    layout
}

fn read_layout(connection: &Connection) -> rusqlite::Result<VecLayout> {
    let legacy = table_exists(connection, LEGACY_CONVERSATION_VEC_TABLE)?;
    let current = table_exists(connection, CONVERSATION_VEC_TABLE)?;
    let copying = connection
        .query_row(
            "SELECT 1 FROM memory_meta WHERE key = ?",
            [CONVERSATION_VEC_COPY_KEY],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if legacy && (!current || copying) {
        return Ok(VecLayout {
            conversation_table: LEGACY_CONVERSATION_VEC_TABLE,
            copy_target: (current && copying).then_some(CONVERSATION_VEC_TABLE),
        });
    }
    Ok(VecLayout::CURRENT)
}

pub fn set_vec_layout(connection: &Connection, layout: VecLayout) {
    *lock(&state_of(connection).vec_layout) = Some(layout);
}

/// Whether the old table is still there although nothing uses it.
///
/// # Errors
/// When the database does not answer.
pub fn legacy_conversation_vec_pending(connection: &Connection) -> rusqlite::Result<bool> {
    let unused = vec_layout(connection).conversation_table != LEGACY_CONVERSATION_VEC_TABLE;
    Ok(unused && table_exists(connection, LEGACY_CONVERSATION_VEC_TABLE)?)
}

/// Why the extension did not load, as the app reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VecLoadCause {
    NotFound,
    BadImage,
    BlockedByPolicy,
    AccessDenied,
    EntryPoint,
    Other,
}

impl VecLoadCause {
    const ALL: [Self; 6] = [
        Self::NotFound,
        Self::BadImage,
        Self::BlockedByPolicy,
        Self::AccessDenied,
        Self::EntryPoint,
        Self::Other,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::BadImage => "bad_image",
            Self::BlockedByPolicy => "blocked_by_policy",
            Self::AccessDenied => "access_denied",
            Self::EntryPoint => "entry_point",
            Self::Other => "other",
        }
    }

    /// The cause a text names (`isVecLoadCause`).
    #[must_use]
    pub fn from_text(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|cause| cause.as_str() == text)
    }

    /// The cause behind a loader's message, which every system words its own way.
    #[must_use]
    pub fn of_message(message: &str) -> Self {
        static PHRASES: LazyLock<Vec<(VecLoadCause, JsRegex)>> = LazyLock::new(|| {
            LOAD_CAUSES
                .iter()
                .map(|(cause, phrases)| (*cause, JsRegex::new(phrases, "i")))
                .collect()
        });
        PHRASES
            .iter()
            .find(|(_, phrases)| phrases.is_match(message))
            .map_or(Self::Other, |(cause, _)| *cause)
    }
}

/// In the order they are tried: a message can match more than one.
const LOAD_CAUSES: [(VecLoadCause, &str); 5] = [
    (
        VecLoadCause::BlockedByPolicy,
        "blocked by group policy|Application Control policy has blocked|cannot verify the digital signature|contains a virus or potentially unwanted software|code signature|not valid for use in process|library load disallowed by system policy",
    ),
    (
        VecLoadCause::AccessDenied,
        "Access is denied|Permission denied|operation not permitted",
    ),
    (
        VecLoadCause::BadImage,
        "is not a valid Win32 application|is not compatible with the version of Windows|side-by-side configuration is incorrect|invalid ELF header|file too short|wrong ELF class|ELF file|not a mach-o file|incompatible architecture|mach-o file, but is an incompatible",
    ),
    (
        VecLoadCause::EntryPoint,
        r"The specified procedure could not be found|undefined symbol|symbol not found|no entry point \[",
    ),
    (
        VecLoadCause::NotFound,
        "The specified module could not be found|The system cannot find the (?:file|path) specified|cannot open shared object file: No such file or directory|image not found|no such file",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_connection_that_loads_it_has_the_extension() {
        let worker = Connection::open_in_memory().unwrap();
        let app = Connection::open_in_memory().unwrap();
        assert!(!has_vec_support(&worker));
        load_vec_extension(&worker).unwrap();
        load_vec_extension(&worker).unwrap();
        assert!(has_vec_support(&worker));
        let version: String = worker
            .query_row("SELECT vec_version()", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, "v0.1.9");

        assert!(!has_vec_support(&app));
        let error = app
            .execute_batch("CREATE VIRTUAL TABLE t USING vec0(embedding float[4])")
            .unwrap_err();
        assert!(error.to_string().contains("no such module: vec0"), "{error}");
    }

    #[test]
    fn names_the_cause_of_every_loader_message_as_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "vec-load-cause") {
            let cause = VecLoadCause::of_message(&case.argument::<String>(0));
            case.assert_returns(&cause.as_str());
            assert_eq!(VecLoadCause::from_text(cause.as_str()), Some(cause));
        }
        assert_eq!(VecLoadCause::from_text("unknown_cause"), None);
    }
}
