//! `adapters/`: what each type of automation does.

mod legacy_spawn_agent;
mod move_to_column;
mod notify;
mod run_script;
mod send_message;
mod webhook;

pub use legacy_spawn_agent::LegacySpawnAgentAdapter;
pub use move_to_column::MoveToColumnAdapter;
pub use notify::NotifyAdapter;
pub use run_script::{RunScriptAdapter, ScriptInvocation, ScriptShells};
pub use send_message::SendMessageAdapter;
pub use webhook::{SystemWebhooks, WebhookAdapter, WebhookRequest, WebhookResponse, Webhooks};
