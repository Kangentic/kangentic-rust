//! The types, defaults and message names the whole app shares: `src/shared/types.ts`, `ipc-channels.ts` and
//! `docs-links.ts` of the original.
//!
//! The JSON is the contract. A value written by the original loads here, and is written back as the same
//! text: the same names, the same key order, the same keys left out. Every type is exported from the
//! crate's root, whichever module holds it.
//!
//! How the original's types come across:
//!
//! | TypeScript | Here |
//! | --- | --- |
//! | `number` | [`Number`], which is an `f64` that JSON writes as JavaScript does |
//! | a union of string literals | an enum with `ALL`, `as_str`, `FromStr` and `Display` |
//! | such a union in a file, the database or an agent's output | [`OrUnknown`] around the enum, which keeps a text it does not know |
//! | `field?: T` | `Option<T>`, left out of the JSON when it is `None` |
//! | `field: T \| null` | `Option<T>`, `null` when it is `None`. The key has to be there |
//! | `field?: T \| null` | `Option<Option<T>>`: `None` is a missing key, `Some(None)` is `null` |
//! | `Record<string, T>` | `IndexMap<String, T>`, which keeps its order |
//! | `true` or `false` as a type | [`Is`] |
//! | `field?: true` or `field?: false` | `Option<bool>`, so a file that holds the other value still loads |
//! | `Uint8Array` or `ArrayBuffer` | [`Bytes`], as base64 text |
//! | a password, a token or an API key | [`Secret`], which `Debug` does not print |
//! | a row of a file people edit by hand | [`OrValue`] around the struct, which keeps a row that does not fit |
//! | `unknown` | `serde_json::Value` |
//! | an object type written inside another | a struct named after the path to it, such as [`AppConfigTerminal`] |
//!
//! A union of objects told apart by one key's text is an enum with that key as its tag. When it can come
//! from a file, it has a last variant, `Unknown`, that keeps an object as it was read. It takes one with
//! another tag, and also one with a known tag whose fields do not fit. Any other union is an enum whose
//! variants are tried in order.
//!
//! A struct drops a key it does not have, where the original's object would carry it along. Code that writes
//! a file back holds the file as JSON, as [`ConfigPatch`] does for the settings. An [`AutomationConfig`] keeps such
//! keys in its `rest`.
//!
//! A struct also refuses a field of another type, where the original reads a stored object one field at a time
//! and skips a bad one. So code that reads an [`AutomationConfig`], a [`TaskDetailViewState`] or a settings
//! file takes it as JSON first, drops the fields that do not fit, and then reads the struct.
//!
//! No files, no threads and no clock: the screens use this crate too.
#![expect(
    clippy::large_enum_variant,
    reason = "a variant is a message the original sends whole, and it is built once and read once"
)]

mod docs_links;
pub mod ipc;
mod json;
mod number;
mod text_enum;

pub use docs_links::*;
pub use json::{Bytes, Is, OrValue, Secret, SecretValue};
pub use number::Number;
pub use text_enum::{OrUnknown, StringEnum, UnknownText};

mod accounts;
mod activity;
mod agent_runtime;
mod agents;
mod artifacts;
mod automations;
mod backlog;
mod board_config;
mod board_prompts;
mod bridge;
mod browser;
mod command_terminal;
mod config;
mod connections;
mod dev;
mod diagnostics;
mod dialogs;
mod dictation;
mod git;
mod imports;
mod knowledge_graph;
mod mobile;
mod monitor;
mod permissions;
mod pop_out;
mod processes;
mod projects;
mod pull_requests;
mod releases;
mod search;
mod sessions;
mod ssh;
mod swimlanes;
mod task_report;
mod tasks;
mod theme;
mod transcripts;
mod usage;
mod workflows;

pub use accounts::*;
pub use activity::*;
pub use agent_runtime::*;
pub use agents::*;
pub use artifacts::*;
pub use automations::*;
pub use backlog::*;
pub use board_config::*;
pub use board_prompts::*;
pub use bridge::*;
pub use browser::*;
pub use command_terminal::*;
pub use config::*;
pub use connections::*;
pub use dev::*;
pub use diagnostics::*;
pub use dialogs::*;
pub use dictation::*;
pub use git::*;
pub use imports::*;
pub use knowledge_graph::*;
pub use mobile::*;
pub use monitor::*;
pub use permissions::*;
pub use pop_out::*;
pub use processes::*;
pub use projects::*;
pub use pull_requests::*;
pub use releases::*;
pub use search::*;
pub use sessions::*;
pub use ssh::*;
pub use swimlanes::*;
pub use task_report::*;
pub use tasks::*;
pub use theme::*;
pub use transcripts::*;
pub use usage::*;
pub use workflows::*;
