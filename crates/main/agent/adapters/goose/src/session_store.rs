//! `session-store.ts`: the sessions Goose keeps in its own database.

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::child_env::{Environment, variable};
use kangentic_shared_types::{
    Number, SessionUsageCost, SessionUsageModel, SessionUsagePatch, SessionUsagePatchContextWindow,
};
use rusqlite::{Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::js;
use crate::store::{LoggedOnce, StoreAccess, number_column, text_column};

/// `gooseDataDirectory(environment, platform, homeDirectory)`
#[must_use]
pub fn goose_data_directory(environment: &Environment, platform: Platform, home: &str) -> String {
    goose_directory(
        "data",
        "XDG_DATA_HOME",
        &[".local", "share"],
        environment,
        platform,
        home,
    )
}

/// `gooseConfigPath(environment, platform, homeDirectory)`
#[must_use]
pub fn goose_config_path(environment: &Environment, platform: Platform, home: &str) -> String {
    let directory = goose_directory(
        "config",
        "XDG_CONFIG_HOME",
        &[".config"],
        environment,
        platform,
        home,
    );
    platform.join(&[&directory, "config.yaml"])
}

/// `gooseSessionsDatabasePath()`
#[must_use]
pub fn goose_sessions_database_path(
    environment: &Environment,
    platform: Platform,
    home: &str,
) -> String {
    let directory = goose_data_directory(environment, platform, home);
    platform.join(&[&directory, "sessions", "sessions.db"])
}

fn goose_directory(
    kind: &str,
    xdg_variable: &str,
    below_home: &[&str],
    environment: &Environment,
    platform: Platform,
    home: &str,
) -> String {
    let setting = |name| {
        let value = variable(environment, name, platform).map(js::trim);
        value.filter(|value| !value.is_empty())
    };
    // Goose ignores a relative root and a relative XDG folder.
    let folder = |name| setting(name).filter(|folder| platform.is_absolute(folder));
    if let Some(root) = folder("GOOSE_PATH_ROOT") {
        return platform.join(&[root, kind]);
    }
    if platform.is_windows() {
        let app_data = setting("APPDATA").map_or_else(
            || platform.join(&[home, "AppData", "Roaming"]),
            str::to_owned,
        );
        return platform.join(&[&app_data, "Block", "goose", kind]);
    }
    let parent = folder(xdg_variable).map_or_else(
        || platform.join(&[&[home], below_home].concat()),
        str::to_owned,
    );
    platform.join(&[&parent, "goose"])
}

/// One session as Goose wrote it. An older Goose lacks some of the columns.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GooseSessionRow {
    pub id: String,
    pub name: Option<String>,
    pub working_directory: Option<String>,
    pub total_tokens: Option<Number>,
    pub input_tokens: Option<Number>,
    pub output_tokens: Option<Number>,
    pub cache_read_tokens: Option<Number>,
    pub accumulated_input_tokens: Option<Number>,
    pub accumulated_output_tokens: Option<Number>,
    pub accumulated_cost: Option<Number>,
    pub model_name: Option<String>,
    pub context_limit: Option<Number>,
}

impl GooseSessionRow {
    /// `gooseSessionUsage(row)`: what the session's line in the app shows.
    #[must_use]
    pub fn usage(&self) -> Option<SessionUsagePatch> {
        let has_tokens = self.total_tokens.is_some()
            || self.accumulated_input_tokens.is_some()
            || self.accumulated_output_tokens.is_some();
        let used_tokens = self.total_tokens.unwrap_or_default();
        let context_window_size = self.context_limit.unwrap_or_default();
        let used_percentage = if context_window_size > Number::ZERO {
            Number::new((used_tokens.get() / context_window_size.get() * 100.0).min(100.0))
        } else {
            Number::ZERO
        };
        let usage = SessionUsagePatch {
            context_window: has_tokens.then(|| SessionUsagePatchContextWindow {
                used_percentage: Some(used_percentage),
                used_tokens: Some(used_tokens),
                cache_tokens: Some(self.cache_read_tokens.unwrap_or_default()),
                total_input_tokens: self
                    .accumulated_input_tokens
                    .or(self.input_tokens)
                    .or(Some(Number::ZERO)),
                total_output_tokens: self
                    .accumulated_output_tokens
                    .or(self.output_tokens)
                    .or(Some(Number::ZERO)),
                context_window_size: Some(context_window_size),
            }),
            cost: self
                .accumulated_cost
                .map(|total_cost_usd| SessionUsageCost {
                    total_cost_usd,
                    total_duration_ms: Number::ZERO,
                }),
            model: self.model_name.as_ref().map(|model| SessionUsageModel {
                id: model.clone(),
                display_name: model.clone(),
                effort: None,
                reported_by_agent: Some(true),
            }),
            ..SessionUsagePatch::default()
        };
        (usage != SessionUsagePatch::default()).then_some(usage)
    }
}

const FIND_SESSION: &str = "SELECT * FROM sessions WHERE name = ?1 OR id = ?1 LIMIT 1";

/// `findGooseSession(database, sessionName)`: by the name Kangentic gave it, or by Goose's own id.
///
/// # Errors
/// What `SQLite` says about the read.
pub fn find_goose_session(
    database: &Connection,
    session_name: &str,
) -> rusqlite::Result<Option<GooseSessionRow>> {
    let mut statement = database.prepare(FIND_SESSION)?;
    let session = statement.query_row([session_name], session_of).optional()?;
    Ok(session.flatten())
}

fn session_of(row: &Row<'_>) -> rusqlite::Result<Option<GooseSessionRow>> {
    let Some(id) = text_column(row, "id")? else {
        return Ok(None);
    };
    let full =
        |name| Ok::<_, rusqlite::Error>(text_column(row, name)?.filter(|text| !text.is_empty()));
    let config = text_column(row, "model_config_json")?.and_then(|text| js::parse_json(&text));
    let config = |name| config.as_ref().and_then(|config| config.get(name));
    Ok(Some(GooseSessionRow {
        id,
        name: full("name")?,
        working_directory: full("working_dir")?,
        total_tokens: number_column(row, "total_tokens")?,
        input_tokens: number_column(row, "input_tokens")?,
        output_tokens: number_column(row, "output_tokens")?,
        cache_read_tokens: number_column(row, "cache_read_tokens")?,
        accumulated_input_tokens: number_column(row, "accumulated_input_tokens")?,
        accumulated_output_tokens: number_column(row, "accumulated_output_tokens")?,
        accumulated_cost: number_column(row, "accumulated_cost")?,
        model_name: js::full_text(config("model_name")).map(str::to_owned),
        context_limit: js::number(config("context_limit")).filter(|limit| *limit > Number::ZERO),
    }))
}

/// An extension a session was saved with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GooseSavedExtension {
    pub name: String,
    /// The program Goose starts for it.
    #[serde(default, skip_serializing)]
    pub command: Option<String>,
    pub args: Vec<String>,
}

/// `parseSavedExtensions(extensionData)`. `None` is a list that cannot be read, so a name in it could be taken.
pub(crate) fn parse_saved_extensions(extension_data: &str) -> Option<Vec<GooseSavedExtension>> {
    let states = js::parse_json(extension_data)?;
    if !states.is_object() && !states.is_array() {
        return None;
    }
    let Some(state) = states.get("enabled_extensions.v0") else {
        return Some(Vec::new());
    };
    let extensions = state.get("extensions")?.as_array()?;
    let saved = extensions.iter().map(|extension| {
        let texts = |value: &Value| {
            let texts = value
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str);
            texts.map(str::to_owned).collect()
        };
        Some(GooseSavedExtension {
            name: extension.get("name")?.as_str()?.to_owned(),
            command: extension
                .get("cmd")
                .and_then(Value::as_str)
                .map(str::to_owned),
            args: extension.get("args").map(texts).unwrap_or_default(),
        })
    });
    saved.collect()
}

/// When the database and its write-ahead log changed last: `gooseDatabaseStamp(dbPath)`. A write can land in
/// the log alone. It is only compared with another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GooseDatabaseStamp([Option<(i128, u64)>; 2]);

/// Reads Goose's database, read-only. Every answer of a database that cannot be read is an empty one.
pub struct GooseStore {
    pub(crate) access: StoreAccess,
    logged: LoggedOnce,
}

impl GooseStore {
    #[must_use]
    pub fn new(access: StoreAccess) -> Self {
        let logged = LoggedOnce::default();
        Self { access, logged }
    }

    /// `withGooseDatabase(dbPath, fallback, read)`. It blocks.
    pub fn with_database<T: Clone>(
        &self,
        db_path: &str,
        fallback: T,
        read: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> T {
        self.access
            .timed("transcript:read-goose", fallback.clone(), || {
                if !self.access.files.exists(db_path) {
                    return fallback;
                }
                let database = self.access.databases.open_read_only(db_path);
                database
                    .and_then(|database| read(&database))
                    .unwrap_or_else(|error| {
                        self.log_failure(db_path, &error.to_string());
                        fallback
                    })
            })
    }

    /// Says each failure of a database once.
    fn log_failure(&self, db_path: &str, message: &str) {
        if self.logged.is_new(format!("{db_path}\n{message}")) {
            tracing::warn!("[goose] Session database read failed: {message}");
        }
    }

    /// `readGooseSession(dbPath, sessionName)`
    #[must_use]
    pub fn session(&self, db_path: &str, session_name: &str) -> Option<GooseSessionRow> {
        self.with_database(db_path, None, |database| {
            find_goose_session(database, session_name)
        })
    }

    /// `readGooseSavedExtensions(dbPath, sessionName)`: what a resume of the session starts by itself.
    #[must_use]
    pub fn saved_extensions(
        &self,
        db_path: &str,
        session_name: &str,
    ) -> Option<Vec<GooseSavedExtension>> {
        let extension_data = self.with_database(db_path, None, |database| {
            let mut statement = database.prepare(FIND_SESSION)?;
            let data =
                statement.query_row([session_name], |row| text_column(row, "extension_data"));
            Ok(data.optional()?.flatten())
        });
        let extension_data = extension_data?;
        if js::parse_json(&extension_data).is_none() {
            self.log_failure(db_path, "the extensions of the session are not JSON");
        }
        parse_saved_extensions(&extension_data)
    }

    /// `gooseDatabaseStamp(dbPath)`
    #[must_use]
    pub fn stamp(&self, db_path: &str) -> Option<GooseDatabaseStamp> {
        let stamp = [db_path.to_owned(), format!("{db_path}-wal")].map(|path| {
            let stat = self.access.files.stat(&path).ok()?;
            Some((stat.modified_ns, stat.size))
        });
        stamp
            .iter()
            .any(Option::is_some)
            .then_some(GooseDatabaseStamp(stamp))
    }
}
