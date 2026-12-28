//! `src/main/remote/ssh-client.ts`: which `ssh` and `ssh-keygen` the app runs, and what it may hand them.
//!
//! On Windows the `ssh` first on the PATH is often the one of Git for Windows, which prints its files as
//! `/c/Users/dev/.ssh/known_hosts`. Windows' own prints native paths, so that one is preferred.

use std::sync::LazyLock;

use kangentic_agent_common::Platform;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js::is_space;

use crate::error::HostError;

pub const INVALID_SSH_DESTINATION_ERROR_NAME: &str = "InvalidSshDestinationError";

/// Refuses a destination `ssh` would read as an option, such as `-oProxyCommand=...`, and one with a space or
/// a control character in it.
pub fn assert_safe_destination(destination: &str) -> Result<(), HostError> {
    let is_unsafe =
        |character: char| is_space(character) || matches!(character, '\u{0}'..='\u{1f}' | '\u{7f}');
    if destination.is_empty() || destination.starts_with('-') || destination.contains(is_unsafe) {
        return Err(HostError::refusal_named(
            INVALID_SSH_DESTINATION_ERROR_NAME,
            "The host address is not valid. Use a name from your SSH config, user@host, or an ssh:// address.",
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshClientPaths {
    pub ssh: String,
    pub ssh_keygen: String,
}

/// Windows' own programs when both are there, else the names, which the PATH finds. `system_root` is the
/// variable `SystemRoot`, and `exists` looks at the disk: a disk that cannot answer has no file.
#[must_use]
pub fn default_ssh_client_paths(
    platform: Platform,
    system_root: Option<&str>,
    exists: impl Fn(&str) -> bool,
) -> SshClientPaths {
    if platform.is_windows() {
        let program = |name| {
            platform.join(&[
                system_root.unwrap_or(r"C:\Windows"),
                "System32",
                "OpenSSH",
                name,
            ])
        };
        let (ssh, ssh_keygen) = (program("ssh.exe"), program("ssh-keygen.exe"));
        if exists(&ssh) && exists(&ssh_keygen) {
            return SshClientPaths { ssh, ssh_keygen };
        }
    }
    SshClientPaths {
        ssh: "ssh".to_owned(),
        ssh_keygen: "ssh-keygen".to_owned(),
    }
}

/// A path as `ssh` printed it, as Windows reads it. Only an MSYS or Cygwin build prints `/c/Users/dev` or
/// `/cygdrive/c/Users/dev`. Every other path stays as it is.
#[must_use]
pub fn native_path_from_ssh(file_path: &str, platform: Platform) -> String {
    static UNIX_DRIVE: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^(?:\/cygdrive)?\/([a-zA-Z])(?:\/(.*))?$", ""));
    if platform.is_windows()
        && let Some(drive) = UNIX_DRIVE.group(file_path, 1)
    {
        let rest = UNIX_DRIVE.group(file_path, 2).unwrap_or_default();
        return format!(
            r"{}:\{}",
            drive.to_ascii_uppercase(),
            rest.replace('/', r"\")
        );
    }
    file_path.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    fn platform(name: &str) -> Platform {
        match name {
            "win32" => Platform::Windows,
            "darwin" => Platform::MacOs,
            _ => Platform::Linux,
        }
    }

    #[test]
    fn refuses_what_ssh_would_read_as_an_option() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "assert-safe-destination") {
            case.assert_result(&assert_safe_destination(&case.argument::<String>(0)));
        }
        let refused = assert_safe_destination("-oProxyCommand=x")
            .map_err(|error| (error.is_refusal(), error.error.name));
        assert_eq!(
            refused,
            Err((true, INVALID_SSH_DESTINATION_ERROR_NAME.to_owned()))
        );
    }

    // runs-here: it only builds the paths, and a closure stands in for the disk.
    #[test]
    fn picks_the_program_to_run() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "default-ssh-client-paths") {
            let system_root: Option<String> = case.argument(1);
            let there: Vec<String> = case.argument(2);
            let asked = std::cell::RefCell::new(Vec::new());
            let paths = default_ssh_client_paths(
                platform(&case.argument::<String>(0)),
                system_root.as_deref(),
                |path| {
                    asked.borrow_mut().push(path.to_owned());
                    there.iter().any(|name| path.ends_with(name.as_str()))
                },
            );
            case.assert_returns(&(paths.ssh, paths.ssh_keygen, asked.into_inner()));
        }
    }

    #[test]
    fn reads_a_path_ssh_printed() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "native-path-from-ssh") {
            let printed: String = case.argument(0);
            case.assert_returns(&native_path_from_ssh(
                &printed,
                platform(&case.argument::<String>(1)),
            ));
        }
    }
}
