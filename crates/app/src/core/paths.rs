//! The check of every folder and file that a page names, before a handler of the app's parts sees the message.
//!
//! The handlers read files, watch folders and start Git where the page says. The original trusts its page. The port may
//! touch nothing outside its test projects, so such a message is refused here, whichever handler it is for.

use std::path::{Component, Path, PathBuf};

use kangentic_core_link::Request;
use kangentic_run_guard::{RunGuard, RunRefused};
use serde_json::Value;

use super::desk::DeskError;

/// How the name of a field that holds paths ends, in any case.
const PATH_FIELDS: [&str; 6] = ["path", "paths", "folder", "directory", "cwd", "dir"];

/// The fields that hold a whole folder. A handler takes a part of a path there as one in the folder that the program was
/// started in, which is no test project.
const FOLDER_FIELDS: [&str; 5] = ["projectpath", "worktreepath", "cwd", "dirpath", "checkpath"];

/// What may stand in a field.
#[derive(Clone, Copy)]
struct Field<'a> {
    is_path: bool,
    /// Whether it is a whole path.
    is_whole: bool,
    /// The folders beside it, which a part of a path is joined to.
    folders: &'a [&'a Path],
}

/// A path as the original and Git write it. Windows puts `\\?\` before one whose links it followed.
pub fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{share}"));
    }
    match text.strip_prefix(r"\\?\") {
        Some(short) => PathBuf::from(short),
        None => path.to_path_buf(),
    }
}

/// Refuses a message with a path outside the test projects in it, however deep.
pub fn check_paths<R: Request>(guard: &RunGuard, asked: &R) -> Result<(), DeskError> {
    // Each path in a message about projects is the folder of one.
    let is_about_projects = R::NAME.starts_with("project:");
    let field = Field {
        is_path: false,
        is_whole: is_about_projects,
        folders: &[],
    };
    check_value(guard, &serde_json::to_value(asked)?, field, is_about_projects)
}

fn check_value(
    guard: &RunGuard,
    value: &Value,
    field: Field<'_>,
    is_about_projects: bool,
) -> Result<(), DeskError> {
    match value {
        Value::Object(fields) => {
            let named = |name: &str| name.to_ascii_lowercase();
            let is_folder = |name: &str| FOLDER_FIELDS.contains(&named(name).as_str());
            let mut folders = field.folders.to_vec();
            let beside = fields.iter().filter(|(name, _)| is_folder(name));
            let beside = beside.filter_map(|(_, value)| value.as_str().map(Path::new));
            folders.extend(beside.filter(|path| path.is_absolute()));
            fields.iter().try_for_each(|(name, value)| {
                let field = Field {
                    is_path: PATH_FIELDS.iter().any(|end| named(name).ends_with(end)),
                    is_whole: is_about_projects || is_folder(name),
                    folders: &folders,
                };
                check_value(guard, value, field, is_about_projects)
            })
        }
        // The folders to link into a worktree are such a list, and they may be links themselves.
        Value::Array(values) => values.iter().try_for_each(|value| {
            let field = Field {
                folders: &[],
                ..field
            };
            check_value(guard, value, field, is_about_projects)
        }),
        // No folder at all, which only a message about projects cannot do without.
        Value::String(text) if field.is_path && text.is_empty() && !is_about_projects => Ok(()),
        Value::String(text) if field.is_path => Ok(check_path(guard, Path::new(text), field)?),
        _ => Ok(()),
    }
}

/// A path inside a project's folder is given without that folder, and may not leave it, through a link either.
fn check_path(guard: &RunGuard, path: &Path, field: Field<'_>) -> Result<(), RunRefused> {
    let climbs = path.components().any(|part| part == Component::ParentDir);
    // `C:file` and `\file` are neither whole nor inside the folder they are joined to.
    let is_inside = !path.is_absolute() && !path.has_root() && !has_drive(path) && !climbs;
    if is_inside && !field.is_whole {
        let mut joined = field.folders.iter().map(|folder| folder.join(path));
        return joined.try_for_each(|path| guard.check_project(&path).map(drop));
    }
    guard.check_project(path).map(drop)
}

fn has_drive(path: &Path) -> bool {
    matches!(path.components().next(), Some(Component::Prefix(_)))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use kangentic_artifact_viewer::bridge::messages::{git, projects};
    use kangentic_shared_types::{GitDiffFilesInput, GitFileContentInput};
    use serde_json::json;

    #[test]
    fn a_page_names_only_what_is_in_the_test_projects() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(&folder.path().join("data")).unwrap();
        let inside = guard.test_projects_dir().join("sample").display().to_string();
        let outside = folder.path().join("real").display().to_string();

        let probe = |path: &str| {
            let asked = projects::ProbePath {
                path: path.to_owned(),
            };
            check_paths(&guard, &asked).is_ok()
        };
        assert!(probe(&inside));
        // Both would be the folder that this program was started in.
        for refused in ["", "src", outside.as_str(), "../real", "/real", r"C:\real"] {
            // On Linux the last one is a name like any other.
            assert!(
                !probe(refused) || cfg!(not(windows)) && refused.starts_with('C'),
                "{refused}"
            );
        }
        let prefetch = |path: &str| {
            let check_path = path.to_owned();
            check_paths(&guard, &git::PrefetchRemotes { check_path }).is_ok()
        };
        assert!(prefetch(&inside) && prefetch(""));
        assert!(!prefetch("src"));

        let diff = |worktree: &str| {
            let input = json!({ "projectPath": inside, "worktreePath": worktree, "baseBranch": "main" });
            let input: GitDiffFilesInput = serde_json::from_value(input).unwrap();
            check_paths(&guard, &git::DiffFiles { input }).is_ok()
        };
        assert!(diff(&inside));
        assert!(!diff(&outside));
    }

    // runs-here: it only compares texts.
    #[test]
    fn a_resolved_path_is_written_without_its_long_form() {
        for (long, short) in [
            (r"\\?\C:\work", r"C:\work"),
            (r"\\?\UNC\server\share\work", r"\\server\share\work"),
            ("/home/dev", "/home/dev"),
        ] {
            assert_eq!(plain(Path::new(long)), Path::new(short));
        }
    }

    /// A link to a folder, which needs no rights on Windows.
    pub fn link(to: &Path, at: &Path) {
        #[cfg(windows)]
        junction::create(to, at).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, at).unwrap();
    }

    #[test]
    fn a_file_in_a_project_is_not_reached_through_a_link_out_of_it() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(&folder.path().join("data")).unwrap();
        let project = guard.test_projects_dir().join("sample");
        let outside = folder.path().join("real");
        for made in [&project.join("src"), &outside] {
            std::fs::create_dir_all(made).unwrap();
        }
        link(&outside, &project.join("away"));
        let reads = |file: &str| {
            let input =
                json!({ "projectPath": project, "baseBranch": "main", "filePath": file, "status": "M" });
            let input: GitFileContentInput = serde_json::from_value(input).unwrap();
            check_paths(&guard, &git::FileContent { input }).is_ok()
        };
        assert!(reads("src/main.rs") && reads("gone/main.rs"));
        assert!(!reads("away/secret.txt"));
    }
}
