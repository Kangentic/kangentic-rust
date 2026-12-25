//! What the windows in the page show, and what the root of the main window draws and calls.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{
    ArtifactPublishEndedEvent, BoardConfigGetShortcutsResultItem, DesignGuideChangedEvent,
    LocalArtifactsChangedEvent,
};
use kangentic_ui_app::main_window::MainWindowOutside;
use kangentic_ui_artifacts::artifacts::artifacts_first_save::handle_artifacts_changed;
use kangentic_ui_artifacts::artifacts::design_guide_toast::receive_design_guide_changed;
use kangentic_ui_artifacts::artifacts::publish_toasts::toast_publish_ended;
use kangentic_ui_board::activity_debug_overlay::ActivityDebugOverlay;
use kangentic_ui_board::agent_wait::agent_wait_kind;
use kangentic_ui_command_terminal::command_terminal_shortcuts;
use kangentic_ui_command_terminal::command_terminal_window::CommandTerminalWindow;
use kangentic_ui_command_terminal::reopen_panel::reopen_command_terminal_panel_after_restart;
use kangentic_ui_common::portal::Draw;
use kangentic_ui_conversation::conversation::conversation_body::ConversationBody;
use kangentic_ui_conversation::conversation::use_conversation_state::{
    ConversationStateOptions, use_conversation_state,
};
use kangentic_ui_helpers_text::open::AgentWaitKindOf;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::pop_out::pop_out_changed::receive_pop_out_open_set;
use kangentic_ui_windows::views::{
    ConversationBodyLook, ConversationInput, ConversationView, TaskWorkflowPanelInput, WindowViews,
};
use kangentic_ui_windows::{ManagedWindow, TaskDetailRenderInput};
use kangentic_ui_workflows::task_workflow_panel::TaskWorkflowPanel;

use super::app::Links;
use super::frame::Page;

impl WindowViews for Links {
    fn use_conversation(&self, of: ConversationInput) -> ConversationView {
        // One value for as long as the wish is the same one: the conversation acts on a new one only.
        let mut kept = use_hook(|| CopyValue::new(None::<Shared<_>>));
        let is_kept = kept.peek().as_deref() == of.tab_request.as_ref();
        if !is_kept {
            kept.set(of.tab_request.map(Shared::new));
        }
        let tab_request = kept.peek().clone();
        let (on_scroll_consumed, on_tui_anchor_consumed) = (of.on_scroll_consumed, of.on_tui_anchor_consumed);
        let state = use_conversation_state(ConversationStateOptions {
            project_id: of.project_id,
            anchor_session_id: of.anchor_session_id,
            request_key: of.request_key,
            tab_request,
            scroll_target: of.scroll_target,
            on_scroll_consumed: Some(Rc::new(move || on_scroll_consumed.call(()))),
            tui_anchor: of.tui_anchor,
            on_tui_anchor_consumed: Some(Rc::new(move || on_tui_anchor_consumed.call(()))),
            is_task_live: Some(of.is_task_live),
        });
        let copies = state.clone();
        let copy_markdown = use_callback(move |()| copies.copy_markdown());
        let pager = Rc::clone(&state.paging.pager);
        let jump_to_start = use_callback(move |()| pager.jump_to_start());
        let title = state
            .response
            .as_ref()
            .map(|response| response.about.task_title.clone());
        ConversationView {
            has_response: state.response.is_some(),
            task_id: state.task_id.clone(),
            task_title: title
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| t!("Session")),
            copied: state.copied,
            copy_markdown,
            jump_to_start: state.paging.enabled.then_some(jump_to_start),
            body: Draw::from(move |look: ConversationBodyLook| {
                rsx! {
                    ConversationBody {
                        state: state.clone(),
                        is_focused: look.is_focused,
                        auto_follow_new_messages: look.auto_follow_new_messages,
                        tab_id_prefix: "conversation-route",
                    }
                }
            }),
        }
    }

    fn command_terminal(&self, window: Shared<ManagedWindow>, is_maximized: bool) -> Element {
        rsx! {
            CommandTerminalWindow { managed_window: window, is_maximized }
        }
    }

    fn task_workflow_panel(&self, input: TaskWorkflowPanelInput) -> Element {
        rsx! {
            TaskWorkflowPanel {
                task: input.task,
                task_project_id: input.task_project_id,
                onclose: input.onclose,
            }
        }
    }

    fn runnable_shortcuts(
        &self,
        shortcuts: &[BoardConfigGetShortcutsResultItem],
    ) -> Vec<BoardConfigGetShortcutsResultItem> {
        command_terminal_shortcuts::runnable_shortcuts(shortcuts)
    }
}

impl MainWindowOutside for Links {
    fn reopen_command_terminal_panel(&self, project_id: &str) {
        drop(reopen_command_terminal_panel_after_restart(
            &self.app().command,
            project_id,
        ));
    }

    fn pop_outs_changed(&self, open_instance_keys: Vec<String>) {
        receive_pop_out_open_set(&self.app().pop_out, open_instance_keys);
    }

    fn artifacts_changed(&self, event: &LocalArtifactsChangedEvent) {
        handle_artifacts_changed(&self.app().artifacts, event);
    }

    fn publish_ended(&self, event: &ArtifactPublishEndedEvent) {
        toast_publish_ended(&self.app().artifacts, event);
    }

    fn design_guide_changed(&self, event: &DesignGuideChangedEvent) {
        receive_design_guide_changed(&self.app().artifacts, event.clone());
    }

    fn agent_wait_kind(&self) -> AgentWaitKindOf {
        agent_wait_kind
    }

    fn app_layout(&self) -> Element {
        rsx! {
            Page {}
        }
    }

    fn activity_debug_overlay(&self) -> Element {
        rsx! {
            ActivityDebugOverlay {}
        }
    }

    fn devtools_bootstrap(&self) -> Element {
        rsx! {
            kangentic_devtools_screens::renderer::install::DevtoolsBootstrap {}
        }
    }

    fn test_harness(&self) -> Element {
        rsx! {
            kangentic_devtools_screens::renderer::test_harness::TestHarness {}
        }
    }
}

/// A task of the window of its own: `MonitorDetailContent`, whose close button closes that window.
#[component]
pub fn TaskOfWindow(input: TaskDetailRenderInput, request_close: Callback) -> Element {
    rsx! {
        kangentic_ui_terminals::monitor_detail_layer::MonitorDetailContent {
            input: TaskDetailRenderInput { request_close, ..input },
        }
    }
}
