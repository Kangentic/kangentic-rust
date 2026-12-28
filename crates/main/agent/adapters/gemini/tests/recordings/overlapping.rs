//! What the tests with two threads need.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use kangentic_agent_adapters_shared::gemini_grok::SpawnCommandOptions;
use kangentic_shared_types::PermissionMode;

use crate::computer::{Computer, LINUX};
use crate::fake_disk::FakeDisk;

pub const OLD: &str = "/work/old-project";
pub const NEW: &str = "/work/new-project";
pub const WORKTREE: &str = "/work/app/.kangentic/worktrees/task";

pub fn computer() -> Computer {
    Computer::new(LINUX, FakeDisk::default())
}

/// Starts `meanwhile` on a thread of its own in the middle of `work`: right before the disk answers this call. Says
/// whether it ended before `work` did, and answers once both have.
pub fn overtakes(
    disk: &FakeDisk,
    (call, path): (&'static str, &str),
    work: impl FnOnce(),
    meanwhile: impl FnOnce() + Send + 'static,
) -> bool {
    let (tell, told) = mpsc::channel();
    disk.before(call, path, move || {
        let (end, ended) = mpsc::channel();
        let thread = thread::spawn(move || {
            meanwhile();
            // Nobody listens any more when it had to wait.
            let _ = end.send(());
        });
        let is_first = ended.recv_timeout(Duration::from_millis(50)).is_ok();
        tell.send((is_first, thread)).unwrap();
    });
    work();
    let (is_first, thread) = told.try_recv().unwrap();
    thread.join().unwrap();
    is_first
}

pub fn session(id: &str, cwd: &str) -> SpawnCommandOptions {
    let mut options = SpawnCommandOptions::new("/usr/bin/agent", cwd, PermissionMode::Default);
    options.events_output_path = Some(format!("{cwd}/.kangentic/sessions/{id}/events.jsonl"));
    options.pty_session_id = Some(id.to_owned());
    options
}
