//! What the app would report: which features are used, and what went wrong.

pub mod caught;
pub mod client;
pub mod client_id;
pub mod crash_notice;
pub mod error_reporting;
pub mod event;
pub mod focus_clock;
pub mod handled_report;
pub mod ipc_handler_report;
pub mod machine_id;
pub mod minidump;
pub mod native_crash;
pub mod os_props;
pub mod redact;
pub mod renderer_classification;
pub mod reportable_module;
pub mod run_state;
pub mod run_uptime;
pub mod settings_snapshot;
pub mod umami;
pub mod usage;
