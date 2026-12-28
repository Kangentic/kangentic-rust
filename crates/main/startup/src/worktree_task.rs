//! Which task a worktree belongs to, read from the databases of a data folder (`worktree-task-lookup.ts`).
//!
//! A preview shows the task it runs for in its title, and has no other way to the app that made the worktree. It opens
//! both databases for reading only, and never makes one.

use std::path::Path;
use std::sync::LazyLock;

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::paths::{is_same_path, to_forward_slash};
use kangentic_devtools::preview::WorktreeTask;
use regex::Regex;
use rusqlite::{Connection, OpenFlags, OptionalExtension as _};

const WORKTREE_MARKER: &str = "/.kangentic/worktrees/";

/// `findTaskByWorktreePath(configDir, worktreePath)`. `None` also when a database cannot be read: a title is not worth
/// an error.
#[must_use]
pub fn find_task_by_worktree_path(config_dir: &Path, worktree_path: &str) -> Option<WorktreeTask> {
    if worktree_path.is_empty() {
        return None;
    }
    let worktree = to_forward_slash(&Platform::current().resolve(&[worktree_path]));
    let (parent_root, inside) = worktree.split_once(WORKTREE_MARKER)?;
    let folder = inside
        .split('/')
        .next()
        .filter(|folder| !folder.is_empty())?;
    let project_id = find_project_id(&config_dir.join("index.db"), parent_root).ok()??;
    find_task(
        &config_dir.join("projects").join(format!("{project_id}.db")),
        folder,
        &format!("{parent_root}{WORKTREE_MARKER}{folder}"),
    )
    .ok()?
}

fn open(path: &Path) -> rusqlite::Result<Option<Connection>> {
    if !path.exists() {
        return Ok(None);
    }
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map(Some)
}

fn find_project_id(database: &Path, parent_root: &str) -> rusqlite::Result<Option<String>> {
    let Some(connection) = open(database)? else {
        return Ok(None);
    };
    let mut statement = connection.prepare("SELECT id, path FROM projects")?;
    let rows: Vec<(String, String)> = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(rows
        .into_iter()
        .find(|(_, path)| is_same_path(path, parent_root, Platform::current()))
        .map(|(id, _)| id))
}

fn find_task(
    database: &Path,
    folder: &str,
    worktree_root: &str,
) -> rusqlite::Result<Option<WorktreeTask>> {
    static SHORT_ID: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new("-([0-9a-f]{8})$").ok());

    let Some(connection) = open(database)? else {
        return Ok(None);
    };
    let task = |row: &rusqlite::Row<'_>| {
        Ok(WorktreeTask {
            display_id: row.get(0)?,
            title: row.get(1)?,
        })
    };
    let has_title = |task: &WorktreeTask| !task.title.is_empty();

    let mut statement = connection.prepare(
        "SELECT display_id, title, worktree_path FROM tasks WHERE worktree_path IS NOT NULL",
    )?;
    let rows: Vec<(WorktreeTask, String)> = statement
        .query_map([], |row| Ok((task(row)?, row.get(2)?)))?
        .collect::<Result<_, _>>()?;
    // Only the first row with that path counts, whether it has a title or not.
    let by_path = rows
        .into_iter()
        .find(|(_, path)| is_same_path(path, worktree_root, Platform::current()))
        .map(|(task, _)| task);
    if let Some(task) = by_path.filter(has_title) {
        return Ok(Some(task));
    }
    if folder.bytes().all(|byte| byte.is_ascii_digit())
        && let Ok(display_id) = folder.parse::<f64>()
    {
        let by_number = connection
            .query_row(
                "SELECT display_id, title FROM tasks WHERE display_id = ? LIMIT 1",
                [display_id],
                task,
            )
            .optional()?;
        if let Some(task) = by_number.filter(has_title) {
            return Ok(Some(task));
        }
    }
    let short_id = SHORT_ID
        .as_ref()
        .and_then(|pattern| pattern.captures(folder))
        .and_then(|found| found.get(1));
    if let Some(short_id) = short_id {
        let by_id = connection
            .query_row(
                "SELECT display_id, title FROM tasks WHERE id LIKE ? LIMIT 1",
                [format!("{}%", short_id.as_str())],
                task,
            )
            .optional()?;
        return Ok(by_id.filter(has_title));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use tempfile::TempDir;

    type Row<'a> = (&'a str, &'a str, Option<i64>, Option<&'a str>);

    struct World {
        _folder: TempDir,
        config_dir: PathBuf,
        root: PathBuf,
    }

    impl World {
        fn worktree(&self, folder: &str) -> String {
            let path = self.root.join(".kangentic").join("worktrees").join(folder);
            path.to_str().unwrap().to_owned()
        }

        fn find(&self, folder: &str) -> Option<(Option<i64>, String)> {
            find_task_by_worktree_path(&self.config_dir, &self.worktree(folder))
                .map(|task| (task.display_id, task.title))
        }
    }

    /// Each task is an id, a title, a number and the folder of its worktree.
    fn world(tasks: &[Row<'_>]) -> World {
        let folder = tempfile::tempdir().unwrap();
        let world = World {
            config_dir: folder.path().join("config"),
            root: folder.path().join("root"),
            _folder: folder,
        };
        fs::create_dir_all(world.config_dir.join("projects")).unwrap();
        let index = Connection::open(world.config_dir.join("index.db")).unwrap();
        index
            .execute_batch("CREATE TABLE projects (id TEXT, path TEXT)")
            .unwrap();
        index
            .execute(
                "INSERT INTO projects VALUES ('other', '/elsewhere'), ('project', ?)",
                [world.root.to_str().unwrap()],
            )
            .unwrap();
        let project = Connection::open(world.config_dir.join("projects/project.db")).unwrap();
        project
            .execute_batch(
                "CREATE TABLE tasks (id TEXT, title TEXT, display_id INTEGER, worktree_path TEXT)",
            )
            .unwrap();
        for (id, title, display_id, folder) in tasks {
            let path = folder.map(|folder| world.worktree(folder));
            project
                .execute(
                    "INSERT INTO tasks VALUES (?, ?, ?, ?)",
                    (id, title, display_id, path),
                )
                .unwrap();
        }
        world
    }

    fn found(display_id: impl Into<Option<i64>>, title: &str) -> Option<(Option<i64>, String)> {
        Some((display_id.into(), title.to_owned()))
    }

    #[test]
    fn the_row_with_the_path_wins_over_the_name_of_the_folder() {
        let world = world(&[
            ("aaaaaaaa-566", "Task five six six", Some(566), None),
            ("bbbbbbbb-612", "Task six one two", Some(612), Some("566")),
            (
                "dddddddd-613",
                "Adopted a spare",
                Some(613),
                Some("spare_0a1b2c3d"),
            ),
        ]);
        assert_eq!(world.find("566"), found(612, "Task six one two"));
        assert_eq!(world.find("spare_0a1b2c3d"), found(613, "Adopted a spare"));
        assert_eq!(
            world.find("spare_0a1b2c3d/packages/app"),
            found(613, "Adopted a spare")
        );
    }

    #[test]
    fn a_folder_no_row_names_is_found_by_its_number_or_its_id() {
        let world = world(&[
            ("aaaaaaaa-459", "Neighbour", Some(459), None),
            ("bbbbbbbb-460", "Finished task", Some(460), None),
            ("7f45c661-4380", "Legacy task", None, None),
            ("cccccccc-700", "", Some(700), Some("42")),
            ("dddddddd-042", "Numeric title", Some(42), None),
            ("eeeeeeee-701", "", Some(701), Some("legacy-slug-0a1b2c3d")),
            ("0a1b2c3d-4380", "Legacy with a path row", Some(33), None),
        ]);
        assert_eq!(world.find("460"), found(460, "Finished task"));
        assert_eq!(
            world.find("improve-preview-dev-7f45c661"),
            found(None, "Legacy task")
        );
        assert_eq!(world.find("42"), found(42, "Numeric title"));
        assert_eq!(
            world.find("legacy-slug-0a1b2c3d"),
            found(33, "Legacy with a path row")
        );
        assert_eq!(world.find("460-7f45c661"), found(None, "Legacy task"));
    }

    #[test]
    fn a_path_is_the_same_in_capitals_on_windows_only() {
        let world = world(&[(
            "aaaaaaaa-001",
            "Adopted a spare",
            Some(1),
            Some("Spare_One"),
        )]);
        assert_eq!(world.find("Spare_One"), found(1, "Adopted a spare"));
        let in_small_letters = (Platform::current() == Platform::Windows)
            .then(|| found(1, "Adopted a spare"))
            .flatten();
        assert_eq!(world.find("spare_one"), in_small_letters);
    }

    #[test]
    fn a_task_without_a_title_is_no_answer() {
        let world = world(&[
            ("aaaaaaaa-042", "", Some(42), None),
            ("7f45c661-4380", "", Some(8), None),
        ]);
        for folder in [
            "42",
            "improve-preview-dev-7f45c661",
            "999",
            "spare_0a1b2c3d",
            "99999999999999999999",
        ] {
            assert_eq!(world.find(folder), None);
        }
    }

    #[test]
    fn a_path_or_a_database_it_cannot_answer_for() {
        let world = world(&[("aaaaaaaa-001", "A task", Some(1), Some("1"))]);
        assert_eq!(world.find("1"), found(1, "A task"));
        assert_eq!(world.find(""), None);
        let find =
            |path: &Path| find_task_by_worktree_path(&world.config_dir, path.to_str().unwrap());
        assert!(find(Path::new("")).is_none());
        assert!(find(&world.root.join("not/a/worktree")).is_none());
        assert!(find(&world.root.join(".kangentic/worktrees-old/1")).is_none());
        assert!(find(&world.config_dir.join(".kangentic/worktrees/1")).is_none());

        let project = world.config_dir.join("projects/project.db");
        fs::remove_file(&project).unwrap();
        assert_eq!(world.find("1"), None);
        assert!(!project.exists());
        fs::write(
            &project,
            "this is not a database, and long enough to be read as one",
        )
        .unwrap();
        assert_eq!(world.find("1"), None);
        fs::remove_file(world.config_dir.join("index.db")).unwrap();
        assert_eq!(world.find("1"), None);
        assert!(!world.config_dir.join("index.db").exists());
    }
}
