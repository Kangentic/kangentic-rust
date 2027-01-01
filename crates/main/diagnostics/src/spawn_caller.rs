//! Who asked for a child process, for the spans of the lag report. Development builds only, because reading
//! the stack is slow.
//!
//! The label is up to three of the app's own functions, the innermost first, joined with `<`. Functions that
//! only pass a start along are left out, so the label names who wanted the program. The original reads the
//! frames of V8. These are Rust's, so a name is `git_summary` or `WorktreeManager::create`.

use std::backtrace::Backtrace;
use std::sync::Arc;

use kangentic_agent_common::utility_process::off_main_cli::DescribeSpawnCaller;

use crate::clock::{MeasuringClock, SystemMeasuringClock};
use crate::lag::event_loop_lag::LagMonitor;
use crate::lag::span_layer::APP_TARGET_PREFIX;

const CALLER_FRAMES: usize = 3;
/// Reading the stack is timed itself, under this label.
const CALLER_LABEL: &str = "diag:spawn-caller";

/// The functions that pass a start along: the original's by their names here, and this crate's own.
const WRAPPERS: [&str; 20] = [
    "stack_caller_label",
    "caller_label",
    "describe_spawn_caller",
    "spawn_traced",
    "exec_async",
    "exec_file_async",
    "run_exec",
    "run_remote",
    "run_off_main_exec",
    "run_off_main_cli",
    "spawn_off_main_cli",
    "spawn_off_main",
    "spawn_here",
    "spawn_with_abort",
    "run_git_command",
    "git_at",
    "spawn_cli",
    "local_exec",
    "local_exec_file",
    "time_sync_work",
];

/// `describeSpawnCaller()`, in the form the starts of programs take it.
#[must_use]
pub fn describe_spawn_caller(monitor: Arc<LagMonitor>) -> DescribeSpawnCaller {
    let clock = SystemMeasuringClock::default();
    Arc::new(move || {
        let started = clock.elapsed_ms();
        let label = caller_label(&Backtrace::force_capture().to_string());
        if monitor.is_timing_sync_work() {
            monitor.record_sync_span(CALLER_LABEL, clock.elapsed_ms() - started);
        }
        Some(label)
    })
}

/// The label of a written stack, one `<number>: <function>` a line with the places between them.
fn caller_label(stack: &str) -> String {
    let mut names: Vec<String> = Vec::new();
    for line in stack.lines() {
        let Some((number, function)) = line.trim_start().split_once(": ") else {
            continue;
        };
        if !number.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        let Some(name) = app_function(function) else {
            continue;
        };
        if names.last() == Some(&name) {
            continue;
        }
        names.push(name);
        if names.len() >= CALLER_FRAMES {
            break;
        }
    }
    if names.is_empty() {
        "unknown".to_owned()
    } else {
        names.join("<")
    }
}

/// A path with no generics: `Type<u8>::go<fn() -> u8>` is `Type::go`.
fn without_generics(path: &str) -> String {
    let mut depth = 0_usize;
    let mut before = ' ';
    let mut kept = String::with_capacity(path.len());
    for character in path.chars() {
        match character {
            '<' => depth += 1,
            '>' if before != '-' => depth = depth.saturating_sub(1),
            _ if depth == 0 => kept.push(character),
            _ => {}
        }
        before = character;
    }
    kept
}

/// The short name of a function of the app that wants something, such as `Type::method`. Windows names no type
/// for a method of a trait, so there it is the method alone.
fn app_function(function: &str) -> Option<String> {
    let mut path = String::new();
    // `<crate::Type as crate::Trait>::method` is the method of the type.
    let function = match function.strip_prefix('<') {
        Some(rest) => {
            let (kind, method) = rest.rsplit_once(">::")?;
            let kind = kind.split_once(" as ").map_or(kind, |(kind, _)| kind);
            path.push_str(kind);
            path.push_str("::");
            method
        }
        None => function,
    };
    path.push_str(function);
    let path = without_generics(&path);
    if !path.starts_with(APP_TARGET_PREFIX) || path.starts_with(env!("CARGO_CRATE_NAME")) {
        return None;
    }
    // `{{closure}}`, and on Windows `closure$0`, `async_fn$0` and `impl$2`.
    let is_name = |part: &&str| !part.is_empty() && !part.starts_with('{') && !part.contains('$');
    let parts: Vec<&str> = path.split("::").filter(is_name).collect();
    if parts.iter().any(|part| WRAPPERS.contains(part)) {
        return None;
    }
    let (name, before) = parts.split_last()?;
    match before.last() {
        Some(kind) if kind.starts_with(|first: char| first.is_ascii_uppercase()) => {
            Some(format!("{kind}::{name}"))
        }
        _ => Some((*name).to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STACK: &str = "   0: std::backtrace::Backtrace::force_capture
             at /rustc/abc/library/std/src/backtrace.rs:312
   1: kangentic_diagnostics::spawn_caller::describe_spawn_caller::{{closure}}
   2: kangentic_agent_common::exec::run_exec::{{closure}}
             at .\\crates\\main\\agent\\common\\src\\exec.rs:80
   3: kangentic_git_core::summary::refresh_branch_summary::{{closure}}::{{closure}}
   4: kangentic_git_core::summary::refresh_branch_summary::{{closure}}
   5: <kangentic_git_core::worktree::WorktreeManager as kangentic_git_core::Worktrees>::create
   6: tokio::runtime::task::core::Core<T,S>::poll
   7: kangentic_app::board::move_task
   8: kangentic_app::main
";

    /// The same names as Windows writes them.
    const WINDOWS_STACK: &str = "   0: std::backtrace::Backtrace::force_capture
   1: kangentic_diagnostics::spawn_caller::describe_spawn_caller::closure$0
   2: kangentic_agent_common::exec::run_exec::async_fn$0
             at .\\crates\\main\\agent\\common\\src\\exec.rs:80
   3: kangentic_git_core::summary::impl$2::refresh::async_fn$0::async_block$0
   4: kangentic_git_core::summary::impl$2::refresh::async_fn$0
   5: kangentic_git_core::cache::Cache<u8,alloc::vec::Vec<u8> >::load<fn() -> u8,tuple$<> >
   6: core::ops::function::FnOnce::call_once<void (*)(),tuple$<> >
   7: kangentic_app::board::move_task<kangentic_app::board::impl$0::run::closure_env$0>
   8: kangentic_app::main
";

    #[test]
    fn names_the_nearest_functions_of_the_app_and_skips_the_plumbing() {
        assert_eq!(
            caller_label(STACK),
            "refresh_branch_summary<WorktreeManager::create<move_task"
        );
        assert_eq!(caller_label(WINDOWS_STACK), "refresh<Cache::load<move_task");
        assert_eq!(caller_label("   0: tokio::spawn\n   1: main\n"), "unknown");
        assert_eq!(caller_label(""), "unknown");
    }

    #[tokio::test]
    async fn times_itself_only_while_work_is_timed() {
        let monitor = Arc::new(LagMonitor::new(Arc::new(SystemMeasuringClock::default())));
        let describe = describe_spawn_caller(Arc::clone(&monitor));
        // Which name it is depends on the build: Windows guesses one when the program has no debug information.
        assert!(describe().is_some());
        assert!(monitor.sync_work_by_label().is_empty());
        monitor.start();
        describe();
        describe();
        monitor.stop();
        assert_eq!(monitor.sync_work_by_label()[CALLER_LABEL].count, 2);
    }

    #[test]
    fn a_line_with_a_colon_but_no_number_is_no_frame() {
        assert_eq!(caller_label("note: kangentic_app::main\n"), "unknown");
    }
}
