//! The files of tests, in the order of the alphabet. A new one gets two lines here.
use crate::runner::File;

mod asana_auth;
mod board_config;
mod board_draws_what_shows_rust_only;
mod board_gaps_projects;
mod browser_page_rust_only;
mod changes_menus_escape;
mod changes_panel_keyboard_nav;
mod combobox_current_row_check;
mod cycle_shortcuts;
mod dictation_settings_search;
mod git_hold_prompt_setting;
mod handoff_suspend_preserves_spawn_label;
mod knowledge_graph_context;
mod notifications_tab;
mod playwright_answers_rust_only;
mod project_sidebar_search;
mod segmented_control;
mod settings_artifacts;
mod settings_pausing_agents;
mod settings_stay_awake;
mod view_toggle_no_cross_fade;
mod window_drag_free_move;
mod workflow_agent_prompt_setting;
mod workflows_page_reconcile;

pub const FILES: &[(&str, &File)] = &[
    ("asana_auth", &asana_auth::FILE),
    ("board_config", &board_config::FILE),
    (
        "board_draws_what_shows_rust_only",
        &board_draws_what_shows_rust_only::FILE,
    ),
    ("board_gaps_projects", &board_gaps_projects::FILE),
    ("browser_page_rust_only", &browser_page_rust_only::FILE),
    ("changes_menus_escape", &changes_menus_escape::FILE),
    (
        "changes_panel_keyboard_nav",
        &changes_panel_keyboard_nav::FILE,
    ),
    (
        "combobox_current_row_check",
        &combobox_current_row_check::FILE,
    ),
    ("cycle_shortcuts", &cycle_shortcuts::FILE),
    (
        "dictation_settings_search",
        &dictation_settings_search::FILE,
    ),
    ("git_hold_prompt_setting", &git_hold_prompt_setting::FILE),
    (
        "handoff_suspend_preserves_spawn_label",
        &handoff_suspend_preserves_spawn_label::FILE,
    ),
    ("knowledge_graph_context", &knowledge_graph_context::FILE),
    ("notifications_tab", &notifications_tab::FILE),
    (
        "playwright_answers_rust_only",
        &playwright_answers_rust_only::FILE,
    ),
    ("project_sidebar_search", &project_sidebar_search::FILE),
    ("segmented_control", &segmented_control::FILE),
    ("settings_artifacts", &settings_artifacts::FILE),
    ("settings_pausing_agents", &settings_pausing_agents::FILE),
    ("settings_stay_awake", &settings_stay_awake::FILE),
    (
        "view_toggle_no_cross_fade",
        &view_toggle_no_cross_fade::FILE,
    ),
    ("window_drag_free_move", &window_drag_free_move::FILE),
    (
        "workflow_agent_prompt_setting",
        &workflow_agent_prompt_setting::FILE,
    ),
    ("workflows_page_reconcile", &workflows_page_reconcile::FILE),
];
