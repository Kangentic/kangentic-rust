//! The Workflows page with its canvas, the update notes and the search palette: `components/workflows/`,
//! `components/updates/` and `components/search/` of the original, one module for each file under its name.
//!
//! [`app::WorkflowsApp`] is what the screens need of the rest of the app, and [`open::WorkflowsOthers`] the part of
//! that which other crates own.

pub mod app;
pub mod canvas_arrange;
pub mod canvas_card_heights;
pub mod flow;
mod motion;
pub mod open;
pub mod open_workflow_agent_settings;
pub mod plan_step_wait;
pub mod release_notes_sections;
pub mod show_project_board;
pub mod workflow_aria_labels;
pub mod workflow_back;
pub mod workflow_breadcrumb;
pub mod workflow_canvas;
pub mod workflow_canvas_card;
pub mod workflow_canvas_context;
pub mod workflow_edge;
pub mod workflow_graph;
pub mod workflow_layout;
pub mod workflow_live_tasks;
pub mod workflow_origin;
pub mod workflow_progress;
pub mod workflow_run_span;
pub mod workflow_strip;
pub mod workflow_task_node;
pub mod workflow_text;
pub mod workflow_track;
