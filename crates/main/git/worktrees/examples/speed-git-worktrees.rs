//! The port's half of `node scripts/port-speed.mjs git-worktrees`.
#![expect(clippy::unwrap_used, reason = "a measuring program")]

use kangentic_git_worktrees::state::work_state::parse_porcelain_status;
use kangentic_speed_kit::{Counted, Speed};

#[global_allocator]
static COUNTED: Counted = Counted;

fn main() {
    let speed = Speed::start();
    let status = speed.read("status.txt");
    speed.case(
        "read the state of 5,000 changed files",
        || parse_porcelain_status(&status),
        |state| {
            format!(
                "{} {} {} {}",
                state.branch.as_ref().unwrap(),
                state.upstream.as_ref().unwrap(),
                state.uncommitted_file_count,
                state.staged_file_count,
            )
        },
    );
}
