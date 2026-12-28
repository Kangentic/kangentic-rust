//! Compares the crate with what the original returned: `fixtures/record.ts`.

#![expect(clippy::unwrap_used, reason = "helpers of the tests below")]

mod accounts;
mod background;
mod claude_cli;
#[expect(dead_code, reason = "the tests of Droid and Warp need more of it")]
mod computer;
mod conversation;
mod diff_panel;
mod fake_disk;
mod hooks;
mod json_lock;
#[expect(dead_code, reason = "the tests of Droid and Warp need more of it")]
mod outside;
mod parsers;
mod places;
mod publishing;
mod subagents;

use computer::{Computer, FakeClock, Step, assert_constant, each_case};
