//! The app's own databases behind this crate's trait, over real files in a folder of the test's own.

use std::path::Path;
use std::sync::Arc;

use kangentic_config::config::{AppPaths, LaunchEnvironment};
use kangentic_config::databases::{Databases as AppDatabases, ProjectAccess};
use kangentic_config::disk::LocalDisk;
use kangentic_database::SystemStamps;

use crate::WorkflowError;
use crate::app::Databases;

fn databases(folder: &Path) -> AppDatabases {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let paths = AppPaths::new(&LaunchEnvironment {
        arguments: Vec::new(),
        data_dir: Some(text(&folder.join("data"))),
        app_data: Some(text(&folder.join("settings"))),
        home: text(folder),
    });
    let stamps = Arc::new(SystemStamps);
    AppDatabases::new(
        paths.unwrap(),
        Arc::new(LocalDisk),
        stamps,
        ProjectAccess::Owner,
    )
}

fn count_workflows(database: &rusqlite::Connection) -> rusqlite::Result<i64> {
    database.query_row("SELECT count(*) FROM workflows", [], |row| row.get(0))
}

#[test]
fn a_database_that_was_closed_is_not_opened_again_for_work_that_kept_it() {
    let folder = tempfile::tempdir().unwrap();
    let app = databases(folder.path());
    let databases: &dyn Databases = &app;
    assert!(databases.existing("a").unwrap().is_none());
    assert!(databases.open("a").is_none());

    let kept = databases.get("a").unwrap().keep();
    assert_eq!(count_workflows(&kept.again().unwrap()).unwrap(), 0);
    assert!(databases.open("a").is_some());

    app.close_project("a");
    assert!(matches!(kept.again(), Err(WorkflowError::DatabaseClosed)));
    assert!(databases.open("a").is_none());
    assert!(databases.existing("a").unwrap().is_some());
}

#[test]
fn a_look_leaves_a_database_closed() {
    let folder = tempfile::tempdir().unwrap();
    let app = databases(folder.path());
    let databases: &dyn Databases = &app;
    let mut found = None;
    let mut look = |database: &rusqlite::Connection| {
        found = Some(count_workflows(database)?);
        Ok(())
    };
    databases.peek("a", &mut look).unwrap();
    drop(databases.get("a").unwrap());
    app.close_project("a");
    assert_eq!(found, None);

    let mut look = |database: &rusqlite::Connection| {
        found = Some(count_workflows(database)?);
        Ok(())
    };
    databases.peek("a", &mut look).unwrap();
    assert!(databases.open("a").is_none());
    assert_eq!(found, Some(0));
}
