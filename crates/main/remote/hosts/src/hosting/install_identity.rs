//! `src/main/remote/install-identity.ts`: the id that tells a host which installation of the app it talks to.

use kangentic_agent_common::Platform;
use kangentic_shared_domain::js::trim;

use crate::disk::Disk;
use crate::error::HostError;
use crate::report::{ReportSource, Reporter};

const FILE_NAME: &str = "remote-install-id";

/// The id kept in the app's data folder. `new_id` makes one when there is none, or when the file holds
/// something else. An id that cannot be kept lasts for this run.
pub fn read_install_id(
    disk: &dyn Disk,
    platform: Platform,
    config_directory: &str,
    new_id: impl FnOnce() -> String,
    reporter: &dyn Reporter,
    log: impl FnOnce(&str),
) -> String {
    let file = platform.join(&[config_directory, FILE_NAME]);
    if let Ok(text) = disk.read_text(&file) {
        let existing = trim(&text);
        if is_install_id(existing) {
            return existing.to_owned();
        }
    }
    let created = new_id();
    let kept = disk
        .create_directories(config_directory)
        .map_err(|error| HostError::file(&error, "mkdir", config_directory))
        .and_then(|()| {
            disk.write_with_mode(&file, created.as_bytes(), 0o600)
                .map_err(|error| HostError::file(&error, "open", &file))
        });
    if let Err(error) = kept {
        reporter.report(ReportSource::Host, &error, "install_identity_write", None);
        log(&format!(
            "[remote] could not keep the installation id ({error}); it lasts for this run only"
        ));
    }
    created
}

/// `/^[0-9a-f-]{36}$/`
fn is_install_id(text: &str) -> bool {
    text.len() == 36
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f' | b'-'))
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    use super::*;
    use crate::disk::MemoryDisk;
    use kangentic_port_fixtures::load;

    struct Told(std::sync::Mutex<Vec<String>>);

    impl Reporter for Told {
        fn report(
            &self,
            source: ReportSource,
            _: &HostError,
            stage: &str,
            ran_for: Option<kangentic_analytics::analytics::handled_report::RanForBucket>,
        ) -> bool {
            assert_eq!(ran_for, None);
            crate::lock(&self.0).push(format!("{} {stage}", source.as_str()));
            true
        }
    }

    #[test]
    fn keeps_one_id() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "read-install-id") {
            let disk = MemoryDisk::new(case.files());
            let directory: String = case.argument(0);
            let (made, lines, told) = (
                Cell::new(0),
                RefCell::new(Vec::new()),
                Told(Vec::new().into()),
            );
            let read = || {
                let new_id = || {
                    made.set(made.get() + 1);
                    format!("00000000-0000-4000-8000-{:012}", made.get())
                };
                let log = |line: &str| lines.borrow_mut().push(line.to_owned());
                read_install_id(&disk, Platform::Linux, &directory, new_id, &told, log)
            };
            let ids = [read(), read()];
            case.assert_files(&disk.left());
            assert_eq!(
                made.get() > 0,
                disk.mode_of("/data/app/remote-install-id") == Some(0o600)
            );
            case.assert_returns(&(&ids[0], &ids[1], lines.borrow().clone()));
            assert!(crate::lock(&told.0).is_empty());
        }
    }

    /// The case is the original's own test, "still returns a UUID and says so through log".
    #[test]
    fn an_id_it_cannot_keep_lasts_for_the_run() {
        let disk = MemoryDisk::new(&BTreeMap::new());
        disk.refuse_to_write("/data/app/remote-install-id");
        let (told, lines) = (Told(Vec::new().into()), RefCell::new(Vec::new()));
        let log = |line: &str| lines.borrow_mut().push(line.to_owned());
        let id = read_install_id(
            &disk,
            Platform::Linux,
            "/data/app",
            || "new".to_owned(),
            &told,
            log,
        );
        assert_eq!(id, "new");
        assert_eq!(
            *crate::lock(&told.0),
            ["remote_host install_identity_write"]
        );
        let lines = lines.into_inner();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].starts_with(
            "[remote] could not keep the installation id (EACCES: permission denied, open"
        ));
        assert!(lines[0].ends_with("); it lasts for this run only"));
    }
}
