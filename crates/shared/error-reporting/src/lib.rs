//! `src/shared/error-reporting/`: what an error report may say, and which errors are not worth one.
//!
//! The rules are plain functions over plain data. Nothing here sends anything, and this crate has no Sentry
//! library in it.

pub mod benign_renderer_errors;
pub mod breadcrumbs;
pub mod data_collection;
pub mod handled_error_copy;
pub mod ipc_rejection;
pub mod refusal;
pub mod reported_failure_marker;
pub mod switch;
pub mod user_configuration_error;
