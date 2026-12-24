//! What the tests of both agents share.

use std::sync::Arc;

use kangentic_agent_common::files::SystemFiles;
use kangentic_agents_opencode_goose::store::{StoreAccess, SystemDatabases, untimed};
use rusqlite::Connection;

/// A database of its own, in a folder that goes away with it.
pub struct TestDatabase {
    folder: tempfile::TempDir,
}

impl TestDatabase {
    pub fn holding(sql: &[String]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let database = Self { folder };
        let connection = database.connect();
        for statement in sql {
            connection.execute_batch(statement).unwrap();
        }
        database
    }

    pub fn path(&self) -> String {
        self.folder.path().join("store.db").to_string_lossy().into_owned()
    }

    pub fn connect(&self) -> Connection {
        Connection::open(self.path()).unwrap()
    }
}

pub fn store_access() -> StoreAccess {
    StoreAccess {
        files: Arc::new(SystemFiles),
        databases: Arc::new(SystemDatabases),
        time_sync_work: untimed(),
    }
}
