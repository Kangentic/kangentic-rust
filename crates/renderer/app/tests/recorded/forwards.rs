//! What the stores ask of the app, by the message each question becomes. The original's stores call the main process
//! themselves, and `src/preload/preload.ts`, which passes their values on, cannot be recorded.
//!
//! Each value here is the name of the parameter it is for, so one that lands in another's place shows.

use kangentic_shared_types::Number;
use kangentic_ui_stores::accounts::AccountsWindow as _;
use kangentic_ui_stores::announcements::AnnouncementsWindow as _;
use kangentic_ui_stores::backlog::BacklogWindow as _;
use kangentic_ui_stores::config::ConfigWindow as _;
use kangentic_ui_stores::knowledge_graph::KnowledgeGraphWindow as _;
use kangentic_ui_stores::leftover_processes::LeftoverProcessesWindow as _;
use kangentic_ui_stores::local_artifacts::LocalArtifactsWindow as _;
use kangentic_ui_stores::mobile::MobileWindow as _;
use kangentic_ui_stores::pr_sign_in::PrSignInWindow as _;
use kangentic_ui_stores::projects::ProjectWindow;
use kangentic_ui_stores::sessions::SessionReplicaWindow as _;
use kangentic_ui_stores::ssh::SshWindow as _;
use kangentic_ui_stores::workflows::{BlockerCard, WorkflowWindow as _};
use kangentic_ui_stores_board::board::BoardWindow as _;
use kangentic_ui_stores_board::sessions::SessionWindow as _;
use serde_json::Value;

use crate::app_stores::Scene;
use crate::messages::MESSAGES;

/// Looks at the one question that was just asked.
fn asked(scene: &Scene, method: &str) {
    let lines = scene.window.take_lines();
    assert_eq!(lines.len(), 1, "{method} asks once: {lines:?}");
    let line = lines[0].as_array().unwrap();
    assert_eq!((&line[0], &line[1]), (&"call".into(), &method.into()));
    let message = MESSAGES.values().find(|message| message.method == method);
    let parameters = &message.unwrap().parameters;
    let mut named = 0;
    for (parameter, value) in parameters.iter().zip(&line[2..]) {
        let value = match value {
            Value::Array(values) => values.first().unwrap_or_default(),
            value => value,
        };
        if let Some(value) = value.as_str() {
            assert_eq!(value, parameter, "{method}");
            named += 1;
        }
    }
    assert!(named > 0, "{method} passes no name on");
}

/// Nobody waits for the answer. Some questions have none.
fn unheard<Answer>(_: Answer) {}

macro_rules! ask {
    ($scene:ident, $($method:literal: $question:expr;)*) => {
        $(
            unheard($question);
            asked(&$scene, $method);
        )*
    };
}

#[test]
fn every_value_goes_where_it_belongs() {
    let scene = Scene::new();
    let app = &scene.app.stores.window;
    let project = Some("projectId");
    let several = |name: &str| [name.to_owned()];
    let version = Number::from(3);
    let card = BlockerCard {
        project_id: "cardProjectId".to_owned(),
        task_id: "cardTaskId".to_owned(),
    };
    ask! { scene,
        "accounts.cancelLogin": app.cancel_account_login("loginId");
        "accounts.reorder": app.reorder_accounts("agent", &several("orderedIds"));
        "accounts.switchTo": app.switch_account("accountId");
        "accounts.remove": app.remove_account("accountId");
        "accounts.checkPlan": app.check_account_plan("accountId");
        "announcements.markRead": app.mark_announcement_read("announcementId");
        "automations.list": app.list_automations(project);
        "automations.replaceForColumn": app.replace_automations_for_column("swimlaneId", &[], project);
        "automations.runAgain": app.run_automation_again("automationId", "taskId", project);
        "backlog.delete": app.delete_backlog_task("id");
        "backlog.reorder": app.reorder_backlog(&several("ids"), Some("movedId"));
        "backlog.bulkDelete": app.delete_backlog_tasks(&several("ids"));
        "backlog.renameLabel": app.rename_label("oldName", "newName");
        "backlog.deleteLabel": app.delete_label("name");
        "boardConfig.getBoardProfiles": app.board_profiles(project);
        "boardConfig.setBoardProfiles": app.set_board_profiles(&[], project);
        "boardConfig.getLastWarnings": app.last_config_warnings("projectId");
        "boardConfig.apply": app.apply_board_config("projectId");
        "config.getProjectOverridesByPath": app.project_overrides("projectPath");
        "git.prSignInsMissing": app.missing_pr_sign_ins(&several("prUrls"));
        "knowledgeGraph.graphSnapshot": app.graph_snapshot(project, Some("knownProjectionKey"));
        "knowledgeGraph.refreshGraph": app.refresh_graph("projectId");
        "knowledgeGraph.endChat": app.end_answer_chat("chatId");
        "leftoverProcesses.stop": app.stop_leftover_process("processId");
        "leftoverProcesses.check": app.check_leftover_processes(&several("processIds"));
        "localArtifacts.list": app.list_artifacts("taskId", "projectId");
        "localArtifacts.publishing": app.publishing_artifacts("taskId", "projectId");
        "localArtifacts.deleteVersion": app.delete_artifact_version("taskId", "artifactId", version, "projectId");
        "localArtifacts.deletePreviousVersions":
            app.delete_previous_artifact_versions("taskId", "artifactId", version, "projectId");
        "localArtifacts.delete": app.delete_artifact("taskId", "artifactId", "projectId");
        "localArtifacts.newCanvas": app.new_canvas("taskId", "projectId");
        "localArtifacts.still": app.artifact_still("taskId", "artifactId", "projectId", None);
        "localArtifacts.cancelImport": app.cancel_artifact_import("importId", "projectId");
        "localArtifacts.snapshotOriginal": app.copy_artifact_link("taskId", "url", "projectId");
        "localArtifacts.retakeOriginal": app.retake_artifact_original("taskId", "artifactId", "projectId");
        "localArtifacts.publish": app.publish_artifact("taskId", "artifactId", version, "projectId");
        "mobile.revokeDevice": app.revoke_mobile_device("deviceId");
        "mobile.renameDevice": app.rename_mobile_device("deviceId", "displayName");
        "mobile.setDeviceCapabilities": app.set_mobile_device_capabilities("deviceId", &[]);
        "projects.delete": app.delete_project("id");
        "projects.open": ProjectWindow::open_project(&**app, "id");
        "projects.openByPath": app.open_project_by_path("path", None);
        "projects.probePath": app.probe_project_path("path");
        "projects.ensureGit": app.ensure_git("path");
        "projects.reorder": app.reorder_projects(&several("ids"));
        "projects.rename": app.rename_project("id", "name");
        "projects.relocate": app.relocate_project("id", "newPath", None);
        "projects.setGroup": app.set_project_group("projectId", Some("groupId"));
        "projects.setDefaultAgent": app.set_project_agent("id", "agentName");
        "projects.setDefaultModel": app.set_project_model("id", Some("model"));
        "projects.setDefaultEffort": app.set_project_effort("id", Some("effort"));
        "projectGroups.update": app.update_group("id", "name");
        "projectGroups.delete": app.delete_group("id");
        "projectGroups.reorder": app.reorder_groups(&several("ids"));
        "projectGroups.setCollapsed": app.set_group_collapsed("id", true);
        "sessions.getUsage": app.session_usage(project);
        "sessions.getEventsCache": app.session_events(project);
        "sessions.kill": app.kill_session("sessionId");
        "sessions.reset": app.reset_session("taskId", project);
        "sessions.suspend": app.suspend_session("taskId", project);
        "sessions.resume": app.resume_session("taskId", Some("resumePrompt"), project);
        "sessions.resumeOnOpen": app.resume_session_on_open("taskId", project);
        "sessions.reconcile": app.live_session("taskId", project);
        "sessions.killTransient": app.kill_transient("sessionId", true);
        "sessions.setTransientBranch": app.set_transient_branch("sessionId", "branch");
        "ssh.probeHostKey": app.probe_host_key("destination");
        "ssh.removeHost": app.remove_ssh_host("hostId");
        "ssh.clearHostData": app.clear_ssh_host_data("hostId");
        "ssh.reconnectHost": app.reconnect_ssh_host("hostId");
        "ssh.hostProgram": app.ssh_host_program("hostId");
        "ssh.checkKeyFile": app.check_key_file("keyFilePath");
        "ssh.probeChangedKey": app.probe_changed_key("hostId");
        "ssh.trustNewKey": app.trust_new_key("hostId", "shownFingerprint");
        "ssh.probeRemoteFolder": app.probe_remote_folder("hostId", "folderPath");
        "ssh.listDirectories": app.list_remote_directories("hostId", "directoryPath");
        "swimlanes.delete": app.delete_swimlane("id", project);
        "swimlanes.reorder": app.reorder_swimlanes(&several("ids"), project);
        "tasks.delete": app.delete_task("id", project);
        "tasks.bulkDelete": app.bulk_delete_tasks(&several("ids"), project);
        "tasks.bulkUnarchive": app.bulk_unarchive_tasks(&several("ids"), "targetSwimlaneId", project);
        "workflows.list": app.list_workflows("projectId");
        "workflows.listSupersessions": app.list_supersessions("projectId");
        "workflows.get": app.workflow_detail("projectId", "workflowId");
        "workflows.create": app.create_workflow("projectId", Some("sourceTaskId"));
        "workflows.rename": app.rename_workflow("projectId", "workflowId", "title");
        "workflows.delete": app.delete_workflow("projectId", "workflowId", None);
        "workflows.start": app.start_workflow("projectId", "workflowId", &several("resetTaskIds"));
        "workflows.pause": app.pause_workflow("projectId", "workflowId");
        "workflows.resume": app.resume_workflow("projectId", "workflowId");
        "workflows.removeTask": app.remove_workflow_task("projectId", "workflowId", "key");
        "workflows.setLink": app.set_workflow_link("projectId", "workflowId", "blockerKey", "blockedKey", true);
        "workflows.listJoinCandidates": app.list_join_candidates("projectId", "workflowId", "boardProjectId");
        "workflows.addCardBlocker": app.add_card_blocker("projectId", "workflowId", "blockedKey", &card);
        "workflows.setRoute": app.set_workflow_route("projectId", "workflowId", "key", &several("swimlaneIds"));
        "workflows.setWait": app.set_workflow_wait("projectId", "workflowId", "key", &several("swimlaneIds"));
        "workflows.setTaskPlanApproval": app.set_task_plan_approval("projectId", "workflowId", "key", None);
        "workflows.setPositions": app.set_workflow_positions("projectId", "workflowId", None);
        "workflows.agentOpen": app.open_workflow_agent("projectId", "workflowId", None);
        "workflows.agentResume": app.resume_workflow_agent("projectId", "workflowId", None);
        "workflows.agentPause": app.pause_workflow_agent("projectId", "workflowId");
    }
}
