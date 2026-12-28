//! The tag itself, and how a WSL shell gets it.

use indexmap::IndexMap;
use kangentic_shared_domain::js::{is_space, trim};

/// The variable every terminal of a task hands down. Its name holds none of `KEY`, `SECRET` and `TOKEN`,
/// which some agents filter out of the environment they pass on.
pub const TASK_PROCESS_TAG_ENV: &str = "KANGENTIC_TASK_ID";

/// Whether this is a task's id, so it can go into a script's arguments.
#[must_use]
pub fn is_valid_task_tag(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

/// A shell setting that starts WSL.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WslShellSpec {
    /// The distro it names, or `None` for the default one.
    pub distro: Option<String>,
}

/// Reads a shell setting. `None` when it does not start WSL.
#[must_use]
pub fn parse_wsl_shell_spec(shell: &str) -> Option<WslShellSpec> {
    let mut parts = trim(shell).split(is_space).filter(|part| !part.is_empty());
    let program = parts.next()?.to_lowercase();
    if program != "wsl" && program != "wsl.exe" {
        return None;
    }
    let names_distro = |part: &&str| *part == "-d" || *part == "--distribution";
    let distro = parts.find(names_distro).and_then(|_| parts.next());
    Some(WslShellSpec {
        distro: distro.map(str::to_owned),
    })
}

/// Adds the task's tag to a terminal's environment. A WSL shell also gets it listed in `WSLENV`.
pub fn add_task_process_tag(
    environment: &mut IndexMap<String, String>,
    task_id: &str,
    wsl_shell: bool,
    inherited_wslenv: Option<&str>,
) {
    environment.insert(TASK_PROCESS_TAG_ENV.to_owned(), task_id.to_owned());
    if wsl_shell {
        list_in_wslenv(environment, &[TASK_PROCESS_TAG_ENV], inherited_wslenv, "u");
    }
}

/// Lists `names` in `WSLENV`, the variables Windows hands to a program inside WSL. A name that is there
/// already keeps its own flags.
pub fn list_in_wslenv(
    environment: &mut IndexMap<String, String>,
    names: &[&str],
    inherited_wslenv: Option<&str>,
    flags: &str,
) {
    let listed = environment.get("WSLENV").map(String::as_str);
    let mut entries: Vec<String> = listed
        .or(inherited_wslenv)
        .unwrap_or_default()
        .split(':')
        .filter(|entry| !entry.is_empty())
        .map(str::to_owned)
        .collect();
    for name in names {
        if !entries
            .iter()
            .any(|entry| entry.split('/').next() == Some(name))
        {
            entries.push(format!("{name}/{flags}"));
        }
    }
    environment.insert("WSLENV".to_owned(), entries.join(":"));
}
