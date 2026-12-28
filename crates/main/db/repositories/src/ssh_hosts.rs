//! The SSH hosts a user has added (`ssh-host-repository.ts`), in the global database.
//!
//! A row is an address and at most the path of a key file, never a password or a key. A host that was removed
//! keeps its row with `removed_at` set, so its projects are hidden and come back when it is added again.

use kangentic_database::{Stamps, write_transaction};
use kangentic_shared_types::{SshHost, SshHostCreateInput};

use crate::dev_ports::DevPortListeners;
use crate::error::{RepositoryError, Result};
use crate::outside::{FailureLog, GlobalDatabase};
use crate::sql::{Row, all, column_of_all, first, from_row, number_positions, run};

pub struct SshHostRepository<'a> {
    database: &'a dyn GlobalDatabase,
    stamps: &'a dyn Stamps,
    dev_ports: &'a DevPortListeners,
    log: &'a dyn FailureLog,
}

fn read(row: &Row<'_>) -> rusqlite::Result<SshHost> {
    from_row!(row => SshHost {
        id, name, destination, key_path, key_created, created_at, removed_at, reveal_pending
    })
}

impl<'a> SshHostRepository<'a> {
    #[must_use]
    pub fn new(
        database: &'a dyn GlobalDatabase,
        stamps: &'a dyn Stamps,
        dev_ports: &'a DevPortListeners,
        log: &'a dyn FailureLog,
    ) -> Self {
        Self {
            database,
            stamps,
            dev_ports,
            log,
        }
    }

    /// The hosts in use, oldest first.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn list(&self) -> Result<Vec<SshHost>> {
        let sql = "SELECT * FROM ssh_hosts WHERE removed_at IS NULL ORDER BY created_at ASC";
        Ok(all(self.database.connection()?, sql, [], read)?)
    }

    /// The hosts that were removed and kept, oldest first.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn list_removed(&self) -> Result<Vec<SshHost>> {
        let sql = "SELECT * FROM ssh_hosts WHERE removed_at IS NOT NULL ORDER BY created_at ASC";
        Ok(all(self.database.connection()?, sql, [], read)?)
    }

    /// A host, removed or not.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn get_by_id(&self, id: &str) -> Result<Option<SshHost>> {
        let sql = "SELECT * FROM ssh_hosts WHERE id = ?";
        Ok(first(self.database.connection()?, sql, [id], read)?)
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn create(&self, input: &SshHostCreateInput) -> Result<SshHost> {
        let host = SshHost {
            id: self.stamps.new_id(),
            name: input.name.clone(),
            destination: input.destination.clone(),
            key_path: input.key_path.clone().flatten(),
            key_created: input.key_created == Some(true),
            created_at: self.stamps.now(),
            removed_at: None,
            reveal_pending: false,
        };
        run(
            self.database.connection()?,
            "INSERT INTO ssh_hosts (id, name, destination, key_path, key_created, created_at) VALUES (?, ?, ?, ?, ?, ?)",
            (
                &host.id,
                &host.name,
                &host.destination,
                &host.key_path,
                host.key_created,
                &host.created_at,
            ),
        )?;
        Ok(host)
    }

    /// Records the key file a host signs in with, and whether Kangentic made it.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn set_key(
        &self,
        id: &str,
        key_path: Option<&str>,
        key_created: bool,
    ) -> Result<Option<SshHost>> {
        let sql = "UPDATE ssh_hosts SET key_path = ?, key_created = ? WHERE id = ?";
        run(
            self.database.connection()?,
            sql,
            (key_path, key_created, id),
        )?;
        self.get_by_id(id)
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn rename(&self, id: &str, name: &str) -> Result<Option<SshHost>> {
        let sql = "UPDATE ssh_hosts SET name = ? WHERE id = ?";
        run(self.database.connection()?, sql, [name, id])?;
        self.get_by_id(id)
    }

    /// Changes the address a host is reached at.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn set_destination(&self, id: &str, destination: &str) -> Result<Option<SshHost>> {
        let sql = "UPDATE ssh_hosts SET destination = ? WHERE id = ?";
        run(self.database.connection()?, sql, [destination, id])?;
        self.get_by_id(id)
    }

    /// Takes a host out of use and forgets its key. Its projects are hidden and keep their ports.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn mark_removed(&self, id: &str) -> Result<Option<SshHost>> {
        let sql = "UPDATE ssh_hosts SET removed_at = ?, key_path = NULL, key_created = 0, reveal_pending = 0 WHERE id = ?";
        run(
            self.database.connection()?,
            sql,
            [self.stamps.now().as_str(), id],
        )?;
        self.get_by_id(id)
    }

    /// Brings a removed host back under this name. `reveal_pending` holds its projects until the first
    /// connection has ended what the host still runs for them.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn restore(&self, id: &str, name: &str) -> Result<Option<SshHost>> {
        let sql =
            "UPDATE ssh_hosts SET removed_at = NULL, name = ?, reveal_pending = 1 WHERE id = ?";
        run(self.database.connection()?, sql, [name, id])?;
        self.get_by_id(id)
    }

    /// The projects of a host that came back are starting.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn clear_reveal_pending(&self, id: &str) -> Result<()> {
        let sql = "UPDATE ssh_hosts SET reveal_pending = 0 WHERE id = ?";
        run(self.database.connection()?, sql, [id])?;
        Ok(())
    }

    /// Deletes a host with its projects and their ports. Only for one whose adding failed partway. A host that
    /// was in use is marked removed.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn delete(&self, id: &str) -> Result<()> {
        write_transaction(self.database.connection()?, |connection| {
            run(
                connection,
                "DELETE FROM dev_ports WHERE project_id IN (SELECT id FROM projects WHERE remote_host_id = ?)",
                [id],
            )?;
            run(
                connection,
                "DELETE FROM projects WHERE remote_host_id = ?",
                [id],
            )?;
            run(connection, "DELETE FROM ssh_hosts WHERE id = ?", [id])?;
            let left = column_of_all(
                connection,
                "SELECT id FROM projects ORDER BY position ASC",
                [],
            )?;
            number_positions(connection, "projects", &left)?;
            Ok::<_, RepositoryError>(())
        })?;
        self.dev_ports.notify(self.log);
        Ok(())
    }
}
