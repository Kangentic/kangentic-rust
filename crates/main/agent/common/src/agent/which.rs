//! The part of the npm package `which` 7 that the detector uses: every program of a name that `PATH` leads to.

use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;

use super::cli_target::ReadEnvironment;
use crate::files::{EntryKind, Files};
use crate::node_path::{ProcessDirectory, WorkingDirectory};
use crate::shared::child_env::variable;
use crate::{Platform, blocking};

/// Finds every program with a name, as `which(name, { all: true, nothrow: true })`.
pub type ProgramLookup = Arc<dyn Fn(String) -> BoxFuture<'static, Vec<String>> + Send + Sync>;

/// The lookup over this process's own `PATH`.
#[must_use]
pub fn look_up_on_path(
    files: Arc<dyn Files>,
    environment: ReadEnvironment,
    platform: Platform,
) -> ProgramLookup {
    Arc::new(move |command| {
        let (files, environment) = (Arc::clone(&files), Arc::clone(&environment));
        blocking(move || {
            let environment = environment();
            let value = |name| variable(&environment, name, platform);
            let here = ProcessDirectory.working_directory(None);
            which_all(
                &*files,
                &command,
                value("PATH"),
                value("PATHEXT"),
                &here,
                platform,
            )
        })
        .boxed()
    })
}

const fn is_slash(character: char, platform: Platform) -> bool {
    character == '/' || platform.is_windows() && character == '\\'
}

/// `getPathPart(raw, cmd)`
fn in_path_part(part: &str, command: &str, platform: Platform) -> String {
    let part = part
        .strip_prefix('"')
        .and_then(|part| part.strip_suffix('"'))
        .unwrap_or(part);
    let mut start = command.chars();
    // Joining takes a leading `./` off.
    let is_relative =
        start.next() == Some('.') && start.next().is_some_and(|next| is_slash(next, platform));
    let prefix = if part.is_empty() && is_relative {
        &command[..2]
    } else {
        ""
    };
    format!("{prefix}{}", platform.join(&[part, command]))
}

/// `isexe(path, { pathExt, ignoreErrors: true })` on Windows: a file with one of the extensions.
fn is_windows_program(files: &dyn Files, path: &str, extensions: &[&str]) -> bool {
    let has_extension = || {
        let path = path.to_lowercase();
        extensions
            .iter()
            .any(|extension| path.ends_with(&extension.to_lowercase()))
    };
    files
        .stat(path)
        .is_ok_and(|stat| stat.kind == EntryKind::File)
        && has_extension()
}

/// `which(command, { all: true, nothrow: true })`. On Windows the folder this process works in comes first,
/// and a program can be in the list once for each spelling of its extension.
#[must_use]
pub fn which_all(
    files: &dyn Files,
    command: &str,
    path: Option<&str>,
    path_extensions: Option<&str>,
    current_directory: &str,
    platform: Platform,
) -> Vec<String> {
    let delimiter = if platform.is_windows() { ';' } else { ':' };
    let is_path = command
        .chars()
        .any(|character| is_slash(character, platform));
    let parts: Vec<&str> = if is_path {
        vec![""]
    } else {
        let here = platform.is_windows().then_some(current_directory);
        let on_path = path.unwrap_or_default().split(delimiter);
        here.into_iter().chain(on_path).collect()
    };
    let candidates = parts
        .iter()
        .map(|part| in_path_part(part, command, platform));
    if !platform.is_windows() {
        return candidates
            .filter(|candidate| files.is_executable(candidate))
            .collect();
    }
    let extensions: Vec<&str> = path_extensions
        .filter(|extensions| !extensions.is_empty())
        .unwrap_or(".EXE;.CMD;.BAT;.COM")
        .split(delimiter)
        .collect();
    let mut endings: Vec<String> = Vec::new();
    if command.contains('.') && !extensions[0].is_empty() {
        endings.push(String::new());
    }
    for extension in &extensions {
        endings.extend([(*extension).to_owned(), extension.to_lowercase()]);
    }
    candidates
        .flat_map(|candidate| {
            let names: Vec<String> = endings
                .iter()
                .map(|ending| format!("{candidate}{ending}"))
                .collect();
            names
        })
        .filter(|name| is_windows_program(files, name, &extensions))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::MemoryFiles;
    use std::collections::BTreeMap;

    #[test]
    fn finds_programs_on_windows_as_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "which-win32") {
            let files = MemoryFiles::new(case.files());
            let [path, extensions]: [Option<String>; 2] = [case.argument(1), case.argument(2)];
            let found = which_all(
                &files,
                &case.argument::<String>(0),
                path.as_deref(),
                extensions.as_deref(),
                r"C:\here",
                Platform::Windows,
            );
            case.assert_returns(&Some(found).filter(|found| !found.is_empty()));
        }
    }

    /// `which` picks its rules when it is loaded, so the recorder on Windows has none for Linux.
    #[test]
    fn finds_programs_on_linux_in_the_order_of_path() {
        let files =
            ["/a/cli", "/b/cli", "/b/dir/x", "/here"].map(|path| (path.to_owned(), String::new()));
        let files = MemoryFiles::new(&BTreeMap::from(files));
        let find = |command: &str, path| {
            which_all(
                &files,
                command,
                Some(path),
                None,
                "/unused",
                Platform::Linux,
            )
        };
        assert_eq!(find("cli", "/b:/none:/a/"), ["/b/cli", "/a/cli"]);
        assert_eq!(find("/a/cli", "/b"), ["/a/cli"]);
        assert_eq!(find("dir", "/b"), Vec::<String>::new());
        assert_eq!(in_path_part("", "./cli", Platform::Linux), "./cli");
        assert_eq!(
            in_path_part("\"/with space\"", "cli", Platform::Linux),
            "/with space/cli"
        );
    }
}
