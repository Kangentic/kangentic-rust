//! `session-history-parser.ts`: which session of OpenCode's database belongs to a terminal.
//!
//! OpenCode 1 keeps its sessions in the table `session`, and OpenCode 2 in `session_v2`. A database that both have
//! used holds both. Kilo's has the first one alone.

use std::collections::HashSet;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::EntryKind;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::child_env::{Environment, variable};
use kangentic_agent_launch::disk::path_store_evidence;
use kangentic_shared_types::SessionIdStoreEvidence;
use rusqlite::{Connection, OptionalExtension};

use crate::spawn::full;
use crate::store::{LoggedOnce, StoreAccess, number_column, text_column};

const CREATED_WINDOW_MS: i64 = 30_000;
/// How far before the spawn a session may have been made. The two clocks are not the same one.
const CREATED_SLACK_MS: i64 = 5_000;
const FAST_POLL_INTERVAL: Duration = Duration::from_millis(500);
const FAST_POLL_SPAN: Duration = Duration::from_secs(10);
const SLOW_POLL_INTERVAL: Duration = Duration::from_secs(2);
const CREATED_WINDOW: Duration = Duration::from_secs(30);
const SPAWN_CLOCK_SLACK_MS: i64 = 1_000;
const VERIFIED_AGAINST_OPENCODE_VERSION: &str = "1.14.25, 2.2.5 and 2.4.5";
const REQUIRED_SESSION_COLUMNS: [&str; 3] = ["id", "directory", "time_created"];
const REQUIRED_PART_COLUMNS: [&str; 7] = [
    "message_id",
    "session_id",
    "ordinal",
    "type",
    "call_id",
    "time_created",
    "data",
];
const SESSION_TABLES: [&str; 2] = ["session_v2", "session"];

/// `openCodeDataHome()`
#[must_use]
pub fn open_code_data_home(environment: &Environment, platform: Platform, home: &str) -> String {
    let data_home = full(variable(environment, "XDG_DATA_HOME", platform));
    match data_home.filter(|path| is_rooted_path(path, platform)) {
        Some(data_home) => data_home.to_owned(),
        None => platform.join(&[home, ".local", "share"]),
    }
}

/// A path that names its drive or its server. One that starts with a single slash depends on the drive the program
/// was started on.
fn is_rooted_path(path: &str, platform: Platform) -> bool {
    static WINDOWS_ROOT: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^(?:[a-zA-Z]:[\\/]|[\\/]{2}[^\\/])", ""));
    if platform.is_windows() {
        WINDOWS_ROOT.is_match(path)
    } else {
        platform.is_absolute(path)
    }
}

/// `openCodeDbPath()`
#[must_use]
pub fn open_code_db_path(environment: &Environment, platform: Platform, home: &str) -> String {
    let data_home = open_code_data_home(environment, platform, home);
    platform.join(&[&data_home, "opencode", "opencode.db"])
}

/// `OpenCodeSessionStore`: a database with OpenCode's tables, and what to call it in the log. Kilo has its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenCodeSessionStore {
    pub db_path: String,
    pub log_tag: &'static str,
    pub verified_against: &'static str,
}

impl OpenCodeSessionStore {
    /// `openCodeStore()`
    #[must_use]
    pub fn open_code(db_path: String) -> Self {
        Self {
            db_path,
            log_tag: "opencode",
            verified_against: VERIFIED_AGAINST_OPENCODE_VERSION,
        }
    }
}

/// `verifyOpenCodeSchemaOnce`, without the once: what the log says about a database this app cannot fully read.
#[must_use]
pub fn open_code_schema_problems(
    database: &Connection,
    agent_version: &dyn Fn() -> Option<String>,
    store: &OpenCodeSessionStore,
    platform: Platform,
) -> Vec<String> {
    let mut problems = Vec::new();
    let mut warn = |problem: String, consequence: &str| {
        let version = agent_version().filter(|version| !version.is_empty());
        let version = version.map_or_else(String::new, |version| {
            format!(" (detected version: {version})")
        });
        problems.push(format!(
            "[{}] {} schema mismatch: {problem}{version}. {consequence} Verified against {}.",
            store.log_tag,
            platform.basename(&store.db_path),
            store.verified_against,
        ));
    };
    // A database that cannot be asked has no more problems to name.
    let _ = find_schema_problems(database, &mut warn);
    problems
}

fn find_schema_problems(
    database: &Connection,
    warn: &mut dyn FnMut(String, &str),
) -> rusqlite::Result<()> {
    let holds = |columns: &HashSet<String>, required: &[&str]| {
        required.iter().all(|column| columns.contains(*column))
    };
    let missing_in = |table: &str, required: &[&str], columns: &HashSet<String>| {
        let missing = required.iter().filter(|column| !columns.contains(**column));
        let missing: Vec<String> = missing.map(|column| format!("`{column}`")).collect();
        format!(
            "missing column(s) {} in `{table}` table",
            missing.join(", ")
        )
    };
    let parts = columns_of(database, "session_part")?;
    if !parts.is_empty() && !holds(&parts, &REQUIRED_PART_COLUMNS) {
        warn(
            missing_in("session_part", &REQUIRED_PART_COLUMNS, &parts),
            "Transcripts will be missing the agent's replies until this is fixed.",
        );
    }
    let v2 = columns_of(database, "session_v2")?;
    if holds(&v2, &REQUIRED_SESSION_COLUMNS) {
        return Ok(());
    }
    let v1 = columns_of(database, "session")?;
    if holds(&v1, &REQUIRED_SESSION_COLUMNS) {
        return Ok(());
    }
    let problem = if !v2.is_empty() {
        missing_in("session_v2", &REQUIRED_SESSION_COLUMNS, &v2)
    } else if v1.is_empty() {
        "`session` table is missing".to_owned()
    } else {
        missing_in("session", &REQUIRED_SESSION_COLUMNS, &v1)
    };
    warn(
        problem,
        "Resume will fall back to fresh sessions until this is fixed.",
    );
    Ok(())
}

/// Empty for a table that is not there.
pub(super) fn columns_of(database: &Connection, table: &str) -> rusqlite::Result<HashSet<String>> {
    let mut statement = database.prepare(&format!("PRAGMA table_info(\"{table}\")"))?;
    let names = statement.query_map([], |row| row.get("name"))?;
    names.collect()
}

struct SessionRow {
    id: String,
    /// `None` for one that is not a text, which the original throws on once it gets to that row.
    directory: Option<String>,
    time_created: f64,
}

/// Every session made since `floor_ms` that no other one started, the newest first, and whether every table there is
/// could be read.
fn root_session_rows(
    database: &Connection,
    floor_ms: i64,
    ceil_ms: i64,
) -> (Vec<SessionRow>, bool) {
    let read = |table: &str| -> rusqlite::Result<Option<Vec<SessionRow>>> {
        let columns = columns_of(database, table)?;
        if columns.is_empty() {
            return Ok(None);
        }
        let roots_only = if columns.contains("parent_id") {
            "AND parent_id IS NULL"
        } else {
            ""
        };
        let mut statement = database.prepare(&format!(
            "SELECT id, directory, time_created FROM {table} WHERE time_created >= ? AND time_created <= ? {roots_only}"
        ))?;
        let rows = statement.query_map([floor_ms, ceil_ms], |row| {
            Ok(SessionRow {
                id: row.get(0)?,
                directory: text_column(row, "directory")?,
                time_created: number_column(row, "time_created")?
                    .unwrap_or_default()
                    .get(),
            })
        })?;
        rows.collect::<rusqlite::Result<_>>().map(Some)
    };
    let tables = SESSION_TABLES.map(read);
    let complete = tables.iter().all(Result::is_ok) && tables.iter().flatten().any(Option::is_some);
    let mut rows: Vec<SessionRow> = tables.into_iter().flatten().flatten().flatten().collect();
    rows.sort_by(|left, right| right.time_created.total_cmp(&left.time_created));
    (rows, complete)
}

/// The first row in the folder, if there is one. The outer `None` is a row before it without a folder to compare.
fn first_in(rows: &[SessionRow], is_in: impl Fn(&str) -> bool) -> Option<Option<&SessionRow>> {
    for row in rows {
        if is_in(row.directory.as_deref()?) {
            return Some(Some(row));
        }
    }
    Some(None)
}

/// Whether a session is in the database: `openCodeSessionRowPresence`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionRowPresence {
    Present,
    Absent,
}

/// What `captureSessionIdFromFilesystem` is asked.
pub struct SessionIdCapture {
    pub spawned_at_ms: i64,
    pub cwd: String,
    pub store: OpenCodeSessionStore,
    /// No end but the time window without one.
    pub max_attempts: Option<u32>,
    /// The CLI's version, for the log.
    pub agent_version: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    /// Whether the id is still wanted, asked after each wait.
    pub should_continue: Arc<dyn Fn() -> bool + Send + Sync>,
}

/// Reads a database with OpenCode's tables, read-only, and blocks. One that cannot be read gives an empty answer.
pub struct OpenCodeStore {
    pub(crate) access: StoreAccess,
    pub(crate) platform: Platform,
    checked_schemas: LoggedOnce,
}

impl OpenCodeStore {
    #[must_use]
    pub fn new(access: StoreAccess, platform: Platform) -> Self {
        Self {
            access,
            platform,
            checked_schemas: LoggedOnce::default(),
        }
    }

    /// `readSessionDatabase(dbPath, read)`
    pub(crate) fn read<T>(
        &self,
        db_path: &str,
        read: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Option<T> {
        if !self.access.files.exists(db_path) {
            return None;
        }
        let database = self.access.databases.open_read_only(db_path).ok()?;
        read(&database).ok()
    }

    /// `verifyOpenCodeSchemaOnce(database, getAgentVersion, store)`: once for each database.
    fn check_schema(
        &self,
        database: &Connection,
        agent_version: &dyn Fn() -> Option<String>,
        store: &OpenCodeSessionStore,
    ) {
        if self.checked_schemas.is_new(store.db_path.clone()) {
            for problem in open_code_schema_problems(database, agent_version, store, self.platform)
            {
                tracing::warn!("{problem}");
            }
        }
    }

    /// `captureSessionIdFromFilesystem(options)`: waits for the session a terminal's CLI makes for itself.
    pub async fn capture_session_id(self: Arc<Self>, capture: SessionIdCapture) -> Option<String> {
        let capture = Arc::new(capture);
        let (store, asked) = (Arc::clone(&self), Arc::clone(&capture));
        let cwd_keys = tokio::task::spawn_blocking(move || store.cwd_keys(&asked.cwd));
        let cwd_keys = Arc::new(cwd_keys.await.ok()?);
        let mut waited = Duration::ZERO;
        let mut attempts = 0;
        while capture.max_attempts.is_none_or(|most| attempts < most) {
            attempts += 1;
            let (store, asked, keys) = (
                Arc::clone(&self),
                Arc::clone(&capture),
                Arc::clone(&cwd_keys),
            );
            let read =
                tokio::task::spawn_blocking(move || store.matching_session_id(&asked, &keys));
            if let Some(id) = read.await.ok().flatten() {
                return Some(id);
            }
            // The last look comes after the window has closed.
            if waited > CREATED_WINDOW {
                return None;
            }
            let delay = if waited < FAST_POLL_SPAN {
                FAST_POLL_INTERVAL
            } else {
                SLOW_POLL_INTERVAL
            };
            tokio::time::sleep(delay).await;
            waited += delay;
            if !(capture.should_continue)() {
                return None;
            }
        }
        None
    }

    fn matching_session_id(
        &self,
        capture: &SessionIdCapture,
        cwd_keys: &HashSet<String>,
    ) -> Option<String> {
        self.read(&capture.store.db_path, |database| {
            self.check_schema(database, &*capture.agent_version, &capture.store);
            let (rows, _) = root_session_rows(
                database,
                capture.spawned_at_ms - CREATED_SLACK_MS,
                capture.spawned_at_ms + CREATED_WINDOW_MS,
            );
            let own = first_in(&rows, |directory| {
                cwd_keys.contains(&self.cwd_key(directory))
            });
            Ok(own.flatten().map(|row| row.id.clone()))
        })?
    }

    /// `locate({ agentSessionId, dbPath })`: the database, when the session is in it.
    #[must_use]
    pub fn locate(&self, db_path: &str, session_id: &str) -> Option<String> {
        let found = self.read(db_path, |database| {
            Ok(SESSION_TABLES
                .iter()
                .any(|table| has_session(database, table, session_id).unwrap_or(false)))
        });
        found.unwrap_or(false).then(|| db_path.to_owned())
    }

    /// `storeEvidence({ cwd, spawnedAt, claimedSessionIds, dbPath })`: with a time, whether the CLI made a session
    /// since then in this folder that no other terminal has.
    #[must_use]
    pub fn store_evidence(
        &self,
        db_path: &str,
        cwd: &str,
        spawned_at_ms: Option<i64>,
        claimed_session_ids: &HashSet<String>,
    ) -> SessionIdStoreEvidence {
        let file = path_store_evidence(&*self.access.files, db_path, EntryKind::File);
        let Some(spawned_at_ms) = spawned_at_ms.filter(|_| file == SessionIdStoreEvidence::Present)
        else {
            return file;
        };
        let rows = self.read(db_path, |database| {
            Ok(root_session_rows(
                database,
                spawned_at_ms - SPAWN_CLOCK_SLACK_MS,
                i64::MAX,
            ))
        });
        let Some((mut rows, complete)) = rows else {
            return SessionIdStoreEvidence::Unknown;
        };
        let cwd_keys = self.cwd_keys(cwd);
        rows.retain(|row| !claimed_session_ids.contains(&row.id));
        match first_in(&rows, |directory| {
            cwd_keys.contains(&self.cwd_key(directory))
        }) {
            Some(Some(_)) => SessionIdStoreEvidence::Present,
            Some(None) if complete => SessionIdStoreEvidence::Absent,
            _ => SessionIdStoreEvidence::Unknown,
        }
    }

    /// `openCodeSessionRowPresence(dbPath, sessionId)`. `None` when the database cannot tell: it cannot be read, or
    /// it holds no session at all.
    #[must_use]
    pub fn session_row_presence(
        &self,
        db_path: &str,
        session_id: &str,
    ) -> Option<SessionRowPresence> {
        self.read(db_path, |database| {
            let mut holds_others = false;
            for table in SESSION_TABLES {
                if columns_of(database, table)?.is_empty() {
                    continue;
                }
                if has_session(database, table, session_id)? {
                    return Ok(Some(SessionRowPresence::Present));
                }
                holds_others = holds_others
                    || database
                        .prepare(&format!("SELECT 1 AS one FROM {table} LIMIT 1"))?
                        .exists([])?;
            }
            Ok(holds_others.then_some(SessionRowPresence::Absent))
        })?
    }

    /// `openCodeCredentialCount(dbPath)`: how many logins OpenCode 2 has saved.
    #[must_use]
    pub fn credential_count(&self, db_path: &str) -> u64 {
        let count = self.read(db_path, |database| {
            database.query_row("SELECT COUNT(*) AS count FROM credential", [], |row| {
                row.get::<_, i64>(0)
            })
        });
        count
            .and_then(|count| u64::try_from(count).ok())
            .unwrap_or(0)
    }

    /// `normalizeCwdForCompare(raw)`
    fn cwd_key(&self, path: &str) -> String {
        let normalized = self.platform.normalize(path);
        let key = normalized.trim_end_matches(['\\', '/']);
        if self.platform.is_windows() {
            key.to_lowercase()
        } else {
            key.to_owned()
        }
    }

    /// The folder as it was given, and as the disk names it.
    fn cwd_keys(&self, cwd: &str) -> HashSet<String> {
        let mut keys = HashSet::from([self.cwd_key(cwd)]);
        if let Ok(real) = self.access.files.real_path(cwd) {
            keys.insert(self.cwd_key(&real));
        }
        keys
    }
}

fn has_session(database: &Connection, table: &str, session_id: &str) -> rusqlite::Result<bool> {
    let mut statement =
        database.prepare(&format!("SELECT id FROM {table} WHERE id = ? LIMIT 1"))?;
    let found = statement.query_row([session_id], |_| Ok(())).optional()?;
    Ok(found.is_some())
}
