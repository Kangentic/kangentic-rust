//! The registered projects (`project-repository.ts`), in the global database.
//!
//! A project whose SSH host was removed is hidden, and hidden is not deleted. [`ProjectRepository::list`],
//! [`ProjectRepository::get_by_id`] and [`ProjectRepository::get_last_opened`] leave it out. Code that takes "not in the
//! list" for "gone", such as a sweep, has to ask [`ProjectRepository::list_including_hidden`] or
//! [`ProjectRepository::is_hidden`], or it destroys what the user can bring back.

use kangentic_database::{Stamps, write_transaction};
use kangentic_shared_types::{DEFAULT_AGENT, Number, Project, ProjectCreateInput, ProjectRemote};
use rusqlite::{Params, params};

use crate::dev_ports::DevPortListeners;
use crate::error::{RepositoryError, Result, refused};
use crate::outside::{FailureLog, GlobalDatabase, ProjectRoots, SoftAccess, softly};
use crate::sql::{Row, all, column, column_of_all, exists, first, from_row, number_positions, run};

/// A project of a host in use, or of this computer.
macro_rules! visible {
    () => {
        "(remote_host_id IS NULL OR remote_host_id NOT IN (SELECT id FROM ssh_hosts WHERE removed_at IS NOT NULL))"
    };
}

pub struct ProjectRepository<'a> {
    database: &'a dyn GlobalDatabase,
    stamps: &'a dyn Stamps,
    dev_ports: &'a DevPortListeners,
    roots: &'a dyn ProjectRoots,
    log: &'a dyn FailureLog,
}

fn read(row: &Row<'_>) -> rusqlite::Result<Project> {
    let host_id: Option<String> = column(row, "remote_host_id")?;
    let path: Option<String> = column(row, "remote_path")?;
    let remote = match (host_id, path) {
        (Some(host_id), Some(path)) if !host_id.is_empty() && !path.is_empty() => {
            Some(ProjectRemote { host_id, path })
        }
        _ => None,
    };
    from_row!(row => Project {
        id, name, path, github_url, default_agent, default_model, default_effort, group_id, position,
        last_opened, created_at;
        remote: Some(remote)
    })
}

fn not_empty(text: Option<&String>) -> Option<String> {
    text.filter(|text| !text.is_empty()).cloned()
}

impl<'a> ProjectRepository<'a> {
    #[must_use]
    pub fn new(
        database: &'a dyn GlobalDatabase,
        stamps: &'a dyn Stamps,
        dev_ports: &'a DevPortListeners,
        roots: &'a dyn ProjectRoots,
        log: &'a dyn FailureLog,
    ) -> Self {
        Self {
            database,
            stamps,
            dev_ports,
            roots,
            log,
        }
    }

    /// The projects a person picks from, in the sidebar's order.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn list(&self) -> Result<Vec<Project>> {
        self.all(
            concat!(
                "SELECT * FROM projects WHERE ",
                visible!(),
                " ORDER BY position ASC"
            ),
            [],
        )
    }

    /// Every project, those of removed hosts included.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn list_including_hidden(&self) -> Result<Vec<Project>> {
        self.all("SELECT * FROM projects ORDER BY position ASC", [])
    }

    /// The projects of removed hosts.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn list_hidden(&self) -> Result<Vec<Project>> {
        self.all(
            concat!(
                "SELECT * FROM projects WHERE NOT ",
                visible!(),
                " ORDER BY position ASC"
            ),
            [],
        )
    }

    /// The projects on a host, hidden or not.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn list_on_host(&self, host_id: &str) -> Result<Vec<Project>> {
        self.all(
            "SELECT * FROM projects WHERE remote_host_id = ? ORDER BY position ASC",
            [host_id],
        )
    }

    /// A project that is not hidden.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn get_by_id(&self, id: &str) -> Result<Option<Project>> {
        let sql = concat!("SELECT * FROM projects WHERE id = ? AND ", visible!());
        Ok(first(self.database.connection()?, sql, [id], read)?)
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn get_last_opened(&self) -> Result<Option<Project>> {
        let sql = concat!(
            "SELECT * FROM projects WHERE ",
            visible!(),
            " ORDER BY last_opened DESC LIMIT 1"
        );
        Ok(first(self.database.connection()?, sql, [], read)?)
    }

    /// Whether the project is there and hidden. Code that takes "not found" for "deleted" asks this first.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn is_hidden(&self, id: &str) -> Result<bool> {
        let sql = concat!("SELECT id FROM projects WHERE id = ? AND NOT ", visible!());
        Ok(exists(self.database.connection()?, sql, [id])?)
    }

    /// Hands the folder of every listed project to [`ProjectRoots`]. The app does this once, when it starts,
    /// and a database that cannot be read does not stop it.
    pub fn remember_registered_roots(&self) {
        let access = SoftAccess {
            operation: "rememberRegisteredRoots",
            note: "Sentry path redaction starts without the registered project roots.",
            tag: "[db]",
            expected: false,
        };
        let projects = softly(self.log, access, Vec::new(), self.list());
        let paths: Vec<&str> = projects
            .iter()
            .map(|project| project.path.as_str())
            .collect();
        self.roots.remember(&paths);
    }

    /// Registers a project and puts it first.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn create(&self, input: &ProjectCreateInput) -> Result<Project> {
        // First, so a failure after this is reported without the path.
        self.roots.remember(&[&input.path]);
        let connection = self.database.connection()?;
        let now = self.stamps.now();
        let project = Project {
            id: self.stamps.new_id(),
            name: input.name.clone(),
            path: input.path.clone(),
            github_url: not_empty(input.github_url.as_ref()),
            default_agent: not_empty(input.default_agent.as_ref())
                .unwrap_or_else(|| DEFAULT_AGENT.to_owned()),
            default_model: input.default_model.clone().flatten(),
            default_effort: input.default_effort.clone().flatten(),
            group_id: None,
            position: Number::ZERO,
            remote: Some(input.remote.clone().flatten()),
            last_opened: now.clone(),
            created_at: now,
        };
        let remote = project.remote.as_ref().and_then(Option::as_ref);
        write_transaction(connection, |connection| {
            run(
                connection,
                "UPDATE projects SET position = position + 1",
                [],
            )?;
            run(
                connection,
                "INSERT INTO projects (id, name, path, github_url, default_agent, default_model, default_effort, group_id, position, remote_host_id, remote_path, last_opened, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    project.id,
                    project.name,
                    project.path,
                    project.github_url,
                    project.default_agent,
                    project.default_model,
                    project.default_effort,
                    project.group_id,
                    project.position.get(),
                    remote.map(|remote| &remote.host_id),
                    remote.map(|remote| &remote.path),
                    project.last_opened,
                    project.created_at,
                ],
            )?;
            Ok::<_, RepositoryError>(())
        })?;
        Ok(project)
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn update_last_opened(&self, id: &str) -> Result<()> {
        let sql = "UPDATE projects SET last_opened = ? WHERE id = ?";
        run(
            self.database.connection()?,
            sql,
            [self.stamps.now().as_str(), id],
        )?;
        Ok(())
    }

    /// Takes a project off the list and gives its ports back.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn delete(&self, id: &str) -> Result<()> {
        write_transaction(self.database.connection()?, |connection| {
            run(
                connection,
                "DELETE FROM dev_ports WHERE project_id = ?",
                [id],
            )?;
            run(connection, "DELETE FROM projects WHERE id = ?", [id])?;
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

    /// # Errors
    /// When there is no such project, the database does not open, or `SQLite` fails.
    pub fn rename(&self, id: &str, name: &str) -> Result<Project> {
        self.change("UPDATE projects SET name = ? WHERE id = ?", [name, id], id)
    }

    /// Points a project at another folder. Its board belongs to its id and stays.
    ///
    /// # Errors
    /// When there is no such project, the database does not open, or `SQLite` fails.
    pub fn update_path(&self, id: &str, new_path: &str) -> Result<Project> {
        self.roots.remember(&[new_path]);
        self.change(
            "UPDATE projects SET path = ? WHERE id = ?",
            [new_path, id],
            id,
        )
    }

    /// Points a project at a folder on a host, or back at this computer.
    ///
    /// # Errors
    /// When there is no such project, the database does not open, or `SQLite` fails.
    pub fn set_remote(&self, id: &str, remote: Option<&ProjectRemote>) -> Result<Project> {
        self.change(
            "UPDATE projects SET remote_host_id = ?, remote_path = ? WHERE id = ?",
            (
                remote.map(|remote| &remote.host_id),
                remote.map(|remote| &remote.path),
                id,
            ),
            id,
        )
    }

    /// # Errors
    /// When there is no such project, the database does not open, or `SQLite` fails.
    pub fn set_default_agent(&self, id: &str, agent: &str) -> Result<Project> {
        self.change(
            "UPDATE projects SET default_agent = ? WHERE id = ?",
            [agent, id],
            id,
        )
    }

    /// # Errors
    /// When there is no such project, the database does not open, or `SQLite` fails.
    pub fn set_default_model(&self, id: &str, model: Option<&str>) -> Result<Project> {
        self.change(
            "UPDATE projects SET default_model = ? WHERE id = ?",
            (model, id),
            id,
        )
    }

    /// # Errors
    /// When there is no such project, the database does not open, or `SQLite` fails.
    pub fn set_default_effort(&self, id: &str, effort: Option<&str>) -> Result<Project> {
        self.change(
            "UPDATE projects SET default_effort = ? WHERE id = ?",
            (effort, id),
            id,
        )
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn reorder(&self, ids: &[String]) -> Result<()> {
        write_transaction(self.database.connection()?, |connection| {
            Ok(number_positions(connection, "projects", ids)?)
        })
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn set_group(&self, id: &str, group_id: Option<&str>) -> Result<()> {
        let sql = "UPDATE projects SET group_id = ? WHERE id = ?";
        run(self.database.connection()?, sql, (group_id, id))?;
        Ok(())
    }

    fn all(&self, sql: &str, values: impl Params) -> Result<Vec<Project>> {
        Ok(all(self.database.connection()?, sql, values, read)?)
    }

    /// Runs an update of one project, and answers with the project after it, hidden or not.
    fn change(&self, sql: &str, values: impl Params, id: &str) -> Result<Project> {
        let connection = self.database.connection()?;
        run(connection, sql, values)?;
        match first(
            connection,
            "SELECT * FROM projects WHERE id = ?",
            [id],
            read,
        )? {
            Some(project) => Ok(project),
            None => refused(format!("Project {id} is not registered.")),
        }
    }
}
