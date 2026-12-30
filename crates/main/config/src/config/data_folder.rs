//! Why one of the app's own folders could not be made (`data-dir-failure.ts`), in fixed words that are safe to
//! report.

use std::error::Error;
use std::io;
use std::path::{Path, PathBuf};

use crate::disk::{Disk, DiskError, Syscall};
use crate::outside::ReportTags;

/// What decided where the folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataFolderOrigin {
    /// `KANGENTIC_DATA_DIR`.
    Environment,
    /// `--data-dir`.
    Flag,
    /// The system's variable for a user's settings: `%APPDATA%`, or `$XDG_CONFIG_HOME`.
    AppData,
    /// The home folder.
    Home,
}

impl DataFolderOrigin {
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Environment => "env",
            Self::Flag => "flag",
            Self::AppData => "appdata",
            Self::Home => "home",
        }
    }
}

/// Which folder it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataFolderKind {
    Config,
    Projects,
    Models,
}

impl DataFolderKind {
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Config => "config",
            Self::Projects => "projects",
            Self::Models => "models",
        }
    }
}

/// What is wrong with the path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataFolderState {
    /// The drive is not there, or the network share does not answer.
    DriveMissing,
    /// A link on the way leads to a folder that is not there.
    DanglingLink,
    /// A character Windows does not take in a name.
    InvalidPath,
    /// None of these, such as a file in the way.
    Other,
}

impl DataFolderState {
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::DriveMissing => "drive_missing",
            Self::DanglingLink => "dangling_link",
            Self::InvalidPath => "invalid_path",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataFolderFailure {
    /// The folder that failed. The user sees it, and it is never sent anywhere.
    pub path: PathBuf,
    pub kind: DataFolderKind,
    pub origin: DataFolderOrigin,
    pub state: DataFolderState,
}

impl DataFolderFailure {
    /// The words a report carries. Never the path.
    #[must_use]
    pub fn tags(&self) -> ReportTags {
        ReportTags::from([
            ("config_dir", self.kind.word().to_owned()),
            ("config_dir_origin", self.origin.word().to_owned()),
            ("config_dir_state", self.state.word().to_owned()),
        ])
    }
}

/// One of the app's own folders could not be made. The text is the disk's own.
#[derive(Debug, thiserror::Error)]
#[error("{error}")]
pub struct DataFolderError {
    pub failure: DataFolderFailure,
    pub error: DiskError,
}

/// The failure an error carries, wherever on its way it is. None when it came from something else.
#[must_use]
pub fn data_folder_failure_of<'error>(
    error: &'error (dyn Error + 'static),
) -> Option<&'error DataFolderFailure> {
    use crate::databases::OpenError;
    use kangentic_db_repositories::RepositoryError;

    if let Some(error) = error.downcast_ref::<DataFolderError>() {
        return Some(&error.failure);
    }
    if let Some(OpenError::Folder(error)) = error.downcast_ref::<OpenError>() {
        return Some(&error.failure);
    }
    let file = match error.downcast_ref::<RepositoryError>() {
        Some(RepositoryError::File(file)) => Some(file),
        _ => error.downcast_ref::<io::Error>(),
    };
    data_folder_failure_of(file?.get_ref()?)
}

/// Makes one folder, and says what is wrong with its path when that fails.
pub(super) fn make_data_folder(
    disk: &dyn Disk,
    path: &Path,
    kind: DataFolderKind,
    origin: DataFolderOrigin,
) -> Result<(), DataFolderError> {
    disk.create_folder(path).map_err(|source| DataFolderError {
        failure: DataFolderFailure {
            path: path.to_path_buf(),
            kind,
            origin,
            state: classify_data_folder(&path.to_string_lossy(), disk, cfg!(windows)),
        },
        error: DiskError {
            syscall: Syscall::Mkdir,
            path: path.to_path_buf(),
            target: None,
            source,
        },
    })
}

/// What is wrong with a folder that could not be made. `folder` is a full path, on Windows with its drive.
#[must_use]
pub fn classify_data_folder(folder: &str, disk: &dyn Disk, windows: bool) -> DataFolderState {
    let (root, names) = parts(folder, windows);
    let refused = |character: char| matches!(character, '<' | '>' | ':' | '"' | '|' | '?' | '*');
    if windows && names.iter().any(|name| name.contains(refused)) {
        return DataFolderState::InvalidPath;
    }
    if !disk.exists(Path::new(&root)) {
        return DataFolderState::DriveMissing;
    }
    let mut current = root;
    for name in names {
        if !current.ends_with(['/', '\\']) {
            current.push(if windows { '\\' } else { '/' });
        }
        current.push_str(name);
        let path = Path::new(&current);
        if disk.exists(path) {
            continue;
        }
        return if disk.is_link(path) {
            DataFolderState::DanglingLink
        } else {
            DataFolderState::Other
        };
    }
    DataFolderState::Other
}

/// The root of a full path, and the names below it with `.` and `..` worked out.
fn parts(folder: &str, windows: bool) -> (String, Vec<&str>) {
    let is_separator = |character: char| character == '/' || (windows && character == '\\');
    let (root, below) = if !windows {
        ("/".to_owned(), folder)
    } else if folder.len() >= 2 && folder.chars().take(2).all(is_separator) {
        let mut share = folder.splitn(5, is_separator).skip(2);
        let (server, name) = (
            share.next().unwrap_or_default(),
            share.next().unwrap_or_default(),
        );
        (
            format!(r"\\{server}\{name}\"),
            share.next().unwrap_or_default(),
        )
    } else {
        match folder.get(..2).filter(|drive| drive.ends_with(':')) {
            Some(drive) => (format!(r"{drive}\"), &folder[2..]),
            None => (r"\".to_owned(), folder),
        }
    };
    let mut names = Vec::new();
    for name in below.split(is_separator) {
        match name {
            "" | "." => {}
            ".." => {
                names.pop();
            }
            name => names.push(name),
        }
    }
    (root, names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::FileStamp;
    use kangentic_port_fixtures::load;

    /// A disk that holds the listed paths, and refuses every new folder.
    struct Listed {
        existing: Vec<String>,
        links: Vec<String>,
    }

    impl Disk for Listed {
        fn exists(&self, path: &Path) -> bool {
            self.existing
                .iter()
                .any(|known| Path::new(known).as_os_str() == path.as_os_str())
        }

        fn is_link(&self, path: &Path) -> bool {
            self.links
                .iter()
                .any(|known| Path::new(known).as_os_str() == path.as_os_str())
        }

        fn create_folder(&self, _: &Path) -> io::Result<()> {
            Err(io::ErrorKind::NotFound.into())
        }

        fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
            Err(io::ErrorKind::NotFound.into())
        }

        fn write(&self, path: &Path, _: &[u8]) -> Result<(), DiskError> {
            Err(DiskError {
                syscall: Syscall::Open,
                path: path.to_path_buf(),
                target: None,
                source: io::ErrorKind::NotFound.into(),
            })
        }

        fn rename(&self, _: &Path, _: &Path) -> io::Result<()> {
            Err(io::ErrorKind::NotFound.into())
        }

        fn stamp(&self, _: &Path) -> io::Result<FileStamp> {
            Err(io::ErrorKind::NotFound.into())
        }
    }

    #[test]
    fn names_what_is_wrong_with_a_path() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "classify-data-dir-state") {
            let disk = Listed {
                existing: case.argument(1),
                links: case.argument(2),
            };
            let windows = case.argument::<String>(3) == "win32";
            case.assert_returns(
                &classify_data_folder(&case.argument::<String>(0), &disk, windows).word(),
            );
        }
    }

    #[test]
    fn a_failure_is_found_inside_the_errors_that_carry_it() {
        let disk = Listed {
            existing: Vec::new(),
            links: Vec::new(),
        };
        let make = || {
            make_data_folder(
                &disk,
                Path::new("/gone/data"),
                DataFolderKind::Models,
                DataFolderOrigin::Flag,
            )
            .unwrap_err()
        };
        let tags = |error: &(dyn Error + 'static)| {
            data_folder_failure_of(error).map(DataFolderFailure::tags)
        };
        let expected = ReportTags::from([
            ("config_dir", "models".to_owned()),
            ("config_dir_origin", "flag".to_owned()),
            ("config_dir_state", "drive_missing".to_owned()),
        ]);
        assert_eq!(tags(&make()), Some(expected.clone()));
        assert_eq!(
            tags(&crate::databases::OpenError::from(make())),
            Some(expected.clone())
        );
        let repository = kangentic_db_repositories::RepositoryError::from(io::Error::new(
            io::ErrorKind::NotFound,
            make(),
        ));
        assert_eq!(tags(&repository), Some(expected));
        assert_eq!(tags(&io::Error::from(io::ErrorKind::NotFound)), None);
        assert_eq!(tags(&rusqlite::Error::QueryReturnedNoRows), None);
    }

    /// A report names the folder that could not be made by the word of `data-dir-failure.ts`.
    #[test]
    fn a_report_says_which_of_the_apps_folders_could_not_be_made() {
        let disk = Listed {
            existing: Vec::new(),
            links: Vec::new(),
        };
        let failed = make_data_folder(
            &disk,
            Path::new("/gone/projects"),
            DataFolderKind::Projects,
            DataFolderOrigin::Home,
        )
        .unwrap_err();
        assert_eq!(failed.failure.tags()["config_dir"], "projects");
    }
}
