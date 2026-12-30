//! `mcp-connection-check.ts`: whether agents can reach the app's server.
//!
//! First from this computer, as every agent here does. Then from each WSL distro a CLI's path points into, as that
//! CLI does: through the script that carries hooks and calls out of the distro, or straight to the port when the
//! distro shares this computer's network. The answer to a failure is the error itself, never a diagnosis.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli_target::parse_wsl_cli_path;
use kangentic_agent_common::agent::wsl_distro::{NetworkingMode, WslDistros, describe_wsl_failure};
use kangentic_agent_common::agent::wsl_hook_transport::{
    WSL_MCP_REQUEST_HEAD, WSL_MCP_TOKEN_ENV, prepare_hook_folder,
};
use kangentic_agent_common::files::Files;
use kangentic_agent_common::shared::child_env::{Environment, child_process_env};
use kangentic_agent_common::shared::paths::to_wsl_path;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecOptions, ExecOutput};
use kangentic_agent_copilot::StartRunRelay;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_pty_lifecycle::readers::wsl_mcp_relay::{RelayHttp, RelayPost};
use kangentic_pty_output::process_tag::tag::list_in_wslenv;
use kangentic_remote_link::node_error::file_error;
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{Is, McpConnectionCheck};
use url::Url;

use super::McpServerAddress;
use crate::adapter::unblocked;
use crate::hook::json::{Json, plain_text};

/// The server answers in milliseconds.
const LOOPBACK_TIMEOUT: Duration = Duration::from_secs(3);
/// The first run after a restart of the computer starts WSL itself, which takes seconds.
const DISTRO_TIMEOUT: Duration = Duration::from_secs(30);

/// A project nobody has, for a check while none is open. The server answers 404 to it, and only once it has seen
/// the token, so that answer is as good as any.
const NO_PROJECT_ID: &str = "connection-check";

/// What an agent's client sends first.
const INITIALIZE: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"kangentic-connection-check","version":"1"}}}"#;

/// Runs `wsl.exe` with these arguments, these variables on top of the app's own, and for at most this long.
pub type RunWsl = Arc<
    dyn Fn(Vec<String>, Environment, Duration) -> BoxFuture<'static, Result<ExecOutput, ExecError>>,
>;

/// [`RunWsl`] of this computer.
#[must_use]
pub fn system_wsl(off_main: Arc<OffMain>) -> RunWsl {
    Arc::new(move |args, variables, timeout| {
        let off_main = Arc::clone(&off_main);
        Box::pin(async move {
            let overrides = variables
                .iter()
                .map(|(name, value)| (name.as_str(), Some(value.as_str())));
            let options = ExecOptions {
                env: Some(child_process_env(overrides)),
                timeout: Some(timeout),
                windows_hide: true,
                max_buffer: Some(1024 * 1024),
                ..ExecOptions::default()
            };
            off_main.exec_file_async("wsl.exe", &args, options).await
        })
    })
}

/// `McpConnectionCheckInput`
#[derive(Debug, Clone, Copy)]
pub struct ConnectionQuestion<'a> {
    /// `None` when the server did not start.
    pub server: Option<&'a McpServerAddress>,
    /// Why it did not, when that is known.
    pub start_failure: Option<&'a str>,
    /// The open project.
    pub project_id: Option<&'a str>,
    pub distros: &'a [String],
    /// Whether to check a distro that does not run, which starts it. Only a check the user asked for does.
    pub start_stopped_distros: bool,
}

/// `wslDistrosOfCliPaths(cliPaths, supportsWsl)`: each distro once, as the first path spells it.
///
/// The path of an agent that cannot run from WSL never names one, because that agent starts on this computer.
pub fn wsl_distros_of_cli_paths<'a>(
    cli_paths: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
    supports_wsl: impl Fn(&str) -> bool,
    platform: Platform,
) -> Vec<String> {
    let mut distros: Vec<String> = Vec::new();
    for (agent, path) in cli_paths {
        if !supports_wsl(agent) {
            continue;
        }
        let Some(found) = parse_wsl_cli_path(path, platform) else {
            continue;
        };
        let is_same = |distro: &String| distro.to_lowercase() == found.distro.to_lowercase();
        if !distros.iter().any(is_same) {
            distros.push(found.distro);
        }
    }
    distros
}

/// The check, and what it works with. The app has one.
pub struct ConnectionCheck {
    pub http: Rc<dyn RelayHttp>,
    pub distros: Arc<WslDistros>,
    pub run_wsl: RunWsl,
    /// Answers the script in a folder until it is dropped.
    pub start_relay: StartRunRelay,
    pub files: Arc<dyn Files>,
    /// `os.tmpdir()`, on a drive of this computer that a distro reaches as `/mnt/...`.
    pub temp_directory: String,
    /// `WSLENV` of the app itself.
    pub inherited_wslenv: Option<String>,
    pub platform: Platform,
}

impl ConnectionCheck {
    /// `checkMcpConnection(input)`. The first failure ends it.
    pub async fn check(&self, question: ConnectionQuestion<'_>) -> McpConnectionCheck {
        match self.failure(question).await {
            None => McpConnectionCheck::Connected { connected: Is },
            Some(error) => McpConnectionCheck::NotConnected {
                connected: Is,
                error,
            },
        }
    }

    async fn failure(&self, question: ConnectionQuestion<'_>) -> Option<String> {
        let Some(server) = question.server else {
            let reason = question
                .start_failure
                .unwrap_or("The MCP server did not start.");
            return Some(reason.to_owned());
        };
        let url = server.url_for_project(question.project_id.unwrap_or(NO_PROJECT_ID));
        let loopback_error =
            self.loopback_error(&url, &server.token, question.project_id.is_none());
        // An error with no text counts as none, as in the original.
        let is_told = |error: &String| !error.is_empty();
        if let Some(error) = loopback_error.await.filter(is_told) {
            return Some(error);
        }
        for distro in question.distros {
            if !question.start_stopped_distros && !self.distros.is_running(distro).await {
                continue;
            }
            let distro_error = self.distro_error(distro, &url, &server.token);
            if let Some(error) = distro_error.await.filter(is_told) {
                return Some(format!("From {distro}: {error}"));
            }
        }
        None
    }

    async fn loopback_error(&self, url: &str, token: &str, has_no_project: bool) -> Option<String> {
        let post = RelayPost {
            url: url.to_owned(),
            token: token.to_owned(),
            body: INITIALIZE.to_owned(),
            timeout: LOOPBACK_TIMEOUT,
        };
        match self.http.post(post).await {
            Err(error) => Some(describe_failure(&error)),
            Ok(answer) if (200..300).contains(&answer.status) => None,
            Ok(answer) if has_no_project && answer.status == 404 => None,
            Ok(answer) => Some(format!("HTTP {} from {url}", answer.status)),
        }
    }

    async fn distro_error(&self, distro: &str, url: &str, token: &str) -> Option<String> {
        match self.distros.resolve_facts(distro).await {
            Err(error) => Some(error.to_string()),
            Ok(facts) if facts.networking_mode == NetworkingMode::Mirrored => {
                self.at_shared_port(distro, url).await
            }
            Ok(_) => self.through_script(distro, url, token).await,
        }
    }

    /// `checkMirroredLoopback`: the distro has this computer's network, so its CLI calls the address itself.
    async fn at_shared_port(&self, distro: &str, url: &str) -> Option<String> {
        let port = Url::parse(url).ok().and_then(|url| url.port());
        let port = port.map_or_else(String::new, |port| port.to_string());
        // The port is an argument, never in the script's text.
        let script = r#"exec 3<>"/dev/tcp/127.0.0.1/$1""#;
        let args = ["-d", distro, "-e", "bash", "-c", script, "bash", &port];
        let variables = Environment::from_iter([("WSL_UTF8".to_owned(), "1".to_owned())]);
        let run = (self.run_wsl)(args.map(str::to_owned).to_vec(), variables, DISTRO_TIMEOUT);
        run.await.err().map(|error| describe_run(&error))
    }

    /// `checkThroughBridge`: the script an agent's CLI there runs, with a folder and a relay of its own.
    async fn through_script(&self, distro: &str, url: &str, token: &str) -> Option<String> {
        let prefix = self
            .platform
            .join(&[&self.temp_directory, "kangentic-mcp-check-"]);
        let files = Arc::clone(&self.files);
        let made = unblocked(move || {
            let made = files.create_temp_directory(&prefix);
            made.map_err(|error| {
                file_error(&error, "mkdtemp", Some(&format!("{prefix}XXXXXX"))).to_string()
            })
        });
        let directory = match made.await {
            Ok(directory) => directory,
            Err(error) => return Some(error),
        };
        let error = self.in_directory(&directory, distro, url, token).await;
        let files = Arc::clone(&self.files);
        // One that stays costs a small folder among the temporary files.
        let _ = unblocked(move || files.remove_tree(&directory)).await;
        error
    }

    async fn in_directory(
        &self,
        directory: &str,
        distro: &str,
        url: &str,
        token: &str,
    ) -> Option<String> {
        let (files, inside, platform) =
            (Arc::clone(&self.files), directory.to_owned(), self.platform);
        let prepared = unblocked(move || prepare_hook_folder(&*files, &inside, platform));
        let paths = match prepared.await {
            Ok(paths) => paths,
            Err(refused) => {
                let error = file_error(&refused.error, refused.call, Some(&refused.path));
                return Some(error.to_string());
            }
        };
        let events = self.platform.join(&[directory, "events.jsonl"]);
        let relay = (self.start_relay)(directory, &events);
        // The token goes through a variable, because any program can read another's arguments.
        let mut variables = Environment::from_iter([
            ("WSL_UTF8".to_owned(), "1".to_owned()),
            (WSL_MCP_TOKEN_ENV.to_owned(), token.to_owned()),
        ]);
        let inherited = self.inherited_wslenv.as_deref();
        list_in_wslenv(&mut variables, &[WSL_MCP_TOKEN_ENV], inherited, "u");
        let script = format!(r#"printf '%s\n' "$1" | sh "$2" {WSL_MCP_REQUEST_HEAD} "$3""#);
        let path = to_wsl_path(&paths.script);
        let args = [
            "-d", distro, "-e", "sh", "-c", &script, "sh", INITIALIZE, &path, url,
        ];
        let run = (self.run_wsl)(args.map(str::to_owned).to_vec(), variables, DISTRO_TIMEOUT);
        let answered = run.await;
        drop(relay);
        match answered {
            Ok(output) => script_error(&output),
            Err(error) => Some(describe_run(&error)),
        }
    }
}

/// `bridgeAnswerError(output)`: `None` for an answer. Anything else is the error, word for word.
fn script_error(output: &ExecOutput) -> Option<String> {
    let first_line = |text: &str| {
        let mut lines = text.split('\n').map(trim);
        lines.find(|line| !line.is_empty()).map(str::to_owned)
    };
    let Some(line) = first_line(&output.stdout) else {
        let error = first_line(&output.stderr);
        return Some(error.unwrap_or_else(|| "The MCP bridge printed no answer.".to_owned()));
    };
    let answer = Json::parse(&line).unwrap_or(Json::Null);
    if answer.named("result").is_some() {
        return None;
    }
    let message = answer
        .named("error")
        .and_then(|error| error.named("message"));
    Some(message.and_then(Json::as_text).map_or(line, plain_text))
}

/// `describeWslRun(error)`
fn describe_run(error: &ExecError) -> String {
    match error {
        ExecError::Failed(failure) if failure.killed => {
            format!("wsl.exe gave no answer in {} s.", DISTRO_TIMEOUT.as_secs())
        }
        error => describe_wsl_failure(error),
    }
}

/// `describeFailure(error)`: with what caused it, because Node's `fetch` says only that it failed.
fn describe_failure(error: &Caught) -> String {
    let message = &error.error().message;
    let cause = error.cause().filter(|cause| cause.is_error());
    match cause.map(|cause| &cause.error().message) {
        Some(cause) if !cause.is_empty() && cause != message => format!("{message}: {cause}"),
        _ => message.clone(),
    }
}
