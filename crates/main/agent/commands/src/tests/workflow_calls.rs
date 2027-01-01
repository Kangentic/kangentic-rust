//! A tool about workflows gets what the workflows of the app answer: each call reaches the right one, with its
//! arguments in place. The refusals are the words of `workflow-service.ts`.

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use kangentic_shared_types::{Number, WorkflowState};
use kangentic_workflows::{
    AddedTaskInput, LinkEndSelector, LinkedTasksInput, PlanInput, PlanLinkInput, PlannedTaskInput,
    ProjectAccessWhen, TaskOnBoard, TaskRouteInput,
};

use crate::app::{TaskWorkflows, WorkflowCalls, WorkflowChecks};
use crate::error::CommandError;

use super::workflow_app::Boards;
use super::world::on_one_thread;

fn planned(key: &str, title: &str) -> PlannedTaskInput {
    PlannedTaskInput {
        key: Some(key.to_owned()),
        title: Some(title.to_owned()),
        ..PlannedTaskInput::default()
    }
}

fn plan(title: &str, tasks: Vec<PlannedTaskInput>) -> PlanInput {
    PlanInput {
        title: Some(title.to_owned()),
        tasks: Some(tasks),
        links: Some(Vec::new()),
        revision: None,
    }
}

fn two_tasks() -> PlanInput {
    plan(
        "Export",
        vec![
            planned("one", "Add the button"),
            planned("two", "Write the file"),
        ],
    )
}

fn end(selector: &str) -> LinkEndSelector {
    LinkEndSelector {
        task: selector.to_owned(),
        project: None,
    }
}

fn refusal<T: std::fmt::Debug>(answer: Result<T, CommandError>) -> String {
    answer.unwrap_err().to_string()
}

/// A workflow of two tasks that has started. Both tasks wait in To Do.
async fn started(boards: &Boards) -> String {
    let calls: &dyn WorkflowCalls = &*boards.workflows;
    let id = calls.create("a", None, &two_tasks()).unwrap().id;
    calls.start("a", &id, &[]).await.unwrap();
    boards.asked();
    id
}

/// A tool that answers before the app is up would write boards that nobody watches.
#[test]
fn a_tool_is_refused_until_the_workflows_are_ready() {
    let boards = Boards::new();
    let calls: &dyn WorkflowCalls = &*boards.workflows;
    let tasks: &dyn TaskWorkflows = &*boards.workflows;
    calls.ready().unwrap();

    let id = calls.create("a", None, &two_tasks()).unwrap().id;
    boards.workflows.set_ready(false);
    let words = "Workflows are not ready yet. Try again in a moment.";
    assert_eq!(refusal(calls.ready()), words);
    let task = on_board("a", "nothing");
    assert_eq!(
        refusal(tasks.set_plan_approval("a", &id, task, None)),
        words
    );
}

fn on_board<'a>(project_id: &'a str, task_id: &'a str) -> TaskOnBoard<'a> {
    TaskOnBoard {
        project_id,
        task_id,
    }
}

#[test]
fn a_draft_is_made_planned_renamed_and_deleted() {
    let boards = Boards::new();
    let calls: &dyn WorkflowCalls = &*boards.workflows;
    let tasks: &dyn TaskWorkflows = &*boards.workflows;

    let made = calls.create("a", Some("Why"), &two_tasks()).unwrap();
    assert_eq!(made.brief.as_deref(), Some("Why"));
    assert_eq!(made.state, WorkflowState::Draft);
    assert_eq!(calls.read("a", &made.id).unwrap().workflow.title, "Export");
    let summary = calls.summarize("a", made.clone()).unwrap();
    assert_eq!(summary.task_count, Number::from(2_usize));

    let one = plan("Import", vec![planned("one", "Read the file")]);
    let saved = calls.save_plan("a", &made.id, &one).unwrap();
    assert_eq!(saved.title, "Import");
    assert_eq!(saved.draft.unwrap().tasks.len(), 1);

    let renamed = calls.rename("a", &made.id, "Sync").unwrap();
    assert_eq!(renamed.title, "Sync");
    assert_eq!(tasks.resolve("a", "Sync").unwrap().id, made.id);
    assert_eq!(
        refusal(tasks.resolve("a", "Export")),
        "No workflow \"Export\" in this project. List them with kangentic_list_workflows."
    );

    let deleted = calls.delete("a", &made.id).unwrap();
    assert_eq!(deleted.workflow.id, made.id);
    assert!(deleted.released.is_empty());
    assert!(calls.read("a", &made.id).is_err());
}

#[test]
fn a_started_workflow_is_changed_task_by_task() {
    on_one_thread(async {
        let boards = Boards::new();
        let calls: &dyn WorkflowCalls = &*boards.workflows;
        let checks: &dyn WorkflowChecks = &*boards.workflows;
        let tasks: &dyn TaskWorkflows = &*boards.workflows;

        assert_eq!(checks.project_id("a", "Beta").unwrap(), "b");
        let id = calls.create("a", None, &two_tasks()).unwrap().id;
        let result = calls.start("a", &id, &[]).await.unwrap();
        assert_eq!((result.created_count, result.link_count), (2, 0));
        let first = boards.task("a", "Add the button");
        let second = boards.task("a", "Write the file");
        assert_eq!(first.swimlane_id, boards.column_id("a", "To Do"));
        assert_eq!(first.workflow_id.as_ref(), Some(&id));

        let held = tasks.hold_refusal(&first, "a").unwrap();
        assert!(held.contains(&format!("#{}", first.display_id)), "{held}");
        assert!(held.contains("Export"), "{held}");

        let ends = LinkedTasksInput {
            blocker: end(&first.display_id.to_string()),
            blocked: end(&second.display_id.to_string()),
        };
        let linked = calls.link("a", &id, &ends).unwrap();
        assert_eq!(linked.link.blocker_task_id, first.id);
        assert_eq!(linked.link.blocked_task_id, second.id);
        assert!(linked.joined.is_empty());
        assert!(calls.unlink("a", &id, &ends).unwrap());
        assert!(!calls.unlink("a", &id, &ends).unwrap());

        let route = TaskRouteInput {
            task: end(&second.display_id.to_string()),
            route_start: None,
            route_last: Some(Some("Code Review".to_owned())),
            skip: None,
            wait: None,
        };
        let routed = calls.set_route("a", &id, &route).unwrap();
        assert_eq!(routed.id, second.id);
        assert_eq!(
            routed.route_last_swimlane_id,
            Some(boards.column_id("a", "Code Review"))
        );

        let added = calls
            .add_task(
                "a",
                &id,
                AddedTaskInput {
                    task: planned("three", "Write the docs"),
                    waits_for: vec![end(&first.display_id.to_string())],
                    run_settings: None,
                },
            )
            .unwrap();
        assert_eq!(added.title, "Write the docs");
        assert_eq!(calls.read("a", &id).unwrap().tasks.len(), 3);

        let removal = calls
            .remove("a", &id, &end(&added.display_id.to_string()))
            .unwrap();
        assert_eq!(removal.task.id, added.id);
        assert_eq!(removal.task.workflow_id, None);

        // The plan approval of a task of this workflow is set, and of no other task.
        let revision = calls.read("a", &id).unwrap().workflow.revision;
        let member = on_board("a", &first.id);
        let set = tasks.set_plan_approval("a", &id, member, None).unwrap();
        assert_eq!(set.id, first.id);
        assert!(calls.read("a", &id).unwrap().workflow.revision != revision);
        let other = on_board("a", &added.id);
        assert_eq!(
            refusal(tasks.set_plan_approval("a", &id, other, None)),
            format!("#{} is not in \"Export\".", added.display_id)
        );
    });
}

/// The lines this thread writes to the log.
#[derive(Clone, Default)]
pub(super) struct Lines(pub(super) Arc<Mutex<Vec<String>>>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Lines {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        struct Message(String);
        impl tracing::field::Visit for Message {
            fn record_debug(&mut self, _: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0 = format!("{} {value:?}", self.0);
            }
        }
        let mut message = Message(String::new());
        event.record(&mut message);
        self.0.lock().unwrap().push(message.0);
    }
}

#[test]
fn a_workflow_is_paused_resumed_and_one_of_its_tasks_sent_back() {
    use tracing_subscriber::layer::SubscriberExt as _;

    let lines = Lines::default();
    kangentic_port_fixtures::keep_every_line();
    let _listening =
        tracing::subscriber::set_default(tracing_subscriber::registry().with(lines.clone()));
    on_one_thread(async {
        let boards = Boards::new();
        let calls: &dyn WorkflowCalls = &*boards.workflows;
        let checks: &dyn WorkflowChecks = &*boards.workflows;
        let id = started(&boards).await;
        let first = boards.task("a", "Add the button");
        let second = boards.task("a", "Write the file");
        let number = first.display_id.to_string();

        // The first task's agent asks for the pause itself.
        boards.sql(
            "a",
            &format!(
                "UPDATE tasks SET session_id = 's1' WHERE id = '{}'",
                first.id
            ),
        );
        let paused = calls.pause("a", &id, "an agent", Some("s1")).await.unwrap();
        assert_eq!(paused.workflow.state, WorkflowState::Paused);
        assert!(paused.caller_pauses_after_turn);
        assert_eq!(
            boards.asked(),
            [
                format!("pause {} on a, only None", second.id),
                "own call of s1".to_owned(),
                format!("pause {} on a, only Some(\"s1\")", first.id),
            ]
        );
        let said = lines.0.lock().unwrap().join("\n");
        assert!(said.contains("Paused \"Export\" from an agent"), "{said}");

        let resumed = calls.resume("a", &id, "the owner").await.unwrap();
        assert_eq!(resumed.workflow.state, WorkflowState::Running);
        let said = lines.0.lock().unwrap().join("\n");
        assert!(said.contains("Resumed \"Export\" from the owner"), "{said}");

        // A task in progress goes back only while its workflow is paused.
        let executing = boards.column_id("a", "Executing");
        boards.sql(
            "a",
            &format!(
                "UPDATE tasks SET swimlane_id = '{executing}', session_id = NULL WHERE id = '{}'",
                first.id
            ),
        );
        let early = refusal(checks.send_back("a", &id, &end(&number)));
        let words = format!(
            "Pause it first (kangentic_pause_workflow), then send #{number} back to To Do."
        );
        assert!(early.ends_with(&words), "{early}");
        calls.pause("a", &id, "an agent", None).await.unwrap();
        boards.asked();

        let to_send = checks.send_back("a", &id, &end(&number)).unwrap();
        assert_eq!(to_send.task.id, first.id);
        assert_eq!(to_send.project_id, "a");
        assert_eq!(to_send.todo_name, "To Do");

        let sent = calls.send_back("a", &id, &end(&number)).await.unwrap();
        assert_eq!(sent.task.swimlane_id, boards.column_id("a", "To Do"));
        assert_eq!(
            boards.asked(),
            [format!(
                "move {} on a: Sent back to To Do in Export",
                first.id
            )]
        );
    });
}

#[test]
fn a_deleted_workflow_leaves_its_tasks_and_those_never_started_can_go() {
    on_one_thread(async {
        let boards = Boards::new();
        let calls: &dyn WorkflowCalls = &*boards.workflows;
        let id = started(&boards).await;

        let deleted = calls.delete("a", &id).unwrap();
        assert_eq!(deleted.released.len(), 2);
        assert_eq!(boards.task("a", "Add the button").workflow_id, None);

        let gone = calls.delete_never_started(deleted.released).await;
        assert_eq!((gone.deleted.len(), gone.kept.len()), (2, 0));
        assert_eq!(boards.asked(), ["deleted on a: 2"]);
    });
}

/// A start sends work in progress back to To Do only when the caller names each such task.
#[test]
fn a_start_asks_for_the_tasks_it_resets() {
    on_one_thread(async {
        let boards = Boards::new();
        let calls: &dyn WorkflowCalls = &*boards.workflows;
        let checks: &dyn WorkflowChecks = &*boards.workflows;
        let earlier = started(&boards).await;
        calls.delete("a", &earlier).unwrap();
        let first = boards.task("a", "Add the button");
        let executing = boards.column_id("a", "Executing");
        boards.sql(
            "a",
            &format!(
                "UPDATE tasks SET swimlane_id = '{executing}' WHERE id = '{}'",
                first.id
            ),
        );
        let taken = PlannedTaskInput {
            existing_task: Some(first.display_id.to_string()),
            ..planned("one", "Add the button")
        };
        // Only work that would have to wait for another task goes back.
        let mut again = plan("Again", vec![planned("before", "Draw the button"), taken]);
        again.links = Some(vec![PlanLinkInput {
            blocker: Some("before".to_owned()),
            blocked: Some("one".to_owned()),
        }]);
        let id = calls.create("a", None, &again).unwrap().id;

        let resets = checks.start_resets("a", &id).unwrap();
        assert_eq!(resets.len(), 1);
        assert_eq!(resets[0].task_id, first.id);

        // Only a start that went through is counted, and once.
        let counted = || {
            let asked = boards.asked();
            asked
                .iter()
                .filter(|line| *line == "counted a start")
                .count()
        };
        assert!(calls.start("a", &id, &[]).await.is_err());
        assert_eq!(counted(), 0);
        calls
            .start("a", &id, std::slice::from_ref(&first.id))
            .await
            .unwrap();
        assert_eq!(counted(), 1);
        assert_eq!(
            boards.task("a", "Add the button").swimlane_id,
            boards.column_id("a", "To Do")
        );
    });
}

/// A plan that names a model its agent does not have is refused before any task is made.
#[test]
fn a_model_that_an_agent_lacks_is_named_with_its_task() {
    on_one_thread(async {
        let boards = Boards::new();
        let calls: &dyn WorkflowCalls = &*boards.workflows;
        let wrong = PlannedTaskInput {
            model_override: Some("no-such".to_owned()),
            ..planned("one", "Add the button")
        };
        assert_eq!(
            refusal(calls.check_models("a", std::slice::from_ref(&wrong)).await),
            "Task 1 (\"one\"): no model no-such"
        );
        assert_eq!(
            refusal(calls.check_model("a", &wrong, "The new task").await),
            "The new task: no model no-such"
        );
    });
}

#[test]
fn an_agent_of_a_workflow_is_given_another_project_to_read() {
    let boards = Boards::new();
    let calls: Rc<dyn WorkflowCalls> = boards.workflows.clone();
    let id = calls.create("a", None, &two_tasks()).unwrap().id;

    let own = calls.clone().request_project_access("a", &id, "a").unwrap();
    assert_eq!(
        (own.name.as_str(), own.when),
        ("Alpha", ProjectAccessWhen::Home)
    );

    let other = calls.request_project_access("a", &id, "b").unwrap();
    assert_eq!(
        (other.name.as_str(), other.path.as_str(), other.when),
        ("Beta", "/b", ProjectAccessWhen::NextStart)
    );
}
