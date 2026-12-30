//! The small program through which macOS starts a shell, so that nothing the shell starts reports its crashes to this
//! app (`findExecutableSpawnHelper`). No other system has one.

use kangentic_agent_common::files::SystemFiles;
use kangentic_pty_lifecycle::spawn::shell_launch::find_executable_spawn_helper;

use crate::shipped::{SPAWN_HELPER, beside_this_program};

/// Its path, when it lies beside this program and may be started. In a checkout there is none, and the shell starts
/// without it.
pub fn spawn_helper() -> Option<String> {
    let place = beside_this_program().ok()?.join(SPAWN_HELPER);
    find_executable_spawn_helper(&SystemFiles, &[place.display().to_string()])
}
