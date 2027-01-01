//! `adapters/`: what each type of automation does.

pub(super) mod adapter;
mod legacy_spawn_agent;
mod move_to_column;
mod notify;
pub(super) mod registry;
mod run_script;
mod send_message;
mod webhook;

pub use legacy_spawn_agent::LegacySpawnAgentAdapter;
pub use move_to_column::MoveToColumnAdapter;
pub use notify::NotifyAdapter;
pub use run_script::{FindSpawnHelper, RunScriptAdapter};
pub use send_message::SendMessageAdapter;
pub use webhook::{SystemWebhooks, WebhookAdapter, WebhookRequest, WebhookResponse, Webhooks};
