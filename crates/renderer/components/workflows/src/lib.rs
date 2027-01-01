//! The Workflows page with its canvas, the update notes and the search palette: `components/workflows/`,
//! `components/updates/` and `components/search/` of the original, one module for each file under its name.
//!
//! [`app::WorkflowsApp`] is what the screens need of the rest of the app, and [`open::WorkflowsOthers`] the part of
//! that which other crates own.

pub mod app;
pub mod baked_release_notes;
pub mod canvas_arrange;
pub mod canvas_card_heights;
pub mod earlier_releases;
pub mod lazy_workflows_view;
mod motion;
pub mod new_workflow_menu;
pub mod no_workflows_illustration;
pub mod open;
pub mod open_workflow_agent_settings;
pub mod plan_step_wait;
pub mod release_notes_sections;
pub mod release_sections;
pub mod search_palette;
pub mod show_project_board;
pub mod task_workflow_panel;
pub mod update_state;
pub mod updates_page;
pub mod use_breadcrumb_collapse;
pub mod use_workflow_live_state;
pub mod use_workflows_detail_ownership;
pub mod workflow_agent_pane;
pub mod workflow_aria_labels;
pub mod workflow_back;
pub mod workflow_breadcrumb;
pub mod workflow_breadcrumb_view;
pub mod workflow_canvas;
pub mod workflow_canvas_card;
pub mod workflow_canvas_context;
pub mod workflow_card_menu;
pub mod workflow_dialogs;
pub mod workflow_edge;
pub mod workflow_graph;
pub mod workflow_header;
pub mod workflow_inspector;
pub mod workflow_layout;
pub mod workflow_live_tasks;
pub mod workflow_origin;
pub mod workflow_progress;
pub mod workflow_progress_pill;
pub mod workflow_run_span;
pub mod workflow_state_chip;
pub mod workflow_strip;
pub mod workflow_task_node;
pub mod workflow_text;
pub mod workflow_track;
pub mod workflows_detail_layer;
pub mod workflows_list_body;
pub mod workflows_page;
pub mod workflows_page_body;
pub mod workflows_page_header;
pub mod workflows_view;
