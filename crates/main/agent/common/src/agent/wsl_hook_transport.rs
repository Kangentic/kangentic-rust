//! `wsl-hook-transport.ts`: hooks for an agent in a WSL distro or on a host, where the app's own program does
//! not run.
//!
//! The hook is a shell script. It publishes what it got as a file in the session's folder, and the app reads
//! it there and writes its answer beside it.

use std::io;
use std::sync::LazyLock;

use regex::Regex;

use super::cli_target::{CliPlace, cli_path_for_target};
use super::hook_utils::quote_for_sh;
use super::mcp_relay_env::KANGENTIC_MCP_TOKEN_ENV;
use super::wsl_distro::NetworkingMode;
use crate::Platform;
use crate::files::Files;
use crate::text_enum::text_enum;

pub const WSL_HOOK_DIRECTORY_NAME: &str = "wsl-hooks";
/// The variable that tells a copy of the script which session's folder to use.
pub const WSL_HOOK_DIRECTORY_ENV: &str = "KANGENTIC_WSL_HOOK_DIR";
/// The first line of every file the script publishes.
pub const WSL_HOOK_RECORD_VERSION: &str = "K1";

text_enum! {
    /// `WslHookReplyKind`: a hook the app has to answer.
    pub enum WslHookReplyKind {
        PlanApproval = "plan-approval",
        BackgroundShellHint = "background-shell-hint",
        BrowserPolicy = "browser-policy",
        DesignEdit = "design-edit",
        SessionStartContext = "session-start-context",
    }
}

/// The second line of a request that is a message for the MCP server.
pub const WSL_MCP_REQUEST_HEAD: &str = "mcp";
pub const WSL_MCP_TOKEN_ENV: &str = KANGENTIC_MCP_TOKEN_ENV;

const WSL_REPLY_REFUSE_ARGUMENT: &str = "refuse";
pub const WSL_REPLY_REFUSED_MESSAGE: &str =
    "Kangentic did not answer, so this call was refused. Try it again.";

pub const WSL_MCP_TAKE_WAIT_SECONDS: u64 = 30;
pub const WSL_MCP_ANSWER_WAIT_SECONDS: u64 = 600;
pub const WSL_MCP_REQUEST_MAX_BYTES: usize = 150_000;
pub const WSL_MCP_NOT_TAKEN_MESSAGE: &str = concat!(
    "Kangentic did not take this call within 30 seconds, so nothing ran. Its desktop app is not connected to ",
    "this machine right now. Carry on without it, or call the tool again later."
);
pub const WSL_MCP_NO_ANSWER_MESSAGE: &str = concat!(
    "Kangentic took this call but sent no answer within 10 minutes. It may still be running there, so check ",
    "what it changed before calling it again."
);

/// `WSL_HOOK_SCRIPT`. The original builds the text from the constants above. The file is that text.
pub const WSL_HOOK_SCRIPT: &str = include_str!("wsl-hook.sh");

/// `WslHookPaths`: the folder a session's hooks publish in, and what is in it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct WslHookPaths {
    pub directory: String,
    pub script: String,
    pub inbox: String,
    pub requests: String,
    pub responses: String,
    pub signal: String,
}

/// `wslHookPaths(sessionDirectory)`
#[must_use]
pub fn wsl_hook_paths(session_directory: &str, platform: Platform) -> WslHookPaths {
    let directory = platform.join(&[session_directory, WSL_HOOK_DIRECTORY_NAME]);
    let inside = |name: &str| platform.join(&[&directory, name]);
    WslHookPaths {
        script: inside("wsl-hook.sh"),
        inbox: inside("inbox"),
        requests: inside("requests"),
        responses: inside("responses"),
        signal: inside("signal"),
        directory,
    }
}

/// What the disk refused while the folder of the hooks was made.
#[derive(Debug, thiserror::Error)]
#[error("{call} '{path}': {error}")]
pub struct HookFolderError {
    /// The call Node names in its error: `mkdir` or `open`.
    pub call: &'static str,
    pub path: String,
    #[source]
    pub error: io::Error,
}

/// `prepareWslHookTransport(sessionDirectory)`
///
/// # Errors
/// When the disk refuses a folder or a file.
pub fn prepare_wsl_hook_transport(
    files: &dyn Files,
    session_directory: &str,
    platform: Platform,
) -> io::Result<WslHookPaths> {
    prepare_hook_folder(files, session_directory, platform).map_err(|refused| refused.error)
}

/// [`prepare_wsl_hook_transport`] for a caller that shows which folder or file was refused.
///
/// # Errors
/// When the disk refuses a folder or a file.
pub fn prepare_hook_folder(
    files: &dyn Files,
    session_directory: &str,
    platform: Platform,
) -> Result<WslHookPaths, HookFolderError> {
    let paths = wsl_hook_paths(session_directory, platform);
    let refused = |call: &'static str, path: &str| {
        let path = path.to_owned();
        move |error| HookFolderError { call, path, error }
    };
    for folder in [&paths.inbox, &paths.requests, &paths.responses] {
        files
            .create_directories(folder)
            .map_err(refused("mkdir", folder))?;
    }
    for (file, contents) in [(&paths.signal, ""), (&paths.script, WSL_HOOK_SCRIPT)] {
        files
            .write(file, contents.as_bytes())
            .map_err(refused("open", file))?;
    }
    Ok(paths)
}

/// Why there is no copy of the script in the agent's folder.
#[derive(Debug, thiserror::Error)]
pub enum WslHookCopyError {
    #[error("workspace copy {0} must end in wsl-hook.sh, or hook cleanup cannot recognize it")]
    Name(String),
    #[error(transparent)]
    Disk(#[from] io::Error),
}

/// `copyWslHookScriptInto(directory, copyName)`: the script in the agent's folder, for a CLI that keeps its
/// hooks in a file there. One that is the same is left alone.
///
/// # Errors
/// When cleanup would not know the name, or the disk refuses the file.
pub fn copy_wsl_hook_script_into(
    files: &dyn Files,
    directory: &str,
    copy_name: &str,
    platform: Platform,
) -> Result<String, WslHookCopyError> {
    if !copy_name.ends_with("wsl-hook.sh") {
        return Err(WslHookCopyError::Name(copy_name.to_owned()));
    }
    let copy = platform.join(&[directory, ".kangentic", copy_name]);
    if files
        .read_text(&copy)
        .is_ok_and(|existing| existing == WSL_HOOK_SCRIPT)
    {
        return Ok(copy);
    }
    files.create_directories(&platform.dirname(&copy))?;
    files.write(&copy, WSL_HOOK_SCRIPT.as_bytes())?;
    Ok(copy)
}

fn quoted_there(path: &str, place: &CliPlace, platform: Platform) -> String {
    quote_for_sh(&cli_path_for_target(path, Some(place), platform))
}

fn script_head(paths: &WslHookPaths, place: &CliPlace, platform: Platform) -> String {
    format!("sh {}", quoted_there(&paths.script, place, platform))
}

/// `wslHookEventCommand(paths, place, eventType, ...directives)`
#[must_use]
pub fn wsl_hook_event_command(
    paths: &WslHookPaths,
    place: &CliPlace,
    event_type: &str,
    directives: &[String],
    platform: Platform,
) -> String {
    let head = [
        script_head(paths, place, platform),
        "event".to_owned(),
        event_type.to_owned(),
    ];
    [&head, directives].concat().join(" ")
}

/// `wslHookReplyCommand(paths, place, kind, encodedSpec)`. A design edit that gets no answer is refused, because
/// the edit would run otherwise.
#[must_use]
pub fn wsl_hook_reply_command(
    paths: &WslHookPaths,
    place: &CliPlace,
    kind: WslHookReplyKind,
    encoded_spec: &str,
    platform: Platform,
) -> String {
    let mut command = format!(
        "{} reply {kind} {encoded_spec}",
        script_head(paths, place, platform)
    );
    if kind == WslHookReplyKind::DesignEdit {
        command.push(' ');
        command.push_str(WSL_REPLY_REFUSE_ARGUMENT);
    }
    command
}

/// `wslReachesLoopback(place)`: whether the agent reaches the app's MCP server at `127.0.0.1` by itself.
#[must_use]
pub fn wsl_reaches_loopback(place: &CliPlace) -> bool {
    match place {
        CliPlace::Ssh(_) => false,
        CliPlace::Wsl(place) => place.facts.networking_mode == NetworkingMode::Mirrored,
    }
}

/// A program and its arguments, as an agent's settings name an MCP server.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct McpServerLaunch {
    pub command: String,
    pub args: Vec<String>,
}

/// `wslMcpServerLaunch(paths, place, mcpServerUrl)`
#[must_use]
pub fn wsl_mcp_server_launch(
    paths: &WslHookPaths,
    place: &CliPlace,
    mcp_server_url: &str,
    platform: Platform,
) -> McpServerLaunch {
    McpServerLaunch {
        command: "sh".to_owned(),
        args: vec![
            cli_path_for_target(&paths.script, Some(place), platform),
            WSL_MCP_REQUEST_HEAD.to_owned(),
            mcp_server_url.to_owned(),
        ],
    }
}

/// `wslStatusLineCommand(paths, place, statusOutputPath)`
#[must_use]
pub fn wsl_status_line_command(
    paths: &WslHookPaths,
    place: &CliPlace,
    status_output_path: &str,
    platform: Platform,
) -> String {
    format!(
        "{} status {}",
        script_head(paths, place, platform),
        quoted_there(status_output_path, place, platform)
    )
}

/// `WslHookRecord`: a file the script published.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct WslHookRecord {
    /// An event's type, or what a request asks for.
    pub head: String,
    pub argument: String,
    /// What the CLI gave the hook.
    pub stdin: String,
}

/// `parseWslHookRecord(content)`
#[must_use]
pub fn parse_wsl_hook_record(content: &str) -> Option<WslHookRecord> {
    let mut parts = content.splitn(4, '\n');
    let version = parts.next()?;
    let [head, argument, stdin] = [parts.next()?, parts.next()?, parts.next()?].map(str::to_owned);
    (version == WSL_HOOK_RECORD_VERSION).then_some(WslHookRecord {
        head,
        argument,
        stdin,
    })
}

/// `wslHookRecordTime(fileName)`: when the hook ran, in milliseconds since 1970. The name starts with the
/// nanoseconds.
#[must_use]
pub fn wsl_hook_record_time(file_name: &str) -> Option<i64> {
    static NAME: LazyLock<Regex> =
        LazyLock::new(|| crate::pattern(r"^([0-9]{13})[0-9]{6}-[0-9]+\."));
    NAME.captures(file_name)?[1].parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::cli_print::tests::facts;
    use crate::agent::cli_target::{SshCliPlace, WslCliPlace};
    use crate::files::MemoryFiles;
    use kangentic_port_fixtures::{Case, load};
    use serde_json::json;

    fn cases(name: &str) -> impl Iterator<Item = Case> {
        load(env!("CARGO_MANIFEST_DIR"), name).into_iter()
    }

    fn distro(networking_mode: NetworkingMode) -> CliPlace {
        let mut facts = facts();
        facts.networking_mode = networking_mode;
        CliPlace::Wsl(WslCliPlace {
            distro: "Ubuntu".to_owned(),
            facts,
            linux_cli_path: None,
        })
    }

    #[test]
    fn has_the_script_of_the_original() {
        for case in cases("wsl-hook-script") {
            case.assert_returns(&WSL_HOOK_SCRIPT);
        }
        assert!(!WSL_HOOK_SCRIPT.contains('\r'));
    }

    #[test]
    fn writes_each_command_as_the_original() {
        const WINDOWS: Platform = Platform::Windows;
        let place = distro(NetworkingMode::Nat);
        for case in cases("wsl-hook-commands") {
            let folder: String = case.argument(0);
            let paths = wsl_hook_paths(&folder, WINDOWS);
            let reply = |kind: &WslHookReplyKind| {
                wsl_hook_reply_command(&paths, &place, *kind, "c3BlYw==", WINDOWS)
            };
            let directives = ["extractTool:eyJ9".to_owned(), "x:y".to_owned()];
            let url = "http://127.0.0.1:4100/mcp/p/s";
            case.assert_returns(&json!({
                "paths": paths,
                "event": wsl_hook_event_command(&paths, &place, "tool_start", &directives, WINDOWS),
                "bareEvent": wsl_hook_event_command(&paths, &place, "idle", &[], WINDOWS),
                "replies": WslHookReplyKind::ALL.iter().map(reply).collect::<Vec<_>>(),
                "server": wsl_mcp_server_launch(&paths, &place, url, WINDOWS),
                "status": wsl_status_line_command(&paths, &place, &format!("{folder}\\status.json"), WINDOWS),
            }));
        }
    }

    #[test]
    fn reaches_the_server_itself_only_on_mirrored_networking() {
        for case in cases("wsl-hook-loopback") {
            let mode = match case.argument::<String>(0).as_str() {
                "mirrored" => NetworkingMode::Mirrored,
                "nat" => NetworkingMode::Nat,
                _ => NetworkingMode::Unknown,
            };
            case.assert_returns(&wsl_reaches_loopback(&distro(mode)));
        }
        let host = CliPlace::Ssh(SshCliPlace {
            host_id: "h".to_owned(),
            home: String::new(),
            shell_name: String::new(),
            local_home: String::new(),
            roots: Vec::new(),
            linux_cli_path: None,
            files: None,
        });
        assert!(!wsl_reaches_loopback(&host));
    }

    /// Settings shows these words when it checks the connection.
    #[test]
    fn a_file_that_is_refused_is_named() {
        let files = MemoryFiles::default();
        files.refuse_next_write("/s/wsl-hooks/wsl-hook.sh");
        let refused = prepare_hook_folder(&files, "/s", Platform::Linux).unwrap_err();
        assert_eq!(
            (refused.call, refused.path.as_str()),
            ("open", "/s/wsl-hooks/wsl-hook.sh")
        );
        assert!(files.exists("/s/wsl-hooks/signal"));
    }

    #[test]
    fn puts_the_script_down_as_the_original() {
        for case in cases("wsl-hook-prepare") {
            let files = MemoryFiles::new(case.files());
            let paths =
                prepare_wsl_hook_transport(&files, &case.argument::<String>(0), Platform::Linux);
            for folder in ["inbox", "requests", "responses"] {
                assert!(files.exists(&format!("/s/wsl-hooks/{folder}")));
            }
            case.assert_result(&paths);
            case.assert_files(&files.left());
        }
        for case in cases("wsl-hook-copy") {
            let files = MemoryFiles::new(case.files());
            // A copy that is the same is not written again.
            if case.argument::<Option<String>>(2).as_deref() == Some("same") {
                files.refuse_next_write("/p/.kangentic/x-wsl-hook.sh");
            }
            let (directory, name): (String, String) = (case.argument(0), case.argument(1));
            case.assert_result(&copy_wsl_hook_script_into(
                &files,
                &directory,
                &name,
                Platform::Linux,
            ));
            case.assert_files(&files.left());
        }
    }

    #[test]
    fn reads_a_record_as_the_original() {
        for case in cases("wsl-hook-record") {
            case.assert_returns(&parse_wsl_hook_record(&case.argument::<String>(0)));
        }
        for case in cases("wsl-hook-record-time") {
            case.assert_returns(&wsl_hook_record_time(&case.argument::<String>(0)));
        }
    }
}
