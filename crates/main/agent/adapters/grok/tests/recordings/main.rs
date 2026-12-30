//! Compares the crate with what the original returned: `fixtures/record.ts`.

#![expect(clippy::unwrap_used, reason = "helpers of the tests below")]

#[path = "../../../gemini/tests/recordings/cases.rs"]
mod cases;
#[path = "../../../gemini/tests/recordings/computer.rs"]
mod computer;
#[path = "../../../gemini/tests/recordings/failing.rs"]
mod failing;
mod failures;
#[path = "../../../gemini/tests/recordings/fake_disk.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod fake_disk;
mod grok_files;
mod grok_folders;
mod grok_texts;
#[path = "../../../gemini/tests/recordings/inputs.rs"]
mod inputs;
#[path = "../../../gemini/tests/recordings/outside.rs"]
mod outside;
#[path = "../../../gemini/tests/recordings/overlapping.rs"]
mod overlapping;
mod overlaps;

use cases::{assert_constant, each_case, finish, finish_paused, value_argument};
