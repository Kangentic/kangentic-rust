//! Stand-ins for what crates that are not here yet draw, as `fixtures/stand-ins/parts.tsx` has them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::msg;
use kangentic_shared_types::{
    ActivityReason, ActivityState, BrowserCrashKind, GitDiffStatus, OrUnknown, PermissionMode,
    Task, TaskArtifactChanges, TaskRunMode,
};
use kangentic_ui_common::badges::icon_badge::IconBadgeKind;
use kangentic_ui_common::marks::activity_mark::ActivityMarkName;
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_kit::icon::{ARROW_RIGHT, COPY, FILE_QUESTION_MARK, MINUS, PENCIL, PLUS};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::sessions::PaneViewMode;
use kangentic_ui_task_detail::elsewhere::{
    AdvancedOverrides, ArtifactsField, BranchName, ChangesSplit, CompletedConversation,
    DesignerState, Elsewhere, FileStatusLook, OpenWindow, PromptsFlyout, PromptsPopover,
    SourceRequirementsInput, SubtitleBranchPicker, TaskBranchRow, TaskBrowserPane,
    TaskChangesPanel, TaskOverrides, TaskShellPane, TaskSplitResize, TaskTerminal, ToggleSwitch,
    ToolBreakdown,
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
    /// How many Browser panes there were.
    panes: Rc<Cell<u32>>,
}

impl FakeElsewhere {
    fn write(&self, line: Value) {
        if let Some(note) = &*self.note.borrow() {
            note(line);
        }
    }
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

/// A `BrowserPane` that knows whether it is still the same one.
#[component]
fn Pane(with: Value) -> Element {
    let panes = use_context::<Panes>().0;
    let pane = use_hook(|| {
        panes.set(panes.get() + 1);
        panes.get()
    });
    let mut with = with;
    with["pane"] = pane.into();
    part("BrowserPane", with, None)
}

/// The count of [`FakeElsewhere`], for a [`Pane`].
#[derive(Clone)]
pub struct Panes(Rc<Cell<u32>>);

impl FakeElsewhere {
    pub fn panes(&self) -> Panes {
        Panes(Rc::clone(&self.panes))
    }
}

/// A click on a panel does what its own button does. It is a callback of its own: see [`ChangesSplit`].
fn toggle(mode: PaneViewMode, onexpand: Callback<()>, oncollapse: Callback<()>) -> Callback<()> {
    Callback::new(move |()| {
        if mode == PaneViewMode::Expanded {
            oncollapse.call(());
        } else {
            onexpand.call(());
        }
    })
}

impl Elsewhere for FakeElsewhere {
    fn open_windows(&self) -> Vec<OpenWindow> {
        self.windows.borrow().clone()
    }

    fn open_knowledge_graph_settings(&self) {
        self.write(json!(["opened settings"]));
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
            GitDiffStatus::A => (
                PLUS,
                "text-green-400",
                msg!("Added", context: "file status"),
            ),
            GitDiffStatus::M => (
                PENCIL,
                "text-modified",
                msg!("Modified", context: "file status"),
            ),
            GitDiffStatus::D => (
                MINUS,
                "text-red-400",
                msg!("Deleted", context: "file status"),
            ),
            GitDiffStatus::R => (
                ARROW_RIGHT,
                "text-blue-400",
                msg!("Renamed", context: "file status"),
            ),
            GitDiffStatus::C => (
                COPY,
                "text-blue-400",
                msg!("Copied", context: "file status"),
            ),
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
            "panelMode": panel.split.as_ref().map(|split| split.mode),
            "paneSettleCount": panel.split.as_ref().map(|split| split.settle_count),
            "showing": panel.split.as_ref().map(|split| split.showing),
        });
        let click = panel.split.map(|split| {
            let ChangesSplit {
                mode,
                onexpand,
                oncollapse,
                ..
            } = split;
            toggle(mode, onexpand, oncollapse)
        });
        part("ChangesPanel", with, click)
    }

    fn toggle_switch(&self, switch: ToggleSwitch) -> Element {
        let ToggleSwitch {
            checked, onchange, ..
        } = switch;
        let with =
            json!({ "checked": checked, "ariaLabel": switch.aria_label, "testId": switch.test_id });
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

    fn agent_activity_mark(
        &self,
        activity: Option<ActivityState>,
        reason: Option<&ActivityReason>,
    ) -> ActivityMarkName {
        match (activity, reason) {
            (Some(ActivityState::Thinking), _) => ActivityMarkName::AgentWorking,
            (_, Some(ActivityReason::Permission { .. })) => ActivityMarkName::AgentApproval,
            _ => ActivityMarkName::AgentIdle,
        }
    }

    fn use_designer_state(&self, project_id: &str, task_id: &str) -> Option<DesignerState> {
        match task_id {
            _ if project_id != "p1" => None,
            "task-1" => Some(DesignerState::Working),
            "task-asks" => Some(DesignerState::Asking),
            "task-waits" => Some(DesignerState::Waiting),
            _ => None,
        }
    }

    fn use_task_split_resize(&self, task_id: &str, _: &ElementRef) -> TaskSplitResize {
        let mut is_resizing = use_signal(|| false);
        let (note, task_id) = (self.note.borrow().clone(), task_id.to_owned());
        TaskSplitResize {
            ratio: 0.58,
            is_resizing: is_resizing(),
            onresizestart: use_callback(move |_| {
                if let Some(note) = &note {
                    note(json!(["resizes", task_id]));
                }
                is_resizing.toggle();
            }),
        }
    }

    fn schedule_window_terminal_resize(&self) {
        self.write(json!(["terminals resize"]));
    }

    fn terminal(&self, terminal: TaskTerminal) -> Element {
        let link_browser = terminal.link_browser;
        let with = json!({
            "sessionId": terminal.session_id,
            "taskId": terminal.task_id,
            "active": true,
            "releaseEscapeWhenPointerOutside": true,
            "immediatePanelResize": true,
            "hasBrowser": link_browser.is_some(),
        });
        let click = Callback::new(move |()| {
            if let Some(open) = link_browser {
                open.call("https://example.com".to_owned());
            }
        });
        part("TerminalTab", with, Some(click))
    }

    fn context_bar(&self, session_id: &str, agent_fallback: Option<&str>) -> Element {
        let with = json!({ "sessionId": session_id, "agentFallback": agent_fallback });
        part("ContextBar", with, None)
    }

    fn pre_spawn_context_bar(&self, task_id: &str) -> Element {
        part("PreSpawnContextBar", json!({ "taskId": task_id }), None)
    }

    fn queued_context_bar(&self, task: &Shared<Task>) -> Element {
        part("QueuedContextBar", json!({ "task": task.id }), None)
    }

    fn browser_pane(&self, pane: TaskBrowserPane) -> Element {
        let with = json!({
            "sessionId": pane.session_id,
            "taskId": pane.task_id,
            "cwd": pane.cwd,
            "projectId": pane.project_id,
            "visibility": pane.visibility,
        });
        rsx! {
            Pane { with }
        }
    }

    fn shell_pane(&self, pane: TaskShellPane) -> Element {
        let with = json!({
            "sessionId": pane.session_id,
            "popOutParams": pane.pop_out_params,
            "panelMode": pane.mode,
        });
        part(
            "ShellPane",
            with,
            Some(toggle(pane.mode, pane.onexpand, pane.oncollapse)),
        )
    }

    fn use_pr_fix_count(&self, task: &Shared<Task>, project_id: Option<&str>) -> usize {
        let is_known =
            project_id == Some("p1") && task.pr_number.is_some_and(|number| number.get() == 45.0);
        if is_known { 2 } else { 0 }
    }

    fn send_prompt_to_task(&self, task_id: &str, prompt_id: &str, project_id: Option<&str>) {
        self.write(json!(["sends prompt", task_id, prompt_id, project_id]));
    }

    fn prompts_popover(&self, popover: PromptsPopover) -> Element {
        if !popover.open {
            return rsx! {};
        }
        let with = json!({
            "projectPath": popover.project_path,
            "testId": popover.test_id,
            "optionTestIdPrefix": popover.option_test_id_prefix,
        });
        let (onpick, onclose) = (popover.onpick, popover.onclose);
        let pick = Callback::new(move |()| onpick.call("prompt-1".to_owned()));
        let close = Callback::new(move |()| onclose.call(false));
        rsx! {
            {part("PromptsPopover", with, Some(pick))}
            {part("PromptsPopoverClose", json!({}), Some(close))}
        }
    }

    fn prompts_flyout(&self, flyout: PromptsFlyout) -> Element {
        let with =
            json!({ "projectPath": flyout.project_path, "testIdPrefix": flyout.test_id_prefix });
        let onpick = flyout.onpick;
        let pick = Callback::new(move |()| onpick.call("prompt-1".to_owned()));
        rsx! {
            {part("PromptsFlyout", with, Some(pick))}
            {part("PromptsFlyoutClose", json!({}), Some(flyout.onclose))}
        }
    }

    fn browser_badge_kind(&self, crash: Option<BrowserCrashKind>, driving: bool) -> IconBadgeKind {
        match crash {
            Some(_) => IconBadgeKind::Problems,
            None if driving => IconBadgeKind::Running,
            None => IconBadgeKind::Idle,
        }
    }

    fn artifacts_field(&self, field: ArtifactsField) -> Element {
        let with = json!({
            "taskId": field.task_id,
            "artifacts": field.artifacts.len(),
            "changes": field.changes,
        });
        let click = Callback::new(move |()| {
            field.onchange.call(TaskArtifactChanges {
                remove: Some(vec!["https://example.com/old".to_owned()]),
                ..TaskArtifactChanges::default()
            });
        });
        part("ArtifactsField", with, Some(click))
    }

    fn advanced_overrides(&self, advanced: AdvancedOverrides) -> Element {
        let shown = advanced.overrides;
        let with = json!({
            "swimlaneId": advanced.swimlane_id,
            "agentOverride": shown.agent_override.unwrap_or_default(),
            "modelOverride": shown.model_override.unwrap_or_default(),
            "effortOverride": shown.effort_override.unwrap_or_default(),
            "permissionOverride": shown.permission_mode.map_or_else(|| json!(""), |mode| json!(mode)),
            "profileId": shown.profile_id,
            "runMode": shown.run_mode,
        });
        let click = Callback::new(move |()| {
            advanced.onchange.call(TaskOverrides {
                run_mode: OrUnknown::<TaskRunMode>::from_text("manual"),
                profile_id: Some("fast".to_owned()),
                agent_override: Some("codex".to_owned()),
                model_override: Some("large".to_owned()),
                effort_override: Some("high".to_owned()),
                permission_mode: Some(OrUnknown::<PermissionMode>::from_text("plan")),
            });
        });
        part("AdvancedOverridesSection", with, Some(click))
    }

    fn task_branch_row(&self, row: TaskBranchRow) -> Element {
        let mut with = json!({
            "baseBranch": row.base_branch,
            "defaultBaseBranch": row.default_base_branch,
            "effectiveWorktree": row.effective_worktree,
            "showWorktree": row.show_worktree,
            "worktreeBlocker": row.worktree_blocker,
        });
        let mut onname = None;
        match row.name {
            BranchName::Fixed(name) => with["fixedBranchName"] = json!(name),
            BranchName::Typed {
                name,
                onchange,
                placeholder,
                error,
                hint,
            } => {
                onname = Some(onchange);
                with["customBranchName"] = json!(name);
                with["branchPlaceholder"] = json!(placeholder);
                with["branchNameError"] = json!(error.unwrap_or_default());
                with["hasHint"] = json!(!hint.is_empty());
            }
        }
        let click = Callback::new(move |()| {
            if let Some(onname) = onname {
                onname.call("fix-login".to_owned());
            }
            row.onbasebranch.call("develop".to_owned());
            row.onuseworktree.call(false);
        });
        part("TaskBranchRow", with, Some(click))
    }

    fn description_limit_note(&self, overage: usize) -> Element {
        if overage == 0 {
            return rsx! {};
        }
        part("DescriptionLimitNote", json!({ "overage": overage }), None)
    }
}
