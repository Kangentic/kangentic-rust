//! Workflows, and the plans they start from.

use kangentic_database::DatabaseKind::Project;
use kangentic_db_repositories::{
    SUPERSEDED_MOVE_REASON_PREFIX, UNTITLED_WORKFLOW, WORKFLOW_COLOR_SLOTS,
    WorkflowAgentConversation, WorkflowRepository, parse_draft,
};
use kangentic_port_fixtures::load;
use kangentic_shared_types::{Number, WorkflowReopenedTask};
use serde::Deserialize;
use serde_json::json;

use crate::harness::{Asked, CRATE, answer, replay};

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct SaveOptions {
    title: Option<String>,
    expected_revision: Option<Number>,
}

#[test]
fn workflows() {
    replay("newer/workflows", Project, |world, method, values| {
        let workflows = WorkflowRepository::new(&world.connection, &world.stamps, &world.asked);
        let id = || values.text(0);
        let reopened = |index| values.get::<Option<Vec<WorkflowReopenedTask>>>(index);
        match method {
            "getById" => answer(workflows.get_by_id(&id())),
            "listAll" => answer(workflows.list_all()),
            "listOpen" => answer(workflows.list_open()),
            "listSupersessions" => answer(workflows.list_supersessions()),
            "hasActive" => answer(workflows.has_active()),
            "create" => answer(workflows.create(&values.get(0))),
            "saveDraft" => {
                let options = values.get::<Option<SaveOptions>>(2).unwrap_or_default();
                let (title, revision) = (options.title.as_deref(), options.expected_revision);
                answer(workflows.save_draft(&id(), &values.get(1), title, revision))
            }
            "writeDraftLayout" => answer(workflows.write_draft_layout(&id(), &values.get(1))),
            "rename" => answer(workflows.rename(&id(), &values.text(1))),
            "markStarted" => answer(workflows.mark_started(&id())),
            "setState" => answer(workflows.set_state(&id(), values.get(1), reopened(2).as_deref())),
            "setReopenedTasks" => {
                answer(workflows.set_reopened_tasks(&id(), reopened(1).as_deref()))
            }
            "bumpRevision" => answer(workflows.bump_revision(&id())),
            "setAgentConversation" => {
                let conversation: Option<WorkflowAgentConversation> = values.get(1);
                answer(workflows.set_agent_conversation(&id(), conversation.as_ref()))
            }
            "forgetAgentSessionId" => answer(workflows.forget_agent_session_id(&id())),
            "writeAdoptedDraft" => answer(workflows.write_adopted_draft(&id(), &values.get(1))),
            "clearLegacyPlanApproval" => answer(workflows.clear_legacy_plan_approval(&id())),
            "setAgentGrid" => answer(workflows.set_agent_grid(&id(), values.get(1))),
            "getAgentGrid" => answer(workflows.get_agent_grid(&id())),
            "addAgentReadProject" => {
                answer(workflows.add_agent_read_project(&id(), &values.text(1)))
            }
            "delete" => answer(workflows.delete(&id())),
            other => panic!("{other}"),
        }
    });
}

#[test]
fn stored_plans() {
    for case in load(CRATE, "newer/draft-board") {
        let stored: serde_json::Value = case.argument(0);
        let plan =
            json!({ "tasks": [{ "key": "a", "title": "A", "board_id": stored }], "links": [] });
        let draft = parse_draft(Some(&plan.to_string()), &Asked::default()).unwrap();
        case.assert_returns(&draft.tasks[0].board_id);
    }
    for case in load(CRATE, "parse-draft") {
        let asked = Asked::default();
        let draft = parse_draft(case.argument::<Option<String>>(0).as_deref(), &asked);
        case.assert_returns(&json!([draft, asked.take()]));
    }
    for case in load(CRATE, "workflow-names") {
        case.assert_returns(&json!([
            WORKFLOW_COLOR_SLOTS,
            UNTITLED_WORKFLOW,
            SUPERSEDED_MOVE_REASON_PREFIX
        ]));
    }
}
