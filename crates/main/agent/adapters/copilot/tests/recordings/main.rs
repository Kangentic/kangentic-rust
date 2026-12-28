//! Compares the crate with what the original returned: `fixtures/record.ts`.

#![expect(clippy::unwrap_used, reason = "helpers of the tests below")]

#[expect(
    dead_code,
    reason = "the tests of Kimi Code and Cursor need more of it"
)]
mod cases;
#[expect(
    dead_code,
    reason = "the tests of Kimi Code and Cursor need more of it"
)]
mod computer;
mod copilot_files;
mod copilot_folders;
mod copilot_texts;
#[expect(
    dead_code,
    reason = "the tests of Kimi Code and Cursor need more of it"
)]
mod fake_disk;
mod inputs;
mod outside;

use cases::{assert_constant, each_case, finish};
