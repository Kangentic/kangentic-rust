//! `shell-launch.ts`: how a shell outside a terminal is started, so that nothing it starts on macOS reports
//! its crashes to this app.
//!
//! A program there inherits its parent's exception ports. A small helper takes them away and then becomes the
//! shell, so the shell keeps the helper's process number. Its arguments are the folder to start in, where an
//! empty one leaves the folder alone, then the program and the program's own arguments. Its input must not be
//! a terminal, which it would take over.
//!
//! In the original the helper is node-pty's `spawn-helper`. Where `spawn-helper-permissions.ts` looks for it
//! in node-pty's folder, the app passes the paths it ships its own at. What that file repairs, an npm package
//! that arrives without its execute bit, cannot happen to a program we build.

use kangentic_agent_common::files::Files;
use serde::Serialize;

use crate::Platform;

/// What to start: a line for the system's shell, or a program with its arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellLaunchTarget<'a> {
    Command(&'a str),
    Program { file: &'a str, args: &'a [String] },
}

/// `ShellLaunch`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShellLaunch {
    pub file: String,
    pub args: Vec<String>,
    /// Whether `file` is a line for the system's shell.
    pub shell: bool,
}

/// `findExecutableSpawnHelper()`: the first of the paths this process may start.
#[must_use]
pub fn find_executable_spawn_helper(files: &dyn Files, candidates: &[String]) -> Option<String> {
    let found = candidates.iter().find(|path| files.is_executable(path));
    found.cloned()
}

/// `resolveShellLaunch(target, findHelper)`. With no helper the shell is started directly.
#[must_use]
pub fn resolve_shell_launch(
    target: ShellLaunchTarget<'_>,
    platform: Platform,
    find_helper: impl FnOnce() -> Option<String>,
) -> ShellLaunch {
    let helper = if platform == Platform::MacOs {
        find_helper().filter(|helper| !helper.is_empty())
    } else {
        None
    };
    let owned = |arguments: &[&str]| {
        arguments
            .iter()
            .map(|&argument| argument.to_owned())
            .collect()
    };
    let (file, args, shell) = match (target, helper) {
        (ShellLaunchTarget::Command(command), None) => (command.to_owned(), Vec::new(), true),
        (ShellLaunchTarget::Command(command), Some(helper)) => {
            (helper, owned(&["", "/bin/sh", "-c", command]), false)
        }
        (ShellLaunchTarget::Program { file, args }, None) => {
            (file.to_owned(), args.to_vec(), false)
        }
        (ShellLaunchTarget::Program { file, args }, Some(helper)) => {
            let mut all: Vec<String> = owned(&["", file]);
            all.extend_from_slice(args);
            (helper, all, false)
        }
    };
    ShellLaunch { file, args, shell }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::BTreeMap;

    use serde::Deserialize;
    use serde_json::json;

    use super::*;
    use crate::testing::disk::MemoryDisk;

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Target {
        Command { command: String },
        Program { file: String, args: Vec<String> },
    }

    #[test]
    fn starts_a_shell_as_the_original() {
        for platform in [Platform::MacOs, Platform::Linux, Platform::Windows] {
            let name = format!("shell-launch-{}", platform.as_str());
            for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), &name) {
                let target: Target = case.argument(0);
                let target = match &target {
                    Target::Command { command } => ShellLaunchTarget::Command(command),
                    Target::Program { file, args } => ShellLaunchTarget::Program { file, args },
                };
                let looked = Cell::new(false);
                let found = resolve_shell_launch(target, platform, || {
                    looked.set(true);
                    case.argument(1)
                });
                case.assert_returns(&json!({ "found": found, "looked": looked.get() }));
            }
        }
    }

    /// The cases of `shell-launch.test.ts`.
    #[test]
    fn takes_the_first_helper_it_may_start() {
        let paths = ["/app/one/helper".to_owned(), "/app/two/helper".to_owned()];
        let files = MemoryDisk::new(&BTreeMap::from([(paths[1].clone(), String::new())]));
        assert_eq!(
            find_executable_spawn_helper(&files, &paths).as_ref(),
            Some(&paths[1])
        );
        assert_eq!(find_executable_spawn_helper(&files, &paths[..1]), None);
        assert_eq!(find_executable_spawn_helper(&files, &[]), None);
    }
}
