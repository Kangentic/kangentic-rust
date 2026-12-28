//! Compares the crate with what the original returned: `fixtures/record.ts`.

#![expect(clippy::unwrap_used, reason = "helpers of the tests below")]

mod cases;
mod computer;
mod failing;
mod failures;
mod fake_disk;
mod gemini_files;
mod gemini_folders;
mod gemini_texts;
mod inputs;
mod outside;
mod overlapping;
mod overlaps;

use cases::{assert_constant, each_case, finish, finish_paused, value_argument};
