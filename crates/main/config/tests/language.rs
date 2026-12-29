//! One reason has two readers: the board shows it in the language of the app, and the log keeps it in English. The
//! language is one for the whole process, so this test has a program of its own.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::error::Error;
use std::fmt::{Debug, Write as _};
use std::path::Path;
use std::sync::{Arc, Mutex};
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
use kangentic_i18n::{Locale, set_language};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use tokio::runtime::Handle;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// The rest of the app: nothing fails, nothing is watched, and no project is on a host.
struct Silent;

impl ErrorReports for Silent {
    fn report(&self, _: &'static str, _: &CaughtError, _: ReportTags, _: ReportLevel) {}
    fn send(&self, _: HandledReport) {}
}

impl FailureLog for Silent {
    fn report(&self, _: &(dyn Error + 'static), _: &'static str) {}
    fn degraded(&self, _: &(dyn Error + 'static), _: SoftAccess) {}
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

/// The lines of the log.
#[derive(Clone, Default)]
struct LogLines(Arc<Mutex<String>>);

impl Visit for LogLines {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        if field.name() == "message" {
            writeln!(self.0.lock().unwrap(), "{value:?}").unwrap();
        }
    }
}

impl Subscriber for LogLines {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }
    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn event(&self, event: &Event<'_>) {
        event.record(&mut self.clone());
    }
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
}

#[tokio::test]
async fn the_board_shows_a_reason_in_german_and_the_log_keeps_it_in_english() {
    let folder = tempfile::tempdir().unwrap();
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let paths = AppPaths::new(&LaunchEnvironment {
        data_dir: Some(text(&folder.path().join("data"))),
        app_data: Some(text(&folder.path().join("settings"))),
        home: text(folder.path()),
        ..LaunchEnvironment::default()
    })
    .unwrap();
    let project = paths.config_dir().join("test-projects").join("one");
    std::fs::create_dir_all(&project).unwrap();
    let newer = r#"{ "version": 99, "columns": [{ "id": "a", "name": "To Do", "role": "todo" }] }"#;
    std::fs::write(project.join("kangentic.json"), newer).unwrap();
    let board_files = BoardConfigManager::new(BoardConfigOutside {
        databases: Arc::new(Databases::new(
            paths,
            Arc::new(LocalDisk),
            Arc::new(SystemStamps),
            ProjectAccess::Owner,
        )),
        disk: Arc::new(LocalDisk),
        log: Arc::new(Silent),
        reports: Arc::new(Silent),
        hosts: Arc::new(Silent),
        watcher: Arc::new(Silent),
        priority_levels: None,
        unique_name: Arc::new(|base: &str, _: &[String]| base.to_owned()),
        host_name: "computer".to_owned(),
        user_name: "dev".to_owned(),
        is_ephemeral: false,
        runtime: Handle::current(),
    });
    kangentic_port_fixtures::keep_every_line();
    let log = LogLines::default();
    let _logging = tracing::subscriber::set_default(log.clone());
    set_language(Locale::De);

    let shown = board_files.apply_config("one", &project).unwrap().warnings;
    let refused = board_files.set_stop_script(&project, Some("stop"));

    let english = "was saved by a newer version of Kangentic";
    assert!(
        shown
            .iter()
            .any(|line| line.contains("mit einer neueren Version von Kangentic")),
        "{shown:?}"
    );
    assert!(refused.unwrap_err().to_string().contains(english));
    let log = log.0.lock().unwrap();
    assert!(log.contains("refused: kangentic.json"), "{log}");
    assert!(log.contains(english), "{log}");
    assert!(!log.contains("neueren Version"), "{log}");
}
