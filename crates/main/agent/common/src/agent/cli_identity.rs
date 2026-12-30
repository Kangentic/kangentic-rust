//! `cli-identity.ts`: whether a CLI's file is still the one detection found. An update replaces it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::files::{FileIdentity, Files, is_link_loop, is_not_a_directory, is_not_found};
use crate::lock;

/// `CliIdentitySinceDetection`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliIdentitySinceDetection {
    Same,
    Changed,
    /// Detection never found it, or the disk does not say.
    Unknown,
}

/// The files detection found. Every detector of the app shares one of these. The calls read the disk, so
/// they block.
pub struct CliIdentities {
    files: Arc<dyn Files>,
    detected: Mutex<HashMap<String, FileIdentity>>,
}

impl CliIdentities {
    #[must_use]
    pub fn new(files: Arc<dyn Files>) -> Self {
        Self {
            files,
            detected: Mutex::default(),
        }
    }

    /// `recordDetectedCliIdentity(cliPath)`
    pub fn record(&self, cli_path: &str) -> Option<FileIdentity> {
        let identity = self.files.identity(cli_path).ok();
        let mut detected = lock(&self.detected);
        match &identity {
            Some(identity) => detected.insert(cli_path.to_owned(), identity.clone()),
            None => detected.remove(cli_path),
        };
        identity
    }

    /// `cliIdentitySinceDetection(cliPath)`
    #[must_use]
    pub fn since_detection(&self, cli_path: &str) -> CliIdentitySinceDetection {
        let detected = lock(&self.detected).get(cli_path).cloned();
        self.compare(cli_path, detected.as_ref())
    }

    /// `compareCliIdentity(cliPath, detected)`
    #[must_use]
    pub fn compare(
        &self,
        cli_path: &str,
        detected: Option<&FileIdentity>,
    ) -> CliIdentitySinceDetection {
        let Some(detected) = detected else {
            return CliIdentitySinceDetection::Unknown;
        };
        match self.files.identity(cli_path) {
            Ok(current) if current == *detected => CliIdentitySinceDetection::Same,
            Err(error)
                if !(is_not_found(&error)
                    || is_not_a_directory(&error)
                    || is_link_loop(&error)) =>
            {
                CliIdentitySinceDetection::Unknown
            }
            _ => CliIdentitySinceDetection::Changed,
        }
    }
}

/// The cases of `tests/unit/cli-identity.test.ts`, on the real disk.
#[cfg(test)]
mod tests {
    use super::CliIdentitySinceDetection::{Changed, Same, Unknown};
    use super::*;
    use crate::files::SystemFiles;
    use std::fs;
    use std::time::{Duration, SystemTime};
    use tempfile::TempDir;

    fn a_cli() -> (TempDir, String, CliIdentities) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("claude");
        fs::write(&path, "#!/bin/sh\necho 2.1.319\n").unwrap();
        let path = path.to_str().unwrap().to_owned();
        (folder, path, CliIdentities::new(Arc::new(SystemFiles)))
    }

    #[test]
    fn reads_the_same_file_as_same_and_one_never_found_as_unknown() {
        let (_folder, path, identities) = a_cli();
        assert_eq!(identities.since_detection(&path), Unknown);
        let identity = identities.record(&path).unwrap();
        assert!(identity.device > 0 && identity.inode > 0);
        assert_eq!(identities.since_detection(&path), Same);
    }

    #[test]
    fn sees_a_file_that_was_replaced_rewritten_touched_or_removed() {
        let (folder, path, identities) = a_cli();
        identities.record(&path);
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        let new = folder.path().join("claude.new");
        fs::write(&new, "#!/bin/sh\necho 2.1.321\n").unwrap();
        // Of the same size and time, so only its number tells it apart.
        fs::File::options()
            .write(true)
            .open(&new)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        fs::rename(new, &path).unwrap();
        assert_eq!(identities.since_detection(&path), Changed);

        identities.record(&path);
        fs::write(&path, "#!/bin/sh\necho 2.1.319 and a longer line\n").unwrap();
        assert_eq!(identities.since_detection(&path), Changed);

        identities.record(&path);
        let later = SystemTime::now() + Duration::from_secs(3600);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert_eq!(identities.since_detection(&path), Changed);

        identities.record(&path);
        fs::remove_file(&path).unwrap();
        assert_eq!(identities.since_detection(&path), Changed);
        assert_eq!(identities.record(&path), None);
        assert_eq!(identities.since_detection(&path), Unknown);
    }

    #[cfg(unix)]
    #[test]
    fn sees_a_link_that_leads_somewhere_else_or_nowhere() {
        let (folder, path, identities) = a_cli();
        let newer = folder.path().join("2.1.321");
        fs::write(&newer, "#!/bin/sh\necho 2.1.321\n").unwrap();
        let link = folder.path().join("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        let link_path = link.to_str().unwrap();
        identities.record(link_path);
        assert_eq!(identities.since_detection(link_path), Same);
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&newer, &link).unwrap();
        assert_eq!(identities.since_detection(link_path), Changed);
        identities.record(link_path);
        fs::remove_file(&newer).unwrap();
        assert_eq!(identities.since_detection(link_path), Changed);
        std::os::unix::fs::symlink(&link, &newer).unwrap();
        assert_eq!(identities.since_detection(link_path), Changed);
    }

    /// A look that fails for another reason than a file that is not there says nothing about an update.
    #[test]
    fn knows_nothing_of_a_cli_whose_file_cannot_be_looked_at() {
        let (_folder, path, identities) = a_cli();
        let identity = identities.record(&path).unwrap();
        assert_eq!(identities.compare("a\0b", Some(&identity)), Unknown);
    }
}
