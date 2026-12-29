//! Every hook against the recordings of the original's scripts, and the program around them on a fake computer.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;

use jiff::Timestamp;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::hook_utils::HookScript;
use serde_json::{Value, json};

use super::plan_approval::plan_approval_answer;
use super::program::{HookMachine, run_script};
use super::*;

const NOW: f64 = 1_766_534_400_123.0;

fn recorded(name: &str) -> Vec<kangentic_port_fixtures::Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}

#[test]
fn turns_a_hook_into_event_lines_as_the_original() {
    for case in recorded("hook-event") {
        let (event_type, directives, input): (String, Vec<String>, String) =
            (case.argument(0), case.argument(1), case.argument(2));
        let directives: Vec<&str> = directives.iter().map(String::as_str).collect();
        let errors = RefCell::new(Vec::new());
        let call = HookEvent {
            event_type: &event_type,
            directives: directives.clone(),
            input: &input,
            now_ms: NOW,
        };
        let lines = Bridges.event_lines(&call, &|message| {
            errors.borrow_mut().push(message.to_owned())
        });
        let reply = event::hook_reply_from(&directives);
        case.assert_returns(
            &json!({ "lines": lines, "errors": errors.into_inner(), "reply": reply }),
        );
    }
}

#[test]
fn reads_the_reply_of_a_hook() {
    for case in recorded("hook-reply") {
        let directives: Vec<String> = case.argument(0);
        let directives: Vec<&str> = directives.iter().map(String::as_str).collect();
        case.assert_returns(&event::hook_reply_from(&directives));
    }
}

#[test]
fn hints_at_a_background_shell_as_the_original() {
    for case in recorded("hook-background-hint") {
        let (spec, input): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&Bridges.background_shell_hint(&spec, &input));
    }
}

#[test]
fn refuses_other_browsers_as_the_original() {
    for case in recorded("hook-browser-policy") {
        let (spec, input): (String, String) = (case.argument(0), case.argument(1));
        let config: Option<String> = case.argument(2);
        let read = |path: &str| {
            assert!(path == "/config.json", "read {path}");
            match config.as_deref() {
                None => Err(io::ErrorKind::NotFound.into()),
                Some("locked") => Err(io::ErrorKind::ResourceBusy.into()),
                Some(text) => Ok(text.to_owned()),
            }
        };
        case.assert_returns(&browser_policy::browser_policy_reply(&spec, &input, read));
    }
}

#[test]
fn keeps_a_design_agent_in_its_folders_as_the_original() {
    kangentic_port_fixtures::work_on_the_drive_of_the_recorder();
    for case in recorded("hook-design-edit") {
        let (spec, input): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&Bridges.design_edit(&spec, &input));
    }
}

#[test]
fn approves_a_plan_as_the_original() {
    for case in recorded("hook-plan-approval") {
        let (spec, input): (String, String) = (case.argument(0), case.argument(1));
        let decision: Value = case.argument(2);
        let mut reads = 0;
        let read_decision = || {
            reads += 1;
            Json::from(&decision)
        };
        let answer = plan_approval_answer(&spec, &input, read_decision, NOW);
        case.assert_result(&answer.map(|answer| match answer {
            Some(answer) => {
                json!({ "marker": answer.marker.stringify(), "reply": answer.reply, "reads": reads })
            }
            None => json!({ "reads": reads }),
        }));
    }
}

/// A computer that holds its files in memory, and notes what happens in order.
#[derive(Default)]
struct FakeMachine {
    files: RefCell<BTreeMap<String, String>>,
    environment: BTreeMap<String, String>,
    unwritable: Vec<&'static str>,
    /// The CLI has closed the pipe the answer goes to.
    is_unread: bool,
    steps: RefCell<Vec<String>>,
}

impl FakeMachine {
    fn with_file(path: &str, text: &str) -> Self {
        let machine = Self::default();
        machine
            .files
            .borrow_mut()
            .insert(path.to_owned(), text.to_owned());
        machine
    }

    fn change(&self, path: &str, change: impl FnOnce(&mut String)) -> io::Result<()> {
        if self.unwritable.contains(&path) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        self.steps.borrow_mut().push(format!("write {path}"));
        change(self.files.borrow_mut().entry(path.to_owned()).or_default());
        Ok(())
    }

    fn file(&self, path: &str) -> Option<String> {
        self.files.borrow().get(path).cloned()
    }

    fn steps(&self) -> Vec<String> {
        self.steps.borrow().clone()
    }

    fn run(&self, script: HookScript, arguments: &[&str], input: &str) {
        let arguments: Vec<String> = arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect();
        run_script(
            self,
            Platform::Linux,
            script,
            &arguments,
            &mut input.as_bytes(),
        )
        .expect("reads its input");
    }
}

impl HookMachine for FakeMachine {
    fn now(&self) -> Timestamp {
        Timestamp::from_millisecond(1_766_534_400_123).expect("a time")
    }

    fn environment(&self, name: &str) -> Option<String> {
        self.environment.get(name).cloned()
    }

    fn read(&self, path: &str) -> io::Result<String> {
        self.file(path)
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn write(&self, path: &str, text: &str) -> io::Result<()> {
        self.change(path, |file| text.clone_into(file))
    }

    fn append(&self, path: &str, text: &str) -> io::Result<()> {
        self.change(path, |file| file.push_str(text))
    }

    fn print(&self, answer: &str) -> io::Result<()> {
        if self.is_unread {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.steps.borrow_mut().push(format!("print {answer}"));
        Ok(())
    }
}

/// The spec, reply and payload of the first recorded case that is answered.
fn answered_case(name: &str) -> (String, String, String) {
    recorded(name)
        .iter()
        .find_map(|case| {
            let (spec, input): (String, String) = (case.argument(0), case.argument(1));
            let reply = match name {
                "hook-design-edit" => design_edit::design_edit_reply(&spec, Some(&input)),
                "hook-browser-policy" => {
                    browser_policy::browser_policy_reply(&spec, &input, |_| Ok("{}".to_owned()))
                }
                _ => background::background_shell_hint_reply(&spec, &input),
            };
            Some((spec, input, reply?))
        })
        .expect("a case with an answer")
}

const REPLY_ALLOW: &str = "replyJson:eyJyZXBseSI6eyJkZWNpc2lvbiI6ImFsbG93In19";
const UNKNOWN_DIRECTIVE: &str = "someFutureKind:e30=";

#[test]
fn an_event_is_answered_first_and_then_written_in_one_line() {
    let machine = FakeMachine::with_file("/s/events.jsonl", "old\n");
    machine.run(
        HookScript::Event,
        &["/s/events.jsonl", "tool_end", REPLY_ALLOW],
        "{}",
    );
    assert_eq!(
        machine.steps(),
        [r#"print {"decision":"allow"}"#, "write /s/events.jsonl"]
    );
    assert_eq!(
        machine.file("/s/events.jsonl").as_deref(),
        Some("old\n{\"ts\":1766534400123,\"type\":\"tool_end\"}\n")
    );
}

#[test]
fn an_event_with_no_type_is_idle_and_one_with_no_file_writes_nothing() {
    let machine = FakeMachine::default();
    machine.run(HookScript::Event, &["/s/events.jsonl"], "");
    machine.run(HookScript::Event, &[], "{}");
    machine.run(HookScript::Event, &["", "prompt"], "{}");
    machine.run(HookScript::Event, &["env:UNSET", "prompt"], "{}");
    assert_eq!(machine.steps(), ["write /s/events.jsonl"]);
    assert_eq!(
        machine.file("/s/events.jsonl").as_deref(),
        Some("{\"ts\":1766534400123,\"type\":\"idle\"}\n")
    );
}

#[test]
fn an_events_file_can_be_named_by_the_environment() {
    let machine = FakeMachine {
        environment: BTreeMap::from([("EVENTS".to_owned(), "/s/events.jsonl".to_owned())]),
        ..FakeMachine::default()
    };
    machine.run(HookScript::Event, &["env:EVENTS", "prompt"], "{}");
    assert!(machine.file("/s/events.jsonl").is_some());
}

#[test]
fn a_failed_event_goes_to_the_error_log_beside_the_events() {
    let machine = FakeMachine {
        unwritable: vec!["/s/events.jsonl"],
        ..FakeMachine::default()
    };
    machine.run(
        HookScript::Event,
        &["/s/events.jsonl", "tool_end", UNKNOWN_DIRECTIVE],
        "{}",
    );
    let log = machine.file("/s/events-bridge.error.log").expect("a log");
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines.len(), 2, "{log}");
    assert!(
        lines[0].starts_with("2025-12-24T00:00:00.123Z tool_end "),
        "{log}"
    );
    assert!(
        lines[1].starts_with("2025-12-24T00:00:00.123Z tool_end "),
        "{log}"
    );
    assert!(lines[1].ends_with(", open '/s/events.jsonl'"), "{log}");
}

#[test]
fn a_status_replaces_the_one_before_and_a_hook_with_no_file_writes_nothing() {
    let machine = FakeMachine::with_file("/s/status.json", "longer than the next");
    machine.run(
        HookScript::Status,
        &["/s/status.json"],
        "{\"a\":\"\u{e9}\"}",
    );
    machine.run(HookScript::Status, &[], "{}");
    assert_eq!(
        machine.file("/s/status.json").as_deref(),
        Some("{\"a\":\"\u{e9}\"}")
    );
    assert_eq!(machine.steps(), ["write /s/status.json"]);
}

/// The CLI shows what its status command prints.
#[test]
fn a_status_that_cannot_be_written_prints_nothing() {
    let machine = FakeMachine {
        unwritable: vec!["/s/status.json"],
        ..FakeMachine::default()
    };
    machine.run(HookScript::Status, &["/s/status.json"], "{}");
    assert_eq!(machine.steps(), Vec::<String>::new());
    assert_eq!(machine.file("/s/status.json"), None);
}

/// A plan approval the decision allows: its spec, input and decision.
fn approved_plan() -> (String, String, String) {
    let case = recorded("hook-plan-approval")
        .into_iter()
        .next()
        .expect("a case");
    let decision: Value = case.argument(2);
    (case.argument(0), case.argument(1), decision.to_string())
}

#[test]
fn a_plan_is_approved_only_after_its_marker_is_written() {
    let (spec, input, decision) = approved_plan();
    let arguments = ["/s/plan-approval.json", "/s/events.jsonl", spec.as_str()];

    let machine = FakeMachine::with_file("/s/plan-approval.json", &decision);
    machine.run(HookScript::PlanApproval, &arguments, &input);
    let steps = machine.steps();
    assert_eq!(steps.len(), 2, "{steps:?}");
    assert_eq!(steps[0], "write /s/events.jsonl");
    assert!(steps[1].starts_with("print {"), "{steps:?}");
    assert!(
        machine
            .file("/s/events.jsonl")
            .expect("a marker")
            .ends_with("}\n")
    );

    let machine = FakeMachine {
        unwritable: vec!["/s/events.jsonl"],
        ..FakeMachine::with_file("/s/plan-approval.json", &decision)
    };
    machine.run(HookScript::PlanApproval, &arguments, &input);
    assert_eq!(machine.steps(), ["write /s/plan-approval-bridge.error.log"]);
}

#[test]
fn a_plan_with_no_events_file_is_approved_without_a_marker() {
    let (spec, input, decision) = approved_plan();
    let machine = FakeMachine::with_file("/s/plan-approval.json", &decision);
    machine.run(
        HookScript::PlanApproval,
        &["/s/plan-approval.json", "", &spec],
        &input,
    );
    let steps = machine.steps();
    assert_eq!(steps.len(), 1, "{steps:?}");
    assert!(steps[0].starts_with("print {"), "{steps:?}");
}

#[test]
fn a_plan_spec_that_cannot_be_read_goes_to_the_error_log() {
    let (_, input, decision) = approved_plan();
    let machine = FakeMachine::with_file("/s/plan-approval.json", &decision);
    machine.run(
        HookScript::PlanApproval,
        &["/s/plan-approval.json", "/s/events.jsonl", "bm90IGpzb24="],
        &input,
    );
    assert_eq!(
        machine.file("/s/plan-approval-bridge.error.log").as_deref(),
        Some("2025-12-24T00:00:00.123Z The spec is not JSON\n")
    );
    assert_eq!(machine.steps(), ["write /s/plan-approval-bridge.error.log"]);
}

/// The program ends with an error then. A Design agent's edit is refused by it, as nobody has checked it.
#[test]
fn an_answer_nobody_reads_is_an_error_and_an_event_is_still_written() {
    let machine = || FakeMachine {
        is_unread: true,
        ..FakeMachine::default()
    };
    let (spec, input, _) = answered_case("hook-design-edit");
    let answered = run_script(
        &machine(),
        Platform::Linux,
        HookScript::DesignEdit,
        &[spec],
        &mut input.as_bytes(),
    );
    assert_eq!(
        answered.expect_err("a closed pipe").kind(),
        io::ErrorKind::BrokenPipe
    );

    let machine = machine();
    machine.run(
        HookScript::Event,
        &["/s/events.jsonl", "tool_end", REPLY_ALLOW],
        "{}",
    );
    assert_eq!(machine.steps(), ["write /s/events.jsonl"]);
}

#[test]
fn a_plan_is_left_to_the_user_without_a_decision() {
    let (spec, input, _) = approved_plan();
    for machine in [
        FakeMachine::default(),
        FakeMachine::with_file("/s/plan-approval.json", "{broken"),
    ] {
        let arguments = ["/s/plan-approval.json", "/s/events.jsonl", spec.as_str()];
        machine.run(HookScript::PlanApproval, &arguments, &input);
        assert_eq!(machine.steps(), Vec::<String>::new());
    }
}

#[test]
fn a_hook_that_answers_a_call_reads_no_more_than_its_limit() {
    let blanks = " ".repeat(MAX_INPUT_UNITS);
    for (script, name) in [
        (HookScript::BackgroundShellHint, "hook-background-hint"),
        (HookScript::BrowserPolicy, "hook-browser-policy"),
    ] {
        let (spec, input, reply) = answered_case(name);
        let machine = FakeMachine::with_file("/config.json", "{}");
        let fits = format!("{input}{}", &blanks[input.encode_utf16().count()..]);
        machine.run(script, &[&spec], &fits);
        assert_eq!(machine.steps(), [format!("print {reply}")]);
        machine.run(script, &[&spec], &format!("{fits} "));
        machine.run(
            script,
            &[&spec],
            &format!("{input}{blanks}{blanks}{blanks}{blanks}"),
        );
        assert_eq!(
            machine.steps().len(),
            1,
            "{name} answered an input over its limit"
        );
    }
}

#[test]
fn a_drawing_may_be_larger_than_the_other_hooks_read() {
    let (spec, input, reply) = answered_case("hook-design-edit");
    let machine = FakeMachine::default();
    machine.run(
        HookScript::DesignEdit,
        &[&spec],
        &format!("{input}{}", " ".repeat(2 * MAX_INPUT_UNITS)),
    );
    assert_eq!(machine.steps(), [format!("print {reply}")]);
}

#[test]
fn counts_a_length_as_javascript_does() {
    assert!(!is_longer_than("\u{e9}\u{e9}", 2));
    assert!(is_longer_than("\u{1f600}\u{e9}", 2));
    assert!(!is_longer_than("\u{1f600}", 2));
}
