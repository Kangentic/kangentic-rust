//! Compares the crate with what the original returned: `fixtures/record.ts`.

#![expect(clippy::unwrap_used, reason = "helpers of the tests below")]

#[path = "../../../claude/adapter/tests/recordings/computer.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod computer;
mod droid;
#[path = "../../../claude/adapter/tests/recordings/fake_disk.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod fake_disk;
#[path = "../../../claude/adapter/tests/recordings/outside.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod outside;

use computer::{Computer, assert_constant, each_case};
