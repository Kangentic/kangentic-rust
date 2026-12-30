//! What the handlers read and write on the real disk, in a folder of their own: the settings and the files of a message
//! to an agent.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;

use kangentic_agent_common::files::SystemFiles;
use kangentic_config::config::{
    AppPaths, ConfigManager, LaunchEnvironment, SettingsOutside, Values, WriteFailureNotices,
    atomic_write_json, platform_name,
};
use kangentic_config::disk::{Disk, LocalDisk};
use kangentic_config::outside::{
    ErrorReports, HandledReport, Later, OpenReads, ReportLevel, ReportTags, SafeWrite,
};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use serde_json::{Value, json};
use tokio::runtime::Handle;

use crate::accounts::AccountSettings;
use crate::browser::{BrowserSettings, CaptureFiles, DiskCaptures};

struct Quiet;

impl ErrorReports for Quiet {
    fn report(&self, _: &'static str, _: &CaughtError, _: ReportTags, _: ReportLevel) {}
    fn send(&self, _: HandledReport) {}
}

impl SafeWrite for Quiet {
    fn write_json(&self, path: &Path, value: &Value, _: &'static str) -> bool {
        LocalDisk.create_folder(path.parent().unwrap()).unwrap();
        atomic_write_json(&LocalDisk, path, value).unwrap();
        true
    }
}

impl OpenReads for Quiet {
    fn read_tracked(&self, path: &Path) -> Later<io::Result<Vec<u8>>> {
        let content = fs::read(path);
        Box::pin(async move { content })
    }

    fn is_rename_blocked(&self, _: &Path) -> bool {
        false
    }

    fn blocking_rename(&self, _: &Path) -> Option<Later<()>> {
        None
    }
}

/// The settings of an app whose folders are all below `root`.
fn settings(root: &Path, runtime: &Handle) -> (ConfigManager, AppPaths) {
    let text = |name: &str| root.join(name).to_string_lossy().into_owned();
    let paths = AppPaths::new(&LaunchEnvironment {
        data_dir: Some(text("data")),
        app_data: Some(text("settings")),
        home: text("home"),
        ..LaunchEnvironment::default()
    })
    .unwrap();
    let outside = SettingsOutside {
        disk: Arc::new(LocalDisk),
        writer: Arc::new(Quiet),
        open_reads: Arc::new(Quiet),
        notices: Arc::new(WriteFailureNotices::new(Arc::new(Quiet))),
        now: Arc::new(std::time::Instant::now),
        timer: Arc::new(|_, _| {}),
        platform: platform_name(),
        runtime: runtime.clone(),
    };
    (ConfigManager::new(paths.clone(), outside), paths)
}

fn values(value: Value) -> Values {
    serde_json::from_value(value).unwrap()
}

/// `saveAccounts` saves `{ agent: { ...config.agent, accounts } }`, so what else is set for the agents stays.
#[test]
fn saving_how_the_accounts_are_used_keeps_the_other_settings_of_the_agents() {
    let root = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread().build().unwrap();
    let (configs, paths) = settings(root.path(), runtime.handle());
    assert!(configs.save(&values(json!({
        "agent": { "cliPaths": { "claude": "/opt/claude" }, "idleTimeoutMinutes": 7 },
    }))));
    assert_eq!(configs.cli_path("claude").as_deref(), Some("/opt/claude"));
    assert_eq!(configs.cli_path("codex"), None);

    let mut next = AccountSettings::accounts(&configs);
    next.auto_switch_at_limit = !next.auto_switch_at_limit;
    configs.save_accounts(&next);
    let saved = AccountSettings::accounts(&configs);
    assert_eq!(saved.auto_switch_at_limit, next.auto_switch_at_limit);
    // This one returns with the file written.
    assert!(configs.save(&Values::new()));

    let file: Value = serde_json::from_slice(&fs::read(paths.config_file()).unwrap()).unwrap();
    assert_eq!(file["agent"]["accounts"], json!(next));
    assert_eq!(
        file["agent"]["cliPaths"],
        json!({ "claude": "/opt/claude" })
    );
    assert_eq!(file["agent"]["idleTimeoutMinutes"], json!(7));
}

/// Somebody can break one of the two by hand. The other still holds.
#[test]
fn a_broken_setting_of_the_accounts_leaves_the_other_one_as_it_is() {
    let root = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread().build().unwrap();
    let (configs, _) = settings(root.path(), runtime.handle());
    let usual = AccountSettings::accounts(&configs);
    assert!(configs.save(&values(json!({
        "agent": { "accounts": {
            "orderMode": 7,
            "autoSwitchAtLimit": !usual.auto_switch_at_limit,
        } },
    }))));
    let read = AccountSettings::accounts(&configs);
    assert_eq!(read.order_mode, usual.order_mode);
    assert_eq!(read.auto_switch_at_limit, !usual.auto_switch_at_limit);
}

#[test]
fn a_project_says_where_its_browser_opens() {
    let root = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread().build().unwrap();
    let (configs, paths) = settings(root.path(), runtime.handle());
    let project = paths.config_dir().join("test-projects").join("one");
    let folder = project.join(".kangentic");
    fs::create_dir_all(&folder).unwrap();
    let file = r#"{ "browser": { "enabled": false, "defaultUrl": "http://localhost:5173" } }"#;
    fs::write(folder.join("config.json"), file).unwrap();

    let browser = configs.of_project(&project.to_string_lossy()).unwrap();
    assert_eq!(browser.enabled, Some(false));
    assert_eq!(
        browser.default_url.as_deref(),
        Some("http://localhost:5173")
    );
    let none = paths.config_dir().join("test-projects").join("two");
    assert!(configs.of_project(&none.to_string_lossy()).is_none());
}

#[tokio::test]
async fn the_files_of_a_message_to_an_agent_reach_the_disk_and_a_failure_is_heard() {
    let root = tempfile::tempdir().unwrap();
    let at = |name: &str| root.path().join(name).to_string_lossy().into_owned();
    let files = DiskCaptures(Arc::new(SystemFiles));
    files.create_folder(&at("session/captures")).await.unwrap();
    let picture = at("session/captures/a.png");
    files.write(&picture, vec![1, 2, 3]).await.unwrap();
    let copy = at("session/captures/b.png");
    files.copy(Path::new(&picture), &copy).await.unwrap();
    assert_eq!(fs::read(&copy).unwrap(), [1, 2, 3]);

    // A file stands where a folder is asked for, and nothing is where one is copied from.
    assert!(files.create_folder(&format!("{picture}/in")).await.is_err());
    assert!(files.write(&at("gone/c.png"), vec![1]).await.is_err());
    let missing = root.path().join("gone.png");
    assert!(files.copy(&missing, &at("d.png")).await.is_err());
    assert!(!root.path().join("d.png").exists());
}
