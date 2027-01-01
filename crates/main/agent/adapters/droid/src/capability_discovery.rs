//! `capability-discovery.ts`: the models Droid lists in `droid exec --help`, each with the efforts it takes.
//!
//! They are for the runs without a terminal. A session has no flag for the model, so nothing here offers one for it.

use std::collections::HashMap;
use std::fmt;
use std::pin::Pin;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliTargets, ExecCliOptions};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::ExecOptions;
use kangentic_shared_domain::js;
use kangentic_shared_domain::utils::quote_cmd_executable;
use kangentic_shared_types::AgentCapabilities;
use tokio::sync::OnceCell;

use crate::turns::locked;

const HELP_TIMEOUT: Duration = Duration::from_secs(5);
const HELP_MAX_BUFFER: usize = 1024 * 1024;

/// What every object of JavaScript has. A bug kept from the original: it looks for an id among the names it has read,
/// finds one of these there, and leaves such a model out.
const NAMES_OF_EVERY_OBJECT: [&str; 12] = [
    "constructor",
    "hasOwnProperty",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "toLocaleString",
    "toString",
    "valueOf",
    "__defineGetter__",
    "__defineSetter__",
    "__lookupGetter__",
    "__lookupSetter__",
    "__proto__",
];

/// The models of the help text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DroidModelList {
    /// Each model's id, with the name Droid shows for it.
    pub display_names: IndexMap<String, String>,
    /// The efforts of each model that has some.
    pub effort_levels: IndexMap<String, Vec<String>>,
}

/// The part of the help a line is in. It ends at the first line that is not one of its rows.
enum Block {
    Models,
    Details,
}

/// Reads the models out of what `droid exec --help` prints.
#[must_use]
pub fn parse_droid_exec_help_models(help_text: &str) -> DroidModelList {
    static LINE_END: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\r?\n", ""));
    static MODEL: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^\s+(\S+)\s{2,}(\S.*?)\s*$", ""));
    static DEFAULT_MARK: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"\s*\(default\)\s*$", "i"));
    static DETAIL: LazyLock<JsRegex> = LazyLock::new(|| {
        let row = r"^\s*-\s+(.+?):\s+supports reasoning:\s*(Yes|No)\b.*?supported:\s*\[([^\]]*)\]";
        JsRegex::new(row, "i")
    });
    let mut display_names: IndexMap<String, String> = IndexMap::new();
    let mut levels_by_name: HashMap<String, Vec<String>> = HashMap::new();
    let mut block = None;
    for line in LINE_END.split(help_text) {
        match js::trim(line) {
            "Available Models:" | "Custom Models:" => {
                block = Some(Block::Models);
                continue;
            }
            "Model details:" => {
                block = Some(Block::Details);
                continue;
            }
            _ => {}
        }
        match block {
            Some(Block::Details) => {
                let Some(detail) = DETAIL.captures(line) else {
                    block = None;
                    continue;
                };
                let levels = detail[3]
                    .split(',')
                    .map(js::trim)
                    .filter(|level| !level.is_empty());
                let levels: Vec<String> = levels.map(str::to_owned).collect();
                if detail[2].eq_ignore_ascii_case("yes") && !levels.is_empty() {
                    levels_by_name.insert(js::trim(&detail[1]).to_owned(), levels);
                }
            }
            Some(Block::Models) => {
                let Some(row) = MODEL.captures(line) else {
                    block = None;
                    continue;
                };
                let id = &row[1];
                if !display_names.contains_key(id) && !NAMES_OF_EVERY_OBJECT.contains(&id) {
                    display_names.insert(id.to_owned(), DEFAULT_MARK.replace(&row[2], ""));
                }
            }
            None => {}
        }
    }
    // The details name a model as it is shown. Two models with one name take no efforts, because the row does not say
    // which of them it is for.
    let models_named = |name: &String| {
        display_names
            .values()
            .filter(|other| *other == name)
            .count()
    };
    let effort_levels = display_names
        .iter()
        .filter(|(_, name)| models_named(name) == 1)
        .filter_map(|(id, name)| Some((id.clone(), levels_by_name.get(name)?.clone())))
        .collect();
    DroidModelList {
        display_names,
        effort_levels,
    }
}

/// Reads the help of the Droid at a path. `None` when the run fails.
pub type ReadDroidHelp =
    Arc<dyn Fn(String) -> Pin<Box<dyn Future<Output = Option<String>> + Send>> + Send + Sync>;

/// Runs `droid exec --help`, in the distro of a Droid that is in one.
#[must_use]
pub fn droid_help_reader(
    off_main: Arc<OffMain>,
    targets: Arc<CliTargets>,
    platform: Platform,
) -> ReadDroidHelp {
    Arc::new(move |cli_path| {
        let (off_main, targets) = (Arc::clone(&off_main), Arc::clone(&targets));
        Box::pin(async move { read_help(&off_main, &targets, platform, &cli_path).await })
    })
}

async fn read_help(
    off_main: &OffMain,
    targets: &CliTargets,
    platform: Platform,
    cli_path: &str,
) -> Option<String> {
    let arguments = ["exec".to_owned(), "--help".to_owned()];
    if let Some(target) = targets
        .resolve_cli_target(Some(cli_path), true)
        .await
        .ok()?
    {
        let options = ExecCliOptions {
            timeout: HELP_TIMEOUT,
            max_buffer: Some(HELP_MAX_BUFFER),
            ..ExecCliOptions::default()
        };
        let output = targets.exec_cli_for_target(&target, &arguments, options);
        return Some(output.await.ok()?.stdout);
    }
    let options = ExecOptions {
        timeout: Some(HELP_TIMEOUT),
        max_buffer: Some(HELP_MAX_BUFFER),
        windows_hide: platform.is_windows(),
        ..ExecOptions::default()
    };
    let output = if platform.is_windows() {
        let line = format!("{} {}", quote_cmd_executable(cli_path), arguments.join(" "));
        off_main.exec_async(&line, options).await
    } else {
        off_main
            .exec_file_async(cli_path, &arguments, options)
            .await
    };
    Some(output.ok()?.stdout)
}

/// What is known, by the path of the CLI.
#[derive(Default)]
struct Reads {
    done: HashMap<String, AgentCapabilities>,
    /// One read for all who ask at once.
    running: HashMap<String, Arc<OnceCell<AgentCapabilities>>>,
}

/// What each Droid can do. The app has one.
pub struct DroidCapabilities {
    read_help: ReadDroidHelp,
    reads: Mutex<Reads>,
}

impl fmt::Debug for DroidCapabilities {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DroidCapabilities")
            .finish_non_exhaustive()
    }
}

impl DroidCapabilities {
    #[must_use]
    pub fn new(read_help: ReadDroidHelp) -> Self {
        Self {
            read_help,
            reads: Mutex::default(),
        }
    }

    /// What the Droid at a path can do, read once. A run that fails names no models, and the next call tries again.
    /// `force_refresh` always starts a run of its own, for a list that is opened now.
    pub async fn discover(&self, cli_path: &str, force_refresh: bool) -> AgentCapabilities {
        if force_refresh {
            return self.read(cli_path).await;
        }
        let running = {
            let mut reads = locked(&self.reads);
            if let Some(done) = reads.done.get(cli_path) {
                return done.clone();
            }
            Arc::clone(reads.running.entry(cli_path.to_owned()).or_default())
        };
        let answer = running.get_or_init(|| self.read(cli_path)).await.clone();
        let mut reads = locked(&self.reads);
        let is_this_one = |other: &Arc<_>| Arc::ptr_eq(other, &running);
        if reads.running.get(cli_path).is_some_and(is_this_one) {
            reads.running.remove(cli_path);
        }
        answer
    }

    async fn read(&self, cli_path: &str) -> AgentCapabilities {
        let mut capabilities = AgentCapabilities {
            supports_model_override: Some(false),
            effort_levels: Some(Vec::new()),
            ..AgentCapabilities::default()
        };
        let Some(help_text) = (self.read_help)(cli_path.to_owned()).await else {
            return capabilities;
        };
        let models = parse_droid_exec_help_models(&help_text);
        if !models.display_names.is_empty() {
            capabilities.models = Some(models.display_names.keys().cloned().collect());
            capabilities.model_display_names = Some(models.display_names);
        }
        if !models.effort_levels.is_empty() {
            capabilities.effort_levels_by_model = Some(models.effort_levels);
        }
        let mut reads = locked(&self.reads);
        reads.done.insert(cli_path.to_owned(), capabilities.clone());
        capabilities
    }
}
