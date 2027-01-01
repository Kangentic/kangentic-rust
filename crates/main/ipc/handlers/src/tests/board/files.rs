//! The board's files of a project through the handlers' own view of them, on the real disk in a folder of the
//! test's own.

use std::error::Error;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use kangentic_config::config::{
    AppPaths, BoardConfigManager, BoardConfigOutside, FileWatching, HostTeamFile, HostTeamFiles,
    HostTeamRead, HostTeamWrite, LaunchEnvironment,
};
use kangentic_config::databases::{Databases, ProjectAccess};
use kangentic_config::disk::LocalDisk;
use kangentic_config::outside::{ErrorReports, HandledReport, Later, ReportLevel, ReportTags};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{FailureLog, SoftAccess};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{BoardPromptEntry, BoardPromptScope};
use serde_json::{Value, json};
use tokio::runtime::Handle;

use crate::board::BoardFiles;

/// The rest of the app: nothing is watched, no host is there, and nobody is told.
struct Plain;

impl ErrorReports for Plain {
    fn report(&self, _: &'static str, _: &CaughtError, _: ReportTags, _: ReportLevel) {}
    fn send(&self, _: HandledReport) {}
}

impl FailureLog for Plain {
    fn report(&self, _: &(dyn Error + 'static), _: &'static str) {}
    fn degraded(&self, _: &(dyn Error + 'static), _: SoftAccess) {}
}

impl FileWatching for Plain {
    fn watch(&self, _: &Path, _: Duration, _: Box<dyn Fn() + Send + Sync>) -> Box<dyn Send + Sync> {
        Box::new(())
    }
}

impl HostTeamFiles for Plain {
    fn place_of(&self, _: &Path) -> Result<Option<HostTeamFile>, Box<CaughtError>> {
        Ok(None)
    }
    fn read(&self, _: &HostTeamFile) -> Later<HostTeamRead> {
        Box::pin(async { HostTeamRead::Unreachable(None) })
    }
    fn write(&self, _: &HostTeamFile, _: String, _: Option<String>) -> Later<HostTeamWrite> {
        Box::pin(async { HostTeamWrite::Failed(None) })
    }
}

fn manager(root: &Path) -> BoardConfigManager {
    manager_and_databases(root).0
}

pub(in crate::tests) fn manager_and_databases(root: &Path) -> (BoardConfigManager, Arc<Databases>) {
    let text = |name: &str| root.join(name).to_string_lossy().into_owned();
    let paths = AppPaths::new(&LaunchEnvironment {
        data_dir: Some(text("data")),
        app_data: Some(text("settings")),
        ..LaunchEnvironment::default()
    })
    .unwrap();
    fs::create_dir_all(paths.projects_dir()).unwrap();
    let databases = Arc::new(Databases::new(
        paths,
        Arc::new(LocalDisk),
        Arc::new(SystemStamps),
        ProjectAccess::Owner,
    ));
    let manager = BoardConfigManager::new(BoardConfigOutside {
        databases: Arc::clone(&databases),
        disk: Arc::new(LocalDisk),
        log: Arc::new(Plain),
        reports: Arc::new(Plain),
        hosts: Arc::new(Plain),
        watcher: Arc::new(Plain),
        priority_levels: None,
        unique_name: Arc::new(|base: &str, _: &[String]| base.to_owned()),
        host_name: "computer".to_owned(),
        user_name: "dev".to_owned(),
        is_ephemeral: false,
        runtime: Handle::current(),
    });
    (manager, databases)
}

fn prompts_of(file: &Path) -> Value {
    let text = fs::read_to_string(file).unwrap();
    serde_json::from_str::<Value>(&text).unwrap()["prompts"].clone()
}

/// The team's file is committed and shared. A prompt of the person's own must not land in it.
#[tokio::test]
async fn a_saved_prompt_goes_to_the_file_of_its_scope_and_to_no_other() {
    let root = tempfile::tempdir().unwrap();
    let manager = manager(root.path());
    let files: &dyn BoardFiles = &manager;
    let project = root.path().join("data/test-projects/one");
    fs::create_dir_all(&project).unwrap();
    let team = project.join("kangentic.json");
    let local = project.join("kangentic.local.json");
    fs::write(&team, r#"{ "version": 1 }"#).unwrap();
    fs::write(&local, "{}").unwrap();
    let folder = project.to_str().unwrap();
    let entry = |id: &str| -> BoardPromptEntry {
        serde_json::from_value(json!({ "id": id, "name": "N", "message": "M" })).unwrap()
    };
    let saved = |id: &str| json!([{ "id": id, "name": "N", "message": "M" }]);

    files
        .set_prompts(&[entry("mine")], BoardPromptScope::Personal, folder)
        .unwrap();
    assert_eq!(prompts_of(&local), saved("mine"));
    assert_eq!(prompts_of(&team), Value::Null);

    files
        .set_prompts(&[entry("ours")], BoardPromptScope::Team, folder)
        .unwrap();
    assert_eq!(prompts_of(&team), saved("ours"));
    assert_eq!(prompts_of(&local), saved("mine"));

    let read = files.prompt_entries(folder);
    assert_eq!(read.team, saved("ours"));
    assert_eq!(read.local, saved("mine"));

    // A file that somebody broke is not written over, and the window is told.
    fs::write(&team, "{ not json").unwrap();
    let refused = files.set_prompts(&[entry("late")], BoardPromptScope::Team, folder);
    assert!(refused.is_err());
    assert_eq!(fs::read_to_string(&team).unwrap(), "{ not json");
}
