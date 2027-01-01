//! What the frame of the app takes from the screens in it: `AppLayout` and what stands around it.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{OnboardingStepKey, UpdatePhase, UpdateStatus};
use kangentic_ui_app::hooks::use_now::use_now;
use kangentic_ui_app::hooks::use_onboarding_progress::use_onboarding_progress;
use kangentic_ui_app::hooks::use_remote_detail_owners_sync::use_remote_detail_owners_sync;
use kangentic_ui_app::hooks::use_search_palette::use_search_palette;
use kangentic_ui_app::hooks::use_sidebar_resize::use_sidebar_resize;
use kangentic_ui_app::hooks::use_ssh_hosts_sync::use_ssh_hosts_sync;
use kangentic_ui_app::hooks::use_view_toggle::use_view_toggle;
use kangentic_ui_artifacts::artifacts::version_tag::VersionTag;
use kangentic_ui_artifacts::artifacts::view::agent::open_artifacts_agent_settings::use_artifacts_settings_requests;
use kangentic_ui_artifacts::language::language_suggestion::LanguageSuggestion;
use kangentic_ui_artifacts::onboarding::overseer_mascot::{OverseerMascot, OverseerSequence};
use kangentic_ui_artifacts::onboarding::use_walkthrough_activation::use_walkthrough_activation;
use kangentic_ui_artifacts::onboarding::walkthrough_layer::WalkthroughLayer;
use kangentic_ui_artifacts::onboarding::walkthrough_steps::{resolve_next_step, step_of};
use kangentic_ui_artifacts::onboarding::welcome_checklist_dialog::WelcomeChecklistDialog;
use kangentic_ui_board::open::CommandTerminalControl;
use kangentic_ui_command_bar::command_terminal_browser::command_terminal_browser_host::{
    CommandTerminalBrowserBridge, CommandTerminalBrowserHost,
};
use kangentic_ui_command_bar::layer::command_terminal_layer::{
    CommandTerminalLayer, use_close_command_window_on_removal,
};
use kangentic_ui_command_bar::use_command_terminal_control::{
    CommandTerminalControlMark, use_command_terminal_control,
};
use kangentic_ui_conversation::app::{
    Elsewhere, OnboardingProgress, SearchPalette, SidebarResize, TerminalPanelView,
};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_knowledge_graph::knowledge_graph_page::KnowledgeGraphPage;
use kangentic_ui_sidebar::sidebar::project_sidebar::ProjectSidebar;
use kangentic_ui_terminal::monitor::monitor_page::MonitorPage;
use kangentic_ui_terminal::monitor::use_monitor_detail_ownership::use_monitor_detail_ownership;
use kangentic_ui_terminal::terminal_panel::TerminalPanel;
use kangentic_ui_workflows::detail::use_workflows_detail_ownership::use_workflows_detail_ownership;
use kangentic_ui_workflows::list::workflows_page::WorkflowsPage;
use kangentic_ui_workflows::search_palette::SearchPalette as Search;
use kangentic_ui_workflows::updates::update_state::{
    UpdateStateIcon, update_needs_attention, update_state_tip,
};
use kangentic_ui_workflows::updates::updates_page::UpdatesPage;

use super::dictation::WindowDictation;
use crate::screen::app::Links;

/// A sequence of the mascot by the name the welcome screen gives it.
fn sequence(name: &str) -> OverseerSequence {
    match name {
        "wave-once" => OverseerSequence::WaveOnce,
        "blink-loop" => OverseerSequence::BlinkLoop,
        _ => OverseerSequence::None,
    }
}

impl Elsewhere for Links {
    fn use_now(&self, tick_ms: u32) -> f64 {
        use_now(tick_ms, true) as f64
    }

    fn version_tag(&self, version: &str, test_id: &'static str) -> Element {
        rsx! {
            VersionTag { test_id, "{version}" }
        }
    }

    fn use_command_terminal_control(&self, is_panel_open: bool) -> CommandTerminalControl {
        use_command_terminal_control(is_panel_open)
    }

    fn command_terminal_control_mark(
        &self,
        control: &CommandTerminalControl,
        size: f64,
        test_id_prefix: &'static str,
    ) -> Element {
        rsx! {
            CommandTerminalControlMark { control: control.clone(), size, test_id_prefix }
        }
    }

    fn update_state_icon(&self, phase: UpdatePhase, size: f64) -> Element {
        rsx! {
            UpdateStateIcon { phase, size }
        }
    }

    fn update_needs_attention(&self, phase: UpdatePhase) -> bool {
        update_needs_attention(phase)
    }

    fn use_update_state_tip(&self, status: &UpdateStatus) -> String {
        update_state_tip(status)
    }

    // The original loads the page's code early. The port has all of it from the start.
    fn warm_knowledge_graph(&self) {}

    fn overseer_mascot(
        &self,
        scale: f64,
        intro: &'static str,
        name: &'static str,
        class: &'static str,
    ) -> Element {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a small whole number"
        )]
        let scale = scale as u32;
        rsx! {
            OverseerMascot { scale, intro: sequence(intro), sequence: sequence(name), class }
        }
    }

    fn use_close_command_window_on_removal(&self) {
        use_close_command_window_on_removal(&self.app().command);
    }

    fn use_view_toggle(&self) {
        use_view_toggle();
    }

    fn use_remote_detail_owners_sync(&self) {
        use_remote_detail_owners_sync();
    }

    fn use_artifacts_settings_requests(&self) {
        use_artifacts_settings_requests();
    }

    fn use_ssh_hosts_sync(&self) {
        use_ssh_hosts_sync();
    }

    fn use_monitor_detail_ownership(&self) {
        use_monitor_detail_ownership();
    }

    fn use_workflows_detail_ownership(&self) {
        use_workflows_detail_ownership();
    }

    fn use_search_palette(&self, on_plain_find_key: Rc<dyn Fn() -> bool>) -> SearchPalette {
        let palette = use_search_palette(Some(on_plain_find_key));
        SearchPalette {
            is_open: palette.is_open,
            open: palette.open,
            close: palette.close,
        }
    }

    fn use_sidebar_resize(&self, _: bool, _: f64) -> SidebarResize {
        // Both are parts of the global settings, which the hook reads by itself. A project's own never count here.
        let config = use_store(self.app().stores.configs.store(), |state| {
            state.global_config.clone()
        });
        let sidebar = use_sidebar_resize(&config);
        SidebarResize {
            is_open: sidebar.open,
            width: sidebar.width,
            is_resizing: sidebar.is_resizing,
            is_ready: sidebar.ready,
            toggle: sidebar.toggle,
            on_resize_start: sidebar.onresizestart,
        }
    }

    fn use_onboarding_progress(&self) -> OnboardingProgress {
        let progress = use_onboarding_progress();
        OnboardingProgress {
            defaults_chosen: progress.defaults_chosen,
            board_shaped: progress.board_shaped,
            task_created: progress.task_created,
            dragged_to_auto_spawn_lane: progress.dragged_to_auto_spawn_lane,
            task_detail_opened: progress.task_detail_opened,
        }
    }

    fn use_start_walkthrough_step(&self) -> Callback<OnboardingStepKey> {
        let activation = use_walkthrough_activation();
        use_callback(move |key| {
            if let Some(step) = step_of(key) {
                activation.start_step(step);
            }
        })
    }

    fn walkthrough_step_opens_dialog(&self, step: OnboardingStepKey) -> bool {
        step_of(step).is_some_and(|step| step.opens_dialog)
    }

    fn next_walkthrough_step(
        &self,
        progress: &OnboardingProgress,
        after: OnboardingStepKey,
    ) -> Option<OnboardingStepKey> {
        resolve_next_step(|step| progress.is_done(step), Some(after)).map(|step| step.key)
    }

    fn project_sidebar(&self, on_toggle: Callback<()>) -> Element {
        rsx! {
            ProjectSidebar { ontogglesidebar: on_toggle }
        }
    }

    fn terminal_panel(&self, view: TerminalPanelView) -> Element {
        rsx! {
            TerminalPanel {
                collapsed: view.is_collapsed,
                show_content: view.shows_content,
                ontogglecollapse: view.on_toggle_collapse,
            }
        }
    }

    fn monitor_page(&self) -> Element {
        rsx! {
            MonitorPage {}
        }
    }

    fn knowledge_graph_page(&self) -> Element {
        rsx! {
            KnowledgeGraphPage {}
        }
    }

    fn workflows_page(&self) -> Element {
        rsx! {
            WorkflowsPage {}
        }
    }

    fn updates_page(&self) -> Element {
        rsx! {
            UpdatesPage {}
        }
    }

    fn command_terminal_layer(&self, on_hide: Callback<()>) -> Element {
        rsx! {
            CommandTerminalLayer { onhide: on_hide }
        }
    }

    fn command_terminal_browser_bridge(&self) -> Element {
        rsx! {
            CommandTerminalBrowserBridge { scope_project_id: None }
        }
    }

    fn command_terminal_browser_host(&self) -> Element {
        rsx! {
            CommandTerminalBrowserHost { scope_project_id: None }
        }
    }

    fn search_palette(&self, on_close: Callback<()>) -> Element {
        rsx! {
            Search { onclose: on_close }
        }
    }

    fn welcome_checklist_dialog(&self) -> Element {
        rsx! {
            WelcomeChecklistDialog {}
        }
    }

    fn walkthrough_layer(&self) -> Element {
        rsx! {
            WalkthroughLayer {}
        }
    }

    fn language_suggestion(&self) -> Element {
        rsx! {
            LanguageSuggestion {}
        }
    }

    fn window_dictation(&self) -> Element {
        rsx! {
            WindowDictation {}
        }
    }
}
