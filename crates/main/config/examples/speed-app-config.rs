//! The port's half of `node scripts/port-speed.mjs app-config`.
#![expect(clippy::unwrap_used, reason = "a measuring program")]

use std::cell::Cell;
use std::error::Error;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use kangentic_config::config::{
    AppPaths, BoardConfigManager, BoardConfigOutside, ConfigManager, FileWatching, HostTeamFile,
    HostTeamFiles, HostTeamRead, HostTeamWrite, LaunchEnvironment, SettingsOutside, Values,
    WriteFailureNotices, atomic_write_json, platform_name,
};
use kangentic_config::databases::{Databases, ProjectAccess};
use kangentic_config::disk::{Disk, LocalDisk};
use kangentic_config::outside::{
    ErrorReports, HandledReport, Later, OpenReads, ReportLevel, ReportTags, SafeWrite,
};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{FailureLog, SoftAccess};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::js::stringify;
use kangentic_speed_kit::{Counted, Speed};
use serde_json::{Value, json};
use tokio::runtime::Handle;

#[global_allocator]
static COUNTED: Counted = Counted;

/// What the app hands in, in its smallest form: nothing fails, nothing is watched, and no project is on a host.
struct Outside {
    notices: Arc<WriteFailureNotices>,
}

struct Silent;

impl ErrorReports for Silent {
    fn report(&self, _: &'static str, _: &CaughtError, _: ReportTags, _: ReportLevel) {}
    fn send(&self, _: HandledReport) {}
}

impl FailureLog for Silent {
    fn report(&self, _: &(dyn Error + 'static), _: &'static str) {}
    fn degraded(&self, _: &(dyn Error + 'static), _: SoftAccess) {}
}

/// `safeWriteJson` when nothing goes wrong, as `crates/main/core/src/outside.rs` has it.
impl SafeWrite for Outside {
    fn write_json(&self, path: &Path, value: &Value, source: &'static str) -> bool {
        LocalDisk.create_folder(path.parent().unwrap()).unwrap();
        atomic_write_json(&LocalDisk, path, value).unwrap();
        self.notices.worked(source);
        true
    }
}

impl OpenReads for Silent {
    fn read_tracked(&self, path: &Path) -> Later<io::Result<Vec<u8>>> {
        let path = path.to_path_buf();
        Box::pin(async move { tokio::fs::read(path).await })
    }
    fn is_rename_blocked(&self, _: &Path) -> bool {
        false
    }
    fn blocking_rename(&self, _: &Path) -> Option<Later<()>> {
        None
    }
}

impl FileWatching for Silent {
    fn watch(&self, _: &Path, _: Duration, _: Box<dyn Fn() + Send + Sync>) -> Box<dyn Send + Sync> {
        Box::new(())
    }
}

impl HostTeamFiles for Silent {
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

fn settings(paths: &AppPaths, runtime: &Handle) -> ConfigManager {
    let notices = Arc::new(WriteFailureNotices::new(Arc::new(Silent)));
    let outside = SettingsOutside {
        disk: Arc::new(LocalDisk),
        writer: Arc::new(Outside {
            notices: Arc::clone(&notices),
        }),
        open_reads: Arc::new(Silent),
        notices,
        now: Arc::new(std::time::Instant::now),
        timer: Arc::new(|_, _| {}),
        platform: platform_name(),
        runtime: runtime.clone(),
    };
    ConfigManager::new(paths.clone(), outside)
}

fn board_files(paths: &AppPaths, runtime: &Handle) -> BoardConfigManager {
    let databases = Databases::new(
        paths.clone(),
        Arc::new(LocalDisk),
        Arc::new(SystemStamps),
        ProjectAccess::Owner,
    );
    BoardConfigManager::new(BoardConfigOutside {
        databases: Arc::new(databases),
        disk: Arc::new(LocalDisk),
        log: Arc::new(Silent),
        reports: Arc::new(Silent),
        hosts: Arc::new(Silent),
        watcher: Arc::new(Silent),
        priority_levels: None,
        unique_name: Arc::new(|base: &str, _: &[String]| base.to_owned()),
        host_name: "computer".to_owned(),
        user_name: "dev".to_owned(),
        is_ephemeral: true,
        runtime: runtime.clone(),
    })
}

fn members(value: Value) -> Values {
    serde_json::from_value(value).unwrap()
}

fn written(values: &Values) -> String {
    stringify(&Value::Object(values.clone()))
}

/// The file without the mark of who wrote it, which is made of the computer's name.
fn board_file(project: &Path) -> String {
    let text = fs::read_to_string(project.join("kangentic.json")).unwrap();
    let lines = text
        .split('\n')
        .filter(|line| !line.contains("\"_modifiedBy\""));
    lines.collect::<Vec<_>>().join("\n")
}

fn main() {
    let speed = Speed::start();
    let home = std::env::var("PORT_SPEED_HOME").unwrap();
    let data = PathBuf::from(&home).join(format!("port-{}", std::process::id()));
    fs::create_dir_all(&data).unwrap();
    let paths = AppPaths::new(&LaunchEnvironment {
        data_dir: Some(data.to_string_lossy().into_owned()),
        app_data: Some(home.clone()),
        home,
        ..LaunchEnvironment::default()
    })
    .unwrap();
    let project = paths.config_dir().join("test-projects").join("one");
    let place = |name: &str, file: PathBuf| {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::copy(speed.folder().join(name), file).unwrap();
    };
    place("config.json", paths.config_file());
    place(
        "project.json",
        project.join(".kangentic").join("config.json"),
    );
    for name in ["kangentic.json", "kangentic.local.json"] {
        place(name, project.join(name));
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let handle = runtime.handle();

    speed.case_from(
        "load the settings",
        || settings(&paths, handle),
        |manager| manager.load(),
        |values| written(values),
    );
    let manager = settings(&paths, handle);
    // The first call reads the files, and the kit sizes its groups by the first call it sees.
    let _ = manager.effective_config(Some(&project));
    speed.case(
        "the settings that hold without a project",
        || manager.effective_config(None),
        |values| written(values),
    );
    speed.case(
        "the settings that hold in a project",
        || manager.effective_config(Some(&project)),
        |values| written(values),
    );
    let saves = Cell::new(0);
    speed.case_from(
        "save one setting",
        || {
            saves.set(saves.get() + 1);
            members(json!({ "theme": if saves.get() % 2 == 1 { "light" } else { "night" } }))
        },
        |change| manager.save(&change),
        |saved| {
            format!(
                "{saved} {}",
                fs::read_to_string(paths.config_file()).unwrap()
            )
        },
    );

    let board = board_files(&paths, handle);
    speed.case(
        "read kangentic.json for its base branch",
        || board.default_base_branch_for_path(&project),
        |branch| branch.clone().unwrap(),
    );
    speed.case(
        "read kangentic.json for its profiles",
        || board.board_profiles(Some(&project)),
        |profiles| stringify(&json!(profiles)),
    );
    let file: Value = serde_json::from_str(&speed.read("kangentic.json")).unwrap();
    let profiles: Vec<Values> = serde_json::from_value(file["profiles"].clone()).unwrap();
    let writes = Cell::new(0);
    speed.case_from(
        "write kangentic.json with other profiles",
        || {
            writes.set(writes.get() + 1);
            if writes.get() % 2 == 1 {
                profiles[1..].to_vec()
            } else {
                profiles.clone()
            }
        },
        |chosen| board.set_board_profiles(chosen, Some(&project)).unwrap(),
        |()| board_file(&project),
    );
    drop(runtime);
    // Whatever stays goes with the whole home at the end of the measurement.
    let _ = fs::remove_dir_all(&data);
}
