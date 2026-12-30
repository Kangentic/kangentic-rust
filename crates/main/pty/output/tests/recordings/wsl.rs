//! The reap inside WSL, with a list of answers in place of `wsl.exe`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use kangentic_pty_output::process_tag::tag::WslShellSpec;
use kangentic_pty_output::process_tag::wsl::{
    WSL_ENVIRONMENT, WSL_PROGRAM, WSL_TASK_ARGUMENT_BUDGET, Wsl, WslReapError, WslReapTask,
    batch_wsl_reap_tasks, build_wsl_reap_invocation, parse_default_distro, parse_running_distros,
    reap_tagged_processes_in_wsl, wsl_reap_specs,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::each_case;

#[derive(Deserialize)]
struct Answer {
    output: Option<String>,
    failed: Option<String>,
    took: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    distro: Option<String>,
    tasks: Vec<WslReapTask>,
    answers: Vec<Answer>,
    #[serde(default)]
    started_again: HashMap<String, usize>,
}

struct AnsweringWsl<'a> {
    answers: &'a [Answer],
    script: String,
    now: Cell<i64>,
    calls: RefCell<Vec<Value>>,
}

impl Wsl for AnsweringWsl<'_> {
    fn run(&self, arguments: &[&str], timeout_ms: i64) -> Result<String, String> {
        let shown = |argument: &&str| match argument.encode_utf16().count() {
            _ if *argument == self.script => json!("<the script>"),
            length if length > 200 => json!(length),
            _ => json!(argument),
        };
        let shown: Vec<Value> = arguments.iter().map(shown).collect();
        let answer = &self.answers[self.calls.borrow().len().min(self.answers.len() - 1)];
        let environment = HashMap::from([WSL_ENVIRONMENT]);
        self.calls.borrow_mut().push(json!({
            "file": WSL_PROGRAM, "args": shown, "timeoutMs": timeout_ms, "env": environment,
        }));
        self.now
            .set(self.now.get() + answer.took.unwrap_or_default());
        match &answer.failed {
            Some(message) => Err(message.clone()),
            None => Ok(answer.output.clone().unwrap_or_default()),
        }
    }

    fn now_ms(&self) -> i64 {
        self.now.get()
    }
}

#[test]
fn reaps_in_wsl_as_the_original_does() {
    let any_task = WslReapTask {
        task_id: "7a1f2c3d-4b5e-4f60-8a71-92b3c4d5e6f7".to_owned(),
        directories: vec!["/x".to_owned()],
    };
    let (script, _) = build_wsl_reap_invocation([&any_task]).unwrap();
    each_case("reap-in-wsl", |case| {
        let run: Run = case.argument(0);
        let wsl = AnsweringWsl {
            answers: &run.answers,
            script: script.clone(),
            now: Cell::new(1_000),
            calls: RefCell::default(),
        };
        let keep_task = |task_id: &str| {
            let until = run.started_again.get(task_id);
            until.is_none_or(|until| wsl.calls.borrow().len() < *until)
        };
        let spec = WslShellSpec {
            distro: run.distro.clone(),
        };
        let reap = reap_tagged_processes_in_wsl(&spec, &run.tasks, &wsl, keep_task);
        let failures: Vec<String> = reap.failure.iter().map(ToString::to_string).collect();
        case.assert_returns(&json!({
            "killed": reap.killed_pids, "failures": failures, "calls": *wsl.calls.borrow(),
        }));
    });
}

#[test]
fn writes_the_original_script_and_arguments() {
    each_case("build-wsl-reap-invocation", |case| {
        let tasks: Vec<WslReapTask> = case.argument(0);
        let invocation = build_wsl_reap_invocation(&tasks);
        case.assert_returns(
            &invocation.map(|(script, args)| json!({ "script": script, "args": args })),
        );
    });
    each_case("batch-wsl-reap-tasks", |case| {
        let tasks: Vec<WslReapTask> = case.argument(0);
        let budget: Option<usize> = case.argument(1);
        let batches = batch_wsl_reap_tasks(&tasks, budget.unwrap_or(WSL_TASK_ARGUMENT_BUDGET));
        let ids =
            |batch: &Vec<&WslReapTask>| batch.iter().map(|task| task.task_id.clone()).collect();
        case.assert_returns(&batches.iter().map(ids).collect::<Vec<Vec<String>>>());
    });
}

#[test]
fn reads_what_wsl_lists() {
    each_case("wsl-reap-specs", |case| {
        let distros: Vec<String> = case.argument(1);
        case.assert_returns(&wsl_reap_specs(case.argument(0), &distros));
    });
    each_case("parse-running-distros", |case| {
        case.assert_returns(&parse_running_distros(&case.argument::<String>(0)));
    });
    each_case("parse-default-distro", |case| {
        case.assert_returns(&parse_default_distro(&case.argument::<String>(0)));
    });
}

#[test]
fn a_reap_in_wsl_that_runs_out_of_time_says_what_it_ended_and_that_tasks_are_left() {
    let task = |id: &str| WslReapTask {
        task_id: id.to_owned(),
        directories: vec![format!("/{}", "d".repeat(15_000))],
    };
    let tasks = [
        task("7a1f2c3d-4b5e-4f60-8a71-92b3c4d5e6f7"),
        task("8b2f3c4d-5b6e-4f60-8a71-92b3c4d5e6f7"),
    ];
    let answers: Vec<Answer> = serde_json::from_value(json!([
        { "output": "Ubuntu\n" },
        // The first batch takes all the time there is.
        { "output": "5", "took": 20_000 },
    ]))
    .unwrap();
    let wsl = AnsweringWsl {
        answers: &answers,
        script: String::new(),
        now: Cell::new(1_000),
        calls: RefCell::default(),
    };
    let spec = WslShellSpec {
        distro: Some("Ubuntu".to_owned()),
    };

    let reap = reap_tagged_processes_in_wsl(&spec, &tasks, &wsl, |_| true);

    assert_eq!(reap.killed_pids, [5]);
    assert!(matches!(reap.failure, Some(WslReapError::OutOfTime)));
    assert_eq!(wsl.calls.borrow().len(), 2, "no second batch was started");
}
