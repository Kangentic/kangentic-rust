//! Stops what a finished task left running inside WSL, where Windows sees no process of it.
//!
//! A script does it in the distro: it finds the tagged processes in the task's folders, asks them to exit,
//! waits a second and forces the rest.

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_domain::js::{is_space, trim};
use serde::{Deserialize, Serialize};

use super::tag::{TASK_PROCESS_TAG_ENV, WslShellSpec, is_valid_task_tag};

pub const WSL_LIST_TIMEOUT_MS: i64 = 5_000;
/// For all the scripts of one reap together.
pub const WSL_SCRIPT_TIMEOUT_MS: i64 = 10_000;
/// How much of a command line the tasks may fill. Windows takes 32,767 characters.
pub const WSL_TASK_ARGUMENT_BUDGET: usize = 24_000;

/// The program, and what its environment gets so that it answers in UTF-8.
pub const WSL_PROGRAM: &str = "wsl.exe";
pub const WSL_ENVIRONMENT: (&str, &str) = ("WSL_UTF8", "1");

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WslReapTask {
    pub task_id: String,
    pub directories: Vec<String>,
}

/// Runs [`WSL_PROGRAM`] with [`WSL_ENVIRONMENT`] added to its environment.
pub trait Wsl {
    /// Gives what it printed.
    ///
    /// # Errors
    /// It did not start, did not finish in time, or failed. The text goes to the local log.
    fn run(&self, arguments: &[&str], timeout_ms: i64) -> Result<String, String>;

    /// The time, in milliseconds.
    fn now_ms(&self) -> i64;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WslReapError {
    #[error("{0}")]
    Run(String),
    #[error("the WSL reap ran out of time before its last batch")]
    OutOfTime,
}

/// What a reap stopped, up to where it failed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WslReap {
    pub killed_pids: Vec<u32>,
    pub failure: Option<WslReapError>,
}

/// The script, for `sh -c`. `{tag}` is [`TASK_PROCESS_TAG_ENV`].
///
/// Its arguments are, for each task, the id, how many folders it has, and the folders.
const SCRIPT: &str = include_str!("wsl_reap.sh");

/// The script and its arguments, or `None` when no task has a folder to look in.
#[must_use]
pub fn build_wsl_reap_invocation<'a>(
    tasks: impl IntoIterator<Item = &'a WslReapTask>,
) -> Option<(String, Vec<String>)> {
    let mut directories_by_task: IndexMap<&str, IndexSet<&str>> = IndexMap::new();
    for task in tasks.into_iter().filter(|task| is_reapable(task)) {
        let directories = directories_by_task.entry(&task.task_id).or_default();
        directories.extend(task.directories.iter().map(String::as_str));
    }
    if directories_by_task.is_empty() {
        return None;
    }
    let mut arguments = Vec::new();
    for (task_id, directories) in directories_by_task {
        arguments.extend([task_id.to_owned(), directories.len().to_string()]);
        arguments.extend(directories.into_iter().map(str::to_owned));
    }
    let script = SCRIPT.trim_end().replace("\r\n", "\n");
    Some((script.replace("{tag}", TASK_PROCESS_TAG_ENV), arguments))
}

fn is_reapable(task: &WslReapTask) -> bool {
    is_valid_task_tag(&task.task_id) && !task.directories.is_empty()
}

/// Splits the tasks so that each part fits one command line. A task alone always gets a part.
#[must_use]
pub fn batch_wsl_reap_tasks<'a>(
    tasks: impl IntoIterator<Item = &'a WslReapTask>,
    budget: usize,
) -> Vec<Vec<&'a WslReapTask>> {
    // Each argument gets a space and two quotes.
    let length_of = |argument: &str| argument.encode_utf16().count() + 3;
    let mut batches: Vec<Vec<&WslReapTask>> = Vec::new();
    let mut batch_length = 0;
    for task in tasks {
        let directories: usize = task
            .directories
            .iter()
            .map(|directory| length_of(directory))
            .sum();
        let count = length_of(&task.directories.len().to_string());
        let task_length = length_of(&task.task_id) + count + directories;
        match batches.last_mut() {
            Some(batch) if batch_length + task_length <= budget => {
                batch.push(task);
                batch_length += task_length;
            }
            _ => {
                batches.push(vec![task]);
                batch_length = task_length;
            }
        }
    }
    batches
}

/// The distros to reap in: the shell's own, and the ones an agent runs in.
#[must_use]
pub fn wsl_reap_specs(shell_spec: Option<WslShellSpec>, cli_distros: &[String]) -> Vec<WslShellSpec> {
    let mut specs: Vec<WslShellSpec> = shell_spec.into_iter().collect();
    let is_listed = |specs: &[WslShellSpec], distro: &str| {
        let mut listed = specs.iter().filter_map(|spec| spec.distro.as_deref());
        listed.any(|listed| listed.to_lowercase() == distro.to_lowercase())
    };
    for distro in cli_distros {
        if !distro.is_empty() && !is_listed(&specs, distro) {
            specs.push(WslShellSpec {
                distro: Some(distro.clone()),
            });
        }
    }
    specs
}

/// `wsl.exe` can print UTF-16 all the same, and read as UTF-8 that has a zero after every letter.
fn lines_of(output: &str) -> Vec<String> {
    let output = output.replace('\0', "");
    output.split('\n').map(|line| trim(line).to_owned()).collect()
}

/// Reads `wsl.exe -l --running -q`.
#[must_use]
pub fn parse_running_distros(output: &str) -> Vec<String> {
    let mut lines = lines_of(output);
    lines.retain(|line| !line.is_empty());
    lines
}

/// Reads the default distro from `wsl.exe -l -v`, which marks it with a star.
#[must_use]
pub fn parse_default_distro(output: &str) -> Option<String> {
    let lines = lines_of(output);
    let marked = lines.iter().find_map(|line| line.strip_prefix('*'))?;
    let name = trim(marked).split(is_space).next()?;
    (!name.is_empty()).then(|| name.to_owned())
}

/// Reaps the tasks in one distro, if it runs. It never starts one, because one that is off runs nothing.
///
/// `keep_task` is asked again before each script: a task that was started again meanwhile is left alone.
pub fn reap_tagged_processes_in_wsl(
    spec: &WslShellSpec,
    tasks: &[WslReapTask],
    wsl: &impl Wsl,
    keep_task: impl Fn(&str) -> bool,
) -> WslReap {
    let mut killed = IndexSet::new();
    let failure = reap(spec, tasks, wsl, keep_task, &mut killed).err();
    WslReap {
        killed_pids: killed.into_iter().collect(),
        failure,
    }
}

fn reap(
    spec: &WslShellSpec,
    tasks: &[WslReapTask],
    wsl: &impl Wsl,
    keep_task: impl Fn(&str) -> bool,
    killed: &mut IndexSet<u32>,
) -> Result<(), WslReapError> {
    let reapable: Vec<&WslReapTask> = tasks.iter().filter(|task| is_reapable(task)).collect();
    if reapable.is_empty() {
        return Ok(());
    }
    let run = |arguments: &[&str], timeout_ms| wsl.run(arguments, timeout_ms).map_err(WslReapError::Run);
    let running = parse_running_distros(&run(&["-l", "--running", "-q"], WSL_LIST_TIMEOUT_MS)?);
    if running.is_empty() {
        return Ok(());
    }
    let distro = match &spec.distro {
        Some(distro) => Some(distro.clone()),
        None => parse_default_distro(&run(&["-l", "-v"], WSL_LIST_TIMEOUT_MS)?),
    };
    let is_running = |distro: &String| {
        let mut running = running.iter();
        running.any(|name| name.to_lowercase() == distro.to_lowercase())
    };
    let Some(distro) = distro.filter(|distro| !distro.is_empty() && is_running(distro)) else {
        return Ok(());
    };
    let mut budget_ms = WSL_SCRIPT_TIMEOUT_MS;
    for batch in batch_wsl_reap_tasks(reapable, WSL_TASK_ARGUMENT_BUDGET) {
        let kept = batch.into_iter().filter(|task| keep_task(&task.task_id));
        let Some((script, task_arguments)) = build_wsl_reap_invocation(kept) else {
            continue;
        };
        if budget_ms <= 0 {
            return Err(WslReapError::OutOfTime);
        }
        let mut arguments = vec!["-d", &distro, "-e", "sh", "-c", &script, "sh"];
        arguments.extend(task_arguments.iter().map(String::as_str));
        let started_at = wsl.now_ms();
        let output = run(&arguments, budget_ms)?;
        budget_ms -= wsl.now_ms() - started_at;
        let digits = |token: &&str| token.bytes().all(|byte| byte.is_ascii_digit());
        killed.extend(
            output
                .split(is_space)
                .filter(digits)
                .filter_map(|token| token.parse::<u32>().ok()),
        );
    }
    Ok(())
}
