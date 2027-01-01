//! The two limits the port runs under, so that a mistake in it cannot reach anybody's real work.
//!
//! - It never opens the data folder of the Kangentic somebody uses every day.
//! - It opens only projects inside its own test projects folder, because a project's worktrees and
//!   sessions live in the project itself, where a separate data folder does not protect them.
//!
//! Every binary builds a [`RunGuard`] before it opens a file, and asks it before it opens a project.
//! A check that cannot be answered is a refusal. Neither limit has a switch.
//!
//! [`TestBox`] is the third one: what starts an agent or ends a process asks for it first.
//!
//! [`Fence`] is the fourth: which processes this program may end, and the only way it ends one.
//!
//! A [`held_file`] keeps two programs from doing one thing at once.

mod fence;
pub mod held_file;
mod test_box;

use std::env;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

pub use fence::{Fence, NotEnded, NotInAPreview, PreviewJob};
#[cfg(windows)]
pub use fence::{JobError, PreviewJobHolder, Tree, TreeEnd};
#[cfg(unix)]
pub use fence::{OwnChildren, ProcessSignal};
pub use test_box::{NotTheTestBox, TestBox};

/// The folder inside the port's data folder that holds every project it may open.
const TEST_PROJECTS_FOLDER: &str = "test-projects";

/// The folder name the daily app uses under the platform's settings folder (`src/main/config/paths.ts`).
const LIVE_FOLDER: &str = "kangentic";

/// Why the port may not go on.
#[derive(Debug, thiserror::Error)]
pub enum RunRefused {
    #[error(
        "cannot tell where the daily Kangentic keeps its data, because none of {variables} is set"
    )]
    LiveDataDirUnknown { variables: &'static str },
    #[error("{} is not an absolute path", .path.display())]
    NotAbsolute { path: PathBuf },
    #[error("cannot resolve {}: {source}", .path.display())]
    Unresolvable { path: PathBuf, source: io::Error },
    #[error("{} is the daily Kangentic's data folder, is inside it, or holds it", .path.display())]
    LiveDataDir { path: PathBuf },
    #[error("{} is not a project inside {}", .path.display(), .test_projects_dir.display())]
    OutsideTestProjects {
        path: PathBuf,
        test_projects_dir: PathBuf,
    },
}

/// A data folder that passed the first limit, and the only place projects may come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunGuard {
    data_dir: PathBuf,
    test_projects_dir: PathBuf,
}

impl RunGuard {
    /// Accept `data_dir`, or refuse it when it touches the daily app's data folder.
    ///
    /// # Errors
    /// When the folder touches the daily app's, is not absolute, or cannot be resolved, and when this
    /// computer does not say where the daily app keeps its data.
    pub fn new(data_dir: &Path) -> Result<Self, RunRefused> {
        Self::with_live_dirs(data_dir, &live_data_dirs(|name| env::var_os(name))?)
    }

    fn with_live_dirs(data_dir: &Path, live_dirs: &[PathBuf]) -> Result<Self, RunRefused> {
        let data_dir = resolve(data_dir)?;
        for live_dir in live_dirs {
            let live_dir = resolve(live_dir)?;
            if is_within(&data_dir, &live_dir) || is_within(&live_dir, &data_dir) {
                return Err(RunRefused::LiveDataDir { path: data_dir });
            }
        }
        let test_projects_dir = resolve(&data_dir.join(TEST_PROJECTS_FOLDER))?;
        if !is_within(&test_projects_dir, &data_dir) {
            return Err(RunRefused::OutsideTestProjects {
                path: test_projects_dir,
                test_projects_dir: data_dir,
            });
        }
        Ok(Self {
            data_dir,
            test_projects_dir,
        })
    }

    /// The port's data folder, with links resolved.
    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// The folder every project has to be in.
    #[must_use]
    pub fn test_projects_dir(&self) -> &Path {
        &self.test_projects_dir
    }

    /// Accept a project folder and return it with links resolved. Use the returned path from here on.
    ///
    /// # Errors
    /// When the folder is not inside [`RunGuard::test_projects_dir`] once links are resolved.
    pub fn check_project(&self, project_dir: &Path) -> Result<PathBuf, RunRefused> {
        let project_dir = resolve(project_dir)?;
        let inside = is_within(&project_dir, &self.test_projects_dir);
        if !inside || is_within(&self.test_projects_dir, &project_dir) {
            return Err(RunRefused::OutsideTestProjects {
                path: project_dir,
                test_projects_dir: self.test_projects_dir.clone(),
            });
        }
        Ok(project_dir)
    }
}

/// Every folder the daily app could be keeping its data in. More than one variable can name it, and a
/// process can run with one of them changed, so each one that is set counts.
fn live_data_dirs(variable: impl Fn(&str) -> Option<OsString>) -> Result<Vec<PathBuf>, RunRefused> {
    let folder = |name: &str, below: &[&str]| {
        let value = variable(name).filter(|value| !value.is_empty())?;
        let mut path = PathBuf::from(value);
        path.extend(below);
        path.push(LIVE_FOLDER);
        Some(path)
    };
    let (variables, found) = if cfg!(windows) {
        (
            "APPDATA, USERPROFILE",
            [
                folder("APPDATA", &[]),
                folder("USERPROFILE", &["AppData", "Roaming"]),
            ],
        )
    } else if cfg!(target_os = "macos") {
        (
            "HOME",
            [folder("HOME", &["Library", "Application Support"]), None],
        )
    } else {
        (
            "XDG_CONFIG_HOME, HOME",
            [folder("XDG_CONFIG_HOME", &[]), folder("HOME", &[".config"])],
        )
    };
    let live_dirs: Vec<PathBuf> = found.into_iter().flatten().collect();
    if live_dirs.is_empty() {
        return Err(RunRefused::LiveDataDirUnknown { variables });
    }
    Ok(live_dirs)
}

/// `path` with every link resolved. A folder that does not exist yet resolves through the closest
/// parent that does, so a link anywhere above it still counts.
fn resolve(path: &Path) -> Result<PathBuf, RunRefused> {
    if !path.is_absolute() {
        return Err(RunRefused::NotAbsolute {
            path: path.to_path_buf(),
        });
    }
    let unresolvable = |source: io::Error| RunRefused::Unresolvable {
        path: path.to_path_buf(),
        source,
    };
    let mut existing = path;
    let mut missing: Vec<OsString> = Vec::new();
    loop {
        match existing.canonicalize() {
            Ok(mut resolved) => {
                resolved.extend(missing.iter().rev());
                return Ok(resolved);
            }
            Err(source) if source.kind() == io::ErrorKind::NotFound => {
                // A link whose target is gone: what gets created there is decided by the link.
                if existing.symlink_metadata().is_ok() {
                    return Err(unresolvable(source));
                }
                // `file_name` is None for a path that ends in `..`, which is refused too.
                let (Some(name), Some(parent)) = (existing.file_name(), existing.parent()) else {
                    return Err(unresolvable(source));
                };
                missing.push(name.to_os_string());
                existing = parent;
            }
            Err(source) => return Err(unresolvable(source)),
        }
    }
}

/// A path as the original and Git write it. Windows puts `\\?\` before one whose links it followed.
#[must_use]
pub fn plain_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{share}"));
    }
    match text.strip_prefix(r"\\?\") {
        Some(short) => PathBuf::from(short),
        None => path.to_path_buf(),
    }
}

/// Whether `path` is `parent` or below it, compared folder by folder, so `kangentic-rust` is not
/// inside `kangentic`. Windows and macOS disks ignore case.
fn is_within(path: &Path, parent: &Path) -> bool {
    let ignores_case = cfg!(any(windows, target_os = "macos"));
    let mut path_parts = path.components();
    parent.components().all(|parent_part| {
        path_parts.next().is_some_and(|path_part| {
            if ignores_case {
                path_part.as_os_str().to_string_lossy().to_lowercase()
                    == parent_part.as_os_str().to_string_lossy().to_lowercase()
            } else {
                path_part == parent_part
            }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    /// A stand-in for the platform's settings folder, with the daily app's folder in it.
    struct Settings {
        root: TempDir,
        live: PathBuf,
    }

    impl Settings {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let live = root.path().join(LIVE_FOLDER);
            fs::create_dir(&live).unwrap();
            Self { root, live }
        }

        fn guard(&self, data_dir: &Path) -> Result<RunGuard, RunRefused> {
            RunGuard::with_live_dirs(data_dir, std::slice::from_ref(&self.live))
        }

        fn port_guard(&self) -> RunGuard {
            self.guard(&self.root.path().join("kangentic-rust"))
                .unwrap()
        }
    }

    #[cfg(windows)]
    fn link_folder(target: &Path, link: &Path) {
        junction::create(target, link).unwrap();
    }

    #[cfg(unix)]
    fn link_folder(target: &Path, link: &Path) {
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    // runs-here: it only compares texts.
    #[test]
    fn a_resolved_path_is_written_without_its_long_form() {
        for (long, short) in [
            (r"\\?\C:\work", r"C:\work"),
            (r"\\?\UNC\server\share\work", r"\\server\share\work"),
            ("/home/dev", "/home/dev"),
        ] {
            assert_eq!(plain_path(Path::new(long)), Path::new(short));
        }
    }

    #[test]
    fn refuses_the_live_folder_anything_in_it_and_anything_that_holds_it() {
        let settings = Settings::new();
        for data_dir in [
            settings.live.clone(),
            settings.live.join("projects"),
            settings.live.join("not-there-yet").join("deeper"),
            settings.root.path().to_path_buf(),
        ] {
            let refused = settings.guard(&data_dir);
            assert!(
                matches!(refused, Err(RunRefused::LiveDataDir { .. })),
                "{data_dir:?}: {refused:?}"
            );
        }
    }

    #[test]
    fn accepts_a_folder_beside_the_live_one_whose_name_starts_the_same() {
        let settings = Settings::new();
        let guard = settings
            .guard(&settings.root.path().join("kangentic-rust"))
            .unwrap();
        assert!(guard.data_dir().ends_with("kangentic-rust"));
        assert!(guard.test_projects_dir().ends_with("test-projects"));
    }

    #[test]
    fn refuses_a_link_into_the_live_folder() {
        let settings = Settings::new();
        let link = settings.root.path().join("looks-safe");
        link_folder(&settings.live, &link);
        for data_dir in [link.clone(), link.join("not-there-yet")] {
            let refused = settings.guard(&data_dir);
            assert!(
                matches!(refused, Err(RunRefused::LiveDataDir { .. })),
                "{data_dir:?}: {refused:?}"
            );
        }
    }

    #[test]
    fn refuses_a_link_whose_target_is_gone() {
        let settings = Settings::new();
        let target = settings.root.path().join("gone");
        let link = settings.root.path().join("dangling");
        fs::create_dir(&target).unwrap();
        link_folder(&target, &link);
        fs::remove_dir(&target).unwrap();
        let refused = settings.guard(&link);
        assert!(
            matches!(refused, Err(RunRefused::Unresolvable { .. })),
            "{refused:?}"
        );
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn refuses_the_live_folder_in_another_case() {
        let settings = Settings::new();
        let refused = settings.guard(&settings.root.path().join("KANGENTIC").join("New"));
        assert!(
            matches!(refused, Err(RunRefused::LiveDataDir { .. })),
            "{refused:?}"
        );
    }

    /// The name Windows also gives a folder with a long one, such as `KANGEN~1`. None on a disk without such names.
    #[cfg(windows)]
    fn short_name_of(folder: &Path) -> Option<PathBuf> {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        use windows::Win32::Storage::FileSystem::GetShortPathNameW;
        use windows::core::PCWSTR;

        let long: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        let mut short = vec![0; 1024];
        // SAFETY: `long` ends with a zero and outlives the call, which writes at most the length of `short`.
        let length = unsafe { GetShortPathNameW(PCWSTR(long.as_ptr()), Some(&mut short)) };
        let short = PathBuf::from(OsString::from_wide(&short[..usize::try_from(length).ok()?]));
        (short.file_name()? != folder.file_name()?).then_some(short)
    }

    #[cfg(windows)]
    #[test]
    fn refuses_the_live_folder_by_its_short_name() {
        let settings = Settings::new();
        let Some(short) = short_name_of(&settings.live) else {
            eprintln!("this disk gives folders no short names");
            return;
        };
        for data_dir in [short.clone(), short.join("not-there-yet")] {
            let refused = settings.guard(&data_dir);
            assert!(
                matches!(refused, Err(RunRefused::LiveDataDir { .. })),
                "{data_dir:?}: {refused:?}"
            );
        }
    }

    /// No system looks at a path with a zero in it, so the answer is an error other than "not there", as for a folder
    /// that may not be opened.
    #[test]
    fn refuses_a_folder_the_system_does_not_answer_for() {
        let settings = Settings::new();
        let refused = settings.guard(&settings.root.path().join("port\0data"));
        assert!(
            matches!(refused, Err(RunRefused::Unresolvable { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn refuses_a_relative_path_and_a_climb_out_of_a_missing_folder() {
        let settings = Settings::new();
        let relative = settings.guard(Path::new("kangentic-rust"));
        assert!(
            matches!(relative, Err(RunRefused::NotAbsolute { .. })),
            "{relative:?}"
        );
        let climbing = settings
            .root
            .path()
            .join("missing")
            .join("..")
            .join(LIVE_FOLDER);
        assert!(settings.guard(&climbing).is_err());
    }

    #[test]
    fn opens_only_a_project_inside_the_test_folder() {
        let settings = Settings::new();
        let guard = settings.port_guard();
        let project = guard.test_projects_dir().join("sample");
        fs::create_dir_all(&project).unwrap();
        assert_eq!(guard.check_project(&project).unwrap(), project);

        let real_project = settings.root.path().join("real-project");
        fs::create_dir(&real_project).unwrap();
        let linked = guard.test_projects_dir().join("linked");
        link_folder(&real_project, &linked);
        for refused_dir in [
            real_project,
            linked,
            guard.test_projects_dir().to_path_buf(),
        ] {
            let refused = guard.check_project(&refused_dir);
            assert!(
                matches!(refused, Err(RunRefused::OutsideTestProjects { .. })),
                "{refused_dir:?}: {refused:?}"
            );
        }
    }

    #[test]
    fn refuses_a_test_folder_that_links_out_of_the_data_folder() {
        let settings = Settings::new();
        let data_dir = settings.root.path().join("kangentic-rust");
        let real_projects = settings.root.path().join("real-projects");
        fs::create_dir(&data_dir).unwrap();
        fs::create_dir(&real_projects).unwrap();
        link_folder(&real_projects, &data_dir.join(TEST_PROJECTS_FOLDER));
        let refused = settings.guard(&data_dir);
        assert!(
            matches!(refused, Err(RunRefused::OutsideTestProjects { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn refuses_when_the_computer_does_not_say_where_the_live_folder_is() {
        let refused = live_data_dirs(|_| None);
        assert!(
            matches!(refused, Err(RunRefused::LiveDataDirUnknown { .. })),
            "{refused:?}"
        );
        let empty = live_data_dirs(|_| Some(OsString::new()));
        assert!(
            matches!(empty, Err(RunRefused::LiveDataDirUnknown { .. })),
            "{empty:?}"
        );
    }

    #[test]
    fn finds_the_live_folder_of_this_computer() {
        let live_dirs = live_data_dirs(|name| env::var_os(name)).unwrap();
        assert!(!live_dirs.is_empty());
        for live_dir in live_dirs {
            let refused = RunGuard::new(&live_dir);
            assert!(
                matches!(refused, Err(RunRefused::LiveDataDir { .. })),
                "{live_dir:?}: {refused:?}"
            );
        }
    }
}
