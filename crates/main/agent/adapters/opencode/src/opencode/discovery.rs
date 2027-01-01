//! `capability-discovery.ts`: the models an OpenCode lists, and whether it takes one.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::{CliTarget, ExecCliOptions};
use kangentic_agent_common::agent::prompt::answer_run_directory::AnswerDirectoryError;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::child_env::{Environment, child_process_env_over};
use kangentic_agent_common::utility_process::off_main_exec::ExecOptions;
use kangentic_shared_domain::utils::quote_cmd_executable;
use kangentic_shared_types::{AgentCapabilities, Number};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::task::spawn_blocking;

use super::plugin::build_hooks;
use super::version::is_open_code_v2;
use crate::js;
use crate::spawn::{AdapterServices, full};

const HELP_TIMEOUT: Duration = Duration::from_secs(5);
const HELP_MAX_BUFFER: usize = 1024 * 1024;
const MODELS_TIMEOUT: Duration = Duration::from_secs(10);
const MODELS_MAX_BUFFER: usize = 16 * 1024 * 1024;

/// `OpenCodeModelInventory`
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenCodeModelInventory {
    pub models: Vec<String>,
    /// By the model's id. A model without a name has none.
    pub display_names: IndexMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort_levels_by_model: Option<IndexMap<String, Vec<String>>>,
}

impl OpenCodeModelInventory {
    fn or_none(self) -> Option<Self> {
        (!self.models.is_empty()).then_some(self)
    }
}

/// `uniqueDisplayNames(entries)`: two models of one name get their provider's behind it.
fn unique_display_names(models: &[(String, Option<String>)]) -> IndexMap<String, String> {
    let mut counts: HashMap<&str, u32> = HashMap::new();
    for name in models.iter().filter_map(|(_, name)| name.as_deref()) {
        *counts.entry(name).or_default() += 1;
    }
    let named = models.iter().filter_map(|(id, name)| {
        let name = name.as_deref()?;
        let provider = id.split('/').next().unwrap_or_default();
        let shown = if counts[name] > 1 {
            format!("{name} ({provider})")
        } else {
            name.to_owned()
        };
        Some((id.clone(), shown))
    });
    named.collect()
}

/// `parseOpenCodeModels(output)`: a line with the id of each model, and with `--verbose` its record below it.
#[must_use]
pub fn parse_open_code_models(output: &str) -> OpenCodeModelInventory {
    static MODEL_ID_LINE: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r#"^[^\s{}"[\]]+\/\S+$"#, ""));
    let output = output.replace("\r\n", "\n");
    let mut lines = output.split('\n').peekable();
    let mut models = Vec::new();
    let mut seen = HashSet::new();
    while let Some(line) = lines.next() {
        let id = js::trim(line);
        if !MODEL_ID_LINE.is_match(id) {
            continue;
        }
        let mut name = None;
        if lines.peek().is_some_and(|line| line.starts_with('{')) {
            let mut block = Vec::new();
            for line in lines.by_ref() {
                block.push(line);
                if line.starts_with('}') {
                    break;
                }
            }
            let record = js::parse_json(&block.join("\n")).unwrap_or_default();
            let given = record.get("name").and_then(Value::as_str);
            name = full(given.map(js::trim)).map(str::to_owned);
        }
        if seen.insert(id) {
            models.push((id.to_owned(), name));
        }
    }
    OpenCodeModelInventory {
        display_names: unique_display_names(&models),
        models: models.into_iter().map(|(id, _)| id).collect(),
        effort_levels_by_model: None,
    }
}

/// `OpenCodeCatalogModel`: a model of the file this app's plugin writes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenCodeCatalogModel {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub variants: Vec<String>,
    /// 0 when it is not known.
    pub context: Number,
}

/// `parseOpenCodeCatalog(raw)`: empty for any other file.
#[must_use]
pub fn parse_open_code_catalog(raw: &str) -> Vec<OpenCodeCatalogModel> {
    let catalog = js::parse_json(raw).unwrap_or_default();
    if catalog
        .get("kangenticOpenCodeCatalog")
        .and_then(Value::as_f64)
        != Some(1.0)
    {
        return Vec::new();
    }
    let models = catalog.get("models").and_then(Value::as_array);
    let models = models.into_iter().flatten().filter_map(|model| {
        let text = |name| model.get(name).and_then(Value::as_str);
        let id = text("id").filter(|id| id.contains('/'))?;
        let variants = model.get("variants").and_then(Value::as_array);
        let variants = variants.into_iter().flatten().filter_map(Value::as_str);
        Some(OpenCodeCatalogModel {
            id: id.to_owned(),
            model_id: text("modelId").map(str::to_owned),
            name: full(text("name").map(js::trim)).map(str::to_owned),
            variants: variants
                .filter(|variant| !variant.is_empty())
                .map(str::to_owned)
                .collect(),
            context: Number::new(js::positive_number(model.get("context"))),
        })
    });
    models.collect()
}

/// `openCodeV2Inventory(listing, catalog)`: the models OpenCode 2 printed, with what the catalog knows of each.
#[must_use]
pub fn open_code_v2_inventory(
    listing: &str,
    catalog: &[OpenCodeCatalogModel],
) -> OpenCodeModelInventory {
    let models = parse_open_code_models(listing).models;
    let by_id: HashMap<&str, &OpenCodeCatalogModel> = catalog
        .iter()
        .map(|model| (model.id.as_str(), model))
        .collect();
    let named: Vec<_> = models
        .iter()
        .map(|id| {
            let known = by_id.get(id.as_str());
            (id.clone(), known.and_then(|model| model.name.clone()))
        })
        .collect();
    let variants = models.iter().filter_map(|id| {
        let variants = &by_id.get(id.as_str())?.variants;
        (!variants.is_empty()).then(|| (id.clone(), variants.clone()))
    });
    let variants: IndexMap<_, _> = variants.collect();
    OpenCodeModelInventory {
        display_names: unique_display_names(&named),
        effort_levels_by_model: (!variants.is_empty()).then_some(variants),
        models,
    }
}

/// How a CLI of this computer is run.
#[derive(Debug, Default)]
struct LocalRun {
    cwd: Option<String>,
    env: Option<Environment>,
}

/// Asks a CLI what it can do. Kilo's is asked the same way.
#[derive(Clone)]
pub struct OpenCodeDiscovery {
    services: AdapterServices,
}

impl OpenCodeDiscovery {
    #[must_use]
    pub const fn new(services: AdapterServices) -> Self {
        Self { services }
    }

    /// Where the CLI is, when that is a distro. `Err` when the distro could not be read.
    async fn target(&self, cli_path: &str) -> Result<Option<CliTarget>, ()> {
        let target = self
            .services
            .targets
            .resolve_cli_target(Some(cli_path), true);
        target.await.map_err(drop)
    }

    /// `readCliOutput(...)`. `None` when the run failed.
    async fn output(
        &self,
        cli_path: &str,
        target: Option<&CliTarget>,
        args: &[&str],
        (timeout, max_buffer): (Duration, usize),
        local: LocalRun,
    ) -> Option<String> {
        let words: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
        if let Some(target) = target {
            let options = ExecCliOptions {
                timeout,
                max_buffer: Some(max_buffer),
                ..ExecCliOptions::default()
            };
            let run = self
                .services
                .targets
                .exec_cli_for_target(target, &words, options);
            return Some(run.await.ok()?.stdout);
        }
        let is_windows = self.services.platform.is_windows();
        let options = ExecOptions {
            cwd: local.cwd,
            env: Some(local.env.unwrap_or_else(|| (self.services.environment)())),
            timeout: Some(timeout),
            max_buffer: Some(max_buffer),
            windows_hide: is_windows,
        };
        let off_main = &self.services.detection.off_main;
        let output = if is_windows {
            let line = format!("{} {}", quote_cmd_executable(cli_path), args.join(" "));
            off_main.exec_async(&line, options).await
        } else {
            off_main.exec_file_async(cli_path, &words, options).await
        };
        Some(output.ok()?.stdout)
    }

    /// `discoverOpenCodeModels(cliPath, cliVersion)`. `None` when the CLI lists none.
    pub async fn models(
        &self,
        cli_path: &str,
        cli_version: Option<&str>,
    ) -> Option<OpenCodeModelInventory> {
        const LIMITS: (Duration, usize) = (MODELS_TIMEOUT, MODELS_MAX_BUFFER);
        let target = self.target(cli_path).await.ok()?;
        if !is_open_code_v2(cli_version) {
            let args = ["models", "--verbose"];
            let output = self.output(
                cli_path,
                target.as_ref(),
                &args,
                LIMITS,
                LocalRun::default(),
            );
            return parse_open_code_models(&output.await?).or_none();
        }
        let args = ["models", "--standalone"];
        if target.is_some() {
            let output = self.output(
                cli_path,
                target.as_ref(),
                &args,
                LIMITS,
                LocalRun::default(),
            );
            return open_code_v2_inventory(&output.await?, &[]).or_none();
        }
        let answers = &self.services.answers;
        let answer_home = answers.ensure_answer_home_directory().await.ok()?;
        self.install_plugin(&answer_home).await;
        let listed = answers.with_answer_run_directory(|run_directory| async move {
            let catalog_path = self
                .services
                .platform
                .join(&[&run_directory, "opencode-catalog.json"]);
            let variable = (
                "KANGENTIC_OPENCODE_CATALOG_PATH",
                Some(catalog_path.as_str()),
            );
            let local = LocalRun {
                cwd: Some(answer_home),
                env: Some(child_process_env_over(
                    &(self.services.environment)(),
                    [variable],
                )),
            };
            let Some(output) = self.output(cli_path, None, &args, LIMITS, local).await else {
                return Ok::<_, AnswerDirectoryError>(None);
            };
            let disk = Arc::clone(&self.services.disk);
            let catalog = spawn_blocking(move || disk.read_text(&catalog_path).ok()).await;
            let catalog = catalog.ok().flatten().unwrap_or_default();
            Ok(open_code_v2_inventory(&output, &parse_open_code_catalog(&catalog)).or_none())
        });
        listed.await.ok().flatten()
    }

    /// Puts the plugin that writes the catalog where OpenCode 2 finds it.
    async fn install_plugin(&self, answer_home: &str) {
        let (services, folder) = (self.services.clone(), answer_home.to_owned());
        let installed = spawn_blocking(move || {
            build_hooks(
                &*services.disk,
                services.platform,
                &services.plugins,
                &folder,
                true,
            );
        });
        // Without the plugin there is a list, and no catalog.
        let _ = installed.await;
    }

    /// `discoverOpenCodeCapabilities(cliPath, cliVersion)`
    pub async fn capabilities(
        &self,
        cli_path: &str,
        cli_version: Option<&str>,
    ) -> AgentCapabilities {
        static MODEL_FLAG: LazyLock<JsRegex> = LazyLock::new(|| {
            JsRegex::new(r"--model\s+<|--model\s+[A-Za-z]|-m\s+<|-m\s+[A-Za-z]", "")
        });
        let found = |supports_model: bool, effort_follows_model: Option<bool>| AgentCapabilities {
            supports_model_override: Some(supports_model),
            effort_levels: Some(Vec::new()),
            session_effort_follows_model: effort_follows_model,
            ..AgentCapabilities::default()
        };
        if is_open_code_v2(cli_version) {
            return found(true, Some(true));
        }
        let limits = (HELP_TIMEOUT, HELP_MAX_BUFFER);
        let help = match self.target(cli_path).await {
            Ok(target) => {
                self.output(
                    cli_path,
                    target.as_ref(),
                    &["--help"],
                    limits,
                    LocalRun::default(),
                )
                .await
            }
            Err(()) => None,
        };
        found(help.is_some_and(|help| MODEL_FLAG.is_match(&help)), None)
    }
}
