//! The check of every folder and file that a page names, before a handler of the app's parts sees the message.
//!
//! The handlers read files, watch folders and start Git where the page says. The original trusts its page. The port may
//! touch nothing outside its test projects, so such a message is refused here, whichever handler it is for.

use std::path::{Component, Path};

use kangentic_core_link::Request;
use kangentic_run_guard::{RunGuard, RunRefused};
use serde_json::Value;

use super::desk::DeskError;

/// How the name of a field that holds paths ends, in any case.
const PATH_FIELDS: [&str; 6] = ["path", "paths", "folder", "directory", "cwd", "dir"];

/// Refuses a message with a path outside the test projects in it, however deep.
pub fn check_paths(guard: &RunGuard, asked: &impl Request) -> Result<(), DeskError> {
    check_value(guard, &serde_json::to_value(asked)?, false)
}

fn check_value(guard: &RunGuard, value: &Value, is_path: bool) -> Result<(), DeskError> {
    match value {
        Value::Object(fields) => fields.iter().try_for_each(|(name, value)| {
            let name = name.to_ascii_lowercase();
            let is_path = PATH_FIELDS.iter().any(|end| name.ends_with(end));
            check_value(guard, value, is_path)
        }),
        Value::Array(values) => values
            .iter()
            .try_for_each(|value| check_value(guard, value, is_path)),
        Value::String(text) if is_path => Ok(check_path(guard, Path::new(text))?),
        _ => Ok(()),
    }
}

/// A path inside a project's folder is given without that folder, and may not leave it.
fn check_path(guard: &RunGuard, path: &Path) -> Result<(), RunRefused> {
    let climbs = path.components().any(|part| part == Component::ParentDir);
    // `C:file` and `\file` are neither whole nor inside the folder they are joined to.
    let is_inside = !path.is_absolute() && !path.has_root() && !has_drive(path) && !climbs;
    if is_inside {
        return Ok(());
    }
    guard.check_project(path).map(drop)
}

fn has_drive(path: &Path) -> bool {
    matches!(path.components().next(), Some(Component::Prefix(_)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_artifact_viewer::bridge::messages::{git, projects};
    use kangentic_shared_types::GitDiffFilesInput;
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
        assert!(probe(""));
        assert!(probe("src/main.rs"));
        for refused in [outside.as_str(), "../real", "/real", r"C:\real"] {
            // On Linux the last one is a name like any other.
            assert!(
                !probe(refused) || cfg!(not(windows)) && refused.starts_with('C'),
                "{refused}"
            );
        }

        let diff = |worktree: &str| {
            let input = json!({ "projectPath": inside, "worktreePath": worktree, "baseBranch": "main" });
            let input: GitDiffFilesInput = serde_json::from_value(input).unwrap();
            check_paths(&guard, &git::DiffFiles { input }).is_ok()
        };
        assert!(diff(&inside));
        assert!(!diff(&outside));
    }
}
