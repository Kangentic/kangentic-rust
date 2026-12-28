//! The check of every folder and file that a page names, before a handler of the app's parts sees the message.
//!
//! The handlers read files, watch folders and start Git where the page says. The original trusts its page. The port may
//! touch nothing outside its test projects, so such a message is refused here, whichever handler it is for.
//!
//! A path on an SSH host is none of this computer. Only a core with hosts takes one, and that runs in the test container.

use std::path::{Component, Path, PathBuf};

use kangentic_config::config::AppPaths;
use kangentic_run_guard::RunRefused;
use serde_json::Value;

use super::folder_check;

/// How the name of a field that holds paths ends, in any case.
const PATH_FIELDS: [&str; 6] = ["path", "paths", "folder", "directory", "cwd", "dir"];

/// The fields that hold a whole folder. A handler takes a part of a path there as one in the folder that the program was
/// started in, which is no test project.
const FOLDER_FIELDS: [&str; 5] = ["projectpath", "worktreepath", "cwd", "dirpath", "checkpath"];

/// The field beside a path that names the host it is on.
const HOST_FIELD: &str = "hostId";

/// The field of a new project that is on a host. The folder beside it is empty, because the app makes that one.
const REMOTE_FIELD: &str = "remote";

/// What a path is checked against.
#[derive(Clone, Copy)]
pub struct Allowed<'a> {
    pub paths: &'a AppPaths,
    /// Whether the core has SSH hosts, which it has in the test container only.
    pub has_hosts: bool,
}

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

/// Refuses a message with a path outside the test projects in it, however deep. `name` is the message's.
pub fn check_paths(allowed: Allowed<'_>, name: &str, asked: &Value) -> Result<(), RunRefused> {
    // Each path in a message about projects is the folder of one.
    let is_about_projects = name.starts_with("project:");
    let field = Field {
        is_path: false,
        is_whole: is_about_projects,
        folders: &[],
    };
    check_value(allowed, asked, field, is_about_projects)
}

/// Whether a message has a field that [`check_paths`] looks at the disk for.
pub fn names_a_path(asked: &Value) -> bool {
    match asked {
        Value::Object(fields) => fields.iter().any(|(name, value)| {
            let holds_text = match value {
                Value::String(text) => !text.is_empty(),
                Value::Array(values) => values.iter().any(Value::is_string),
                _ => false,
            };
            holds_text && is_path_field(name) || names_a_path(value)
        }),
        Value::Array(values) => values.iter().any(names_a_path),
        _ => false,
    }
}

fn is_path_field(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    PATH_FIELDS.iter().any(|end| name.ends_with(end))
}

fn check_value(
    allowed: Allowed<'_>,
    value: &Value,
    field: Field<'_>,
    is_about_projects: bool,
) -> Result<(), RunRefused> {
    match value {
        Value::Object(fields) => {
            let named = |name: &str| name.to_ascii_lowercase();
            let is_folder = |name: &str| FOLDER_FIELDS.contains(&named(name).as_str());
            let mut folders = field.folders.to_vec();
            let beside = fields.iter().filter(|(name, _)| is_folder(name));
            let beside = beside.filter_map(|(_, value)| value.as_str().map(Path::new));
            folders.extend(beside.filter(|path| path.is_absolute()));
            let has = |name: &str| {
                allowed.has_hosts && fields.get(name).is_some_and(|value| !value.is_null())
            };
            let (is_on_a_host, is_of_a_remote) = (has(HOST_FIELD), has(REMOTE_FIELD));
            fields.iter().try_for_each(|(name, value)| {
                if value.is_string() && (is_on_a_host || is_of_a_remote && value == "") {
                    return Ok(());
                }
                let field = Field {
                    is_path: is_path_field(name),
                    is_whole: is_about_projects || is_folder(name),
                    folders: &folders,
                };
                check_value(allowed, value, field, is_about_projects)
            })
        }
        // The folders to link into a worktree are such a list, and they may be links themselves.
        Value::Array(values) => values.iter().try_for_each(|value| {
            let field = Field {
                folders: &[],
                ..field
            };
            check_value(allowed, value, field, is_about_projects)
        }),
        // No folder at all, which only a message about projects cannot do without.
        Value::String(text) if field.is_path && text.is_empty() && !is_about_projects => Ok(()),
        Value::String(text) if field.is_path => check_path(allowed.paths, Path::new(text), field),
        _ => Ok(()),
    }
}

/// A path inside a project's folder is given without that folder, and may not leave it, through a link either.
fn check_path(paths: &AppPaths, path: &Path, field: Field<'_>) -> Result<(), RunRefused> {
    let climbs = path.components().any(|part| part == Component::ParentDir);
    // `C:file` and `\file` are neither whole nor inside the folder they are joined to.
    let is_inside = !path.is_absolute() && !path.has_root() && !has_drive(path) && !climbs;
    if is_inside && !field.is_whole {
        let mut joined = field.folders.iter().map(|folder| folder.join(path));
        return joined.try_for_each(|path| folder_check::check(paths, &path));
    }
    folder_check::check(paths, path)
}

fn has_drive(path: &Path) -> bool {
    matches!(path.components().next(), Some(Component::Prefix(_)))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::core::desk::app_paths;
    use kangentic_artifact_viewer::bridge::messages::{git, projects, ssh};
    use kangentic_core_link::Request;
    use kangentic_run_guard::RunGuard;
    use kangentic_shared_types::{GitDiffFilesInput, GitFileContentInput, ProjectCreateInput};
    use serde_json::json;

    fn is_allowed_with<R: Request>(paths: &AppPaths, has_hosts: bool, asked: &R) -> bool {
        let asked = serde_json::to_value(asked).unwrap();
        let is_ok = check_paths(Allowed { paths, has_hosts }, R::NAME, &asked).is_ok();
        // What is refused for a path is a message that is looked at ahead.
        assert!(
            is_ok || names_a_path(&asked) || asked.to_string().contains("\"\""),
            "{asked}"
        );
        is_ok
    }

    fn is_allowed<R: Request>(paths: &AppPaths, asked: &R) -> bool {
        is_allowed_with(paths, false, asked)
    }

    #[test]
    // runs-here: it only looks at paths in a temporary folder.
    fn a_page_names_only_what_is_in_the_test_projects() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(&folder.path().join("data")).unwrap();
        let paths = app_paths(&guard).unwrap();
        let inside = guard
            .test_projects_dir()
            .join("sample")
            .display()
            .to_string();
        let outside = folder.path().join("real").display().to_string();

        let probe = |path: &str| {
            let asked = projects::ProbePath {
                path: path.to_owned(),
            };
            is_allowed(&paths, &asked)
        };
        assert!(probe(&inside));
        // The folder in the port's own data that stands in for a project on a host.
        assert!(probe(
            &paths.remote_project_shell("one").display().to_string()
        ));
        assert!(!probe(&paths.projects_dir().display().to_string()));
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
            is_allowed(&paths, &git::PrefetchRemotes { check_path })
        };
        assert!(prefetch(&inside) && prefetch(""));
        assert!(!prefetch("src"));

        let diff = |worktree: &str| {
            let input =
                json!({ "projectPath": inside, "worktreePath": worktree, "baseBranch": "main" });
            let input: GitDiffFilesInput = serde_json::from_value(input).unwrap();
            is_allowed(&paths, &git::DiffFiles { input })
        };
        assert!(diff(&inside));
        assert!(!diff(&outside));
    }

    #[test]
    // runs-here: it only looks at paths in a temporary folder.
    fn a_path_on_a_host_is_taken_only_by_a_core_with_hosts() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(&folder.path().join("data")).unwrap();
        let paths = app_paths(&guard).unwrap();
        let on_host = |has_hosts| {
            let asked = ssh::ListDirectories {
                host_id: "host".to_owned(),
                directory_path: "/home/dev".to_owned(),
            };
            is_allowed_with(&paths, has_hosts, &asked)
        };
        assert!(on_host(true) && !on_host(false));

        let outside = folder.path().join("real").display().to_string();
        let makes = |path: &str, remote: Value, has_hosts| {
            let input = json!({ "name": "Far", "path": path, "remote": remote });
            let input: ProjectCreateInput = serde_json::from_value(input).unwrap();
            is_allowed_with(&paths, has_hosts, &projects::Create { input })
        };
        let remote = json!({ "hostId": "host", "path": "/home/dev/work" });
        assert!(makes("", remote.clone(), true) && !makes("", remote.clone(), false));
        // A folder of this computer is checked beside a host too.
        assert!(!makes(&outside, remote, true) && !makes("", Value::Null, true));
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
    // runs-here: it only looks at paths in a temporary folder.
    fn a_file_in_a_project_is_not_reached_through_a_link_out_of_it() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(&folder.path().join("data")).unwrap();
        let paths = app_paths(&guard).unwrap();
        let project = guard.test_projects_dir().join("sample");
        let outside = folder.path().join("real");
        for made in [&project.join("src"), &outside] {
            std::fs::create_dir_all(made).unwrap();
        }
        link(&outside, &project.join("away"));
        let reads = |file: &str| {
            let input = json!({ "projectPath": project, "baseBranch": "main", "filePath": file, "status": "M" });
            let input: GitFileContentInput = serde_json::from_value(input).unwrap();
            is_allowed(&paths, &git::FileContent { input })
        };
        assert!(reads("src/main.rs") && reads("gone/main.rs"));
        assert!(!reads("away/secret.txt"));
    }
}
