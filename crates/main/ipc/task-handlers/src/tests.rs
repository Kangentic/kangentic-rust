//! The port against the recordings of the original.

mod artifacts;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../automations/src/tests/bench.rs"]
mod bench;
mod checkouts;
pub(crate) mod cleanup_world;
mod cleanups;
#[expect(dead_code, reason = "the tests of the windows use more of it")]
#[path = "../../../pop-out/tests/pop_out/desk.rs"]
mod desk;
mod directory_move;
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../agent/launch/tests/recordings/fake_disk.rs"]
mod fake_disk;
mod folders;
mod forwards;
mod git;
mod launches;
mod leftovers;
mod move_attachments;
mod move_counts;
mod project_git;
mod projects;
mod relays;
mod relocations;
mod reopens;
mod resumes;
#[expect(
    dead_code,
    reason = "the tests of the retrieval service use more of it"
)]
#[path = "../../../retrieval/index/tests/service/fakes.rs"]
mod retrieval_fakes;
#[expect(
    dead_code,
    reason = "the tests of the retrieval service use more of it"
)]
#[path = "../../../retrieval/index/tests/common/folders.rs"]
mod retrieval_folders;
mod search;
mod sendable;
mod sessions;
mod stale_worktrees;
#[expect(dead_code, reason = "the tests of the starts use more of it")]
#[path = "../../helpers/src/tests/start_world.rs"]
mod start_world;
mod target_actions;
mod task_move;
#[path = "../../../boards/shared/src/testing_log.rs"]
mod testing_log;
mod windows;
#[expect(dead_code, reason = "the tests of the agents' tools use more of it")]
#[path = "../../../agent/commands/src/tests/workflow_app.rs"]
mod workflow_app;
#[expect(dead_code, reason = "app-services uses more of it")]
#[path = "../../helpers/src/tests/world.rs"]
mod world;

use kangentic_port_fixtures::Case;

fn cases(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}
