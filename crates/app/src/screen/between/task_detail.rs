//! What a task's window takes from the other screens.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{
    ActivityReason, ActivityState, BrowserCrashKind, GitDiffStatus, OrUnknown, Task,
};
use kangentic_ui_app::hooks::use_pr_checks::{pr_fix_count, use_pr_checks};
use kangentic_ui_app::hooks::use_prompt_sender::PromptSender;
use kangentic_ui_app::hooks::use_task_split_resize::use_task_split_resize;
use kangentic_ui_artifacts::artifacts::artifact_agent_state as artifact_agent;
use kangentic_ui_artifacts::artifacts::artifacts_chip::{self, ArtifactsChip};
use kangentic_ui_artifacts::artifacts::artifacts_field;
use kangentic_ui_board::activity::agent_wait::agent_activity_mark;
use kangentic_ui_board::toolbar::prompts_menu;
use kangentic_ui_board_manager::automation::automation_icons::AutomationIcon;
use kangentic_ui_browser::browser_badge_kind::browser_badge_kind;
use kangentic_ui_browser::browser_pane::BrowserPane;
use kangentic_ui_changes::changes_panel::ChangesPanel;
use kangentic_ui_changes_list::changes_panel_skeleton::ChangesPanelSkeleton;
use kangentic_ui_changes_list::file_status::file_status_config;
use kangentic_ui_common::badges::icon_badge::IconBadgeKind;
use kangentic_ui_common::marks::activity_mark::ActivityMarkName;
use kangentic_ui_common::overlays::popover_position::PopoverVertical;
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_conversation::conversation::conversation_body::ConversationBody;
use kangentic_ui_conversation::conversation::use_conversation_state::{
    ConversationStateOptions, use_conversation_state,
};
use kangentic_ui_dialogs::advanced_overrides_section::AdvancedOverridesSection;
use kangentic_ui_dialogs::branch_picker::{BranchPicker, BranchPickerVariant};
use kangentic_ui_dialogs::description_limit_note::DescriptionLimitNote;
use kangentic_ui_dialogs::new_task_dialog::drawn_hint;
use kangentic_ui_dialogs::task_branch_row;
use kangentic_ui_knowledge_graph::open_knowledge_graph_settings::open_knowledge_graph_settings;
use kangentic_ui_settings_panel::settings::shared as settings;
use kangentic_ui_settings_tabs::knowledge_graph_tab::index_sources::{
    SourceRequirementInput, source_requirements,
};
use kangentic_ui_stores::{Shared, Subscription};
use kangentic_ui_task_detail::elsewhere::{
    AdvancedOverrides, ArtifactsField, BranchName, CompletedConversation, DesignerState, Elsewhere,
    FileStatusLook, OpenWindow, PromptsFlyout, PromptsPopover, SourceRequirementsInput,
    SubtitleBranchPicker, TaskBranchRow, TaskBrowserPane, TaskChangesPanel, TaskOverrides,
    TaskShellPane, TaskSplitResize, TaskTerminal, ToggleSwitch, ToolBreakdown,
};
use kangentic_ui_terminal::context_bar::ContextBar;
use kangentic_ui_terminal::context_bar::pre_spawn_context_bar::PreSpawnContextBar;
use kangentic_ui_terminal::context_bar::queued_context_bar::QueuedContextBar;
use kangentic_ui_terminal::context_bar::tool_breakdown_popover::{
    ToolBreakdownPopover, ToolBreakdownSource,
};
use kangentic_ui_terminal::shell_pane::ShellPane;
use kangentic_ui_terminal::terminal_tab::{LinkBrowser, TerminalTab};
use kangentic_ui_utils_text::terminal::terminal_links::link_targets::TerminalLinkBrowser;

use super::browser::expect_browser;
use crate::screen::app::Links;

/// The conversation of a finished task.
#[component]
fn Conversation(of: CompletedConversation) -> Element {
    // One value for as long as the wish is the same one: the conversation acts on a new one only.
    let mut kept = use_hook(|| CopyValue::new(None));
    let wish = of
        .tab_request
        .as_ref()
        .map(|wish| (wish.number, wish.target.clone()));
    let is_kept = kept.peek().as_ref().map(|(wish, _)| wish) == wish.as_ref();
    if !is_kept {
        kept.set(wish.map(|wish| (wish.clone(), Shared::new(wish.1))));
    }
    let tab_request = kept.peek().as_ref().map(|(_, target)| target.clone());
    let state = use_conversation_state(ConversationStateOptions {
        project_id: Some(of.project_id),
        anchor_session_id: of.anchor_session_id,
        request_key: of.request_key,
        tab_request,
        scroll_target: None,
        on_scroll_consumed: None,
        tui_anchor: None,
        on_tui_anchor_consumed: None,
        is_task_live: None,
    });
    rsx! {
        ConversationBody {
            state,
            is_focused: of.is_focused,
            auto_follow_new_messages: false,
            tab_id_prefix: "completed-conversation-route",
        }
    }
}

/// Opens the links of a terminal in the browser beside it.
struct OpensBeside(Callback<String>);

impl TerminalLinkBrowser for OpensBeside {
    fn open(&self, url: &str) {
        self.0.call(url.to_owned());
    }
}

#[component]
fn Terminal(terminal: TaskTerminal) -> Element {
    // A terminal hears of its browser once, so another value would look like another browser.
    let link_browser = use_memo(use_reactive!(|(terminal)| {
        terminal
            .link_browser
            .map(|open| LinkBrowser(Rc::new(OpensBeside(open))))
    }));
    rsx! {
        TerminalTab {
            session_id: terminal.session_id,
            task_id: terminal.task_id,
            active: true,
            release_escape_when_pointer_outside: true,
            immediate_panel_resize: true,
            link_browser: link_browser(),
        }
    }
}

/// `AdvancedOverridesSection`, whose setters are one here.
///
/// It calls more than one of them for one click, so each starts from what the last one left.
#[component]
fn Overrides(advanced: AdvancedOverrides) -> Element {
    let AdvancedOverrides {
        swimlane_id,
        overrides: shown,
        onchange,
    } = advanced;
    let mut now = use_hook(|| CopyValue::new(shown.clone()));
    now.set(shown.clone());
    let change = move |change: &dyn Fn(&mut TaskOverrides)| {
        let mut now = now;
        now.with_mut(|overrides| change(overrides));
        onchange.call(now.cloned());
    };
    let given = |text: String| (!text.is_empty()).then_some(text);
    let permission = shown
        .permission_mode
        .as_ref()
        .map(|mode| mode.as_str().to_owned());
    rsx! {
        AdvancedOverridesSection {
            swimlane_id,
            run_mode: shown.run_mode.known().unwrap_or(kangentic_shared_types::TaskRunMode::ColumnSettings),
            set_run_mode: move |mode| change(&|now| now.run_mode = OrUnknown::Known(mode)),
            agent_override: shown.agent_override.unwrap_or_default(),
            set_agent_override: move |agent| change(&|now| now.agent_override = given(String::clone(&agent))),
            model_override: shown.model_override.unwrap_or_default(),
            set_model_override: move |model| change(&|now| now.model_override = given(String::clone(&model))),
            effort_override: shown.effort_override.unwrap_or_default(),
            set_effort_override: move |effort| change(&|now| now.effort_override = given(String::clone(&effort))),
            permission_override: permission.unwrap_or_default(),
            set_permission_override: move |mode: String| {
                change(&|now| now.permission_mode = given(mode.clone()).map(|mode| OrUnknown::from_text(&mode)));
            },
            profile_id: shown.profile_id,
            set_profile_id: move |profile| change(&|now| now.profile_id = Option::clone(&profile)),
        }
    }
}

impl Elsewhere for Links {
    fn open_windows(&self) -> Vec<OpenWindow> {
        let windows = self.app().windows.layers.board.get();
        windows
            .windows
            .values()
            .map(|window| OpenWindow {
                kind: window.kind,
                anchor: window.anchor.clone(),
                z_index: window.z_index.into(),
            })
            .collect()
    }

    fn open_knowledge_graph_settings(&self) {
        open_knowledge_graph_settings(&self.app().stores.configs);
    }

    fn summary_requirement(&self, input: SourceRequirementsInput) -> Option<String> {
        source_requirements(SourceRequirementInput {
            knowledge_graph_supported: input.knowledge_graph_supported,
            semantic_enabled: input.semantic_enabled,
            answer_capable_agents: input.answer_capable_agents,
            agent_setup: input.agent_setup,
            agent_chosen: input.agent_chosen,
        })
        .summaries
    }

    fn file_status(&self, status: GitDiffStatus) -> FileStatusLook {
        file_status_config(status)
    }

    fn automation_icon(&self, name: &str, size: f64, class: &'static str) -> Element {
        rsx! {
            AutomationIcon { name, size, class }
        }
    }

    fn tool_breakdown_popover(&self, popover: ToolBreakdown) -> Element {
        rsx! {
            ToolBreakdownPopover {
                trigger: popover.trigger,
                source: ToolBreakdownSource::Rows(popover.rows),
                placement: PopoverVertical::Below,
                onclose: popover.onclose,
                test_id: popover.test_id,
            }
        }
    }

    fn artifacts_chip(&self, task: &Shared<Task>, test_id: &'static str) -> Element {
        rsx! {
            ArtifactsChip { task: task.clone(), test_id }
        }
    }

    fn task_artifact_count(&self, task: &Task) -> usize {
        artifacts_chip::task_artifact_count(&task.artifacts, artifacts_chip::local_of(task))
    }

    fn completed_conversation(&self, conversation: CompletedConversation) -> Element {
        rsx! {
            Conversation { of: conversation }
        }
    }

    fn changes_panel(&self, panel: TaskChangesPanel) -> Element {
        let split = panel.split.as_ref();
        rsx! {
            ChangesPanel {
                entity_id: panel.entity_id,
                showing: split.is_none_or(|split| split.showing),
                is_focused: panel.is_focused,
                scroll_key: panel.scroll_key,
                project_path: panel.project_path,
                worktree_path: panel.worktree_path,
                base_branch: panel.base_branch,
                panel_mode: split.map(|split| split.mode),
                on_expand: split.map(|split| split.onexpand),
                on_collapse: split.map(|split| split.oncollapse),
                pane_settle_count: split.map_or(0, |split| split.settle_count),
                task: panel.task,
                completed_changes: panel.completed_changes,
                pop_out_params: panel.pop_out_params.clone(),
                file_pop_out_params: panel.pop_out_params,
            }
        }
    }

    fn toggle_switch(&self, switch: ToggleSwitch) -> Element {
        rsx! {
            settings::ToggleSwitch {
                checked: switch.checked,
                onchange: switch.onchange,
                aria_label: switch.aria_label,
                test_id: switch.test_id,
            }
        }
    }

    fn subtitle_branch_picker(&self, picker: SubtitleBranchPicker) -> Element {
        rsx! {
            BranchPicker {
                value: picker.value,
                default_branch: picker.default_branch,
                onchange: picker.onchange,
                variant: BranchPickerVariant::Subtitle,
                project_id: picker.project_id,
            }
        }
    }

    fn changes_panel_skeleton(&self) -> Element {
        rsx! {
            ChangesPanelSkeleton {}
        }
    }

    fn agent_activity_mark(
        &self,
        activity: Option<ActivityState>,
        reason: Option<&ActivityReason>,
    ) -> ActivityMarkName {
        agent_activity_mark(activity, reason)
    }

    fn use_designer_state(&self, project_id: &str, task_id: &str) -> Option<DesignerState> {
        let project_id = Some(project_id).filter(|id| !id.is_empty());
        let state = artifact_agent::use_designer_state(project_id, task_id)?;
        Some(match state {
            artifact_agent::DesignerState::Working => DesignerState::Working,
            artifact_agent::DesignerState::Asking => DesignerState::Asking,
            artifact_agent::DesignerState::Waiting => DesignerState::Waiting,
        })
    }

    fn use_task_split_resize(&self, task_id: &str, container: &ElementRef) -> TaskSplitResize {
        let split = use_task_split_resize(task_id, container);
        TaskSplitResize {
            ratio: split.ratio,
            is_resizing: split.is_resizing,
            onresizestart: split.onresizestart,
        }
    }

    fn schedule_window_terminal_resize(&self) {
        self.app().windows.resizes.schedule();
    }

    fn terminal(&self, terminal: TaskTerminal) -> Element {
        rsx! {
            Terminal { terminal }
        }
    }

    fn context_bar(&self, session_id: &str, agent_fallback: Option<&str>) -> Element {
        rsx! {
            ContextBar { session_id, agent_fallback: agent_fallback.map(str::to_owned) }
        }
    }

    fn pre_spawn_context_bar(&self, task_id: &str) -> Element {
        rsx! {
            PreSpawnContextBar { task_id }
        }
    }

    fn queued_context_bar(&self, task: &Shared<Task>) -> Element {
        rsx! {
            QueuedContextBar { task: task.clone() }
        }
    }

    fn browser_pane(&self, pane: TaskBrowserPane) -> Element {
        rsx! {
            BrowserPane {
                session_id: pane.session_id,
                task_id: pane.task_id,
                cwd: pane.cwd,
                project_id: pane.project_id,
                visibility: pane.visibility,
            }
        }
    }

    fn shell_pane(&self, pane: TaskShellPane) -> Element {
        rsx! {
            ShellPane {
                session_id: pane.session_id,
                panel_mode: pane.mode,
                onexpand: pane.onexpand,
                oncollapse: pane.oncollapse,
                pop_out_params: pane.pop_out_params,
            }
        }
    }

    fn use_pr_fix_count(&self, task: &Shared<Task>, project_id: Option<&str>) -> usize {
        let checks = use_pr_checks(Some(task), project_id).checks;
        pr_fix_count(Some(task), checks.as_deref())
    }

    fn send_prompt_to_task(&self, task_id: &str, prompt_id: &str, project_id: Option<&str>) {
        PromptSender::new(self.app().frame.clone()).to_task(task_id, prompt_id, project_id);
    }

    fn prompts_popover(&self, popover: PromptsPopover) -> Element {
        rsx! {
            prompts_menu::PromptsPopover {
                open: popover.open,
                onclose: popover.onclose,
                trigger: popover.trigger,
                menu_id: popover.menu_id,
                project_path: popover.project_path,
                onpick: popover.onpick,
                test_id: popover.test_id,
                option_test_id_prefix: popover.option_test_id_prefix,
            }
        }
    }

    fn prompts_flyout(&self, flyout: PromptsFlyout) -> Element {
        rsx! {
            prompts_menu::PromptsFlyout {
                project_path: flyout.project_path,
                onpick: flyout.onpick,
                onclose: flyout.onclose,
                test_id_prefix: flyout.test_id_prefix,
            }
        }
    }

    fn expect_browser(&self, task_id: &str, project_id: &str) -> Subscription {
        expect_browser(&self.app().windows, task_id, project_id)
    }

    fn browser_badge_kind(&self, crash: Option<BrowserCrashKind>, driving: bool) -> IconBadgeKind {
        browser_badge_kind(crash, driving)
    }

    fn artifacts_field(&self, field: ArtifactsField) -> Element {
        rsx! {
            artifacts_field::ArtifactsField {
                task_id: field.task_id,
                artifacts: field.artifacts,
                changes: field.changes,
                onchange: field.onchange,
            }
        }
    }

    fn advanced_overrides(&self, overrides: AdvancedOverrides) -> Element {
        rsx! {
            Overrides { advanced: overrides }
        }
    }

    fn task_branch_row(&self, row: TaskBranchRow) -> Element {
        let rest =
            move |typed: Option<(String, Callback<String>)>, fixed, placeholder, error, hint| {
                let (name, onname) = typed.unzip();
                rsx! {
                    task_branch_row::TaskBranchRow {
                        custom_branch_name: name.unwrap_or_default(),
                        set_custom_branch_name: onname,
                        fixed_branch_name: fixed,
                        branch_placeholder: placeholder,
                        branch_name_error: error,
                        branch_hint: hint,
                        base_branch: row.base_branch,
                        set_base_branch: row.onbasebranch,
                        default_base_branch: row.default_base_branch,
                        effective_worktree: row.effective_worktree,
                        set_use_worktree: row.onuseworktree,
                        show_worktree: row.show_worktree,
                        worktree_blocker: row.worktree_blocker,
                    }
                }
            };
        match row.name {
            BranchName::Fixed(name) => {
                rest(None, name, None::<String>, None::<String>, None::<Element>)
            }
            BranchName::Typed {
                name,
                onchange,
                placeholder,
                error,
                hint,
            } => {
                let hint = (!hint.is_empty()).then(|| drawn_hint(hint));
                rest(Some((name, onchange)), None, Some(placeholder), error, hint)
            }
        }
    }

    fn description_limit_note(&self, overage: usize) -> Element {
        rsx! {
            DescriptionLimitNote { overage: i64::try_from(overage).unwrap_or(i64::MAX) }
        }
    }
}
