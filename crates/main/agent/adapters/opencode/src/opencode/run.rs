//! The headless runs of `opencode-adapter.ts`: a title for a task, and an answer to a question.

use std::sync::{Arc, Mutex, PoisonError};

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_print::{CliStart, RunCliPrintOptions};
use kangentic_agent_common::agent::cli::cli_target::CliTarget;
use kangentic_agent_common::agent::prompt::auto_name::{build_summarize_prompt, title_from_answer};
use kangentic_agent_launch::answer::{
    ANSWER_STREAM_OUTPUT_BUDGET, StreamLines, run_cli_print_answer,
};
use kangentic_agent_launch::hooks::{
    KangenticMcpServer, McpServerInput, kangentic_mcp_server, start_run_mcp_relay,
};
use serde_json::{Map, Value, json};
use tokio::task::spawn_blocking;

use super::adapter::OpenCodeAdapter;
use super::answer::{extract_open_code_answer, open_code_answer_events, open_code_session_id};
use super::command::open_code_kangentic_mcp_entry;
use super::version::{is_open_code_v2, open_code_has_archived_run};
use crate::js;
use crate::spawn::{AgentRunError, AnswerOptions, AnswerRetrieval, full};

/// `/^[\w<others>]+$/`
fn is_word(text: &str, others: &[u8]) -> bool {
    let is_allowed =
        |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || others.contains(&byte);
    !text.is_empty() && text.bytes().all(is_allowed)
}

/// `openCodeAnswerArgs({ model, effort, version })`
#[must_use]
pub fn open_code_answer_args(
    model: Option<&str>,
    effort: Option<&str>,
    version: Option<&str>,
) -> Vec<String> {
    let is_version_2 = is_open_code_v2(version);
    let mut args = vec!["run", "--agent", "plan", "--format", "json"];
    args.push(if is_version_2 {
        "--standalone"
    } else {
        "--pure"
    });
    if open_code_has_archived_run(version) {
        args.push("--archived");
    }
    let mut args: Vec<String> = args.into_iter().map(str::to_owned).collect();
    if let Some(model) = full(model.map(js::trim)) {
        let effort = effort
            .map(js::trim)
            .filter(|effort| is_version_2 && is_word(effort, b".-"));
        let model = effort.map_or_else(|| model.to_owned(), |effort| format!("{model}#{effort}"));
        args.extend(["--model".to_owned(), model]);
    }
    args
}

/// `openCodeSessionDeleteArgs(sessionId, openCode2)`
#[must_use]
pub fn open_code_session_delete_args(session_id: &str, open_code_2: bool) -> Vec<String> {
    let own_server = open_code_2.then_some("--standalone");
    let args = ["session", "delete", session_id]
        .into_iter()
        .chain(own_server);
    args.map(str::to_owned).collect()
}

/// `openCodeAnswerConfig(server, openCode2)`: OpenCode 2 lets its plan agent run a shell and edit, unless it is told
/// not to. `None` when there is nothing to tell it.
#[must_use]
pub fn open_code_answer_config(
    server: Option<&KangenticMcpServer>,
    open_code_2: bool,
) -> Option<Value> {
    let mut config = Map::new();
    if open_code_2 {
        let deny = |action: &str| json!({ "action": action, "resource": "*", "effect": "deny" });
        config.insert(
            "permissions".to_owned(),
            json!([deny("shell"), deny("edit")]),
        );
    }
    if let Some(server) = server {
        let entry = open_code_kangentic_mcp_entry(server);
        config.insert("mcp".to_owned(), json!({ "kangentic": entry }));
    }
    (!config.is_empty()).then_some(Value::Object(config))
}

struct Question<'a> {
    prompt: String,
    cli_path: &'a str,
    cwd: &'a str,
    model: Option<&'a str>,
    cli_target: Option<CliTarget>,
}

impl OpenCodeAdapter {
    /// `summarize(prompt, cliPath, cwd, options)`: a title for a task. Of the options it reads the effort and the
    /// run's folder.
    ///
    /// # Errors
    /// When the run gave no title.
    pub async fn summarize(
        &self,
        prompt: &str,
        cli_path: &str,
        cwd: &str,
        model: Option<&str>,
        options: AnswerOptions<'_>,
    ) -> Result<String, AgentRunError> {
        let options = AnswerOptions {
            retrieval: None,
            on_event: None,
            ..options
        };
        let prompt = build_summarize_prompt(prompt);
        let answer = self.answer_from_context(prompt, cli_path, cwd, model, options);
        Ok(title_from_answer(&answer.await?)?)
    }

    /// `answerFromContext(prompt, cliPath, cwd, model, options)`: one run, whose session is deleted afterwards.
    ///
    /// # Errors
    /// When the run gave no answer.
    pub async fn answer_from_context(
        &self,
        prompt: String,
        cli_path: &str,
        cwd: &str,
        model: Option<&str>,
        options: AnswerOptions<'_>,
    ) -> Result<String, AgentRunError> {
        let targets = &self.services.targets;
        let cli_target = targets.resolve_cli_target(Some(cli_path), true).await?;
        let own_directory = full(options.run_directory);
        // An OpenCode in a distro reaches the tools through files, which need a folder of the run's own.
        let needs_directory =
            options.retrieval.is_some() && cli_target.is_some() && own_directory.is_none();
        let question = Question {
            prompt,
            cli_path,
            cwd,
            model,
            cli_target,
        };
        if !needs_directory {
            let directory = own_directory.unwrap_or(cwd).to_owned();
            return self.answer(question, options, directory).await;
        }
        let answers = &self.services.answers;
        let answer = answers
            .with_answer_run_directory(|directory| self.answer(question, options, directory));
        answer.await
    }

    async fn mcp_server(
        &self,
        retrieval: AnswerRetrieval<'_>,
        cli_target: Option<&CliTarget>,
        directory: &str,
    ) -> Result<KangenticMcpServer, AgentRunError> {
        let (disk, platform) = (Arc::clone(&self.services.disk), self.services.platform);
        let (url, token) = (retrieval.url.to_owned(), retrieval.token.to_owned());
        let (target, directory) = (cli_target.cloned(), directory.to_owned());
        let made = spawn_blocking(move || {
            let input = McpServerInput {
                url: &url,
                token: &token,
                place: target.as_ref().map(CliTarget::place),
                directory: &directory,
            };
            kangentic_mcp_server(&*disk, platform, input)
        });
        Ok(made.await.map_err(std::io::Error::from)??)
    }

    async fn answer(
        &self,
        question: Question<'_>,
        options: AnswerOptions<'_>,
        directory: String,
    ) -> Result<String, AgentRunError> {
        let Question {
            prompt,
            cli_path,
            cwd,
            model,
            cli_target,
        } = question;
        let server = match options.retrieval {
            Some(retrieval) => Some(
                self.mcp_server(retrieval, cli_target.as_ref(), &directory)
                    .await?,
            ),
            None => None,
        };
        let version = self.version_for(cli_path).await;
        let is_version_2 = is_open_code_v2(version.as_deref());
        let config = open_code_answer_config(server.as_ref(), is_version_2);
        let env = config.map(|config| {
            (
                "OPENCODE_CONFIG_CONTENT".to_owned(),
                Some(config.to_string()),
            )
        });
        let relay = start_run_mcp_relay(
            &directory,
            self.services.platform,
            server.as_ref(),
            |directory, events_path| (self.services.start_hook_inbox)(directory, events_path),
        );
        let start = CliStart {
            cli_path: cli_path.to_owned(),
            args: open_code_answer_args(model, options.effort, version.as_deref()),
            cwd: cwd.to_owned(),
            env: IndexMap::from_iter(env),
            cli_target,
        };
        let session_id: Arc<Mutex<Option<String>>> = Arc::default();
        let seen = Arc::clone(&session_id);
        let mut on_event = options.on_event;
        let mut lines = StreamLines::default();
        let on_chunk = move |chunk: &str| {
            lines.push(chunk, |line| {
                let mut seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
                if seen.is_none() {
                    *seen = open_code_session_id(line);
                }
                drop(seen);
                if let (Some(on_event), Some(event)) =
                    (&mut on_event, open_code_answer_events(line))
                {
                    on_event(event);
                }
            });
        };
        let run = RunCliPrintOptions {
            start: start.clone(),
            prompt,
            extract_raw: Some(Box::new(|stdout| Ok(extract_open_code_answer(stdout)?))),
            output_budget: Some(ANSWER_STREAM_OUTPUT_BUDGET),
            on_chunk: Some(Box::new(on_chunk)),
            ..RunCliPrintOptions::default()
        };
        let answer = run_cli_print_answer(&self.services.runs, run).await;
        drop(relay);
        let session_id = session_id
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(session_id) = session_id.filter(|id| is_word(id, b"-")) {
            let delete = CliStart {
                args: open_code_session_delete_args(&session_id, is_version_2),
                env: IndexMap::new(),
                ..start
            };
            // The answer counts, also when its session stays.
            let _ = self.services.runs.start_cli_cleanup(&delete);
        }
        Ok(answer?)
    }
}
