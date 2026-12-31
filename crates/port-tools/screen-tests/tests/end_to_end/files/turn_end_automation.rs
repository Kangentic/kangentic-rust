//! A column can move a task on by itself when the agent has finished its turn. A user who set that up finds the work in the next column.
//!
//! The end of a turn goes a long way: from the file that an agent's hook writes, over the judgment that the agent is idle and a wait
//! until its terminal is still, to the automation and the move. If one of these does not hear the one before it, nothing moves and nobody
//! says why.
//!
//! This mock plays one finished turn and then prints nothing. Neither column here has anything else that moves a task.
use std::fs;
use std::rc::Rc;

use serde_json::{Value, json};

use crate::agents::{Desk, settings};
use crate::board::{column_id, column_of};
use crate::expect::poll;
use crate::folders::{Data, mock};
use crate::page::Page;
use crate::runner::{File, shared};
use crate::sessions::{activity, wait_for_task_session};
use crate::steps::{attempt, pause};

pub const FILE: File = File::sharing(&[
    (
        "Turn-end automations > a Move to column row at a turn end moves the task to the target column",
        moves_on_after_a_turn,
    ),
    (
        "Turn-end automations > a switched-off row does not move the task when its turn ends",
        stays_when_it_is_off,
    ),
]);

const FROM: &str = "Executing";
const TO: &str = "Code Review";
const PAUSES: &[u64] = &[250, 500, 1_000];

fn desk() -> Rc<Desk> {
    shared(|| {
        let name = "turn-end-automation";
        let mut settings = settings(&["claude"], "default");
        settings["agent"]["cliPaths"]["claude"] = json!(mock("mock-claude-turnend"));
        Desk::open(Data::new(name), name, &settings, &[])
    })
}

/// Gives the column one automation, which moves a task on at the end of a turn.
fn set_row(page: &Page, is_on: bool) {
    page.evaluate_with(
        "async ({ column, target, enabled }) => {
          const project = await window.electronAPI.projects.getCurrent();
          if (!project) throw new Error('no project is open');
          await window.electronAPI.automations.replaceForColumn(column, [{
            name: 'Hand off',
            type: 'move_to_column',
            trigger: 'turn_end',
            enabled,
            config: { targetColumn: target },
            condition: null,
            max_runs: null,
          }], project.id);
        }",
        json!({ "column": column_id(page, FROM), "target": TO, "enabled": is_on }),
    );
}

/// What has run for a task, each as its name, kind, trigger and outcome.
fn runs(page: &Page, task: &str) -> Vec<String> {
    page.read(
        "async (id) => (await window.electronAPI.automations.runsForTask(id))
          .map((run) => `${run.automation_name}:${run.type}:${run.trigger}:${run.status}`)",
        task,
    )
}

struct Started {
    task: String,
    session: String,
}

impl Started {
    /// Starts a task in the first column, and waits until its agent has played its turn.
    #[track_caller]
    fn new(desk: &Desk, title: &str) -> Self {
        let page = &desk.page;
        let task = desk.task_in(title, "Plays one finished turn", &column_id(page, FROM));
        let session = wait_for_task_session(page, &task, 15_000);
        let played = desk.session_folder(&session).join("turn-end.emitted");
        poll(|| played.exists()).timeout(20_000).to_be(true);
        Self { task, session }
    }

    /// What tells at which step it went wrong.
    fn about(&self, desk: &Desk) -> String {
        let events = desk.session_folder(&self.session).join("events.jsonl");
        let events = fs::read_to_string(events).unwrap_or_else(|error| error.to_string());
        let runs: Value = desk.page.read(
            "(id) => window.electronAPI.automations.runsForTask(id)",
            &self.task,
        );
        let activity = activity(&desk.page).remove(&self.session);
        format!("the session is {activity:?}, these ran: {runs}, and the agent wrote:\n{events}")
    }
}

fn moves_on_after_a_turn() {
    let desk = desk();
    let page = &desk.page;
    set_row(page, true);
    let started = Started::new(&desk, "Turn End Move");
    let target = Some(column_id(page, TO));
    let moved = attempt(|| {
        poll(|| column_of(page, &started.task))
            .timeout(20_000)
            .pauses(PAUSES)
            .to_be(target);
    });
    if let Err(failure) = moved {
        panic!("{}\n{}", failure.message, started.about(&desk));
    }
    // The run is kept, so that a user can see what moved the task.
    poll(|| runs(page, &started.task))
        .timeout(10_000)
        .until(|runs| {
            runs.iter()
                .any(|run| run == "Hand off:move_to_column:turn_end:succeeded")
        });
}

fn stays_when_it_is_off() {
    let desk = desk();
    let page = &desk.page;
    set_row(page, false);
    let started = Started::new(&desk, "Turn End Off");
    let stays = Some(column_id(page, FROM));
    // Without the end of a turn nothing would move either.
    poll(|| activity(page).remove(&started.session))
        .timeout(20_000)
        .to_be(Some("idle".to_owned()));
    // Longer than the 1.5 seconds that the terminal has to be still and the move after them.
    pause(5_000);
    assert_eq!(
        column_of(page, &started.task),
        stays,
        "{}",
        started.about(&desk)
    );
}
