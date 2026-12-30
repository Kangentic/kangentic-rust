//! A task that goes back to To Do loses its agent. The core may still send a word of that agent while it ends it. Without this the card,
//! the tab and the figures of an agent that is gone could come back and stay.
use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::one_agent::{OneAgent, PROJECT, SESSION, TASK, usage};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "To Do reset does not leave a ghost running session > a status push landing after the todo-role eviction is corrected by the removal push",
    late_word_of_a_gone_agent,
)]);

const WORK_TREE: &str = "/mock/sample-app/.kangentic/worktrees/ghost";
const AGENT_SESSION: &str = "agent-session-one";

/// How many sessions the page has for the task, or how many of them in one state.
#[track_caller]
fn sessions(page: &Page, status: Option<&str>) -> Value {
    page.evaluate_with(
        "([task, status]) => window.__zustandStores.session.getState().sessions
          .filter((one) => one.taskId === task && (status === null || one.status === status)).length",
        json!([TASK, status]),
    )
}

#[track_caller]
fn has_usage(page: &Page) -> Value {
    page.evaluate_with(
        "(id) => id in window.__zustandStores.session.getState().sessionUsage",
        SESSION,
    )
}

/// Sends the page what the core says of the session, by the name of the mock's function for it.
#[track_caller]
fn push_session(page: &Page, push: &str) {
    wait_for_push(page, push);
    let session = json!({
        "id": SESSION,
        "taskId": TASK,
        "projectId": PROJECT,
        "pid": null,
        "status": "running",
        "shell": "bash",
        "cwd": WORK_TREE,
        "exitCode": null,
        "resuming": false,
        "agentSessionId": AGENT_SESSION,
    });
    page.evaluate_with(
        "([push, session]) => { window[push](session.id, { ...session, startedAt: new Date().toISOString() }); }",
        json!([push, session]),
    );
}

/// The mock has the function once the page listens.
#[track_caller]
fn wait_for_push(page: &Page, push: &str) {
    page.wait_for_function("(push) => typeof window[push] === 'function'", push, 10_000);
}

fn late_word_of_a_gone_agent() {
    let page = OneAgent {
        lane: Some("Planning"),
        task: json!({
            "worktree_path": WORK_TREE,
            "branch_name": "todo-reset-ghost",
            "base_branch": "main",
            "use_worktree": 1,
        }),
        session: json!({ "cwd": WORK_TREE, "agentSessionId": AGENT_SESSION }),
        ..OneAgent::default()
    }
    .launch();
    let [todo, planning]: [String; 2] = page.read(
        "async () => {
          const lanes = await window.electronAPI.swimlanes.list();
          return [
            lanes.find((lane) => lane.role === 'todo')?.id ?? '',
            lanes.find((lane) => lane.name === 'Planning')?.id ?? '',
          ];
        }",
        (),
    );
    assert_ne!(todo, "");
    assert_ne!(planning, "");
    let card_in = |lane: &str| {
        page.locator(&format!("[data-swimlane-name=\"{lane}\"]"))
            .locator(&format!("[data-task-id=\"{TASK}\"]"))
    };

    // The agent runs, and its card shows it.
    let before = card_in("Planning");
    expect(&before).to_be_visible();
    expect(&before.locator("[data-mark]")).to_have_count(1);
    assert_eq!(sessions(&page, Some("running")), 1);

    // This is what a drop of the card ends in. The page forgets the session before the core has answered.
    page.evaluate_with(
        "async ([taskId, targetSwimlaneId]) => {
          await window.__zustandStores.board.getState().moveTask({ taskId, targetSwimlaneId, targetPosition: 0 }, true);
        }",
        [TASK, &todo],
    );
    let card = card_in("To Do");
    let mark = card.locator("[data-mark]");
    let tab = page.locator(&format!(
        r#"[data-testid="terminal-session-tab"][data-session-id="{SESSION}"]"#
    ));
    expect(&card).to_be_visible();
    poll(|| sessions(&page, None)).timeout(3_000).to_be(0);
    expect(&mark).to_have_count(0);

    // A word that was on its way brings the session back, with its mark, its tab and its figures.
    push_session(&page, "__mockFireStatus");
    poll(|| sessions(&page, Some("running")))
        .timeout(3_000)
        .to_be(1);
    expect(&mark).to_have_count(1);
    expect(&tab).to_have_count(1);
    wait_for_push(&page, "__mockFireUsage");
    page.evaluate_with(
        "([session, usage, project]) => { window.__mockFireUsage(session, usage, project); }",
        json!([
            SESSION,
            usage(&json!({ "id": "claude-opus-5", "displayName": "Opus 5" })),
            PROJECT,
        ]),
    );
    poll(|| has_usage(&page)).timeout(3_000).to_be(true);

    // Then the core says that the session is gone. All of it has to go, and not only change its state.
    push_session(&page, "__mockFireRemoved");
    poll(|| sessions(&page, None)).timeout(3_000).to_be(0);
    assert_eq!(has_usage(&page), false);
    expect(&mark).to_have_count(0);
    expect(&tab).to_have_count(0);
}
