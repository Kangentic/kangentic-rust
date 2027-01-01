//! `capability-discovery.ts`: the models Ollama has, and the levels its `--think` takes.

use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliTarget, CliTargets, ExecCliOptions};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::ExecOptions;
use kangentic_shared_domain::js;
use kangentic_shared_domain::utils::quote_cmd_executable;
use kangentic_shared_types::AgentCapabilities;

use crate::pattern;

const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_BUFFER: usize = 1024 * 1024;

/// `parseOllamaThinkLevels(helpText)`. `true` and `false` are a switch and no level.
#[must_use]
pub fn parse_ollama_think_levels(help_text: &str) -> Vec<String> {
    pattern!(THINK_LINE, r"^\s*--think(?![\w-])");
    pattern!(WORDS_WITH_SLASHES, r"[a-z]+(?:\/[a-z]+)+", "gi");
    let mut levels = Vec::new();
    let Some(line) = help_text.split('\n').find(|line| THINK_LINE.is_match(line)) else {
        return levels;
    };
    let groups = WORDS_WITH_SLASHES.all(line).into_iter();
    for level in groups
        .flat_map(|group| group.split('/'))
        .map(str::to_lowercase)
    {
        if level != "true" && level != "false" && !levels.contains(&level) {
            levels.push(level);
        }
    }
    levels
}

/// `parseOllamaModelList(stdout)`: the first column of `ollama list`, without its heading.
#[must_use]
pub fn parse_ollama_model_list(stdout: &str) -> Vec<String> {
    pattern!(FIRST_COLUMN, r"^\S+");
    let lines = stdout.split('\n').map(js::trim);
    let names = lines.filter_map(|line| FIRST_COLUMN.group(line, 0));
    let mut models: Vec<String> = names
        .filter(|name| *name != "NAME")
        .map(str::to_owned)
        .collect();
    models.sort_by(|left, right| js::compare_units(left, right));
    models.dedup();
    models
}

/// What an Ollama said of itself.
#[derive(Debug, Clone, PartialEq)]
pub struct OllamaDiscovery {
    pub capabilities: AgentCapabilities,
    /// `None` when its help could not be read, which is not the same as a help that names no level.
    pub think_levels: Option<Vec<String>>,
}

/// Runs the Ollama of a path.
#[derive(Clone)]
pub struct OllamaCli {
    pub off_main: Arc<OffMain>,
    pub targets: Arc<CliTargets>,
    pub platform: Platform,
}

impl OllamaCli {
    /// `readCliOutput(cliPath, args, timeoutMs, knownTarget)`. `None` when the run failed.
    async fn output(
        &self,
        cli_path: &str,
        args: &[&str],
        known_target: Option<&CliTarget>,
    ) -> Option<String> {
        let words: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
        let target = match known_target {
            Some(target) => Some(target.clone()),
            None => self
                .targets
                .resolve_cli_target(Some(cli_path), true)
                .await
                .ok()?,
        };
        if let Some(target) = target {
            let options = ExecCliOptions {
                timeout: TIMEOUT,
                max_buffer: Some(MAX_BUFFER),
                ..ExecCliOptions::default()
            };
            let run = self.targets.exec_cli_for_target(&target, &words, options);
            return Some(run.await.ok()?.stdout);
        }
        let options = ExecOptions {
            timeout: Some(TIMEOUT),
            max_buffer: Some(MAX_BUFFER),
            windows_hide: self.platform.is_windows(),
            ..ExecOptions::default()
        };
        let output = if self.platform.is_windows() {
            let line = format!("{} {}", quote_cmd_executable(cli_path), args.join(" "));
            self.off_main.exec_async(&line, options).await
        } else {
            self.off_main
                .exec_file_async(cli_path, &words, options)
                .await
        };
        Some(output.ok()?.stdout)
    }

    /// `discoverOllama(cliPath, target)`. A run that fails takes only its own part away.
    pub async fn discover(&self, cli_path: &str, target: Option<&CliTarget>) -> OllamaDiscovery {
        let (models, help) = tokio::join!(
            self.output(cli_path, &["list"], target),
            self.output(cli_path, &["run", "--help"], target),
        );
        let models = models.map_or_else(Vec::new, |stdout| parse_ollama_model_list(&stdout));
        let think_levels = help.map(|help| parse_ollama_think_levels(&help));
        OllamaDiscovery {
            capabilities: AgentCapabilities {
                supports_model_override: Some(true),
                models: Some(models).filter(|models| !models.is_empty()),
                effort_levels: Some(think_levels.clone().unwrap_or_default()),
                ..AgentCapabilities::default()
            },
            think_levels,
        }
    }
}
