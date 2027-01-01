//! The port's half of `node scripts/port-speed.mjs git-core`.
#![expect(clippy::unwrap_used, reason = "a measuring program")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::which::look_up_on_path;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions, SystemProcesses,
};
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_git_core::diff::diff_service::DiffService;
use kangentic_git_core::diff::line_count::line_count_client::line_count_policy_options;
use kangentic_git_core::error::PlainError;
use kangentic_git_core::history::blame::parse_blame_porcelain;
use kangentic_git_core::history::commit_graph::parse_commit_graph_log;
use kangentic_git_core::process::git_client::{
    GitDiffFile, parse_diff_stat_summary, parse_status_summary,
};
use kangentic_git_core::process::spawn_with_abort::ShellLaunch;
use kangentic_git_core::{Git, GitParts};
use kangentic_shared_domain::js;
use kangentic_shared_types::{GitCommitGraphInput, GitDiffFilesInput};
use kangentic_speed_kit::{Counted, Speed};
use serde::Serialize;
use tokio::runtime::Runtime;

#[global_allocator]
static COUNTED: Counted = Counted;

/// The programs of this computer, with a count of the ones that were started.
#[derive(Default)]
struct CountedProcesses(AtomicUsize);

impl Processes for CountedProcesses {
    fn spawn(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child {
        self.0.fetch_add(1, Ordering::Relaxed);
        SystemProcesses.spawn(command, args, options)
    }

    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        SystemProcesses.signal(target, signal)
    }

    fn end_tree(&self, pid: u32) -> Child {
        SystemProcesses.end_tree(pid)
    }
}

/// Nobody reads what is reported.
struct Nobody;

impl Telemetry for Nobody {
    fn track_event(&self, _: &str, _: serde_json::Map<String, serde_json::Value>) {}
    fn report_handled_error(&self, _: HandledError) {}
    fn redact_event_text(&self, text: &str) -> String {
        text.to_owned()
    }
}

impl ErrorReports for Nobody {
    fn report_handled_error(&self, _: &Caught, _: ReportDetails) -> bool {
        true
    }
    fn is_shutting_down(&self) -> bool {
        false
    }
}

fn real_git(processes: Arc<CountedProcesses>) -> Git {
    let platform = Platform::current();
    let files = Arc::new(SystemFiles);
    Git::new(GitParts {
        off_main: Arc::new(OffMain::new(processes, platform, None)),
        files: files.clone(),
        platform,
        environment: Arc::new(process_environment),
        current_directory: Arc::new(|| std::env::var("PORT_SPEED_HOME").ok()),
        look_up: look_up_on_path(files, Arc::new(process_environment), platform),
        clock: Arc::new(SystemClock),
        reports: Arc::new(Nobody),
        // The new files of the repository are too small to be handed to it.
        start_line_count_worker: Arc::new(|| Err(PlainError::new("no worker here"))),
        line_count_policy: UtilityRestartPolicy::new(
            line_count_policy_options(),
            Arc::new(Nobody),
            Arc::default(),
        ),
        resolve_shell_launch: Arc::new(|command: &str| ShellLaunch {
            file: command.to_owned(),
            args: Vec::new(),
            shell: true,
        }),
    })
}

fn length_of(value: &impl Serialize) -> usize {
    js::length(&serde_json::to_string(value).unwrap())
}

fn main() {
    let speed = Speed::start();
    let [status, stat, log, blame] =
        ["status.txt", "stat.txt", "log.txt", "blame.txt"].map(|name| speed.read(name));
    speed.case(
        "read the status of 5,000 files",
        || parse_status_summary(&status),
        |summary| {
            let (files, added) = (&summary.files, &summary.not_added);
            format!("{} {} {}", files.len(), added.len(), files[1].path)
        },
    );
    speed.case(
        "read the diff stat of 5,000 files",
        || parse_diff_stat_summary(&stat),
        |summary| {
            let (GitDiffFile::Text { file, .. } | GitDiffFile::Binary { file, .. }) =
                &summary.files[0];
            let count = summary.files.len();
            format!(
                "{count} {} {} {file}",
                summary.insertions, summary.deletions
            )
        },
    );
    speed.case(
        "read a log of 5,000 commits",
        || parse_commit_graph_log(&log),
        |commits| format!("{} {}", commits.len(), length_of(commits)),
    );
    speed.case(
        "read the blame of 12,000 lines",
        || parse_blame_porcelain(&blame),
        |lines| format!("{} {}", lines.as_ref().unwrap().len(), length_of(lines)),
    );

    let runtime = Runtime::new().unwrap();
    let processes = Arc::new(CountedProcesses::default());
    let git = real_git(Arc::clone(&processes));
    let repository = speed
        .folder()
        .join("repository")
        .to_str()
        .unwrap()
        .to_owned();
    let input = serde_json::json!({ "projectPath": repository, "baseBranch": "main" });
    let files_input: GitDiffFilesInput = serde_json::from_value(input.clone()).unwrap();
    let graph_input: GitCommitGraphInput = serde_json::from_value(input).unwrap();
    // A new service for each, because one keeps where the branch began.
    let diff_files = || {
        let service = DiffService::new(git.clone(), repository.clone());
        runtime
            .block_on(service.get_diff_files(&files_input))
            .unwrap()
    };
    // An answer is asked for after the first call.
    let programs = || processes.0.swap(0, Ordering::Relaxed);
    speed.case(
        "list the files a branch changed, with git",
        diff_files,
        |result| {
            let (added, removed) = (result.total_insertions.get(), result.total_deletions.get());
            let files = result.files.len();
            format!("{files} {added} {removed}, {} programs started", programs())
        },
    );
    programs();
    speed.case(
        "draw the commit graph, with git",
        || runtime.block_on(git.get_commit_graph(&graph_input)),
        |graph| {
            let (commits, length) = (graph.commits.len(), length_of(graph));
            format!("{commits} {length}, {} programs started", programs())
        },
    );
}
