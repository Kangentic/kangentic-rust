//! Compares the crate with what the original returned: `fixtures/record.ts`.

#![expect(clippy::unwrap_used, reason = "helpers of the tests below")]

mod aider;
#[path = "../../../codex/tests/recordings/computer.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod computer;
#[path = "../../../codex/tests/recordings/fake_disk.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod fake_disk;
#[path = "../../../codex/tests/recordings/outside.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod outside;

use computer::{Computer, each_case, target_named};
