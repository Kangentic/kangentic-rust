//! What the dialogs, the settings, the sidebar and the accounts ask of the other screens.

use dioxus::prelude::*;
use kangentic_shared_types::{
    GitResolveRefResultOkKind, RateLimitWindow, RateLimitWindowIconKind, TerminalColorOverrides,
};
use kangentic_terminal_view::draw::color::{Color, Theme};
use kangentic_ui_app::hooks::use_now::use_now;
use kangentic_ui_app::hooks::use_task_board_facts::use_task_board_facts;
use kangentic_ui_app::hooks::use_terminal::theme::build_terminal_theme;
use kangentic_ui_app::hooks::use_window_resizing::use_window_resizing;
use kangentic_ui_app::hooks::use_workflow_agent_working::use_workflow_agent_working;
use kangentic_ui_changes::changes_panel;
use kangentic_ui_changes_list::base_kind_icon::BaseKindIcon;
use kangentic_ui_command_bar::window::command_terminal_icon::CommandTerminalIcon;
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_dialogs::app::{Elsewhere, Pieces, SelectField, TaskBoardFacts};
use kangentic_ui_dialogs::icon_picker_dialog::IconPickerDialog;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::projects::sidebar_app as sidebar;
use kangentic_ui_kit::icon::IconData;
use kangentic_ui_pop_out::app::ChangesPanel;
use kangentic_ui_settings_panel::app::OpenParts;
use kangentic_ui_settings_panel::settings::app_settings_panel::SettingsTabContext;
use kangentic_ui_settings_panel::settings::settings_tabs::SettingsTab;
use kangentic_ui_settings_panel::settings::shared::{ReportedError, Select, SelectOption};
use kangentic_ui_settings_tabs::tabs::settings_tab;
use kangentic_ui_stores_board::sessions::CommandTerminalTone;
use kangentic_ui_terminal::context_bar::rate_limit_meter::{
    self, RateLimitTrack, format_reset_moment, format_reset_time,
};

use super::terminals::use_pulse;
use crate::screen::app::Links;

/// `BaseKindIcon`, `ReportedError` and `Select`.
pub struct AppPieces;

impl Pieces for AppPieces {
    fn base_kind_icon(
        &self,
        kind: GitResolveRefResultOkKind,
        size: f64,
        shows_branch: bool,
    ) -> Element {
        rsx! {
            BaseKindIcon { kind, size, show_branch: shows_branch }
        }
    }

    fn reported_error(&self, error: &str, test_id: &'static str) -> Element {
        rsx! { ReportedError { error, test_id } }
    }

    fn select(&self, field: SelectField) -> Element {
        let options = field.options.into_iter();
        rsx! {
            Select {
                value: field.value,
                options: options.map(|(value, text)| SelectOption::new(value, text)).collect::<Vec<_>>(),
                onchange: field.onchange,
                disabled: field.disabled,
                class: field.class,
                wrapper_class: field.wrapper_class,
                attributes: field.attributes,
            }
        }
    }
}

impl Elsewhere for Links {
    fn use_now(&self, tick_ms: u32) -> f64 {
        use_now(tick_ms, true) as f64
    }

    fn use_task_board_facts(
        &self,
        project_id: Option<&str>,
        board_id: Option<&str>,
    ) -> TaskBoardFacts {
        let facts = use_task_board_facts(project_id, board_id);
        TaskBoardFacts {
            project: facts.project,
            todo_lane: facts.todo_lane,
            board_profiles: facts.board_profiles,
            default_base_branch: facts.default_base_branch,
            worktrees_enabled: facts.worktrees_enabled,
            agent_execution: facts.agent_execution,
            permission_mode: facts.permission_mode,
            is_open_board: facts.is_open_board,
            is_loading: facts.loading,
        }
    }

    fn use_workflow_agent_working(&self, workflow_id: Option<&str>) -> bool {
        use_workflow_agent_working(workflow_id)
    }

    fn changes_panel(&self, panel: ChangesPanel, empty_message: String) -> Element {
        rsx! {
            changes_panel::ChangesPanel {
                entity_id: panel.entity_id,
                scroll_key: panel.scroll_key,
                project_path: panel.project_path,
                worktree_path: panel.worktree_path,
                base_branch: panel.base_branch,
                empty_message,
                task: panel.task,
                completed_changes: panel.completed_changes,
                file_pop_out_params: panel.file_pop_out_params,
            }
        }
    }
}

impl sidebar::Elsewhere for Links {
    fn command_terminal_icon(
        &self,
        tone: CommandTerminalTone,
        size: f64,
        test_id: String,
    ) -> Element {
        rsx! {
            CommandTerminalIcon { tone, size, test_id }
        }
    }
}

/// The two classes the accounts give a bar.
fn track_class(class: &str) -> &'static str {
    match class {
        "w-full" => "w-full",
        _ => "min-w-[40px] flex-1",
    }
}

impl OpenParts for Links {
    fn use_value_pulse(&self, value: &str, reset_key: &str) -> ElementRef {
        use_pulse(value.to_owned(), reset_key.to_owned())
    }

    fn use_window_resizing(&self) -> bool {
        use_window_resizing(200)
    }

    fn icon_picker(
        &self,
        selected_icon: String,
        onselect: Callback<Option<String>>,
        onclose: Callback<()>,
    ) -> Element {
        rsx! {
            IconPickerDialog { selected_icon: Some(selected_icon), onselect, onclose, hide_none: true }
        }
    }

    fn settings_tab(&self, tab: SettingsTab, context: SettingsTabContext) -> Element {
        settings_tab(tab, context)
    }

    fn rate_limit_icon(&self, kind: RateLimitWindowIconKind) -> Option<IconData> {
        Some(rate_limit_meter::rate_limit_icon(&kind.into()))
    }

    fn rate_limit_track(
        &self,
        limit_window: Option<&RateLimitWindow>,
        now: f64,
        class: &str,
    ) -> Element {
        rsx! {
            RateLimitTrack { limit_window: limit_window.cloned(), now, class: track_class(class) }
        }
    }

    fn format_reset_moment(&self, epoch_seconds: f64, now: f64) -> String {
        format_reset_moment(epoch_seconds, now)
    }

    fn format_reset_time(&self, epoch_seconds: f64) -> String {
        format_reset_time(epoch_seconds, &LocalTime::now())
    }

    fn terminal_theme(&self, colors: &TerminalColorOverrides) -> Theme {
        build_terminal_theme(Some(colors)).drawn(Color::parse)
    }
}
