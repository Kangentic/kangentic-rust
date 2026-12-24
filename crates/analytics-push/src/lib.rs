//! What the app would report about its use and its errors.
//!
//! **Nothing here can send.** The port builds the same reports 0.74.0 sends, at the same moments, and
//! hands each to a trait. The only implementation outside the tests is the one that drops it, and the
//! crate has no HTTP client.
//!
//! What the original keeps in module variables is a struct here, which the app makes once and shares.
//!
//! - [`analytics::client::Analytics`] counts use. [`analytics::usage::UsageAnalytics`] sits on top.
//! - [`analytics::run_state::RunState`] says what the machine and the window were doing.
//! - [`analytics::run_uptime::RunUptime`] keeps the record of how the last run ended.

pub mod analytics;
mod js;
pub mod mobile_bridge;
pub mod outside;
mod words;
