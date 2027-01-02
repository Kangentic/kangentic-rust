//! What a tool saves of a project, in the real files: the prompts of the board's menu, the label
//! colors, and what a deleted column leaves behind.

use std::cell::RefCell;
use std::error::Error;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use indexmap::IndexMap;
use kangentic_agent_core::project_context::{AppFiles, AppTools, SavedFiles};
use kangentic_agent_mcp_http::request::project_resolver::ToolApp;
use kangentic_config::config::{
    AppPaths, BoardConfigManager, BoardConfigOutside, ConfigManager, FileWatching, HostTeamFile,
    HostTeamFiles, HostTeamRead, HostTeamWrite, LaunchEnvironment, SettingsOutside, Values,
    WriteFailureNotices,
};
use kangentic_config::databases::{Databases, ProjectAccess};
use kangentic_config::disk::LocalDisk;
use kangentic_config::outside::{
    ErrorReports, HandledReport, Later, OpenReads, ReportLevel, ReportTags, SafeWrite,
};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{FailureLog, ProjectGroupRepository, ProjectRoots, SoftAccess};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::board::profile_references::DeletedColumn;
use kangentic_shared_types::{
    BoardPromptChange, BoardPromptInput, BoardPromptScope, ProjectGroupCreateInput,
};
use serde_json::{Value, json};
use tokio::runtime::Handle;

use super::bench::Log;
use super::threads::contexts_of;
use super::world::World;

/// The rest of the app: the files are written and read as they are, and nothing else happens.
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

impl SafeWrite for Plain {
    fn write_json(&self, path: &Path, value: &Value, _: &'static str) -> bool {
        let folder = path.parent().expect("a folder");
        std::fs::create_dir_all(folder).expect("a folder");
        std::fs::write(path, value.to_string()).expect("a file");
        true
    }
}

impl OpenReads for Plain {
    fn read_tracked(&self, path: &Path) -> Later<io::Result<Vec<u8>>> {
        let content = std::fs::read(path);
        Box::pin(async move { content })
    }
    fn is_rename_blocked(&self, _: &Path) -> bool {
        false
    }
    fn blocking_rename(&self, _: &Path) -> Option<Later<()>> {
        None
    }
}

struct Setup {
    files: AppFiles,
    /// What the windows were told.
    told: Rc<RefCell<Vec<String>>>,
    paths: AppPaths,
    project: PathBuf,
    _root: tempfile::TempDir,
}

fn setup() -> Setup {
    let root = tempfile::tempdir().expect("a folder");
    let text = |name: &str| root.path().join(name).to_string_lossy().into_owned();
    let paths = AppPaths::new(&LaunchEnvironment {
        data_dir: Some(text("data")),
        app_data: Some(text("settings")),
        ..LaunchEnvironment::default()
    })
    .expect("folders of their own");
    let project = paths.config_dir().join("test-projects").join("one");
    std::fs::create_dir_all(&project).expect("a project");
    std::fs::create_dir_all(paths.projects_dir()).expect("a folder");
    let databases = Databases::new(
        paths.clone(),
        Arc::new(LocalDisk),
        Arc::new(SystemStamps),
        ProjectAccess::Owner,
    );
    let settings = ConfigManager::new(
        paths.clone(),
        SettingsOutside {
            disk: Arc::new(LocalDisk),
            writer: Arc::new(Plain),
            open_reads: Arc::new(Plain),
            notices: Arc::new(WriteFailureNotices::new(Arc::new(Plain))),
            now: Arc::new(Instant::now),
            timer: Arc::new(|_, _| {}),
            platform: if cfg!(windows) { "win32" } else { "linux" },
            runtime: Handle::current(),
        },
    );
    let boards = BoardConfigManager::new(BoardConfigOutside {
        databases: Arc::new(databases),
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
    let told: Rc<RefCell<Vec<String>>> = Rc::default();
    let windows = told.clone();
    let files = AppFiles {
        settings,
        boards,
        prompt_windows: Rc::new(move |path: &str| windows.borrow_mut().push(path.to_owned())),
    };
    Setup {
        files,
        told,
        paths,
        project,
        _root: root,
    }
}

fn read(file: &Path) -> Value {
    let content = std::fs::read(file).expect("a file");
    serde_json::from_slice(&content).expect("JSON")
}

/// What is written on another thread is there soon.
async fn until(file: &Path, holds: impl Fn(&Value) -> bool) {
    let written = async {
        loop {
            let content = std::fs::read(file).unwrap_or_default();
            if serde_json::from_slice(&content).is_ok_and(|content| holds(&content)) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let written = tokio::time::timeout(Duration::from_secs(30), written).await;
    written.expect("the file is written");
}

fn create(id: &str, name: &str, scope: BoardPromptScope) -> BoardPromptChange {
    BoardPromptChange::Create {
        prompt: BoardPromptInput {
            id: id.to_owned(),
            name: name.to_owned(),
            body: format!("Do {name}."),
            icon: "sparkles".to_owned(),
        },
        scope,
        position: None,
    }
}

fn ids(file: &Path) -> Vec<String> {
    let prompts = read(file);
    let prompts = prompts["prompts"].as_array().cloned().unwrap_or_default();
    let ids = prompts.iter().filter_map(|prompt| prompt["id"].as_str());
    ids.map(str::to_owned).collect()
}

#[tokio::test]
async fn a_prompt_goes_to_the_file_of_its_scope_and_the_windows_are_told() {
    let setup = setup();
    let project = setup.project.to_string_lossy().into_owned();
    let team = setup.project.join("kangentic.json");
    let local = setup.project.join("kangentic.local.json");
    for (id, scope) in [
        ("for-all", BoardPromptScope::Team),
        ("for-me", BoardPromptScope::Personal),
    ] {
        let change = create(id, id, scope);
        setup
            .files
            .change_prompts(&project, &change)
            .expect("saved");
    }
    assert_eq!(ids(&team), ["for-all"]);
    assert_eq!(ids(&local), ["for-me"]);
    let kept = setup.files.prompts(&project);
    assert_eq!(json!(kept.team)[0]["id"], "for-all");
    assert_eq!(json!(kept.local)[0]["id"], "for-me");
    assert_eq!(*setup.told.borrow(), [project.clone(), project]);
}

#[tokio::test]
async fn prompts_of_an_older_settings_file_move_to_the_board_file_of_this_computer() {
    let setup = setup();
    let project = setup.project.to_string_lossy().into_owned();
    let settings = setup.project.join(".kangentic/config.json");
    let older = json!({ "custom": [{ "id": "old", "name": "Old", "body": "Do it." }] });
    let content = json!({ "theme": "light", "boardPrompts": older });
    std::fs::create_dir_all(setup.project.join(".kangentic")).expect("a folder");
    std::fs::write(&settings, content.to_string()).expect("a file");

    let change = create("new", "New", BoardPromptScope::Personal);
    setup
        .files
        .change_prompts(&project, &change)
        .expect("saved");

    let local = setup.project.join("kangentic.local.json");
    assert_eq!(ids(&local), ["old", "new"]);
    until(&settings, |content| content.get("boardPrompts").is_none()).await;
    assert_eq!(read(&settings)["theme"], "light");
}

#[tokio::test]
async fn label_colors_are_kept_in_the_settings_of_the_app() {
    let setup = setup();
    let colors = IndexMap::from([("bug".to_owned(), "#ff0000".to_owned())]);
    setup.files.save_label_colors(&colors);
    until(&setup.paths.config_file(), |content| {
        content["backlog"]["labelColors"] == json!({ "bug": "#ff0000" })
    })
    .await;
}

#[tokio::test]
async fn a_deleted_column_leaves_the_profiles_and_the_board_file_of_this_computer() {
    let setup = setup();
    let project = setup.project.to_string_lossy().into_owned();
    let profile = json!({
        "name": "Careful",
        "columns": { "gone": {}, "kept": { "planExitTarget": "Review" } },
    });
    let profile: Values = profile.as_object().expect("a profile").clone();
    let saved = setup.files.set_board_profiles(vec![profile], &project);
    saved.expect("saved");

    let gone = DeletedColumn {
        id: "gone".to_owned(),
        name: "Review".to_owned(),
        board_column_ids: ["gone", "kept"].map(str::to_owned).into(),
    };
    let pruned = setup.files.prune_deleted_column(&gone, &project);
    assert_eq!(pruned.taken_out.removed_entries, 1);
    assert_eq!(pruned.taken_out.cleared_plan_exit_targets, 1);
    assert!(pruned.before[0]["columns"].get("gone").is_some());
    assert_eq!(pruned.after[0]["columns"], json!({ "kept": {} }));

    let local = setup.project.join("kangentic.local.json");
    let columns = json!({
        "version": 1,
        "columns": [{ "id": "gone", "name": "A" }, { "id": "kept", "name": "B" }],
    });
    std::fs::write(&local, columns.to_string()).expect("a file");
    setup.files.remove_local_column("p1", &project, "gone");
    assert_eq!(
        read(&local)["columns"],
        json!([{ "id": "kept", "name": "B" }])
    );
}

#[tokio::test]
async fn a_board_file_that_cannot_be_written_over_stays_as_it_is() {
    let newer = r#"{ "version": 99, "columns": [] }"#;
    for content in [newer, "not JSON"] {
        let setup = setup();
        let project = setup.project.to_string_lossy().into_owned();
        let team = setup.project.join("kangentic.json");
        std::fs::write(&team, content).expect("a file");
        let change = create("for-all", "All", BoardPromptScope::Team);
        let saved = setup.files.change_prompts(&project, &change);
        assert!(saved.is_err(), "{content}");
        assert_eq!(std::fs::read_to_string(&team).expect("the file"), content);
        assert!(setup.told.borrow().is_empty());
    }
}

impl ProjectRoots for Plain {
    fn remember(&self, _: &[&str]) {}
}

#[tokio::test]
async fn a_tool_reads_the_settings_and_the_search_model_as_they_are_at_the_time() {
    let Setup { files, .. } = setup();
    let projects = World::new(&json!({}), Log::default());
    let (contexts, _work, _root) = contexts_of(Arc::new(projects));
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&asked);
    let tools = AppTools {
        contexts,
        settings: files.settings.clone(),
        boards: files.boards.clone(),
        roots: Arc::new(Plain),
        failure_log: Arc::new(Plain),
        embedder: Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            None
        }),
    };
    let colors = || json!(tools.config().expect("settings"))["backlog"]["labelColors"].clone();
    let red = json!({ "bug": "#ff0000" });
    assert_ne!(colors(), red);

    files.save_label_colors(&IndexMap::from([("bug".to_owned(), "#ff0000".to_owned())]));

    let changed = async {
        while colors() != red {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let changed = tokio::time::timeout(Duration::from_secs(30), changed).await;
    changed.expect("the saved colors");
    assert!(tools.embedder().is_none() && tools.embedder().is_none());
    assert_eq!(asked.load(Ordering::SeqCst), 2);
}

/// An agent asks about every project there is, and most of them are closed.
#[tokio::test]
async fn a_tool_reads_the_groups_and_the_boards_of_a_closed_project() {
    let Setup { files, .. } = setup();
    let projects = World::new(&json!({}), Log::default());
    let (contexts, _work, _root) = contexts_of(Arc::new(projects));
    let databases = Arc::clone(&contexts.databases);
    let tools = AppTools {
        contexts,
        settings: files.settings.clone(),
        boards: files.boards.clone(),
        roots: Arc::new(Plain),
        failure_log: Arc::new(Plain),
        embedder: Arc::new(|| None),
    };
    let names = |project: &str| {
        let boards = tools.named_boards(project).expect("the boards");
        boards
            .into_iter()
            .map(|board| board.name)
            .collect::<Vec<_>>()
    };
    let second = "INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('b', 'Bugfix', 1, 0, 't')";
    let database = databases.project("p1").expect("a database");
    database.execute_batch(second).expect("a second board");
    drop(database);
    assert_eq!(names("p1"), ["Default", "Bugfix"]);
    databases.close_project("p1");
    assert_eq!(names("p1"), ["Default", "Bugfix"]);
    assert!(databases.open_project("p1").is_none());
    assert!(names("without-a-file").is_empty());

    assert!(tools.groups().expect("no group").is_empty());
    let global = databases.global_when_needed();
    let group = ProjectGroupCreateInput {
        name: "Client work".to_owned(),
    };
    let groups = ProjectGroupRepository::new(&global, &SystemStamps);
    groups.create(&group).expect("a group");
    let groups = tools.groups().expect("the group");
    assert_eq!(groups[0].name, "Client work");
}
