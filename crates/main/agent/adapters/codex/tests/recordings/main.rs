//! Compares the crate with what the original returned: `fixtures/record.ts`.

#![expect(clippy::unwrap_used, reason = "helpers of the tests below")]

mod codex_adapter;
mod codex_catalog;
mod codex_conversations;
mod codex_hook_trust;
mod codex_launch;
mod codex_parsers;
mod computer;
mod fake_disk;
mod handoff;
mod outside;

use computer::{Computer, each_case, target_named, target_with};
