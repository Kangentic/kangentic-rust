//! What the tests of failures need.

use std::io::ErrorKind;

use kangentic_agent_adapters_shared::gemini_grok::SpawnCommandOptions;
use kangentic_shared_types::PermissionMode;

use crate::computer::{Computer, LINUX};
use crate::fake_disk::FakeDisk;

pub const DENIED: ErrorKind = ErrorKind::PermissionDenied;
pub const OLD: &str = "/work/old-project";
pub const NEW: &str = "/work/new-project";

pub fn computer() -> Computer {
    Computer::new(LINUX, FakeDisk::default())
}

/// A session that reports its events and has the app's server.
pub fn session() -> SpawnCommandOptions {
    let mut options = SpawnCommandOptions::new("/usr/bin/agent", "/p", PermissionMode::Default);
    options.events_output_path = Some("/p/.kangentic/sessions/a/events.jsonl".to_owned());
    options.mcp_server_url = Some("http://127.0.0.1:4100/mcp/p/s".to_owned());
    options.mcp_server_token = Some("secret".to_owned());
    options.pty_session_id = Some("a".to_owned());
    options
}

/// Each line starts with the text of its place, and there are no others.
pub fn assert_logged(lines: &[String], starts: &[&str]) {
    let is_each = lines.len() == starts.len();
    let mut pairs = lines.iter().zip(starts);
    assert!(
        is_each && pairs.all(|(line, start)| line.starts_with(start)),
        "{lines:?}"
    );
}
