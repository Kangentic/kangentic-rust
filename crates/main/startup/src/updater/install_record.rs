//! What this computer knows of its installs of updates (`update-install-record.ts` of the desktop app after 0.74.0).
//!
//! It is kept over the restart that an install is: the version that was downloaded last, the version that a start of the
//! app has tried to install already, and what began the last install. Each write is on the disk before the app ends.
//!
//! Electron reads and writes the same file, so the names in it stay. What is in it under another name is written back.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kangentic_config::disk::Disk;
use kangentic_config::outside::SafeWrite;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};

/// Its name in the data folder.
pub const INSTALL_RECORD_FILE: &str = "update-install.json";

/// What began an install.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateTriggerWord {
    /// The app was closed.
    Quit,
    /// "Restart to update" was pressed.
    Restart,
    /// The app was opened.
    Launch,
}

impl UpdateTriggerWord {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Quit => "quit",
            Self::Restart => "restart",
            Self::Launch => "launch",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTrigger {
    pub word: UpdateTriggerWord,
    /// The version that is installed.
    pub version: String,
    /// In milliseconds since 1970.
    pub started_at: serde_json::Number,
    /// The installer's process. It is known only for one that a start of the app began.
    #[serde(
        default,
        deserialize_with = "process",
        skip_serializing_if = "Option::is_none"
    )]
    pub installer_pid: Option<u32>,
}

/// What is no process counts as not there, and the rest of the trigger stays.
fn process<'de, D: Deserializer<'de>>(from: D) -> Result<Option<u32>, D::Error> {
    let value = Value::deserialize(from)?;
    Ok(value.as_u64().and_then(|number| u32::try_from(number).ok()))
}

/// In a change, None leaves what is there.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UpdateInstallRecord {
    pub downloaded_version: Option<String>,
    /// It is never tried a second time.
    pub tried_at_launch: Option<String>,
    pub trigger: Option<UpdateTrigger>,
}

/// Keeps what changes in the record.
pub trait InstallRecord {
    /// False when it did not reach the disk, which has been reported by then.
    fn patch(&self, change: &UpdateInstallRecord) -> bool;
}

/// The file in the app's data folder.
pub struct InstallRecordFile {
    path: PathBuf,
    disk: Arc<dyn Disk>,
    writer: Arc<dyn SafeWrite>,
}

impl InstallRecordFile {
    #[must_use]
    pub fn new(data: &Path, disk: Arc<dyn Disk>, writer: Arc<dyn SafeWrite>) -> Self {
        Self {
            path: data.join(INSTALL_RECORD_FILE),
            disk,
            writer,
        }
    }

    /// There is none before the first download, and half a file only costs an install at the next start.
    fn members(&self) -> Map<String, Value> {
        let content = self.disk.read(&self.path).unwrap_or_default();
        serde_json::from_slice(&content).unwrap_or_default()
    }

    /// `readUpdateInstallRecord()`. Without a file that can be read it is empty, and then no start installs anything.
    #[must_use]
    pub fn read(&self) -> UpdateInstallRecord {
        let members = self.members();
        let text = |name| members.get(name)?.as_str().map(str::to_owned);
        let trigger = members.get("trigger");
        UpdateInstallRecord {
            downloaded_version: text("downloadedVersion"),
            tried_at_launch: text("triedAtLaunch"),
            trigger: trigger.and_then(|trigger| UpdateTrigger::deserialize(trigger).ok()),
        }
    }

    /// `updateTriggerFor(runningVersion)`. None when nothing here began that install.
    #[must_use]
    pub fn trigger_for(&self, running_version: &str) -> Option<UpdateTriggerWord> {
        let trigger = self.read().trigger?;
        (trigger.version == running_version).then_some(trigger.word)
    }
}

impl InstallRecord for InstallRecordFile {
    fn patch(&self, change: &UpdateInstallRecord) -> bool {
        let mut members = self.members();
        let mut put = |name: &str, value: Option<Value>| {
            if let Some(value) = value {
                members.insert(name.to_owned(), value);
            }
        };
        let UpdateInstallRecord {
            downloaded_version,
            tried_at_launch,
            trigger,
        } = change;
        put(
            "downloadedVersion",
            downloaded_version.clone().map(Value::from),
        );
        put("triedAtLaunch", tried_at_launch.clone().map(Value::from));
        put("trigger", trigger.as_ref().map(|trigger| json!(trigger)));
        self.writer
            .write_json(&self.path, &members.into(), "update_install_record")
    }
}

#[cfg(test)]
mod tests {
    use kangentic_config::config::WriteFailureNotices;
    use kangentic_config::disk::LocalDisk;
    use kangentic_config::outside::{ErrorReports, HandledReport, ReportLevel, ReportTags};
    use kangentic_error_reporting::handled_error_copy::CaughtError;
    use kangentic_port_fixtures::load;

    use super::*;
    use crate::files::{JsonFiles, LocalJsonDisk};

    struct Nobody;

    impl ErrorReports for Nobody {
        fn report(&self, _: &'static str, _: &CaughtError, _: ReportTags, _: ReportLevel) {}

        fn send(&self, _: HandledReport) {}
    }

    fn record(data: &Path) -> InstallRecordFile {
        let notices = Arc::new(WriteFailureNotices::new(Arc::new(Nobody)));
        let writer = JsonFiles::new(Arc::new(LocalJsonDisk), notices);
        InstallRecordFile::new(data, Arc::new(LocalDisk), Arc::new(writer))
    }

    fn change(value: &Value) -> UpdateInstallRecord {
        let text = |name: &str| value[name].as_str().map(str::to_owned);
        UpdateInstallRecord {
            downloaded_version: text("downloadedVersion"),
            tried_at_launch: text("triedAtLaunch"),
            trigger: serde_json::from_value(value["trigger"].clone()).ok(),
        }
    }

    fn told(record: &UpdateInstallRecord) -> Value {
        let mut told = Map::new();
        for (name, value) in [
            ("downloadedVersion", json!(record.downloaded_version)),
            ("triedAtLaunch", json!(record.tried_at_launch)),
            ("trigger", json!(record.trigger)),
        ] {
            if !value.is_null() {
                told.insert(name.to_owned(), value);
            }
        }
        told.into()
    }

    #[test]
    fn reads_and_changes_the_file_as_the_desktop_app() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "newer/update-install-record") {
            let folder = tempfile::tempdir().unwrap();
            let (content, asked, running): (Option<String>, Value, String) =
                (case.argument(0), case.argument(1), case.argument(2));
            let file = folder.path().join(INSTALL_RECORD_FILE);
            if let Some(content) = content {
                std::fs::write(&file, content).unwrap();
            }
            let record = record(folder.path());
            let trigger = |record: &InstallRecordFile| {
                record
                    .trigger_for(&running)
                    .map_or("unknown", UpdateTriggerWord::as_str)
            };
            let before = (told(&record.read()), trigger(&record));
            let is_written = record.patch(&change(&asked));
            let after = (told(&record.read()), trigger(&record));
            case.assert_returns(&json!([before, is_written, after]));
        }
    }

    #[test]
    fn a_report_has_the_word_that_is_in_the_file() {
        for word in [
            UpdateTriggerWord::Quit,
            UpdateTriggerWord::Restart,
            UpdateTriggerWord::Launch,
        ] {
            assert_eq!(json!(word), word.as_str());
        }
    }

    /// A newer version of the app can keep more in it, and this one may not lose that.
    #[test]
    fn what_another_version_keeps_in_the_file_stays() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join(INSTALL_RECORD_FILE);
        std::fs::write(&file, r#"{"later":{"a":1},"downloadedVersion":"1.0.0"}"#).unwrap();
        assert!(record(folder.path()).patch(&UpdateInstallRecord {
            downloaded_version: Some("1.1.0".to_owned()),
            ..UpdateInstallRecord::default()
        }));
        let kept: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(
            kept,
            json!({ "later": { "a": 1 }, "downloadedVersion": "1.1.0" })
        );
    }

    /// A start installs nothing when its try was not written down, or it would try at each start.
    #[test]
    fn a_change_that_does_not_reach_the_disk_is_told() {
        let folder = tempfile::tempdir().unwrap();
        let in_the_way = folder.path().join("file");
        std::fs::write(&in_the_way, "").unwrap();
        let record = record(&in_the_way);
        assert!(!record.patch(&UpdateInstallRecord::default()));
        assert_eq!(record.read(), UpdateInstallRecord::default());
    }
}
