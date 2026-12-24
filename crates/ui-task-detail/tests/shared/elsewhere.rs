//! Stand-ins for what crates that are not here yet draw, as `fixtures/stand-ins/parts.tsx` has them.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::msg;
use kangentic_shared_types::{GitDiffStatus, Task};
use kangentic_ui_kit::icon::{ARROW_RIGHT, COPY, FILE_QUESTION_MARK, MINUS, PENCIL, PLUS};
use kangentic_ui_stores::Shared;
use kangentic_ui_task_detail::elsewhere::{
    CompletedConversation, Elsewhere, FileStatusLook, OpenWindow, SourceRequirementsInput,
    SubtitleBranchPicker, TaskChangesPanel, ToggleSwitch, ToolBreakdown,
};
use serde_json::{Value, json};

use super::sorted;

/// Hears a line, once a scene listens.
type Listener = RefCell<Option<Rc<dyn Fn(Value)>>>;

/// What other crates give a task's window.
#[derive(Default)]
pub struct FakeElsewhere {
    pub windows: RefCell<Vec<OpenWindow>>,
    /// Hears what was called here, besides what was drawn.
    pub note: Listener,
}

/// Without what has no value.
fn given(value: Value) -> Value {
    match value {
        Value::Object(members) => {
            let members = members.into_iter().filter(|(_, member)| !member.is_null());
            members.map(|(key, member)| (key, given(member))).collect()
        }
        Value::Array(items) => items.into_iter().map(given).collect(),
        other => other,
    }
}

/// An `other-part` with its name and what it was given.
pub fn part(of: &'static str, with: Value, onclick: Option<Callback<()>>) -> Element {
    let with = sorted(given(with)).to_string();
    rsx! {
        Part { of, with, onclick }
    }
}

#[component]
fn Part(of: &'static str, with: String, onclick: Option<Callback<()>>) -> Element {
    let click = move |_| {
        if let Some(onclick) = onclick {
            onclick.call(());
        }
    };
    rsx! {
        other-part { "data-testid": of, "given": with, onclick: click }
    }
}

impl Elsewhere for FakeElsewhere {
    fn open_windows(&self) -> Vec<OpenWindow> {
        self.windows.borrow().clone()
    }

    fn open_knowledge_graph_settings(&self) {
        if let Some(note) = &*self.note.borrow() {
            note(json!(["opened settings"]));
        }
    }

    fn summary_requirement(&self, input: SourceRequirementsInput) -> Option<String> {
        let has_all = input.knowledge_graph_supported
            && input.semantic_enabled
            && input.agent_setup.is_none()
            && input.agent_chosen;
        let input = json!({
            "knowledgeGraphSupported": input.knowledge_graph_supported,
            "semanticEnabled": input.semantic_enabled,
            "answerCapableAgents": input.answer_capable_agents,
            "agentSetup": input.agent_setup,
            "agentChosen": input.agent_chosen,
        });
        (!has_all).then(|| sorted(given(input)).to_string())
    }

    fn file_status(&self, status: GitDiffStatus) -> FileStatusLook {
        let (icon, color_class, label) = match status {
            GitDiffStatus::A => (PLUS, "text-green-400", msg!("Added", context: "file status")),
            GitDiffStatus::M => (PENCIL, "text-modified", msg!("Modified", context: "file status")),
            GitDiffStatus::D => (MINUS, "text-red-400", msg!("Deleted", context: "file status")),
            GitDiffStatus::R => (
                ARROW_RIGHT,
                "text-blue-400",
                msg!("Renamed", context: "file status"),
            ),
            GitDiffStatus::C => (COPY, "text-blue-400", msg!("Copied", context: "file status")),
            GitDiffStatus::U => (
                FILE_QUESTION_MARK,
                "text-green-300",
                msg!("Untracked", context: "file status"),
            ),
        };
        FileStatusLook {
            icon,
            color_class,
            label,
        }
    }

    fn automation_icon(&self, name: &str, size: f64, class: &'static str) -> Element {
        let size = size as u32;
        part(
            "AutomationIcon",
            json!({ "name": name, "size": size, "className": class }),
            None,
        )
    }

    fn tool_breakdown_popover(&self, popover: ToolBreakdown) -> Element {
        let with = json!({ "rows": popover.rows, "testId": popover.test_id });
        part("ToolBreakdownPopover", with, Some(popover.onclose))
    }

    fn artifacts_chip(&self, task: &Shared<Task>, test_id: &'static str) -> Element {
        part(
            "ArtifactsChip",
            json!({ "task": task.id, "testId": test_id }),
            None,
        )
    }

    fn task_artifact_count(&self, task: &Task) -> usize {
        task.artifacts.len()
    }

    fn completed_conversation(&self, conversation: CompletedConversation) -> Element {
        let with = json!({
            "projectId": conversation.project_id,
            "anchorSessionId": conversation.anchor_session_id,
            "requestKey": conversation.request_key,
            "tabRequest": conversation.tab_request.map(|request| request.target),
            "isFocused": conversation.is_focused,
        });
        part("ConversationBody", with, None)
    }

    fn changes_panel(&self, panel: TaskChangesPanel) -> Element {
        let completed = panel.completed_changes.as_ref();
        let with = json!({
            "task": panel.task.id,
            "completed": completed.map(|changes| changes.branch_name.clone()),
            "entityId": panel.entity_id,
            "isFocused": panel.is_focused,
            "scrollKey": panel.scroll_key,
            "projectPath": panel.project_path,
            "worktreePath": panel.worktree_path,
            "baseBranch": panel.base_branch,
            "popOutParams": panel.pop_out_params,
        });
        part("ChangesPanel", with, None)
    }

    fn toggle_switch(&self, switch: ToggleSwitch) -> Element {
        let ToggleSwitch {
            checked, onchange, ..
        } = switch;
        let with = json!({ "checked": checked, "ariaLabel": switch.aria_label, "testId": switch.test_id });
        let click = Callback::new(move |()| onchange.call(!checked));
        part("ToggleSwitch", with, Some(click))
    }

    fn subtitle_branch_picker(&self, picker: SubtitleBranchPicker) -> Element {
        let with = json!({
            "value": picker.value,
            "defaultBranch": picker.default_branch,
            "projectId": picker.project_id,
            "variant": "subtitle",
        });
        let click = Callback::new(move |()| picker.onchange.call("develop".to_owned()));
        part("BranchPicker", with, Some(click))
    }

    fn changes_panel_skeleton(&self) -> Element {
        part("ChangesPanelSkeleton", json!({}), None)
    }
}
