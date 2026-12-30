//! Compares the crate with what the original returned: `fixtures/record.ts`.

#![expect(clippy::unwrap_used, reason = "helpers of the tests below")]

#[path = "../../../copilot/tests/recordings/cases.rs"]
mod cases;
#[path = "../../../copilot/tests/recordings/computer.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod computer;
#[path = "../../../copilot/tests/recordings/fake_disk.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod fake_disk;
#[path = "../../../copilot/tests/recordings/inputs.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod inputs;
mod kimi_files;
mod kimi_texts;
mod kimi_waits;
#[path = "../../../copilot/tests/recordings/outside.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod outside;

use cases::{assert_constant, each_case, finish, value_argument};
