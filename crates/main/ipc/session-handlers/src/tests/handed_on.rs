//! The parts that only hand a call on to another crate: each is asked through its trait, and the real part
//! shows what it did.

use std::error::Error;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_agent_launch::prompt::TemplateVars;
use kangentic_automations::AbortSignal;
use kangentic_automations::app::{Failure, FixedTags, PasteErrors, Reports};
use kangentic_automations::held_messages::{HeldMessages, HeldParts};
use kangentic_automations::turn_end::turn_app::{
    AgentMessage, AgentSessions, KeyScheduler, KeysIdle, MessageRules, OnReport, PasteOptions,
    PromptVariables, TerminalPaste, TurnCompletion, TurnWait, TurnWaits,
};
use kangentic_automations::turn_end::{
    AbandonedTurns, AgentMessages, MessageParts, RecapTurns, TurnEndPasses,
};
use kangentic_db_repositories::{HeldMessageCaller, SentSessionMessageRepository};
use kangentic_shared_types::{Session, SessionRecord, SwimlaneRole, Task};
use kangentic_workflows::app::Databases as _;
use serde_json::json;

use super::bench::Bench;
use super::typed;
use super::world::FakeApp;
use crate::task_parts::HeldForTasks;

/// No task has a live session, so a held message stays where it is.
pub(super) struct NoAgents;

impl AgentSessions for NoAgents {
    fn get(&self, _: &str) -> Option<Session> {
        unreachable!()
    }

    fn find_live_by_task(&self, _: &str) -> Option<Session> {
        None
    }

    fn is_writable(&self, _: &str) -> bool {
        unreachable!()
    }

    fn is_agent_starting(&self, _: &str) -> bool {
        unreachable!()
    }

    fn agent_name(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn command_folder(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn queues_paste_mid_turn(&self, _: &str) -> bool {
        unreachable!()
    }

    fn is_in_bracketed_paste_mode(&self, _: &str) -> bool {
        unreachable!()
    }

    fn agent_launched(&self, _: &str, _: f64, _: &AbortSignal) -> LocalBoxFuture<'static, bool> {
        unreachable!()
    }

    fn agent_ready(&self, _: &str) -> LocalBoxFuture<'static, bool> {
        unreachable!()
    }

    fn input_ready(&self, _: &str, _: f64, _: &AbortSignal) -> LocalBoxFuture<'static, bool> {
        unreachable!()
    }

    fn read_pending_draft(
        &self,
        _: &str,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Failure>> {
        unreachable!()
    }

    fn current_turn_anchor(&self, _: &str) -> Option<TranscriptAnchor> {
        unreachable!()
    }
}

/// What a held message asks for only once an agent is there.
struct NotReached;

impl TurnWaits for NotReached {
    fn completion(&self, _: &str, _: TurnWait) -> LocalBoxFuture<'static, TurnCompletion> {
        unreachable!()
    }

    fn paint_give_up_ms(&self) -> f64 {
        unreachable!()
    }
}

impl KeyScheduler for NotReached {
    fn schedule(&self, _: AgentMessage, _: OnReport) {
        unreachable!()
    }

    fn deliver(
        &self,
        _: AgentMessage,
        _: &AbortSignal,
        _: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }

    fn has_pending(&self, _: &str) -> bool {
        unreachable!()
    }

    fn idle(&self, _: &str, _: f64, _: &AbortSignal) -> LocalBoxFuture<'static, KeysIdle> {
        unreachable!()
    }
}

impl TerminalPaste for NotReached {
    fn submit(
        &self,
        _: &str,
        _: &str,
        _: PasteOptions,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }
}

impl PasteErrors for NotReached {
    fn user_facing_detail(&self, _: &(dyn Error + 'static)) -> Option<String> {
        unreachable!()
    }

    fn wrote_nothing(&self, _: &(dyn Error + 'static)) -> bool {
        unreachable!()
    }

    fn reached_permission_prompt(&self, _: &(dyn Error + 'static)) -> bool {
        unreachable!()
    }

    fn sender_message(&self, _: &(dyn Error + 'static)) -> Option<String> {
        unreachable!()
    }
}

impl MessageRules for NotReached {
    fn is_slash_command(&self, _: &str) -> bool {
        unreachable!()
    }

    fn longest_message(&self) -> usize {
        unreachable!()
    }

    fn agent_can_run(&self, _: &Task, _: Option<SwimlaneRole>) -> bool {
        unreachable!()
    }

    fn can_resume(&self, _: Option<&SessionRecord>) -> bool {
        unreachable!()
    }
}

impl PromptVariables for NotReached {
    fn for_task(&self, _: &str, _: &Task) -> Result<TemplateVars, Failure> {
        unreachable!()
    }
}

impl Reports for NotReached {
    fn report(
        &self,
        source: &'static str,
        error: &(dyn Error + 'static),
        _: FixedTags<'_>,
        _: FixedTags<'_>,
    ) {
        panic!("{source}: {error}")
    }
}

pub(super) fn held_messages(bench: &Rc<Bench>, fake: &Rc<FakeApp>) -> Rc<HeldMessages> {
    let not_reached = Rc::new(NotReached);
    let messages = AgentMessages::new(MessageParts {
        sessions: Rc::new(NoAgents),
        turns: not_reached.clone(),
        keys: not_reached.clone(),
        terminal: not_reached.clone(),
        paste_errors: not_reached.clone(),
        rules: not_reached.clone(),
        passes: TurnEndPasses::new(Rc::new(AbandonedTurns::default())),
        timers: bench.timers.clone(),
        background: bench.clone(),
    });
    HeldMessages::new(HeldParts {
        databases: fake.clone(),
        stamps: bench.clone(),
        variables: not_reached.clone(),
        reports: not_reached,
        messages,
        recaps: RecapTurns::new(bench.timers.clone()),
    })
}

/// A message that stayed held would go to the next agent of a task that was to start fresh.
#[test]
fn clearing_a_tasks_held_messages_leaves_those_of_every_other_task() {
    let bench = Bench::new();
    // The tasks themselves are not needed.
    let alone = ["PRAGMA foreign_keys = OFF"];
    let world = typed(json!({ "sql": { "project-1": alone, "project-2": alone } }));
    let fake = FakeApp::new(&bench, world);
    let rows = [
        ("project-1", "task-1"),
        ("project-1", "task-2"),
        ("project-2", "task-1"),
    ];
    for (project_id, task_id) in rows {
        let database = fake.get(project_id).unwrap();
        SentSessionMessageRepository::new(&database, &*bench)
            .insert_held(task_id, &HeldMessageCaller::default(), "go on", false)
            .unwrap();
    }
    let held = held_messages(&bench, &fake);

    HeldForTasks::clear(&*held, "project-1", "task-1");

    let left = rows.map(|(project_id, task_id)| {
        let database = fake.get(project_id).unwrap();
        SentSessionMessageRepository::new(&database, &*bench)
            .list_held_for_task(task_id)
            .unwrap()
            .len()
    });
    assert_eq!(left, [0, 1, 1]);
}
