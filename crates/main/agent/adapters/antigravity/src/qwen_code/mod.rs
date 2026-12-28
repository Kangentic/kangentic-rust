//! `src/main/agent/adapters/qwen-code/`: Alibaba's Qwen Code, `qwen`.

pub mod accounts;
mod adapter;
pub mod capabilities;
pub mod cleanup;
pub mod command;
pub mod home;
pub mod hooks;
pub mod metrics;
pub mod session_text;
pub mod subagents;
pub mod submission;
pub mod transcript;
pub mod trust;

pub use adapter::QwenAdapter;
pub use command::{CommandError, QWEN_WSL_HOOK_COPY_NAME};
