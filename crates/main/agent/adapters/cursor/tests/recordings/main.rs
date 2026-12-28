//! Compares the crate with what the original returned: `fixtures/record.ts`.

#![expect(clippy::unwrap_used, reason = "helpers of the tests below")]

#[path = "../../../copilot/tests/recordings/cases.rs"]
mod cases;
#[path = "../../../copilot/tests/recordings/computer.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod computer;
mod cursor_files;
mod cursor_project;
mod cursor_texts;
mod cursor_waits;
#[path = "../../../copilot/tests/recordings/fake_disk.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod fake_disk;
#[path = "../../../copilot/tests/recordings/inputs.rs"]
mod inputs;
#[path = "../../../copilot/tests/recordings/outside.rs"]
mod outside;

use cases::{assert_constant, each_case, finish, value_argument};
