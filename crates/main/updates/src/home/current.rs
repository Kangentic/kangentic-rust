//! Keeps a path that stays right when the version that runs is deleted.
//!
//! Some agents keep the path of the app's hook program in a file of the project, and read it again at a later start. A version in the
//! home folder goes two updates later. So its paths go through the link `current`, which leads to the version that runs, or to the
//! folder of the package once that is the one that runs.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports, ReportLevel,
};

use kangentic_shared_domain::missing_file::is_not_found;

use super::version_of;
use crate::fault::Fault;

/// The link, beside the versions. The Electron app has the same.
const CURRENT: &str = "current";

/// Points the link at the folder of `program`, and answers the folder to name to agents. `None` is the program's own: for a package,
/// whose place never changes, and for a version whose link cannot be made.
///
/// It runs before a path of the app is written anywhere.
#[must_use]
pub fn follow(root: &Path, program: &Path, reports: Arc<dyn ErrorReports>) -> Option<PathBuf> {
    let version = version_of(program, root).map(|version| root.join(version));
    let folder = match &version {
        Some(folder) => folder,
        // Nobody has updated into the home folder, and no file names the link.
        None if !root.exists() => return None,
        None => program.parent()?,
    };
    let link = root.join(CURRENT);
    match lead(&link, folder) {
        Ok(()) => version.map(|_| link),
        Err(error) => {
            // The path of this version works until it is deleted.
            let details = ChokepointDetails {
                tags: [("stage".to_owned(), "link_current".to_owned())].into(),
                level: ReportLevel::Warning,
                ..ChokepointDetails::default()
            };
            let fault = Fault::of_system("Cannot link to this version", &error);
            ChokepointReporter::new("updater_home_install", reports)
                .report(&fault.caught(), details);
            None
        }
    }
}

/// In one rename, so that a hook that starts meanwhile finds the old folder or the new one.
fn lead(link: &Path, folder: &Path) -> io::Result<()> {
    if std::fs::read_link(link).is_ok_and(|now| now == folder) {
        return Ok(());
    }
    let part = link.with_file_name(format!("{CURRENT}.tmp.{}", std::process::id()));
    match std::fs::remove_file(&part) {
        Err(error) if !is_not_found(&error) => return Err(error),
        _ => {}
    }
    make(&part, folder)?;
    std::fs::rename(part, link)
}

#[cfg(unix)]
fn make(link: &Path, folder: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(folder, link)
}

/// No version lies in the home folder there.
#[cfg(not(unix))]
fn make(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Mutex;

    use kangentic_analytics::analytics::caught::Caught;
    use kangentic_analytics::analytics::handled_report::ReportDetails;

    use super::*;

    #[derive(Default)]
    struct Reports(Mutex<Vec<String>>);

    impl ErrorReports for Reports {
        fn report_handled_error(&self, _: &Caught, details: ReportDetails) -> bool {
            assert_eq!(details.level, ReportLevel::Warning);
            let stage = details.tags["stage"].clone();
            self.0.lock().unwrap().push(stage);
            true
        }

        fn is_shutting_down(&self) -> bool {
            false
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_path_of_a_version_leads_to_the_next_one_and_back_to_the_package() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("versions");
        let package = folder.path().join("lib").join("App").join("app");
        let follow = |program: &Path| super::follow(&root, program, Arc::new(Reports::default()));
        assert_eq!(follow(&package), None);
        assert!(!root.exists(), "somebody without an update gets no folder");

        let beside = |folder: &Path| fs::read_to_string(folder.join("agent-hook")).unwrap();
        for version in ["1.1.0", "1.2.0"] {
            fs::create_dir_all(root.join(version)).unwrap();
            fs::write(root.join(version).join("agent-hook"), version).unwrap();
        }
        fs::create_dir_all(package.parent().unwrap()).unwrap();
        fs::write(package.with_file_name("agent-hook"), "package").unwrap();
        let named = follow(&root.join("1.1.0").join("app")).unwrap();
        assert_eq!(named, root.join("current"));
        assert_eq!(beside(&named), "1.1.0");
        // Twice, because most starts change nothing.
        for _ in 0..2 {
            let again = follow(&root.join("1.2.0").join("app"));
            assert_eq!(again.as_ref(), Some(&named));
            assert_eq!(beside(&named), "1.2.0");
        }
        assert_eq!(follow(&package), None, "its own place never changes");
        assert_eq!(beside(&named), "package");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 3, "no part is left");
    }

    /// A folder of somebody is in the way, and Windows makes no such link at all.
    #[test]
    fn a_link_that_cannot_be_made_is_told_and_the_version_names_itself() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        fs::create_dir_all(root.join("1.1.0")).unwrap();
        // A folder of somebody, which a link cannot take the place of.
        fs::create_dir_all(root.join("current").join("inside")).unwrap();
        let reports = Arc::new(Reports::default());
        let program = root.join("1.1.0").join("app");
        assert_eq!(follow(root, &program, reports.clone()), None);
        assert_eq!(*reports.0.lock().unwrap(), ["link_current"]);
        assert!(root.join("current").join("inside").exists());
    }
}
