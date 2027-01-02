//! The files of tests, in the order of the alphabet. A new one gets two lines here.
use crate::runner::File;

mod activity_debug_overlay;
mod activity_log_first_frame;
mod activity_marks;
mod activity_marks_gaps;
mod add_project_flow;
mod add_remote_project;
mod agent_auth_warning;
mod agent_driven_invalidation;
mod agent_monitor;
mod agent_open_pane_focus;
mod agent_open_pane_hosting;
mod agent_tab_auth_warning;
mod agent_tab_force_refresh;
mod agent_tab_remote_execution;
mod agent_tab_wsl_status;
mod announcements;
mod app;
mod app_rail;
mod archived_context_menu;
mod archived_lazy_load;
mod artifact_viewer_board_tab_rust_only;
mod artifact_viewer_live_board_rust_only;
mod artifact_viewer_page_rust_only;
mod artifacts_design_guide_rust_only;
mod artifacts_designer_rust_only;
mod artifacts_image_message_outcomes;
mod artifacts_pop_out_saved_view;
mod artifacts_view;
mod artifacts_view_escape_rust_only;
mod asana_auth;
mod attachment_add_failure;
mod attachment_open_failure;
mod auto_name_from_prompt;
mod automation_run_again_toast;
mod automation_user_message_unsupported;
mod backlog;
mod backlog_dialog_ux;
mod backlog_list_columns;
mod backlog_mcp_push;
mod base_branch_ready_rust_only;
mod base_ref_picker;
mod bitbucket_connect;
mod board_collapse;
mod board_config;
mod board_config_save_refusals;
mod board_cross_column_drop_gap;
mod board_drag_skips_card_content;
mod board_draws_what_shows_rust_only;
mod board_filter;
mod board_gaps_cards;
mod board_gaps_columns;
mod board_gaps_projects;
mod board_keyboard_drag_intent;
mod board_manager_agent_gate;
mod board_manager_automations;
mod board_manager_dialog;
mod board_manager_dialog_ext;
mod board_manager_legacy_role;
mod board_manager_profiles;
mod board_pick_box;
mod board_prompts;
mod board_prompts_settings;
mod browser_annotations;
mod browser_crashed_marks;
mod browser_download_toast;
mod browser_empty_state;
mod browser_offscreen_surface;
mod browser_page_rust_only;
mod browser_pane_active;
mod browser_pane_agent_input_focus;
mod browser_pane_close;
mod browser_pane_crashed;
mod browser_pane_hold_on_hide;
mod browser_pane_jar_sync_gate;
mod browser_pane_park_on_close;
mod browser_pane_refetch_guard;
mod browser_pane_registration;
mod browser_pane_request_bridge;
mod browser_pane_shortcuts;
mod browser_pane_viewport_chip;
mod browser_pill_gate;
mod browser_pop_out_pane;
mod bulk_delete_failures;
mod bulk_delete_progress;
mod card_link_row_fit;
mod card_pill_settings;
mod card_start_blocked;
mod changes_blame_gutter;
mod changes_commit_selection_bar;
mod changes_diff_scroll_memory;
mod changes_file_history;
mod changes_file_popout;
mod changes_gaps;
mod changes_history_section;
mod changes_line_comment;
mod changes_menus_escape;
mod changes_missing_folder_message;
mod changes_panel_base_label;
mod changes_panel_branch_header;
mod changes_panel_collapse_unchanged;
mod changes_panel_diffviewer_copy;
mod changes_panel_fetch_guard;
mod changes_panel_file_actions;
mod changes_panel_file_list;
mod changes_panel_keyboard_nav;
mod changes_panel_remote_refresh;
mod changes_panel_scope;
mod changes_panel_viewed;
mod changes_pull_request_section;
mod changes_staging_groups;
mod changes_stale_selection;
mod collect_page_errors;
mod column_agent_limit;
mod column_icon_catalog;
mod column_run_order;
mod combobox_current_row_check;
mod combobox_escape_layering;
mod combobox_portal_clipping;
mod command_terminal;
mod command_terminal_branch;
mod command_terminal_browser;
mod command_terminal_earlier;
mod command_terminal_gaps;
mod command_terminal_launch_overlay;
mod command_terminal_rail;
mod command_terminal_rename;
mod command_terminal_shell;
mod commit_detail_selection;
mod commit_graph_hash_link;
mod commit_graph_panel;
mod completed_task_changes;
mod completed_task_tabs_scroll;
mod completed_task_view;
mod config_write_failed_toast;
mod context_bar_effort;
mod context_bar_fold;
mod context_bar_popover;
mod context_bar_shell_pill;
mod context_bar_tool_breakdown;
mod context_bar_version_pill;
mod controls_have_names;
mod conversation_auto_follow;
mod conversation_expired_toast;
mod conversation_open_position;
mod conversation_paging;
mod conversation_pill_disabled_state;
mod conversation_pill_session_flips;
mod conversation_route_tabs;
mod conversation_scrollbar;
mod conversation_search;
mod conversation_viewer;
mod conversation_window_workspace_restore;
mod cross_project_pages_command_terminal;
mod cursor_context_bar;
mod cycle_shortcuts;
mod delete_task_optimistic;
mod description_editor_file_mentions;
mod design_agent_work_on_task;
mod design_guide_settings;
mod dev_restart_rust_only;
mod dialog_save_hotkey;
mod dictation_live_chip;
mod dictation_mouse_hold;
mod dictation_note_input;
mod dictation_pop_out;
mod dictation_settings_models;
mod dictation_settings_search;
mod dictation_stop_failure;
mod dictation_tap_window;
mod dictation_worker_unavailable;
mod diff_file_switch_no_flash;
mod diff_laid_out_state;
mod diff_swap_stale_view_model;
mod diff_view_mode_preference;
mod diff_viewer_theme_preview;
mod display_language;
mod done_card_labels;
mod drag_and_drop;
mod drag_coalesce;
mod drag_prefetch_remotes;
mod edit_automation_condition_list;
mod edit_automation_guards;
mod embedding_model_picker;
mod feature_usage_telemetry;
mod git_actions_dialogs;
mod git_hold_prompt_setting;
mod git_pull_pull_request;
mod git_state_and_actions;
mod gitlab_import;
mod graphics_recovery;
mod handoff_suspend_preserves_spawn_label;
mod hotkeys_settings;
mod idle_hint_activity_log;
mod idle_timeout_toast;
mod idle_toast;
mod image_compression;
mod import_connect_dialog;
mod import_filter;
mod import_sources;
mod jira_import;
mod kebab_menu_escape_guard;
mod kimi_subagent_activity_log;
mod knowledge_graph;
mod knowledge_graph_context;
mod label_input;
mod languages_gaps;
mod launch_overlay_terminal_surface;
mod leftover_processes;
mod linear_import;
mod mcp_connection_row;
mod mobile_devices_settings;
mod model_picker_aliases;
mod monitor_card_priority;
mod monitor_confirm_and_detail_writes;
mod monitor_writes_reach_board;
mod move_stale_reload_no_lane_flash;
mod move_to_done_archives;
mod move_to_done_completion_store;
mod move_to_done_confirm;
mod move_to_done_confirm_animation;
mod move_to_done_continuous_visibility;
mod move_to_done_cross_project;
mod move_to_done_no_snapback;
mod move_to_done_reload_no_source_flash;
mod move_to_done_worktree_await_no_source_flash;
mod move_to_done_worktree_rect_fallback;
mod move_to_todo_confirm;
mod new_task_dialog;
mod no_motion_tailwind_variant;
mod non_done_drop_settle;
mod notification_events;
mod notifications_tab;
mod obsidian_import;
mod onboarding_walkthrough;
mod onboarding_welcome_screen;
mod overlay_exit_fallback;
mod parts_tell_faults_rust_only;
mod pattern_lines_field;
mod plan_approval_controls;
mod playwright_answers_rust_only;
mod popout_loading_states;
mod popout_terminal_webgl_unavailable;
mod popout_window_frame_escape;
mod popover_clipping_promote_restore_shortcuts;
mod popover_first_open_alignment;
mod popover_viewport_flip;
mod pr_link_badge;
mod pr_link_resolve_toast;
mod pr_url;
mod project_boards_rust_only;
mod project_groups;
mod project_move;
mod project_open_not_found;
mod project_session_scope;
mod project_sidebar_actions;
mod project_sidebar_search;
mod project_switch_warm_cache;
mod rate_limits_pill_tick;
mod rate_limits_sync;
mod reduced_motion_animate_pulse;
mod remember_active_task;
mod renderer_failure_reports;
mod restore_from_done_shows_progress;
mod search_palette;
mod segmented_control;
mod session_fork_toast;
mod session_pause_move;
mod session_resume_self_heal_toast;
mod setting_text_input_commit;
mod settings_accounts;
mod settings_accounts_flows;
mod settings_accounts_own_login;
mod settings_artifacts;
mod settings_drawer_chrome;
mod settings_panel;
mod settings_panel_scroll;
mod settings_pausing_agents;
mod settings_project_target;
mod settings_shortcuts;
mod settings_shown_before_saved_rust_only;
mod settings_stay_awake;
mod settings_tab_rail;
mod sidebar_boards_rust_only;
mod sidebar_command_terminals;
mod sidebar_divider;
mod sidebar_paused_count;
mod slow_start_rust_only;
mod spawn_blocked_toast;
mod spawn_stall_toast;
mod ssh_host_removal_next_project;
mod ssh_settings;
mod status_bar_agent_not_found;
mod stop_script_setting;
mod task_activity_indicators;
mod task_artifacts;
mod task_attachments;
mod task_automations_disabled;
mod task_card_agent_trail;
mod task_card_context_window;
mod task_card_display_id;
mod task_card_priority;
mod task_create_hotkey;
mod task_detail_archived_no_resume;
mod task_detail_attachments;
mod task_detail_changes_diffviewer_toolbar;
mod task_detail_changes_image_diff;
mod task_detail_changes_markdown_document;
mod task_detail_changes_markdown_links;
mod task_detail_changes_panel;
mod task_detail_changes_popout_close;
mod task_detail_close_on_pause;
mod task_detail_description_limit;
mod task_detail_description_peek;
mod task_detail_header_overflow;
mod task_detail_launch_overlay;
mod task_detail_maximize;
mod task_detail_move_column_hotkeys;
mod task_detail_prespawn_layout;
mod task_detail_save_hotkey;
mod task_detail_shell_pane;
mod task_detail_split_divider;
mod task_detail_suspended_self_heal;
mod task_detail_update_from_base;
mod task_detail_view_state_persistence;
mod task_issue_links;
mod task_level_overrides;
mod task_menu_session_toggle;
mod task_menu_session_toggle_hosts;
mod task_move_revert_on_spawn_failure;
mod task_priority_field;
mod task_resume_on_open;
mod task_window_gaps;
mod task_window_write_then_close;
mod task_worktree_refusal_toast;
mod template_text_field;
mod terminal_arrival_focus;
mod terminal_arrival_focus_hidden;
mod terminal_canvas_font;
mod terminal_ctrl_c_interrupt;
mod terminal_dispose_mouse_tracking;
mod terminal_find_bar;
mod terminal_gaps;
mod terminal_held_grid_conform;
mod terminal_host_file_place;
mod terminal_image_paste_reference;
mod terminal_init_timing_trace;
mod terminal_link_click;
mod terminal_link_task_window;
mod terminal_no_flash_on_switch;
mod terminal_osc52_copy;
mod terminal_panel_collapsed_focus;
mod terminal_panel_gaps;
mod terminal_panel_hidden_webgl;
mod terminal_panel_reveal;
mod terminal_query_replies;
mod terminal_replay_veil;
mod terminal_reset;
mod terminal_resize_echo_reassert;
mod terminal_tab_marks;
mod terminal_webgl_retry;
mod terminal_webgl_subpixel_font;
mod terminal_webgl_unavailable;
mod theme_swatch_grid;
mod toast_behavior;
mod toast_click_through;
mod todo_reset_no_ghost_session;
mod todo_stale_exited_row_opens_edit;
mod toggle_card;
mod toolbar_collapse_remeasure;
mod toolbar_narrow_window;
mod tooltip;
mod tooltip_behaviour;
mod trello_import;
mod turn_retrying_activity_log;
mod unarchive_task_optimistic;
mod updates_page;
mod updates_toast_rust_only;
mod usage_dashboard;
mod use_value_pulse_reset_key;
mod view_toggle_no_cross_fade;
mod views_gaps;
mod window_auto_close_on_done;
mod window_click_outside_close;
mod window_drag_free_move;
mod window_geometry_gaps;
mod window_hidden_on_backlog;
mod window_light_dismiss_terminal_panel;
mod window_no_entrance_animation_on_restore;
mod window_park_reveal;
mod window_reveal_grid_width;
mod workflow_agent_pane;
mod workflow_agent_prompt_setting;
mod workflow_back_guards;
mod workflow_boards_rust_only;
mod workflow_complete_toast;
mod workflow_planned_task_form;
mod workflow_stalled_toast;
mod workflows_board;
mod workflows_canvas;
mod workflows_canvas_card_fit;
mod workflows_canvas_gestures;
mod workflows_detail_layer;
mod workflows_page;
mod workflows_page_reconcile;
mod workflows_view;
mod write_batcher_integration;

pub const FILES: &[(&str, &File)] = &[
    ("activity_debug_overlay", &activity_debug_overlay::FILE),
    ("activity_log_first_frame", &activity_log_first_frame::FILE),
    ("activity_marks", &activity_marks::FILE),
    ("activity_marks_gaps", &activity_marks_gaps::FILE),
    ("add_project_flow", &add_project_flow::FILE),
    ("add_remote_project", &add_remote_project::FILE),
    ("agent_auth_warning", &agent_auth_warning::FILE),
    (
        "agent_driven_invalidation",
        &agent_driven_invalidation::FILE,
    ),
    ("agent_monitor", &agent_monitor::FILE),
    ("agent_open_pane_focus", &agent_open_pane_focus::FILE),
    ("agent_open_pane_hosting", &agent_open_pane_hosting::FILE),
    ("agent_tab_auth_warning", &agent_tab_auth_warning::FILE),
    ("agent_tab_force_refresh", &agent_tab_force_refresh::FILE),
    (
        "agent_tab_remote_execution",
        &agent_tab_remote_execution::FILE,
    ),
    ("agent_tab_wsl_status", &agent_tab_wsl_status::FILE),
    ("announcements", &announcements::FILE),
    ("app", &app::FILE),
    ("app_rail", &app_rail::FILE),
    ("archived_context_menu", &archived_context_menu::FILE),
    ("archived_lazy_load", &archived_lazy_load::FILE),
    (
        "artifacts_image_message_outcomes",
        &artifacts_image_message_outcomes::FILE,
    ),
    (
        "artifact_viewer_board_tab_rust_only",
        &artifact_viewer_board_tab_rust_only::FILE,
    ),
    (
        "artifact_viewer_live_board_rust_only",
        &artifact_viewer_live_board_rust_only::FILE,
    ),
    (
        "artifact_viewer_page_rust_only",
        &artifact_viewer_page_rust_only::FILE,
    ),
    (
        "artifacts_design_guide_rust_only",
        &artifacts_design_guide_rust_only::FILE,
    ),
    (
        "artifacts_designer_rust_only",
        &artifacts_designer_rust_only::FILE,
    ),
    (
        "artifacts_pop_out_saved_view",
        &artifacts_pop_out_saved_view::FILE,
    ),
    ("artifacts_view", &artifacts_view::FILE),
    (
        "artifacts_view_escape_rust_only",
        &artifacts_view_escape_rust_only::FILE,
    ),
    ("asana_auth", &asana_auth::FILE),
    ("attachment_add_failure", &attachment_add_failure::FILE),
    ("attachment_open_failure", &attachment_open_failure::FILE),
    ("auto_name_from_prompt", &auto_name_from_prompt::FILE),
    (
        "automation_run_again_toast",
        &automation_run_again_toast::FILE,
    ),
    (
        "automation_user_message_unsupported",
        &automation_user_message_unsupported::FILE,
    ),
    ("backlog", &backlog::FILE),
    ("backlog_dialog_ux", &backlog_dialog_ux::FILE),
    ("backlog_list_columns", &backlog_list_columns::FILE),
    ("backlog_mcp_push", &backlog_mcp_push::FILE),
    (
        "base_branch_ready_rust_only",
        &base_branch_ready_rust_only::FILE,
    ),
    ("base_ref_picker", &base_ref_picker::FILE),
    ("bitbucket_connect", &bitbucket_connect::FILE),
    ("board_collapse", &board_collapse::FILE),
    ("board_config", &board_config::FILE),
    (
        "board_config_save_refusals",
        &board_config_save_refusals::FILE,
    ),
    (
        "board_cross_column_drop_gap",
        &board_cross_column_drop_gap::FILE,
    ),
    (
        "board_drag_skips_card_content",
        &board_drag_skips_card_content::FILE,
    ),
    (
        "board_draws_what_shows_rust_only",
        &board_draws_what_shows_rust_only::FILE,
    ),
    ("board_filter", &board_filter::FILE),
    ("board_gaps_cards", &board_gaps_cards::FILE),
    ("board_gaps_columns", &board_gaps_columns::FILE),
    ("board_gaps_projects", &board_gaps_projects::FILE),
    (
        "board_keyboard_drag_intent",
        &board_keyboard_drag_intent::FILE,
    ),
    ("board_manager_agent_gate", &board_manager_agent_gate::FILE),
    (
        "board_manager_automations",
        &board_manager_automations::FILE,
    ),
    ("board_manager_dialog", &board_manager_dialog::FILE),
    ("board_manager_dialog_ext", &board_manager_dialog_ext::FILE),
    (
        "board_manager_legacy_role",
        &board_manager_legacy_role::FILE,
    ),
    ("board_manager_profiles", &board_manager_profiles::FILE),
    ("board_pick_box", &board_pick_box::FILE),
    ("board_prompts", &board_prompts::FILE),
    ("board_prompts_settings", &board_prompts_settings::FILE),
    ("browser_annotations", &browser_annotations::FILE),
    ("browser_crashed_marks", &browser_crashed_marks::FILE),
    ("browser_download_toast", &browser_download_toast::FILE),
    ("browser_empty_state", &browser_empty_state::FILE),
    (
        "browser_offscreen_surface",
        &browser_offscreen_surface::FILE,
    ),
    ("browser_page_rust_only", &browser_page_rust_only::FILE),
    ("browser_pane_active", &browser_pane_active::FILE),
    (
        "browser_pane_agent_input_focus",
        &browser_pane_agent_input_focus::FILE,
    ),
    ("browser_pane_close", &browser_pane_close::FILE),
    ("browser_pane_crashed", &browser_pane_crashed::FILE),
    (
        "browser_pane_hold_on_hide",
        &browser_pane_hold_on_hide::FILE,
    ),
    (
        "browser_pane_jar_sync_gate",
        &browser_pane_jar_sync_gate::FILE,
    ),
    (
        "browser_pane_park_on_close",
        &browser_pane_park_on_close::FILE,
    ),
    (
        "browser_pane_refetch_guard",
        &browser_pane_refetch_guard::FILE,
    ),
    (
        "browser_pane_registration",
        &browser_pane_registration::FILE,
    ),
    (
        "browser_pane_request_bridge",
        &browser_pane_request_bridge::FILE,
    ),
    ("browser_pane_shortcuts", &browser_pane_shortcuts::FILE),
    (
        "browser_pane_viewport_chip",
        &browser_pane_viewport_chip::FILE,
    ),
    ("browser_pill_gate", &browser_pill_gate::FILE),
    ("browser_pop_out_pane", &browser_pop_out_pane::FILE),
    ("bulk_delete_failures", &bulk_delete_failures::FILE),
    ("bulk_delete_progress", &bulk_delete_progress::FILE),
    ("card_link_row_fit", &card_link_row_fit::FILE),
    ("card_pill_settings", &card_pill_settings::FILE),
    ("card_start_blocked", &card_start_blocked::FILE),
    ("changes_blame_gutter", &changes_blame_gutter::FILE),
    (
        "changes_commit_selection_bar",
        &changes_commit_selection_bar::FILE,
    ),
    (
        "changes_diff_scroll_memory",
        &changes_diff_scroll_memory::FILE,
    ),
    ("changes_file_history", &changes_file_history::FILE),
    ("changes_file_popout", &changes_file_popout::FILE),
    ("changes_gaps", &changes_gaps::FILE),
    ("changes_history_section", &changes_history_section::FILE),
    ("changes_line_comment", &changes_line_comment::FILE),
    ("changes_menus_escape", &changes_menus_escape::FILE),
    (
        "changes_missing_folder_message",
        &changes_missing_folder_message::FILE,
    ),
    ("changes_panel_base_label", &changes_panel_base_label::FILE),
    (
        "changes_panel_branch_header",
        &changes_panel_branch_header::FILE,
    ),
    (
        "changes_panel_collapse_unchanged",
        &changes_panel_collapse_unchanged::FILE,
    ),
    (
        "changes_panel_diffviewer_copy",
        &changes_panel_diffviewer_copy::FILE,
    ),
    (
        "changes_panel_fetch_guard",
        &changes_panel_fetch_guard::FILE,
    ),
    (
        "changes_panel_file_actions",
        &changes_panel_file_actions::FILE,
    ),
    ("changes_panel_file_list", &changes_panel_file_list::FILE),
    (
        "changes_panel_keyboard_nav",
        &changes_panel_keyboard_nav::FILE,
    ),
    (
        "changes_panel_remote_refresh",
        &changes_panel_remote_refresh::FILE,
    ),
    ("changes_panel_scope", &changes_panel_scope::FILE),
    ("changes_panel_viewed", &changes_panel_viewed::FILE),
    (
        "changes_pull_request_section",
        &changes_pull_request_section::FILE,
    ),
    ("changes_staging_groups", &changes_staging_groups::FILE),
    ("changes_stale_selection", &changes_stale_selection::FILE),
    ("collect_page_errors", &collect_page_errors::FILE),
    ("column_agent_limit", &column_agent_limit::FILE),
    ("column_icon_catalog", &column_icon_catalog::FILE),
    ("column_run_order", &column_run_order::FILE),
    (
        "combobox_current_row_check",
        &combobox_current_row_check::FILE,
    ),
    ("combobox_escape_layering", &combobox_escape_layering::FILE),
    ("combobox_portal_clipping", &combobox_portal_clipping::FILE),
    ("command_terminal", &command_terminal::FILE),
    ("command_terminal_branch", &command_terminal_branch::FILE),
    ("command_terminal_browser", &command_terminal_browser::FILE),
    ("command_terminal_earlier", &command_terminal_earlier::FILE),
    ("command_terminal_gaps", &command_terminal_gaps::FILE),
    (
        "command_terminal_launch_overlay",
        &command_terminal_launch_overlay::FILE,
    ),
    ("command_terminal_rail", &command_terminal_rail::FILE),
    ("command_terminal_rename", &command_terminal_rename::FILE),
    ("command_terminal_shell", &command_terminal_shell::FILE),
    ("commit_detail_selection", &commit_detail_selection::FILE),
    ("commit_graph_hash_link", &commit_graph_hash_link::FILE),
    ("commit_graph_panel", &commit_graph_panel::FILE),
    ("completed_task_changes", &completed_task_changes::FILE),
    (
        "completed_task_tabs_scroll",
        &completed_task_tabs_scroll::FILE,
    ),
    ("completed_task_view", &completed_task_view::FILE),
    (
        "config_write_failed_toast",
        &config_write_failed_toast::FILE,
    ),
    ("context_bar_effort", &context_bar_effort::FILE),
    ("context_bar_fold", &context_bar_fold::FILE),
    ("context_bar_popover", &context_bar_popover::FILE),
    ("context_bar_shell_pill", &context_bar_shell_pill::FILE),
    (
        "context_bar_tool_breakdown",
        &context_bar_tool_breakdown::FILE,
    ),
    ("context_bar_version_pill", &context_bar_version_pill::FILE),
    ("controls_have_names", &controls_have_names::FILE),
    ("conversation_auto_follow", &conversation_auto_follow::FILE),
    (
        "conversation_expired_toast",
        &conversation_expired_toast::FILE,
    ),
    (
        "conversation_open_position",
        &conversation_open_position::FILE,
    ),
    ("conversation_paging", &conversation_paging::FILE),
    (
        "conversation_pill_disabled_state",
        &conversation_pill_disabled_state::FILE,
    ),
    (
        "conversation_pill_session_flips",
        &conversation_pill_session_flips::FILE,
    ),
    ("conversation_route_tabs", &conversation_route_tabs::FILE),
    ("conversation_scrollbar", &conversation_scrollbar::FILE),
    ("conversation_search", &conversation_search::FILE),
    ("conversation_viewer", &conversation_viewer::FILE),
    (
        "conversation_window_workspace_restore",
        &conversation_window_workspace_restore::FILE,
    ),
    (
        "cross_project_pages_command_terminal",
        &cross_project_pages_command_terminal::FILE,
    ),
    ("cursor_context_bar", &cursor_context_bar::FILE),
    ("cycle_shortcuts", &cycle_shortcuts::FILE),
    ("delete_task_optimistic", &delete_task_optimistic::FILE),
    (
        "description_editor_file_mentions",
        &description_editor_file_mentions::FILE,
    ),
    (
        "design_agent_work_on_task",
        &design_agent_work_on_task::FILE,
    ),
    ("design_guide_settings", &design_guide_settings::FILE),
    ("dev_restart_rust_only", &dev_restart_rust_only::FILE),
    ("dialog_save_hotkey", &dialog_save_hotkey::FILE),
    ("dictation_live_chip", &dictation_live_chip::FILE),
    ("dictation_mouse_hold", &dictation_mouse_hold::FILE),
    ("dictation_note_input", &dictation_note_input::FILE),
    ("dictation_pop_out", &dictation_pop_out::FILE),
    (
        "dictation_settings_models",
        &dictation_settings_models::FILE,
    ),
    (
        "dictation_settings_search",
        &dictation_settings_search::FILE,
    ),
    ("dictation_stop_failure", &dictation_stop_failure::FILE),
    ("dictation_tap_window", &dictation_tap_window::FILE),
    (
        "dictation_worker_unavailable",
        &dictation_worker_unavailable::FILE,
    ),
    (
        "diff_file_switch_no_flash",
        &diff_file_switch_no_flash::FILE,
    ),
    ("diff_laid_out_state", &diff_laid_out_state::FILE),
    (
        "diff_swap_stale_view_model",
        &diff_swap_stale_view_model::FILE,
    ),
    (
        "diff_view_mode_preference",
        &diff_view_mode_preference::FILE,
    ),
    (
        "diff_viewer_theme_preview",
        &diff_viewer_theme_preview::FILE,
    ),
    ("display_language", &display_language::FILE),
    ("done_card_labels", &done_card_labels::FILE),
    ("drag_and_drop", &drag_and_drop::FILE),
    ("drag_coalesce", &drag_coalesce::FILE),
    ("drag_prefetch_remotes", &drag_prefetch_remotes::FILE),
    (
        "edit_automation_condition_list",
        &edit_automation_condition_list::FILE,
    ),
    ("edit_automation_guards", &edit_automation_guards::FILE),
    ("embedding_model_picker", &embedding_model_picker::FILE),
    ("feature_usage_telemetry", &feature_usage_telemetry::FILE),
    ("git_actions_dialogs", &git_actions_dialogs::FILE),
    ("git_hold_prompt_setting", &git_hold_prompt_setting::FILE),
    ("git_pull_pull_request", &git_pull_pull_request::FILE),
    ("git_state_and_actions", &git_state_and_actions::FILE),
    ("gitlab_import", &gitlab_import::FILE),
    ("graphics_recovery", &graphics_recovery::FILE),
    (
        "handoff_suspend_preserves_spawn_label",
        &handoff_suspend_preserves_spawn_label::FILE,
    ),
    ("hotkeys_settings", &hotkeys_settings::FILE),
    ("idle_hint_activity_log", &idle_hint_activity_log::FILE),
    ("idle_timeout_toast", &idle_timeout_toast::FILE),
    ("idle_toast", &idle_toast::FILE),
    ("image_compression", &image_compression::FILE),
    ("import_connect_dialog", &import_connect_dialog::FILE),
    ("import_filter", &import_filter::FILE),
    ("import_sources", &import_sources::FILE),
    ("jira_import", &jira_import::FILE),
    ("kebab_menu_escape_guard", &kebab_menu_escape_guard::FILE),
    (
        "kimi_subagent_activity_log",
        &kimi_subagent_activity_log::FILE,
    ),
    ("knowledge_graph", &knowledge_graph::FILE),
    ("knowledge_graph_context", &knowledge_graph_context::FILE),
    ("label_input", &label_input::FILE),
    ("languages_gaps", &languages_gaps::FILE),
    (
        "launch_overlay_terminal_surface",
        &launch_overlay_terminal_surface::FILE,
    ),
    ("leftover_processes", &leftover_processes::FILE),
    ("linear_import", &linear_import::FILE),
    ("mcp_connection_row", &mcp_connection_row::FILE),
    ("mobile_devices_settings", &mobile_devices_settings::FILE),
    ("model_picker_aliases", &model_picker_aliases::FILE),
    ("monitor_card_priority", &monitor_card_priority::FILE),
    (
        "monitor_confirm_and_detail_writes",
        &monitor_confirm_and_detail_writes::FILE,
    ),
    (
        "monitor_writes_reach_board",
        &monitor_writes_reach_board::FILE,
    ),
    (
        "move_stale_reload_no_lane_flash",
        &move_stale_reload_no_lane_flash::FILE,
    ),
    ("move_to_done_archives", &move_to_done_archives::FILE),
    (
        "move_to_done_completion_store",
        &move_to_done_completion_store::FILE,
    ),
    ("move_to_done_confirm", &move_to_done_confirm::FILE),
    (
        "move_to_done_confirm_animation",
        &move_to_done_confirm_animation::FILE,
    ),
    (
        "move_to_done_continuous_visibility",
        &move_to_done_continuous_visibility::FILE,
    ),
    (
        "move_to_done_cross_project",
        &move_to_done_cross_project::FILE,
    ),
    ("move_to_done_no_snapback", &move_to_done_no_snapback::FILE),
    (
        "move_to_done_reload_no_source_flash",
        &move_to_done_reload_no_source_flash::FILE,
    ),
    (
        "move_to_done_worktree_await_no_source_flash",
        &move_to_done_worktree_await_no_source_flash::FILE,
    ),
    (
        "move_to_done_worktree_rect_fallback",
        &move_to_done_worktree_rect_fallback::FILE,
    ),
    ("move_to_todo_confirm", &move_to_todo_confirm::FILE),
    ("new_task_dialog", &new_task_dialog::FILE),
    (
        "no_motion_tailwind_variant",
        &no_motion_tailwind_variant::FILE,
    ),
    ("non_done_drop_settle", &non_done_drop_settle::FILE),
    ("notification_events", &notification_events::FILE),
    ("notifications_tab", &notifications_tab::FILE),
    ("obsidian_import", &obsidian_import::FILE),
    ("onboarding_walkthrough", &onboarding_walkthrough::FILE),
    (
        "onboarding_welcome_screen",
        &onboarding_welcome_screen::FILE,
    ),
    ("overlay_exit_fallback", &overlay_exit_fallback::FILE),
    (
        "parts_tell_faults_rust_only",
        &parts_tell_faults_rust_only::FILE,
    ),
    ("pattern_lines_field", &pattern_lines_field::FILE),
    ("plan_approval_controls", &plan_approval_controls::FILE),
    (
        "playwright_answers_rust_only",
        &playwright_answers_rust_only::FILE,
    ),
    ("popout_loading_states", &popout_loading_states::FILE),
    (
        "popout_terminal_webgl_unavailable",
        &popout_terminal_webgl_unavailable::FILE,
    ),
    (
        "popout_window_frame_escape",
        &popout_window_frame_escape::FILE,
    ),
    (
        "popover_clipping_promote_restore_shortcuts",
        &popover_clipping_promote_restore_shortcuts::FILE,
    ),
    (
        "popover_first_open_alignment",
        &popover_first_open_alignment::FILE,
    ),
    ("popover_viewport_flip", &popover_viewport_flip::FILE),
    ("pr_link_badge", &pr_link_badge::FILE),
    ("pr_link_resolve_toast", &pr_link_resolve_toast::FILE),
    ("pr_url", &pr_url::FILE),
    ("project_boards_rust_only", &project_boards_rust_only::FILE),
    ("project_groups", &project_groups::FILE),
    ("project_move", &project_move::FILE),
    ("project_open_not_found", &project_open_not_found::FILE),
    ("project_session_scope", &project_session_scope::FILE),
    ("project_sidebar_actions", &project_sidebar_actions::FILE),
    ("project_sidebar_search", &project_sidebar_search::FILE),
    (
        "project_switch_warm_cache",
        &project_switch_warm_cache::FILE,
    ),
    ("rate_limits_pill_tick", &rate_limits_pill_tick::FILE),
    ("rate_limits_sync", &rate_limits_sync::FILE),
    (
        "reduced_motion_animate_pulse",
        &reduced_motion_animate_pulse::FILE,
    ),
    ("remember_active_task", &remember_active_task::FILE),
    ("renderer_failure_reports", &renderer_failure_reports::FILE),
    (
        "restore_from_done_shows_progress",
        &restore_from_done_shows_progress::FILE,
    ),
    ("search_palette", &search_palette::FILE),
    ("segmented_control", &segmented_control::FILE),
    ("session_fork_toast", &session_fork_toast::FILE),
    ("session_pause_move", &session_pause_move::FILE),
    (
        "session_resume_self_heal_toast",
        &session_resume_self_heal_toast::FILE,
    ),
    (
        "setting_text_input_commit",
        &setting_text_input_commit::FILE,
    ),
    ("settings_accounts", &settings_accounts::FILE),
    ("settings_accounts_flows", &settings_accounts_flows::FILE),
    (
        "settings_accounts_own_login",
        &settings_accounts_own_login::FILE,
    ),
    ("settings_artifacts", &settings_artifacts::FILE),
    ("settings_drawer_chrome", &settings_drawer_chrome::FILE),
    ("settings_panel", &settings_panel::FILE),
    ("settings_panel_scroll", &settings_panel_scroll::FILE),
    ("settings_pausing_agents", &settings_pausing_agents::FILE),
    ("settings_project_target", &settings_project_target::FILE),
    ("settings_shortcuts", &settings_shortcuts::FILE),
    (
        "settings_shown_before_saved_rust_only",
        &settings_shown_before_saved_rust_only::FILE,
    ),
    ("settings_stay_awake", &settings_stay_awake::FILE),
    ("settings_tab_rail", &settings_tab_rail::FILE),
    ("sidebar_boards_rust_only", &sidebar_boards_rust_only::FILE),
    (
        "sidebar_command_terminals",
        &sidebar_command_terminals::FILE,
    ),
    ("sidebar_divider", &sidebar_divider::FILE),
    ("sidebar_paused_count", &sidebar_paused_count::FILE),
    ("slow_start_rust_only", &slow_start_rust_only::FILE),
    ("spawn_blocked_toast", &spawn_blocked_toast::FILE),
    ("spawn_stall_toast", &spawn_stall_toast::FILE),
    (
        "ssh_host_removal_next_project",
        &ssh_host_removal_next_project::FILE,
    ),
    ("ssh_settings", &ssh_settings::FILE),
    (
        "status_bar_agent_not_found",
        &status_bar_agent_not_found::FILE,
    ),
    ("stop_script_setting", &stop_script_setting::FILE),
    ("task_activity_indicators", &task_activity_indicators::FILE),
    ("task_artifacts", &task_artifacts::FILE),
    ("task_attachments", &task_attachments::FILE),
    (
        "task_automations_disabled",
        &task_automations_disabled::FILE,
    ),
    ("task_card_agent_trail", &task_card_agent_trail::FILE),
    ("task_card_context_window", &task_card_context_window::FILE),
    ("task_card_display_id", &task_card_display_id::FILE),
    ("task_card_priority", &task_card_priority::FILE),
    ("task_create_hotkey", &task_create_hotkey::FILE),
    (
        "task_detail_archived_no_resume",
        &task_detail_archived_no_resume::FILE,
    ),
    ("task_detail_attachments", &task_detail_attachments::FILE),
    (
        "task_detail_changes_diffviewer_toolbar",
        &task_detail_changes_diffviewer_toolbar::FILE,
    ),
    (
        "task_detail_changes_image_diff",
        &task_detail_changes_image_diff::FILE,
    ),
    (
        "task_detail_changes_markdown_document",
        &task_detail_changes_markdown_document::FILE,
    ),
    (
        "task_detail_changes_markdown_links",
        &task_detail_changes_markdown_links::FILE,
    ),
    (
        "task_detail_changes_panel",
        &task_detail_changes_panel::FILE,
    ),
    (
        "task_detail_changes_popout_close",
        &task_detail_changes_popout_close::FILE,
    ),
    (
        "task_detail_close_on_pause",
        &task_detail_close_on_pause::FILE,
    ),
    (
        "task_detail_description_limit",
        &task_detail_description_limit::FILE,
    ),
    (
        "task_detail_description_peek",
        &task_detail_description_peek::FILE,
    ),
    (
        "task_detail_header_overflow",
        &task_detail_header_overflow::FILE,
    ),
    (
        "task_detail_launch_overlay",
        &task_detail_launch_overlay::FILE,
    ),
    ("task_detail_maximize", &task_detail_maximize::FILE),
    (
        "task_detail_move_column_hotkeys",
        &task_detail_move_column_hotkeys::FILE,
    ),
    (
        "task_detail_prespawn_layout",
        &task_detail_prespawn_layout::FILE,
    ),
    ("task_detail_save_hotkey", &task_detail_save_hotkey::FILE),
    ("task_detail_shell_pane", &task_detail_shell_pane::FILE),
    (
        "task_detail_split_divider",
        &task_detail_split_divider::FILE,
    ),
    (
        "task_detail_suspended_self_heal",
        &task_detail_suspended_self_heal::FILE,
    ),
    (
        "task_detail_update_from_base",
        &task_detail_update_from_base::FILE,
    ),
    (
        "task_detail_view_state_persistence",
        &task_detail_view_state_persistence::FILE,
    ),
    ("task_issue_links", &task_issue_links::FILE),
    ("task_level_overrides", &task_level_overrides::FILE),
    ("task_menu_session_toggle", &task_menu_session_toggle::FILE),
    (
        "task_menu_session_toggle_hosts",
        &task_menu_session_toggle_hosts::FILE,
    ),
    (
        "task_move_revert_on_spawn_failure",
        &task_move_revert_on_spawn_failure::FILE,
    ),
    ("task_priority_field", &task_priority_field::FILE),
    ("task_resume_on_open", &task_resume_on_open::FILE),
    ("task_window_gaps", &task_window_gaps::FILE),
    (
        "task_window_write_then_close",
        &task_window_write_then_close::FILE,
    ),
    (
        "task_worktree_refusal_toast",
        &task_worktree_refusal_toast::FILE,
    ),
    ("template_text_field", &template_text_field::FILE),
    ("terminal_arrival_focus", &terminal_arrival_focus::FILE),
    (
        "terminal_arrival_focus_hidden",
        &terminal_arrival_focus_hidden::FILE,
    ),
    ("terminal_canvas_font", &terminal_canvas_font::FILE),
    (
        "terminal_ctrl_c_interrupt",
        &terminal_ctrl_c_interrupt::FILE,
    ),
    (
        "terminal_dispose_mouse_tracking",
        &terminal_dispose_mouse_tracking::FILE,
    ),
    ("terminal_find_bar", &terminal_find_bar::FILE),
    ("terminal_gaps", &terminal_gaps::FILE),
    (
        "terminal_held_grid_conform",
        &terminal_held_grid_conform::FILE,
    ),
    ("terminal_host_file_place", &terminal_host_file_place::FILE),
    (
        "terminal_image_paste_reference",
        &terminal_image_paste_reference::FILE,
    ),
    (
        "terminal_init_timing_trace",
        &terminal_init_timing_trace::FILE,
    ),
    ("terminal_link_click", &terminal_link_click::FILE),
    (
        "terminal_link_task_window",
        &terminal_link_task_window::FILE,
    ),
    (
        "terminal_no_flash_on_switch",
        &terminal_no_flash_on_switch::FILE,
    ),
    ("terminal_osc52_copy", &terminal_osc52_copy::FILE),
    (
        "terminal_panel_collapsed_focus",
        &terminal_panel_collapsed_focus::FILE,
    ),
    ("terminal_panel_gaps", &terminal_panel_gaps::FILE),
    (
        "terminal_panel_hidden_webgl",
        &terminal_panel_hidden_webgl::FILE,
    ),
    ("terminal_panel_reveal", &terminal_panel_reveal::FILE),
    ("terminal_query_replies", &terminal_query_replies::FILE),
    ("terminal_replay_veil", &terminal_replay_veil::FILE),
    ("terminal_reset", &terminal_reset::FILE),
    (
        "terminal_resize_echo_reassert",
        &terminal_resize_echo_reassert::FILE,
    ),
    ("terminal_tab_marks", &terminal_tab_marks::FILE),
    ("terminal_webgl_retry", &terminal_webgl_retry::FILE),
    (
        "terminal_webgl_subpixel_font",
        &terminal_webgl_subpixel_font::FILE,
    ),
    (
        "terminal_webgl_unavailable",
        &terminal_webgl_unavailable::FILE,
    ),
    ("theme_swatch_grid", &theme_swatch_grid::FILE),
    ("toast_behavior", &toast_behavior::FILE),
    ("toast_click_through", &toast_click_through::FILE),
    (
        "todo_reset_no_ghost_session",
        &todo_reset_no_ghost_session::FILE,
    ),
    (
        "todo_stale_exited_row_opens_edit",
        &todo_stale_exited_row_opens_edit::FILE,
    ),
    ("toggle_card", &toggle_card::FILE),
    (
        "toolbar_collapse_remeasure",
        &toolbar_collapse_remeasure::FILE,
    ),
    ("toolbar_narrow_window", &toolbar_narrow_window::FILE),
    ("tooltip", &tooltip::FILE),
    ("tooltip_behaviour", &tooltip_behaviour::FILE),
    ("trello_import", &trello_import::FILE),
    (
        "turn_retrying_activity_log",
        &turn_retrying_activity_log::FILE,
    ),
    (
        "unarchive_task_optimistic",
        &unarchive_task_optimistic::FILE,
    ),
    ("updates_page", &updates_page::FILE),
    ("updates_toast_rust_only", &updates_toast_rust_only::FILE),
    ("usage_dashboard", &usage_dashboard::FILE),
    (
        "use_value_pulse_reset_key",
        &use_value_pulse_reset_key::FILE,
    ),
    (
        "view_toggle_no_cross_fade",
        &view_toggle_no_cross_fade::FILE,
    ),
    ("views_gaps", &views_gaps::FILE),
    (
        "window_auto_close_on_done",
        &window_auto_close_on_done::FILE,
    ),
    (
        "window_click_outside_close",
        &window_click_outside_close::FILE,
    ),
    ("window_drag_free_move", &window_drag_free_move::FILE),
    ("window_geometry_gaps", &window_geometry_gaps::FILE),
    ("window_hidden_on_backlog", &window_hidden_on_backlog::FILE),
    (
        "window_light_dismiss_terminal_panel",
        &window_light_dismiss_terminal_panel::FILE,
    ),
    (
        "window_no_entrance_animation_on_restore",
        &window_no_entrance_animation_on_restore::FILE,
    ),
    ("window_park_reveal", &window_park_reveal::FILE),
    ("window_reveal_grid_width", &window_reveal_grid_width::FILE),
    ("workflow_agent_pane", &workflow_agent_pane::FILE),
    (
        "workflow_agent_prompt_setting",
        &workflow_agent_prompt_setting::FILE,
    ),
    ("workflow_back_guards", &workflow_back_guards::FILE),
    (
        "workflow_boards_rust_only",
        &workflow_boards_rust_only::FILE,
    ),
    ("workflow_complete_toast", &workflow_complete_toast::FILE),
    (
        "workflow_planned_task_form",
        &workflow_planned_task_form::FILE,
    ),
    ("workflow_stalled_toast", &workflow_stalled_toast::FILE),
    ("workflows_board", &workflows_board::FILE),
    ("workflows_canvas", &workflows_canvas::FILE),
    (
        "workflows_canvas_card_fit",
        &workflows_canvas_card_fit::FILE,
    ),
    (
        "workflows_canvas_gestures",
        &workflows_canvas_gestures::FILE,
    ),
    ("workflows_detail_layer", &workflows_detail_layer::FILE),
    ("workflows_page", &workflows_page::FILE),
    ("workflows_page_reconcile", &workflows_page_reconcile::FILE),
    ("workflows_view", &workflows_view::FILE),
    (
        "write_batcher_integration",
        &write_batcher_integration::FILE,
    ),
];
