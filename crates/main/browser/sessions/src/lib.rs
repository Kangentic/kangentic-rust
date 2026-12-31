//! Who owns a browser pane, what an agent may do in it, and its cookies, crashes and downloads.
//!
//! The page itself is `kangentic-browser-pane`'s, and driving it is `kangentic-browser-cdp`'s. This crate
//! decides whose page a call reaches, whether it may, and in what order calls run.

pub mod agent_input;
pub mod annotation_drafts;
pub mod app_reports;
pub mod app_windows;
pub mod automation_config;
pub mod cookies;
pub mod design_browser;
pub mod dev_server_error;
pub mod display_server;
pub mod downloads;
pub mod drive_failures;
pub mod drive_log;
pub mod drive_queue;
pub mod engine;
pub mod guest_page_script;
pub mod guest_policy;
pub mod guest_stores;
pub mod guests;
pub mod hidden_pages;
pub mod idle_sweep;
pub mod jar_seeder;
pub mod jar_sweep;
pub mod lane_handoff;
pub mod lanes;
pub mod loopback;
pub mod machine_state;
pub mod navigation;
pub mod outside;
pub mod pane_detach;
pub mod pane_driver;
pub mod pane_jars;
pub mod pane_opener;
pub mod pane_page;
pub mod pane_pages;
pub mod pane_reasons;
pub mod passkeys;
pub mod pop_out;
pub mod registry;
pub mod side_buttons;
pub mod sign_in_refusal;
pub mod state_files;
pub mod surface_reach;
pub mod targets;
pub mod terminal_keys;
pub mod throttle;
pub mod user_agent;
pub mod viewport;

mod sync;
