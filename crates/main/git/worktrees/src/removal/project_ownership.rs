//! `project-ownership.ts`: whether this app's database owns a project's folder.
//!
//! The folders of a project's tasks lie in `<project>/.kangentic/`, and their rows in a database elsewhere. A
//! second app, started with a copy of the list of projects and empty databases, took every folder for an orphan
//! and deleted them. So a database has to prove itself first, with a token that is in it and in a file of the
//! folder.
//!
//! Only [`Worktrees::verify_project_ownership`] makes a [`VerifiedOwnership`], and whatever deletes what no row
//! names takes one.

pub mod set_aside;

use std::collections::HashSet;
use std::error::Error;
use std::path::Path;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::EntryKind;
use kangentic_agent_common::shared::paths::is_same_path;
use kangentic_config::databases::{DatabaseConnection, Databases, OpenError};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{SessionRepository, TaskRepository};
use kangentic_mobile_bridge_relay::uploads::sweep;
use kangentic_shared_types::Task;
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::create::spare_worktree::is_spare_worktree_folder;
use crate::disk::{DiskError, DiskResult};
use crate::worktrees::{Worktrees, blocking, parse_json_object};

const PROJECT_OWNER_FILE: &str = "project-owner.json";
const OWNER_TOKEN_KEY: &str = "folder_owner_token";

/// An error of the database's, or of what is in front of it.
pub type DatabaseFailure = Box<dyn Error + Send + Sync>;

/// `ProjectOwnerMarker`: what the file in the folder says.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectOwnerMarker {
    pub token: String,
    /// The database that wrote it.
    pub database: String,
    /// The folder it was written for. In a copy of the folder that is another one.
    pub project_path: String,
}

/// `VerifiedOwnership`: the proof that this app owns the folder in it.
#[derive(Debug, PartialEq, Eq)]
pub struct VerifiedOwnership {
    project_path: String,
}

impl VerifiedOwnership {
    /// The folder.
    #[must_use]
    pub fn project_path(&self) -> &str {
        &self.project_path
    }
}

impl sweep::VerifiedOwnership for VerifiedOwnership {
    fn project_path(&self) -> &Path {
        Path::new(&self.project_path)
    }
}

/// `ProjectStanding`
#[derive(Debug, PartialEq, Eq)]
pub enum ProjectStanding {
    Owned(VerifiedOwnership),
    /// Another database that is there owns the folder. This app starts and deletes nothing in it.
    Foreign {
        owner_database: String,
    },
    /// Nobody can tell, so nothing is deleted.
    Unclaimed,
}

/// `OwnershipFacts`
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnershipFacts {
    pub marker: Option<ProjectOwnerMarker>,
    pub project_path: String,
    pub database_path: String,
    pub database_token: Option<String>,
    pub marker_database_exists: bool,
    #[serde(flatten)]
    pub evidence: FolderEvidence,
}

/// What the rows and the folder have in common.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderEvidence {
    pub has_tasks: bool,
    /// A row names a folder that is there.
    pub shares_folder_entry: bool,
    /// There is nothing to lose.
    pub folder_empty: bool,
}

impl FolderEvidence {
    const NONE: Self = Self {
        has_tasks: false,
        shares_folder_entry: false,
        folder_empty: false,
    };
}

/// What the folder says of its owner.
struct MarkerRead {
    /// The file, with what it names as it stands there.
    marker: Option<(ProjectOwnerMarker, Map<String, Value>)>,
    facts: OwnershipFacts,
}

/// `OwnershipDecision`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnershipDecision {
    Owned,
    Foreign,
    Claim,
    Unclaimed,
}

/// `decideOwnership(facts)`. A database without a task has no evidence, so it never claims.
#[must_use]
pub fn decide_ownership(facts: &OwnershipFacts, platform: Platform) -> OwnershipDecision {
    if let Some(marker) = &facts.marker {
        let is_this_database = is_same_path(&marker.database, &facts.database_path, platform);
        if is_this_database && facts.database_token.as_ref() == Some(&marker.token) {
            return OwnershipDecision::Owned;
        }
        if !is_this_database
            && facts.marker_database_exists
            && is_same_path(&marker.project_path, &facts.project_path, platform)
        {
            return OwnershipDecision::Foreign;
        }
    }
    let evidence = facts.evidence;
    if evidence.has_tasks && (evidence.shares_folder_entry || evidence.folder_empty) {
        OwnershipDecision::Claim
    } else {
        OwnershipDecision::Unclaimed
    }
}

/// What the database of a project says of its folder. Each call blocks.
pub trait OwnerDatabase: Send + Sync {
    /// The token, once it has one.
    ///
    /// # Errors
    /// When it cannot be read.
    fn token(&self) -> Result<Option<String>, DatabaseFailure>;

    /// Keeps a token.
    ///
    /// # Errors
    /// When it cannot be written.
    fn set_token(&self, token: &str) -> Result<(), DatabaseFailure>;

    /// Every task, on the board and archived.
    ///
    /// # Errors
    /// When they cannot be read.
    fn tasks(&self) -> Result<Vec<Task>, DatabaseFailure>;

    /// The id of every session.
    ///
    /// # Errors
    /// When they cannot be read.
    fn session_ids(&self) -> Result<Vec<String>, DatabaseFailure>;
}

/// The app's database of a project.
pub struct ProjectDatabase {
    databases: Arc<Databases>,
    project_id: String,
}

impl ProjectDatabase {
    /// The one of this project. It is opened when it is first asked something.
    #[must_use]
    pub fn new(databases: Arc<Databases>, project_id: impl Into<String>) -> Self {
        Self {
            databases,
            project_id: project_id.into(),
        }
    }

    fn connection(&self) -> Result<DatabaseConnection, OpenError> {
        self.databases.project(&self.project_id)
    }
}

impl OwnerDatabase for ProjectDatabase {
    fn token(&self) -> Result<Option<String>, DatabaseFailure> {
        let connection = self.connection()?;
        let read = connection.query_row(
            "SELECT value FROM schema_meta WHERE key = ?",
            [OWNER_TOKEN_KEY],
            |row| row.get(0),
        );
        Ok(read.optional()?)
    }

    fn set_token(&self, token: &str) -> Result<(), DatabaseFailure> {
        let statement = "INSERT OR REPLACE INTO schema_meta (key, value) VALUES (?, ?)";
        self.connection()?
            .execute(statement, [OWNER_TOKEN_KEY, token])?;
        Ok(())
    }

    fn tasks(&self) -> Result<Vec<Task>, DatabaseFailure> {
        let connection = self.connection()?;
        let repository = TaskRepository::new(&connection, &SystemStamps);
        let mut tasks = repository.list(None)?;
        tasks.extend(repository.list_archived()?);
        Ok(tasks)
    }

    fn session_ids(&self) -> Result<Vec<String>, DatabaseFailure> {
        let connection = self.connection()?;
        Ok(SessionRepository::new(&connection, &SystemStamps).list_all_session_ids()?)
    }
}

fn grant_ownership(project_path: &str) -> VerifiedOwnership {
    VerifiedOwnership {
        project_path: project_path.to_owned(),
    }
}

/// The file as it was read, with keys this version may not know.
fn parse_marker(text: &str) -> Option<(ProjectOwnerMarker, Map<String, Value>)> {
    let fields = parse_json_object(text)?;
    let marker = serde_json::from_value(Value::Object(fields.clone())).ok()?;
    Some((marker, fields))
}

impl Worktrees {
    fn marker_path_for(&self, project_path: &str) -> String {
        self.platform()
            .join(&[project_path, ".kangentic", PROJECT_OWNER_FILE])
    }

    /// `resolvedPath(target)`: with its links followed, or as it is when it is not there.
    async fn resolved_path(&self, target: &str) -> String {
        let path = target.to_owned();
        let resolved = self.on_disk(move |disk| disk.real_path(&path)).await;
        resolved.unwrap_or_else(|_| target.to_owned())
    }

    /// `readFolderEvidence(...)`
    async fn read_folder_evidence(
        &self,
        project_path: &str,
        tasks: Vec<Task>,
        session_ids: Vec<String>,
    ) -> DiskResult<FolderEvidence> {
        let platform = self.platform();
        let worktree_folders = (self.parts().worktree_folders_of)(&tasks);
        let has_tasks = !tasks.is_empty();
        let task_ids: HashSet<String> = tasks.into_iter().map(|task| task.id).collect();
        let sessions = session_ids
            .into_iter()
            .chain(task_ids.iter().cloned())
            .collect();
        let known = [
            ("sessions", sessions),
            ("worktrees", worktree_folders),
            ("artifacts", task_ids.clone()),
            ("tasks", task_ids),
        ];
        let kangentic_path = platform.join(&[project_path, ".kangentic"]);
        self.on_disk(move |disk| {
            let mut shares_folder_entry = false;
            let mut folder_empty = true;
            for (folder, known) in known {
                let path = platform.join(&[&kangentic_path, folder]);
                let entries = match disk.entries_in(&path) {
                    Ok(entries) => entries,
                    Err(error) => {
                        let error = DiskError::new(&error, "scandir", &path);
                        if error.is("ENOENT") {
                            continue;
                        }
                        return Err(error);
                    }
                };
                // A spare worktree is no task's yet, so it proves nothing and nothing of it can be lost.
                let names = entries.into_iter().filter(|(name, kind)| {
                    *kind == EntryKind::Directory
                        && !(folder == "worktrees" && is_spare_worktree_folder(name))
                });
                for (name, _) in names {
                    folder_empty = false;
                    shares_folder_entry |= known.contains(&name);
                }
            }
            Ok(FolderEvidence {
                has_tasks,
                shares_folder_entry,
                folder_empty,
            })
        })
        .await
    }

    /// Writes the file, once no read of it by this app is open. What goes in it is made at that moment, with no
    /// other claim in between. So of two claims at once, the last one leaves a token that is the same in the
    /// database and in the folder.
    async fn write_marker(
        &self,
        project_path: &str,
        marker: impl FnOnce() -> Result<Value, DatabaseFailure> + Send + 'static,
    ) -> Result<bool, DatabaseFailure> {
        let path = self.marker_path_for(project_path);
        let files = Arc::clone(&self.parts().app_files);
        files.open_read_blocking_rename(&path).await;
        let worktrees = self.clone();
        blocking(move || {
            let _claim = worktrees.ownership_claim();
            Ok(files.safe_write_json(&path, &marker()?, "project_owner"))
        })
        .await
    }

    /// The file in the folder, and how it compares with this database. Who reads it adds the token and the evidence.
    async fn read_marker(
        &self,
        project_path: &str,
        database_path: &str,
    ) -> Result<MarkerRead, DatabaseFailure> {
        let marker_path = self.marker_path_for(project_path);
        let marker = match self.parts().app_files.read_file_tracked(&marker_path).await {
            Ok(text) => parse_marker(&text),
            Err(error) if error.is("ENOENT") => None,
            Err(error) => return Err(error.into()),
        };
        // With links followed, so a folder that is reached through one is still the same folder.
        let resolved_project_path = self.resolved_path(project_path).await;
        let mut marker_database_exists = false;
        let mut resolved_marker = None;
        if let Some((marker, _)) = &marker {
            let marker_database = marker.database.clone();
            marker_database_exists = self
                .on_disk(move |disk| disk.exists(&marker_database))
                .await;
            resolved_marker = Some(ProjectOwnerMarker {
                token: marker.token.clone(),
                database: self.resolved_path(&marker.database).await,
                project_path: self.resolved_path(&marker.project_path).await,
            });
        }
        Ok(MarkerRead {
            marker,
            facts: OwnershipFacts {
                marker: resolved_marker,
                project_path: resolved_project_path,
                database_path: self.resolved_path(database_path).await,
                database_token: None,
                marker_database_exists,
                evidence: FolderEvidence::NONE,
            },
        })
    }

    /// Whether another database that is there owns the folder, for an agent that wants to delete the project. It only
    /// reads, so it gives no proof.
    ///
    /// # Errors
    /// When nobody can tell. Nothing may be deleted then.
    pub async fn is_folder_of_another_install(
        &self,
        project_path: &str,
        database_path: &str,
        database: Arc<dyn OwnerDatabase>,
    ) -> Result<bool, DatabaseFailure> {
        let MarkerRead { mut facts, .. } = self.read_marker(project_path, database_path).await?;
        facts.database_token = blocking(move || database.token()).await?;
        // The evidence only tells a claim from none, and never whether the folder is another's.
        Ok(decide_ownership(&facts, self.platform()) == OwnershipDecision::Foreign)
    }

    async fn check_ownership(
        &self,
        project_path: &str,
        database_path: &str,
        database: Arc<dyn OwnerDatabase>,
    ) -> Result<ProjectStanding, DatabaseFailure> {
        let platform = self.platform();
        let MarkerRead { marker, mut facts } =
            self.read_marker(project_path, database_path).await?;
        let rows = Arc::clone(&database);
        let (database_token, tasks, session_ids) =
            blocking(move || -> Result<_, DatabaseFailure> {
                Ok((rows.token()?, rows.tasks()?, rows.session_ids()?))
            })
            .await?;
        facts.database_token = database_token;
        facts.evidence = self
            .read_folder_evidence(project_path, tasks, session_ids)
            .await?;
        let owned = || ProjectStanding::Owned(grant_ownership(project_path));
        match decide_ownership(&facts, platform) {
            OwnershipDecision::Owned => {
                let has_moved = facts.marker.is_some_and(|marker| {
                    !is_same_path(&marker.project_path, &facts.project_path, platform)
                });
                if let Some((_, mut fields)) = marker.filter(|_| has_moved) {
                    fields.insert("projectPath".to_owned(), project_path.into());
                    // The token is the proof, so it does not matter when this fails.
                    self.write_marker(project_path, || Ok(Value::Object(fields)))
                        .await?;
                }
                Ok(owned())
            }
            OwnershipDecision::Claim => {
                let (database_path, folder) = (database_path.to_owned(), project_path.to_owned());
                // The database first. When the app ends in between, the next open uses the same token.
                let marker = move || -> Result<Value, DatabaseFailure> {
                    let token = if let Some(token) = facts.database_token {
                        token
                    } else {
                        let token = uuid::Uuid::new_v4().to_string();
                        database.set_token(&token)?;
                        token
                    };
                    Ok(json!({ "token": token, "database": database_path, "projectPath": folder }))
                };
                Ok(if self.write_marker(project_path, marker).await? {
                    owned()
                } else {
                    ProjectStanding::Unclaimed
                })
            }
            OwnershipDecision::Foreign => Ok(ProjectStanding::Foreign {
                owner_database: marker
                    .map(|(marker, _)| marker.database)
                    .unwrap_or_default(),
            }),
            OwnershipDecision::Unclaimed => Ok(ProjectStanding::Unclaimed),
        }
    }

    /// `verifyProjectOwnership(...)`: asked once when a project is opened, before anything is deleted in it. A
    /// check that fails leaves the folder unclaimed.
    pub async fn verify_project_ownership(
        &self,
        project_path: &str,
        database_path: &str,
        database: Arc<dyn OwnerDatabase>,
    ) -> ProjectStanding {
        self.check_ownership(project_path, database_path, database)
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(
                    "[PROJECT_OWNER] Could not verify ownership of {project_path}, so nothing is swept this \
                     open: {error}"
                );
                ProjectStanding::Unclaimed
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::LinkKind;
    use crate::test_support::{
        FakeWorktrees, FaultyDisk, TempFolder, fake_worktrees, make_link, task,
    };
    use kangentic_config::config::{AppPaths, LaunchEnvironment};
    use kangentic_config::databases::ProjectAccess;
    use kangentic_config::disk::LocalDisk;
    use kangentic_port_fixtures::load;
    use std::sync::Mutex;

    /// A database with rows a test sets.
    #[derive(Default)]
    struct FakeDatabase {
        token: Mutex<Option<String>>,
        tasks: Vec<Task>,
        sessions: Vec<String>,
        fails: bool,
    }

    impl OwnerDatabase for FakeDatabase {
        fn token(&self) -> Result<Option<String>, DatabaseFailure> {
            Ok(self.token.lock().unwrap().clone())
        }

        fn set_token(&self, token: &str) -> Result<(), DatabaseFailure> {
            *self.token.lock().unwrap() = Some(token.to_owned());
            Ok(())
        }

        fn tasks(&self) -> Result<Vec<Task>, DatabaseFailure> {
            if self.fails {
                return Err("the disk is gone".into());
            }
            Ok(self.tasks.clone())
        }

        fn session_ids(&self) -> Result<Vec<String>, DatabaseFailure> {
            Ok(self.sessions.clone())
        }
    }

    fn with_task(id: &str) -> FakeDatabase {
        let mut task = task(1);
        id.clone_into(&mut task.id);
        task.worktree_folder = Some(format!("tree-of-{id}"));
        FakeDatabase {
            tasks: vec![task],
            sessions: vec![format!("session-of-{id}")],
            ..FakeDatabase::default()
        }
    }

    impl FakeDatabase {
        /// A copy of the file.
        fn copy(&self) -> Self {
            Self {
                token: Mutex::new(self.token.lock().unwrap().clone()),
                tasks: self.tasks.clone(),
                sessions: self.sessions.clone(),
                fails: false,
            }
        }
    }

    struct Computer {
        folder: TempFolder,
        fake: FakeWorktrees,
    }

    impl Computer {
        fn new() -> Self {
            let folder = TempFolder::new();
            folder.make_folder("project");
            Self {
                folder,
                fake: fake_worktrees(FaultyDisk::default()),
            }
        }

        fn has(&self, entry: &str) {
            self.folder
                .make_folder(&format!("project/.kangentic/{entry}"));
        }

        async fn verify_at(
            &self,
            project: &str,
            name: &str,
            database: &Arc<FakeDatabase>,
        ) -> ProjectStanding {
            self.folder.write(&format!("data/{name}.db"), "");
            let (project, path) = (
                self.folder.at(project),
                self.folder.at(&format!("data/{name}.db")),
            );
            let worktrees = &self.fake.worktrees;
            worktrees
                .verify_project_ownership(&project, &path, Arc::clone(database) as _)
                .await
        }

        async fn verify(&self, name: &str, database: &Arc<FakeDatabase>) -> ProjectStanding {
            self.verify_at("project", name, database).await
        }

        fn owned(&self, project: &str) -> ProjectStanding {
            ProjectStanding::Owned(grant_ownership(&self.folder.at(project)))
        }

        fn foreign(&self, name: &str) -> ProjectStanding {
            ProjectStanding::Foreign {
                owner_database: self.folder.at(&format!("data/{name}.db")),
            }
        }

        fn marker(&self, project: &str) -> Option<String> {
            std::fs::read_to_string(
                self.folder
                    .at(&format!("{project}/.kangentic/project-owner.json")),
            )
            .ok()
        }

        /// One whose database owns the folder.
        async fn claimed() -> (Self, Arc<FakeDatabase>) {
            let computer = Self::new();
            let owner = Arc::new(with_task("one"));
            computer.has("tasks/one");
            assert_eq!(
                computer.verify("owner", &owner).await,
                computer.owned("project")
            );
            (computer, owner)
        }
    }

    #[test]
    fn decides_like_the_original() {
        for (fixture, platform) in [
            ("ownership-win32", Platform::Windows),
            ("ownership-linux", Platform::Linux),
        ] {
            for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
                let all: Vec<OwnershipFacts> = case.argument(0);
                let decisions = all
                    .iter()
                    .map(|facts| match decide_ownership(facts, platform) {
                        OwnershipDecision::Owned => "owned",
                        OwnershipDecision::Foreign => "foreign",
                        OwnershipDecision::Claim => "claim",
                        OwnershipDecision::Unclaimed => "unclaimed",
                    });
                case.assert_returns(&decisions.collect::<Vec<_>>());
            }
        }
    }

    #[tokio::test]
    async fn an_empty_database_claims_nothing() {
        let computer = Computer::new();
        let empty = Arc::new(FakeDatabase::default());
        assert_eq!(
            computer.verify("empty", &empty).await,
            ProjectStanding::Unclaimed
        );
        computer.has("worktrees/5");
        assert_eq!(
            computer.verify("empty", &empty).await,
            ProjectStanding::Unclaimed
        );
        assert_eq!(
            (computer.marker("project"), empty.token().unwrap()),
            (None, None)
        );
    }

    #[tokio::test]
    async fn claims_what_its_rows_name() {
        for (entry, expected) in [
            ("tasks/one", true),
            ("sessions/session-of-one", true),
            ("sessions/one", true),
            ("worktrees/tree-of-one", true),
            ("artifacts/one", true),
            // Another's.
            ("tasks/two", false),
            ("artifacts/two", false),
            ("worktrees/5", false),
            // No task's, and no folder that is swept.
            ("worktrees/spare_0123abcd", true),
            ("uploads/two", true),
        ] {
            let computer = Computer::new();
            computer.has(entry);
            let standing = computer.verify("owner", &Arc::new(with_task("one"))).await;
            assert_eq!(standing == computer.owned("project"), expected, "{entry}");
        }
    }

    #[tokio::test]
    async fn the_owner_keeps_the_folder_and_a_copy_of_its_database_does_not_get_it() {
        let (computer, owner) = Computer::claimed().await;
        let marker = computer.marker("project").unwrap();
        let token = owner.token().unwrap().unwrap();
        let database = serde_json::to_string(&computer.folder.at("data/owner.db")).unwrap();
        let project = serde_json::to_string(&computer.folder.at("project")).unwrap();
        assert_eq!(
            marker,
            format!(
                "{{\n  \"token\": \"{token}\",\n  \"database\": {database},\n  \"projectPath\": {project}\n}}\n"
            )
        );
        assert_eq!(
            computer.verify("owner", &owner).await,
            computer.owned("project")
        );
        let copy = Arc::new(owner.copy());
        assert_eq!(
            computer.verify("copy", &copy).await,
            computer.foreign("owner")
        );
        let own_tasks = Arc::new(with_task("two"));
        computer.has("tasks/two");
        assert_eq!(
            computer.verify("other", &own_tasks).await,
            computer.foreign("owner")
        );
        // Put in the owner's place, an empty one has nothing.
        let empty = Arc::new(FakeDatabase::default());
        assert_eq!(
            computer.verify("owner", &empty).await,
            ProjectStanding::Unclaimed
        );
        assert_eq!(computer.marker("project").unwrap(), marker);
        // Once the owner is gone, the copy takes over.
        std::fs::remove_file(computer.folder.at("data/owner.db")).unwrap();
        assert_eq!(
            computer.verify("copy", &copy).await,
            computer.owned("project")
        );
    }

    #[tokio::test]
    async fn a_folder_that_moved_is_still_owned_and_a_copy_of_it_is_new() {
        let (computer, owner) = Computer::claimed().await;
        std::fs::rename(computer.folder.at("project"), computer.folder.at("moved")).unwrap();
        let standing = computer.verify_at("moved", "owner", &owner).await;
        assert_eq!(standing, computer.owned("moved"));
        let marker = computer.marker("moved").unwrap();
        assert!(marker.contains("moved") && !marker.contains("project\""));
        // A copy, whose marker still names the first.
        computer
            .folder
            .write("project/.kangentic/project-owner.json", &marker);
        let other = Arc::new(with_task("two"));
        computer.has("tasks/two");
        assert_eq!(
            computer.verify("other", &other).await,
            computer.owned("project")
        );
    }

    #[tokio::test]
    async fn a_marker_that_says_nothing_counts_as_none() {
        for torn in [
            "{ torn",
            "{}",
            "null",
            r#"{"token":1,"database":"a","projectPath":"b"}"#,
        ] {
            let computer = Computer::new();
            computer
                .folder
                .write("project/.kangentic/project-owner.json", torn);
            computer.has("tasks/one");
            let empty = Arc::new(FakeDatabase::default());
            assert_eq!(
                computer.verify("empty", &empty).await,
                ProjectStanding::Unclaimed
            );
            let owner = Arc::new(with_task("one"));
            assert_eq!(
                computer.verify("owner", &owner).await,
                computer.owned("project")
            );
        }
    }

    #[tokio::test]
    async fn a_check_that_fails_proves_nothing() {
        let computer = Computer::new();
        let broken = Arc::new(FakeDatabase {
            fails: true,
            ..with_task("one")
        });
        assert_eq!(
            computer.verify("broken", &broken).await,
            ProjectStanding::Unclaimed
        );
        // A marker that could not be written leaves the token, and the next open uses it.
        let owner = Arc::new(with_task("one"));
        computer.fake.app_files.refuse_writes(true);
        assert_eq!(
            computer.verify("owner", &owner).await,
            ProjectStanding::Unclaimed
        );
        let token = owner.token().unwrap();
        computer.fake.app_files.refuse_writes(false);
        assert_eq!(
            computer.verify("owner", &owner).await,
            computer.owned("project")
        );
        assert!(token.is_some() && owner.token().unwrap() == token);
    }

    /// An agent's delete asks this before it takes the folder. It changes neither the file nor a database.
    #[tokio::test]
    async fn says_whose_folder_it_is_and_writes_nothing() {
        let (computer, owner) = Computer::claimed().await;
        computer.folder.write("data/other.db", "");
        let before = computer.marker("project");
        let asked = async |name: &str, database: &Arc<FakeDatabase>| {
            let path = computer.folder.at(&format!("data/{name}.db"));
            let worktrees = &computer.fake.worktrees;
            let folder = computer.folder.at("project");
            worktrees
                .is_folder_of_another_install(&folder, &path, Arc::clone(database) as _)
                .await
        };
        let stranger = Arc::new(with_task("one"));
        assert!(!asked("owner", &owner).await.unwrap());
        assert!(asked("other", &stranger).await.unwrap());
        assert!(asked("other", &Arc::new(owner.copy())).await.unwrap());
        assert_eq!(computer.marker("project"), before);
        assert_eq!(stranger.token().unwrap(), None);

        // The owner is gone, or there never was one.
        std::fs::remove_file(computer.folder.at("data/owner.db")).unwrap();
        assert!(!asked("other", &stranger).await.unwrap());
        let file = computer.folder.at("project/.kangentic/project-owner.json");
        std::fs::remove_file(&file).unwrap();
        assert!(!asked("other", &stranger).await.unwrap());
        assert_eq!(computer.marker("project"), None);

        // Whose it is cannot be told.
        std::fs::create_dir(&file).unwrap();
        assert!(asked("other", &stranger).await.is_err());
    }

    /// The original's check throws there, and so nothing is swept.
    #[tokio::test]
    async fn a_file_in_the_place_of_a_swept_folder_proves_nothing() {
        let computer = Computer::new();
        computer.folder.write("project/.kangentic/tasks", "a file");
        let owner = Arc::new(with_task("one"));
        assert_eq!(
            computer.verify("owner", &owner).await,
            ProjectStanding::Unclaimed
        );
        assert_eq!(
            (computer.marker("project"), owner.token().unwrap()),
            (None, None)
        );
    }

    /// Whose folder it is cannot be told, so nobody gets it.
    #[tokio::test]
    async fn a_marker_that_cannot_be_read_proves_nothing() {
        let computer = Computer::new();
        computer.has("project-owner.json");
        computer.has("tasks/one");
        let owner = Arc::new(with_task("one"));
        assert_eq!(
            computer.verify("owner", &owner).await,
            ProjectStanding::Unclaimed
        );
        assert_eq!(owner.token().unwrap(), None);
    }

    /// A link is no folder of the project's, whoever made it.
    #[tokio::test]
    async fn a_link_among_the_swept_folders_counts_for_nobody() {
        let computer = Computer::new();
        computer.folder.make_folder("elsewhere");
        let link = "project/.kangentic/tasks/two";
        make_link(&computer.folder, "elsewhere", link, LinkKind::Junction);
        let owner = Arc::new(with_task("one"));
        // Nothing of another's is there, so the folder is free to claim.
        assert_eq!(
            computer.verify("owner", &owner).await,
            computer.owned("project")
        );
    }

    #[tokio::test]
    async fn a_marker_keeps_what_it_does_not_know_when_its_folder_moves() {
        let (computer, owner) = Computer::claimed().await;
        let marker = computer.marker("project").unwrap();
        let marker = marker.replacen('{', "{\n  \"later\": [1],", 1);
        computer
            .folder
            .write("moved/.kangentic/project-owner.json", &marker);
        computer.folder.make_folder("moved/.kangentic/tasks/one");
        std::fs::remove_dir_all(computer.folder.at("project")).unwrap();
        // The token proves it, whether the file can be written or not.
        computer.fake.app_files.refuse_writes(true);
        let standing = computer.verify_at("moved", "owner", &owner).await;
        assert_eq!(standing, computer.owned("moved"));
        assert_eq!(computer.marker("moved").unwrap(), marker);
        computer.fake.app_files.refuse_writes(false);
        let standing = computer.verify_at("moved", "owner", &owner).await;
        assert_eq!(standing, computer.owned("moved"));
        let written = computer.marker("moved").unwrap();
        assert!(written.contains("\"later\"") && !written.contains("project\""));
    }

    #[tokio::test]
    async fn two_claims_at_once_leave_one_token() {
        let computer = Computer::new();
        computer.has("tasks/one");
        let owner = Arc::new(with_task("one"));
        let (first, second) = tokio::join!(
            computer.verify("owner", &owner),
            computer.verify("owner", &owner)
        );
        assert_eq!((&first, &second), (&computer.owned("project"), &first));
        let token = owner.token().unwrap().unwrap();
        assert!(computer.marker("project").unwrap().contains(&token));
        assert_eq!(computer.verify("owner", &owner).await, first);
    }

    /// `JSON.parse` takes half of a surrogate pair, and no byte order mark.
    #[test]
    fn reads_a_marker_as_the_original_does() {
        let marker = r#"{"token":"a","database":"\ud83d","projectPath":"b"}"#;
        assert!(parse_json_object(marker).is_some());
        assert!(parse_json_object(&format!(" \r\n{marker}\t")).is_some());
        assert!(parse_json_object(&format!("\u{feff}{marker}")).is_none());
        assert!(parse_json_object(&format!("{marker}\u{a0}")).is_none());
        assert!(parse_json_object("[]").is_none());
    }

    #[tokio::test]
    async fn a_link_to_the_folder_is_the_same_folder() {
        let (computer, owner) = Computer::claimed().await;
        make_link(&computer.folder, "project", "linked", LinkKind::Junction);
        let marker = computer.marker("project");
        let standing = computer.verify_at("linked", "owner", &owner).await;
        assert_eq!(standing, computer.owned("linked"));
        let copy = Arc::new(owner.copy());
        let standing = computer.verify_at("linked", "copy", &copy).await;
        assert_eq!(standing, computer.foreign("owner"));
        assert_eq!(computer.marker("project"), marker);
    }

    #[test]
    fn asks_a_real_database() {
        let folder = TempFolder::new();
        let paths = AppPaths::new(&LaunchEnvironment {
            arguments: Vec::new(),
            data_dir: Some(folder.at("data")),
            app_data: Some(folder.at("settings")),
            home: folder.path(),
        })
        .unwrap();
        let databases = Arc::new(Databases::new(
            paths,
            Arc::new(LocalDisk),
            Arc::new(SystemStamps),
            ProjectAccess::Owner,
        ));
        let database: Box<dyn OwnerDatabase> =
            Box::new(ProjectDatabase::new(Arc::clone(&databases), "one"));
        assert_eq!(database.token().unwrap(), None);
        database.set_token("first").unwrap();
        database.set_token("second").unwrap();
        assert_eq!(database.token().unwrap().as_deref(), Some("second"));
        assert!(database.tasks().unwrap().is_empty() && database.session_ids().unwrap().is_empty());
        // A row that is not named here has its folder swept, so those of finished tasks are named too.
        let rows = "INSERT INTO tasks (id, display_id, title, archived_at, swimlane_id, position, created_at, updated_at)
                SELECT task, number, '', archived, (SELECT id FROM swimlanes LIMIT 1), 0, '', ''
                FROM (SELECT 'open' AS task, 1 AS number, NULL AS archived UNION ALL SELECT 'finished', 2, '2026-05-01');
            INSERT INTO sessions (id, task_id, session_type, started_at, status, command, cwd)
                VALUES ('runs', 'open', 'claude_agent', '', 'running', '', ''),
                    ('ended', 'finished', 'claude_agent', '', 'exited', '', '');";
        databases
            .project("one")
            .unwrap()
            .execute_batch(rows)
            .unwrap();
        let tasks = database.tasks().unwrap().into_iter().map(|task| task.id);
        assert_eq!(tasks.collect::<Vec<_>>(), ["open", "finished"]);
        let mut sessions = database.session_ids().unwrap();
        sessions.sort_unstable();
        assert_eq!(sessions, ["ended", "runs"]);
    }

    /// What deletes a folder's uploads takes the same proof.
    #[test]
    fn the_proof_names_the_folder_to_every_sweep() {
        let proof = grant_ownership("a folder/of mine");
        let path = sweep::VerifiedOwnership::project_path(&proof);
        assert_eq!(path, Path::new("a folder/of mine"));
        assert_eq!(proof.project_path(), "a folder/of mine");
    }
}
