//! What each agent's own CLI is asked when the app wants a name, an answer or its models. No program is started: a
//! function plays them. Two arguments in the wrong order would ask the wrong program, or in the wrong folder.

use std::sync::{Arc, Mutex};

use kangentic_agent_common::utility_process::off_main_exec::ExecOutput;
use kangentic_agent_core::adapter::AnswerRequest;
use kangentic_agent_launch::answer::AnswerStreamEvent;

use super::computer::{Computer, Run};
use super::stand_in::held;

const CLI: &str = "/cli/agent";
const PROMPT: &str = "What is blue?";

fn computer(prints: &'static str) -> Computer {
    Computer::with_programs(move |_| {
        Ok(ExecOutput {
            stdout: prints.to_owned(),
            stderr: String::new(),
        })
    })
}

fn names() -> Vec<&'static str> {
    let agents = Computer::new().agents;
    let names = agents.adapters().map(|agent| agent.name());
    // Claude's runs have tests of their own beside its sessions.
    names.filter(|name| *name != "claude").collect()
}

fn question(computer: &Computer) -> AnswerRequest {
    AnswerRequest {
        prompt: PROMPT.to_owned(),
        cli_path: CLI.to_owned(),
        cwd: computer.beside_home("project").display().to_string(),
        model: Some("acme/model-1".to_owned()),
        ..AnswerRequest::default()
    }
}

/// The run that was given the question.
fn asked(computer: &Computer, name: &str) -> Arc<Run> {
    let runs = computer.runs();
    let run = runs
        .iter()
        .find(|run| run.line.contains(PROMPT) || run.read().contains(PROMPT));
    let run = run.unwrap_or_else(|| panic!("{name} asked nobody"));
    assert!(run.line.starts_with(CLI), "{name}: {}", run.line);
    assert!(run.line.contains("model-1"), "{name}: {}", run.line);
    Arc::clone(run)
}

// runs-here: a function plays every program, and nothing starts.
#[tokio::test]
async fn each_agent_names_a_task_with_its_own_cli() {
    // Antigravity is asked in a real terminal, which only the container has.
    for name in names().into_iter().filter(|name| *name != "antigravity") {
        let computer = computer("Blue.\n");
        let agent = computer.agents.get(name).expect("an agent");
        let request = question(&computer);
        let project = request.cwd.clone();
        let Some(answer) = agent.summarize(request) else {
            assert!(matches!(name, "aider" | "ollama" | "warp"), "{name}");
            continue;
        };
        // Most answer in JSON, so this is no answer of theirs. Goose prints the text alone.
        let answer = answer.await;
        let run = asked(&computer, name);
        assert_eq!(run.cwd.as_deref(), Some(project.as_str()), "{name}");
        if name == "goose" {
            assert!(answer.is_ok(), "{name}");
        }
    }
}

// runs-here: a function plays every program, and nothing starts.
#[tokio::test]
async fn each_agent_answers_a_question_with_its_own_cli() {
    for name in names() {
        let computer = computer("Blue.\n");
        let agent = computer.agents.get(name).expect("an agent");
        let request = question(&computer);
        let project = request.cwd.clone();
        let Some(answer) = agent.answer_from_context(request) else {
            assert!(matches!(name, "kimi" | "warp"), "{name}");
            continue;
        };
        let answer = answer.await;
        let run = asked(&computer, name);
        assert_eq!(run.cwd.as_deref(), Some(project.as_str()), "{name}");
        if matches!(name, "goose" | "ollama") {
            assert_eq!(answer.expect("an answer"), "Blue.", "{name}");
        }
    }
}

// runs-here: a function plays every program, and nothing starts.
/// The output is that of a recording of Copilot's own crate.
#[tokio::test]
async fn what_an_agent_says_on_the_way_is_passed_on() {
    let half =
        "{\"type\":\"assistant.message\",\"data\":{\"messageId\":\"m\",\"content\":\"Half\"}}\n";
    let computer = computer(half);
    let agent = computer.agents.get("copilot").expect("an agent");
    let heard = Arc::<Mutex<Vec<String>>>::default();
    let listener = Arc::clone(&heard);
    let request = AnswerRequest {
        on_event: Some(Arc::new(move |event| {
            if let AnswerStreamEvent::Text { text } = event {
                held(&listener).push(text);
            }
        })),
        ..question(&computer)
    };
    let answer = agent.answer_from_context(request).expect("an answer");
    assert_eq!(answer.await.expect("an answer"), "Half");
    assert_eq!(*held(&heard), ["Half"]);
}

// runs-here: a function plays every program, and nothing starts.
#[tokio::test]
async fn each_agent_asks_its_own_cli_what_it_can_do() {
    for name in names() {
        let computer = computer("");
        let agent = computer.agents.get(name).expect("an agent");
        let found = agent.discover_capabilities(CLI, false).await;
        assert!(found.is_ok(), "{name}");
        let is_asked = computer.runs().iter().any(|run| run.line.contains(CLI));
        // Two have a fixed list.
        assert_eq!(is_asked, !matches!(name, "goose" | "warp"), "{name}");
    }
}
