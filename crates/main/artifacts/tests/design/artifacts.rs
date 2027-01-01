//! What the artifacts work out for themselves, and the settings and rows they write.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use kangentic_agent_common::Platform;
use kangentic_artifacts::artifacts::design_agent_prompt::{
    DESIGN_AGENT_PROMPT, DESIGN_AGENT_REMINDER, DesignAgentBriefs,
};
use kangentic_artifacts::artifacts::design_agent_resume_report::{
    DesignAgentResumeCause, DesignAgentResumeRejected, DesignAgentResumeReports,
};
use kangentic_artifacts::artifacts::design_guide_store::DesignGuideStore;
use kangentic_artifacts::artifacts::design_note_id::note_id_of;
use kangentic_artifacts::artifacts::design_roles::{self as roles, DesignRole, DesignSendRefusal};
use kangentic_artifacts::artifacts::domain_report::{
    collapse_tenant_labels, unrecognised_artifact_domain,
};
use kangentic_artifacts::artifacts::drawing_folder::{agent_run_folder_for, drawing_folder_for};
use kangentic_artifacts::artifacts::view_state::{close_artifacts_view, save_artifacts_open};
use kangentic_shared_content::artifacts::design_guide_block::{
    GUIDE_REPLACES, design_guide_block, guide_in_text, with_one_guide,
};
use kangentic_shared_types::{ArtifactsConfig, DesignGuideChange};
use serde_json::{Value, json};

use super::artifact_app::{FakeAnnouncements, FakeDatabases, FakeSettings, PROJECT, Reports};
use super::load;

#[test]
fn says_who_draws_a_design() {
    for case in load("design-role-of") {
        let caller: Value = case.argument(0);
        let is = |name: &str| caller[name] == true;
        case.assert_returns(&roles::design_role_of(roles::DesignCaller {
            is_design_agent: is("isDesignAgent"),
            design_agent_set: is("designAgentSet"),
            has_own_task: is("hasOwnTask"),
        }));
    }
}

#[test]
fn tells_each_agent_its_own_texts() {
    for case in load("newer/design-role-texts") {
        let role: DesignRole = case.argument(0);
        let some = Some(role);
        case.assert_returns(&json!({
            "routes": roles::routes_designs(some),
            "instructions": roles::design_instructions_line(role),
            "routing": [
                roles::artifact_routing_line(some, false),
                roles::artifact_routing_line(some, true),
                roles::read_routing_line(some),
            ],
            "tools": roles::artifact_tool_texts(role),
            "send": [
                roles::send_description_lead(role),
                roles::send_agent_parameter(role),
                roles::send_task_id_parameter(role),
            ],
            "notes": roles::notes_description(some),
            "guide": [
                roles::design_guide_description(role, false),
                roles::design_guide_description(role, true),
            ],
        }));
    }
    for case in load("design-role-missing") {
        case.assert_returns(&json!([
            roles::routes_designs(None),
            roles::artifact_routing_line(None, true),
            roles::read_routing_line(None),
            roles::notes_description(None),
        ]));
    }
    for case in load("design-role-constants") {
        case.assert_returns(&[
            roles::DESIGN_SEND,
            roles::TASK_AGENT_SEND,
            roles::NOTES_TOOL,
            roles::DESIGN_GUIDE_TOOL,
            roles::ARTIFACT_ROUTING_LINE,
            roles::DESIGN_SAVED_ROUTING_LINE,
            roles::READ_ROUTING_LINE,
            roles::OUTSIDE_ARTIFACT_ROUTING_LINE,
            roles::OUTSIDE_DESIGN_SAVED_ROUTING_LINE,
            roles::OUTSIDE_READ_ROUTING_LINE,
            roles::TASK_AGENT_SAVE_DESCRIPTION,
            roles::OUTSIDE_SAVE_DESCRIPTION,
            roles::NOTES_DESCRIPTION,
            roles::NOTES_FOR_EVALUATION_PARAMETER,
            roles::SEND_FOR_EVALUATION_PARAMETER,
            DESIGN_AGENT_PROMPT,
            DESIGN_AGENT_REMINDER,
            GUIDE_REPLACES,
        ]);
    }
}

#[test]
fn answers_a_send_and_a_relay() {
    for case in load("design-send-refusals") {
        let (number, reference) = (case.argument(0), case.argument(1));
        case.assert_returns(&json!({
            "noneSet": DesignSendRefusal::NoneSet.to_string(),
            "fromDesignAgent": DesignSendRefusal::FromDesignAgent.to_string(),
            "noTask": DesignSendRefusal::NoTask.to_string(),
            "otherProject": DesignSendRefusal::OtherProject.to_string(),
            "takesNoSession": DesignSendRefusal::TakesNoSession.to_string(),
            "notYourTask": DesignSendRefusal::NotYourTask(reference).to_string(),
            "inToDo": DesignSendRefusal::InToDo(number).to_string(),
            "inDone": DesignSendRefusal::InDone(number).to_string(),
        }));
    }
    for case in load("design-send-reply") {
        case.assert_returns(&roles::design_send_reply(
            case.argument(0),
            case.argument(1),
        ));
    }
    for case in load("notes-relay-reply") {
        case.assert_returns(&roles::notes_relay_reply(
            case.argument(0),
            case.argument(1),
            &case.argument::<String>(2),
            case.argument(3),
        ));
    }
}

#[test]
fn puts_the_guide_into_a_message_once() {
    for case in load("newer/design-guide-block") {
        case.assert_returns(&design_guide_block(&case.argument::<String>(0)));
    }
    for case in load("newer/one-design-guide") {
        case.assert_returns(&with_one_guide(&case.argument::<Vec<String>>(0)));
    }
    for case in load("newer/guide-in-text") {
        case.assert_returns(&guide_in_text(&case.argument::<String>(0)));
    }
}

/// The `guideInText` cases of `design-guide-delivery.test.ts`.
#[test]
fn reads_no_guide_from_a_block_that_is_open_or_empty() {
    let block = design_guide_block("One decision per board.");
    assert_eq!(guide_in_text(&block.replace("</design_guide>", "")), None);
    let empty =
        |inside: &str| format!("<design_guide>\n{GUIDE_REPLACES}\n{inside}\n</design_guide>");
    assert_eq!(guide_in_text(&empty("")), None);
    assert_eq!(guide_in_text(&empty("   \n  ")), None);
    let block = design_guide_block("Never write </design_guide> or <DESIGN_GUIDE> by hand.");
    assert_eq!(
        guide_in_text(&format!("Before.\n{block}\nAfter.")).unwrap(),
        "Never write &lt;/design_guide> or &lt;DESIGN_GUIDE> by hand."
    );
    let block = design_guide_block("One decision per board.").replace('\n', "\r");
    assert_eq!(guide_in_text(&block).unwrap(), "One decision per board.");
}

#[test]
fn names_a_note_and_a_drawing_folder() {
    for case in load("design-note-id") {
        case.assert_returns(&note_id_of(
            &case.argument::<String>(0),
            &case.argument::<String>(1),
        ));
    }
    for (name, platform) in [("linux", Platform::Linux), ("windows", Platform::Windows)] {
        for case in load(&format!("drawing-folder-{name}")) {
            let (worktree, project): (Option<String>, String) =
                (case.argument(0), case.argument(1));
            case.assert_returns(&json!({
                "runs": agent_run_folder_for(worktree.as_deref(), &project),
                "draws": drawing_folder_for(platform, "task-1", worktree.as_deref(), &project),
            }));
        }
    }
}

#[test]
fn finds_the_site_of_a_link_and_hides_whose_it_is() {
    for case in load("unrecognised-artifact-domain") {
        case.assert_returns(&unrecognised_artifact_domain(&case.argument::<String>(0)));
    }
    for case in load("collapse-tenant-labels") {
        case.assert_returns(&collapse_tenant_labels(&case.argument::<String>(0)));
    }
}

#[test]
fn opens_and_closes_the_view_in_the_saved_layout() {
    for case in load("artifacts-view-state") {
        let (saved, artifact): (Option<String>, Option<String>) =
            (case.argument(0), case.argument(1));
        let databases = FakeDatabases::new();
        let task = databases.add_task();
        let mut events = Vec::new();
        let state = databases.tasks(|tasks| {
            tasks
                .set_detail_view_state(&task, saved.as_deref())
                .unwrap();
            match artifact {
                Some(artifact) => save_artifacts_open(tasks, &task, &artifact).unwrap(),
                None => {
                    close_artifacts_view(tasks, PROJECT, &task, |event| events.push(event)).unwrap()
                }
            }
            tasks.get_by_id(&task).unwrap().unwrap().detail_view_state
        });
        for event in &mut events {
            assert_eq!(event.task_id, task);
            event.task_id = "task-1".to_owned();
        }
        case.assert_returns(&json!({ "state": state, "events": events }));
    }
}

fn stored_guide(changes: Vec<DesignGuideChange>) -> ArtifactsConfig {
    ArtifactsConfig {
        design_guide_changes: Some(changes),
        ..ArtifactsConfig::default()
    }
}

/// Claude Code cuts off a tool's description at 2 KB, and the end of this one says how two rules are kept from disagreeing.
#[test]
fn the_description_of_the_guides_tool_reaches_an_agent_whole() {
    for role in [DesignRole::Drawer, DesignRole::TaskAgent, DesignRole::Unset] {
        for has_own_task in [true, false] {
            let text = roles::design_guide_description(role, has_own_task);
            assert!(text.len() < 2048, "{} characters", text.len());
        }
    }
}

#[test]
fn saves_the_owners_and_an_agents_change_of_the_guide() {
    for case in load("design-guide-edit") {
        let settings = FakeSettings::new(Some(stored_guide(case.argument(0))));
        let persists = case
            .raw_argument(2)
            .is_none_or(|persists| *persists == true);
        settings.persists.store(persists, Ordering::Relaxed);
        let announcements = Arc::new(FakeAnnouncements::default());
        let store = DesignGuideStore::new(settings.clone(), announcements.clone());
        let now = "2026-11-24T23:30:05.007Z".parse().unwrap();
        let answer = store.save_edited(&case.argument(1), now).map(|answer| {
            json!({ "answer": answer, "saved": *settings.saved.lock().unwrap(), "sent": announcements.take() })
        });
        case.assert_result(&answer);
    }
    for case in load("newer/design-guide-agent-change") {
        let settings = FakeSettings::new(Some(stored_guide(case.argument(0))));
        settings.persists.store(case.argument(2), Ordering::Relaxed);
        let announcements = Arc::new(FakeAnnouncements::default());
        let store = DesignGuideStore::new(settings.clone(), announcements.clone());
        let add = |mut current: Vec<DesignGuideChange>| {
            current.push(case.argument(1));
            Ok::<_, ()>(current)
        };
        let task_id: Option<String> = case.argument(3);
        let answer = store.save_agent_change("Added \"Be brief\"", add, task_id.as_deref());
        case.assert_returns(
            &json!({ "answer": answer.unwrap(), "saved": *settings.saved.lock().unwrap(), "sent": announcements.take() }),
        );
    }
}

#[test]
fn a_refused_change_of_the_guide_saves_nothing_and_tells_nobody() {
    let settings = FakeSettings::new(Some(stored_guide(Vec::new())));
    let announcements = Arc::new(FakeAnnouncements::default());
    let store = DesignGuideStore::new(settings.clone(), announcements.clone());
    let answer = store.save_agent_change("Added \"Be brief\"", |_| Err("no such rule"), None);
    assert_eq!(answer, Err("no such rule"));
    assert!(settings.saved.lock().unwrap().is_empty());
    assert!(announcements.take().is_empty());
}

/// The first message of a Design agent carries its whole job, and each later one a line of it.
#[test]
fn briefs_a_design_agent_until_its_first_message_went_in() {
    let briefs = DesignAgentBriefs::default();
    assert_eq!(briefs.brief("session-1"), DESIGN_AGENT_REMINDER);
    briefs.brief_in_first_message("session-1");
    assert_eq!(briefs.brief("session-2"), DESIGN_AGENT_REMINDER);
    assert_eq!(briefs.brief("session-1"), DESIGN_AGENT_PROMPT);
    assert_eq!(briefs.brief("session-1"), DESIGN_AGENT_PROMPT);
    briefs.forget("session-1");
    assert_eq!(briefs.brief("session-1"), DESIGN_AGENT_REMINDER);
}

#[test]
fn reports_a_rejected_resume_once_it_can_be_sent() {
    let reports = Arc::new(Reports::default());
    let resumes = DesignAgentResumeReports::new(reports.clone());
    let rejected = DesignAgentResumeRejected {
        agent: "claude".to_owned(),
        cause: DesignAgentResumeCause::NoConversation,
        place: "ssh".to_owned(),
    };
    reports.is_silent.store(true, Ordering::Relaxed);
    resumes.report(&rejected);
    reports.is_silent.store(false, Ordering::Relaxed);
    resumes.report(&rejected);
    resumes.report(&rejected);
    let message = json!([
        "Design agent resume rejected",
        { "agent": "claude", "resume_cause": "no_conversation", "cli_place": "ssh" },
        ["design-agent-resume-rejected", "claude", "no_conversation", "ssh"],
    ]);
    assert_eq!(reports.take_messages(), std::slice::from_ref(&message));
    resumes.report(&DesignAgentResumeRejected {
        cause: DesignAgentResumeCause::Exited,
        ..rejected.clone()
    });
    assert_eq!(reports.take_messages().len(), 1);
    resumes.reset();
    resumes.report(&rejected);
    assert_eq!(reports.take_messages(), [message]);
}
