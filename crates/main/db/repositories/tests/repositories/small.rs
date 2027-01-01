//! The repositories with one table each.

use kangentic_database::DatabaseKind::Project;
use kangentic_db_repositories::{
    ActionRepository, BackgroundCallRepository, DesignAgentUsageRepository,
    DesignGuideDeliveryRepository, GUIDE_DELIVERY_KEPT_MS, HandoffRepository,
    RemoteCommandTerminalRepository, TaskLinkRepository,
};
use kangentic_port_fixtures::load;
use kangentic_shared_content::artifacts::design_guide_version::design_guide_key;
use serde_json::Value;

use crate::harness::{CRATE, answer, replay};

#[test]
fn actions() {
    replay("actions", Project, |world, method, values| {
        let actions = ActionRepository::new(&world.connection, &world.stamps);
        match method {
            "list" => answer(actions.list()),
            "getById" => answer(actions.get_by_id(&values.text(0))),
            "create" => {
                let id = values.get::<Value>(0)["id"].as_str().map(str::to_owned);
                answer(actions.create(&values.get(0), id.as_deref()))
            }
            "update" => answer(actions.update(&values.get(0))),
            "delete" => answer(actions.delete(&values.text(0))),
            "listTransitions" => answer(actions.list_transitions()),
            "getTransitionsFor" => {
                answer(actions.get_transitions_for(&values.text(0), &values.text(1)))
            }
            "getAgentSwimlaneIds" => answer(actions.get_agent_swimlane_ids()),
            "setTransitions" => {
                let ids: Vec<String> = values.get(2);
                answer(actions.set_transitions(&values.text(0), &values.text(1), &ids))
            }
            other => panic!("{other}"),
        }
    });
}

#[test]
fn handoffs() {
    replay("handoffs", Project, |world, method, values| {
        let handoffs = HandoffRepository::new(&world.connection, &world.stamps);
        match method {
            "insert" => answer(handoffs.insert(values.get(0))),
            "updateToSession" => {
                answer(handoffs.update_to_session(&values.text(0), &values.text(1)))
            }
            "listByTaskId" => answer(handoffs.list_by_task_id(&values.text(0))),
            "getLatestForTask" => answer(handoffs.get_latest_for_task(&values.text(0))),
            "getByFromSession" => answer(handoffs.get_by_from_session(&values.text(0))),
            "getByToSession" => answer(handoffs.get_by_to_session(&values.text(0))),
            other => panic!("{other}"),
        }
    });
}

#[test]
fn design_guide_deliveries() {
    replay(
        "design-guide-deliveries",
        Project,
        |world, method, values| {
            let deliveries = DesignGuideDeliveryRepository::new(&world.connection, &world.stamps);
            match method {
                "hasGuide" => answer(deliveries.has_guide(&values.text(0))),
                "record" => answer(deliveries.record(&values.text(0), &values.text(1))),
                "forget" => answer(deliveries.forget(&values.text(0))),
                other => panic!("{other}"),
            }
        },
    );
    for case in load(CRATE, "design-guide-key") {
        case.assert_returns(&design_guide_key(&case.argument::<String>(0)));
    }
    for case in load(CRATE, "guide-delivery-kept-ms") {
        case.assert_returns(&GUIDE_DELIVERY_KEPT_MS);
    }
}

#[test]
fn remote_command_terminals() {
    replay(
        "remote-command-terminals",
        Project,
        |world, method, values| {
            let terminals = RemoteCommandTerminalRepository::new(&world.connection);
            match method {
                "record" => answer(terminals.record(&values.get(0))),
                "list" => answer(terminals.list()),
                "setConversation" => {
                    answer(terminals.set_conversation(&values.text(0), &values.text(1)))
                }
                "end" => answer(terminals.end(&values.text(0))),
                other => panic!("{other}"),
            }
        },
    );
}

#[test]
fn background_calls() {
    replay("background-calls", Project, |world, method, values| {
        let calls = BackgroundCallRepository::new(&world.connection);
        match method {
            "record" => answer(calls.record(&values.get(0))),
            "listForTask" => answer(calls.list_for_task(&values.text(0))),
            "listGroups" => {
                let (since, until) = (values.optional_text(0), values.optional_text(1));
                answer(calls.list_groups(since.as_deref(), until.as_deref(), values.get(2)))
            }
            other => panic!("{other}"),
        }
    });
}

#[test]
fn design_agent_usage() {
    replay("design-agent-usage", Project, |world, method, values| {
        let usage = DesignAgentUsageRepository::new(&world.connection, &world.stamps);
        match method {
            "record" => answer(usage.record(&values.get(0))),
            "taskOfSession" => answer(usage.task_of_session(&values.text(0))),
            "listForTask" => answer(usage.list_for_task(&values.text(0))),
            other => panic!("{other}"),
        }
    });
}

#[test]
fn task_links() {
    replay("task-links", Project, |world, method, values| {
        let links = TaskLinkRepository::new(&world.connection, &world.stamps);
        match method {
            "listForWorkflow" => answer(links.list_for_workflow(&values.text(0))),
            "listBlockersOf" => answer(links.list_blockers_of(&values.text(0))),
            "listBlockedBy" => answer(links.list_blocked_by(&values.text(0))),
            "insert" => answer(links.insert(values.get(0))),
            "delete" => answer(links.delete(&values.text(0), &values.text(1))),
            "deleteForTask" => answer(links.delete_for_task(&values.text(0))),
            "deleteForProject" => answer(links.delete_for_project(&values.text(0))),
            other => panic!("{other}"),
        }
    });
}
