//! Deletes the cookie jars whose project or task is gone, once when the app starts and before its first page.
//!
//! A jar's name says whose it is. When the answer is not certain, because a database cannot be read or the
//! jar was just used, the jar stays.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use kangentic_shared_domain::browser::{
    BROWSER_PARTITION, ParsedPartitionDir, browser_partition_for_project_identity,
    is_legacy_worktree_jar_dir_name, normalize_partition_id, parse_kng_partition_dir,
};
use rusqlite::{Connection, OpenFlags};

use crate::cookies::{CookieJarError, JarReply};

/// A pane's jar can be there before its task is.
pub const JAR_SWEEP_GRACE_PERIOD_MS: i64 = 10 * 60 * 1000;

/// A jar with data on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedJar {
    /// Its folder's name in the original, `kng-<project>-<task>`.
    pub name: String,
    /// Milliseconds since 1970, or `None` when that cannot be read.
    pub modified_at: Option<i64>,
}

/// The jars on disk. The browser deletes one by its name, so no path is made up here.
pub trait SavedJars: Send + Sync {
    /// Reads the disk on the caller's thread.
    ///
    /// # Errors
    /// When the folder that holds them cannot be read.
    fn saved(&self) -> Result<Vec<SavedJar>, CookieJarError>;
    fn delete(&self, name: &str) -> JarReply<()>;
}

/// Who a jar can belong to. Both read a database on the caller's thread.
pub trait JarOwners: Send + Sync {
    /// The ids of every project, the ones hidden with their host too: those keep their sign-ins for when the
    /// host comes back.
    ///
    /// # Errors
    /// When they cannot be read. Then nothing is deleted.
    fn projects(&self) -> Result<Vec<String>, String>;
    /// The ids of a project's tasks. [`read_task_ids`] reads them. `None` keeps the project's jars.
    fn task_ids(&self, project: &str) -> Option<Vec<String>>;
}

/// Reads the task ids from a project's database, over a connection of its own that changes nothing. No file
/// means no tasks, and `None` that it could not be read.
#[must_use]
pub fn read_task_ids(project_database: &Path) -> Option<Vec<String>> {
    if !project_database.exists() {
        return Some(Vec::new());
    }
    let read = || -> rusqlite::Result<Vec<String>> {
        let database =
            Connection::open_with_flags(project_database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut statement = database.prepare("SELECT id FROM tasks")?;
        let ids = statement.query_map([], |row| row.get(0))?;
        ids.collect()
    };
    read().ok()
}

/// The partitions "Clear browser data" empties for a project: the shared one, the project's sign-ins, and
/// each jar of its tasks and Command Terminals on disk. The caller hands over the jars there are, none when
/// they cannot be read.
#[must_use]
pub fn project_partitions(project: Option<&str>, saved: &[String]) -> Vec<String> {
    let mut partitions = vec![BROWSER_PARTITION.to_owned()];
    let Some(project) = project.filter(|project| !project.is_empty()) else {
        return partitions;
    };
    partitions.push(browser_partition_for_project_identity(Some(project)));
    let key = normalize_partition_id(project);
    for name in saved {
        let partition = format!("persist:{name}");
        let is_own = parse_kng_partition_dir(name).is_some_and(|jar| project_of(jar) == key);
        if is_own && !partitions.contains(&partition) {
            partitions.push(partition);
        }
    }
    partitions
}

const fn project_of(jar: ParsedPartitionDir<'_>) -> &str {
    match jar {
        ParsedPartitionDir::Task { project_id, .. }
        | ParsedPartitionDir::Identity { project_id }
        | ParsedPartitionDir::Terminals { project_id } => project_id,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JarSweepSummary {
    pub removed: Vec<String>,
    /// The projects could not be read, so nothing was deleted.
    pub abstained: bool,
    pub skipped_recent: usize,
}

struct Owners<'a> {
    owners: &'a dyn JarOwners,
    /// Each project's id by the form a jar's name has it in.
    projects: HashMap<String, String>,
    tasks: HashMap<String, Option<HashSet<String>>>,
}

impl Owners<'_> {
    fn is_orphan(&mut self, name: &str) -> bool {
        // One jar for each worktree, from before jars belonged to tasks.
        if is_legacy_worktree_jar_dir_name(name) {
            return true;
        }
        let Some(jar) = parse_kng_partition_dir(name) else {
            return false;
        };
        let key = project_of(jar);
        let Some(project) = self.projects.get(key) else {
            return true;
        };
        let ParsedPartitionDir::Task { task_id, .. } = jar else {
            return false;
        };
        let tasks = self.tasks.entry(key.to_owned()).or_insert_with(|| {
            let ids = self.owners.task_ids(project)?;
            Some(ids.iter().map(|id| normalize_partition_id(id)).collect())
        });
        tasks.as_ref().is_some_and(|tasks| !tasks.contains(task_id))
    }
}

/// The jars to look at, or the summary when there is nothing to do.
fn find_orphans(
    jars: &dyn SavedJars,
    owners: &dyn JarOwners,
) -> Result<Vec<SavedJar>, JarSweepSummary> {
    let Ok(saved) = jars.saved() else {
        return Err(JarSweepSummary::default());
    };
    let projects = owners.projects().map_err(|error| {
        tracing::warn!("[browser-partition] sweep abstaining: could not list projects: {error}");
        JarSweepSummary {
            abstained: true,
            ..JarSweepSummary::default()
        }
    })?;
    let mut owners = Owners {
        owners,
        projects: projects
            .into_iter()
            .map(|id| (normalize_partition_id(&id), id))
            .collect(),
        tasks: HashMap::new(),
    };
    Ok(saved
        .into_iter()
        .filter(|jar| owners.is_orphan(&jar.name))
        .collect())
}

/// Deletes the jars nobody owns. `now` is in milliseconds since 1970.
pub async fn sweep_orphaned_jars(
    jars: Arc<dyn SavedJars>,
    owners: Arc<dyn JarOwners>,
    now: i64,
) -> JarSweepSummary {
    let looks = Arc::clone(&jars);
    let found = tokio::task::spawn_blocking(move || find_orphans(&*looks, &*owners)).await;
    let orphans = match found {
        Ok(Ok(orphans)) => orphans,
        Ok(Err(summary)) => return summary,
        // The app is closing.
        Err(_) => return JarSweepSummary::default(),
    };
    let mut summary = JarSweepSummary::default();
    for SavedJar { name, modified_at } in orphans {
        let Some(modified_at) = modified_at else {
            tracing::warn!(
                "[browser-partition] Skipping orphan jar (its time cannot be read): {name}"
            );
            continue;
        };
        if now - modified_at < JAR_SWEEP_GRACE_PERIOD_MS {
            summary.skipped_recent += 1;
            continue;
        }
        match jars.delete(&name).await {
            Ok(()) => summary.removed.push(name),
            Err(error) => {
                tracing::warn!("[browser-partition] Could not remove orphan jar: {name}: {error}");
            }
        }
    }
    if !summary.removed.is_empty() {
        let count = summary.removed.len();
        tracing::info!("[browser-partition] Reclaimed {count} orphaned browser jar(s).");
    }
    summary
}
