//! Which agent a preview starts, and what its programs see of the session that it was opened from.
//!
//! The mock agent is `tests/fixtures/mock-claude.js`, which costs nothing. `--real-agents` picks the real one, and
//! `core/preview_programs.rs` holds that one to the cheapest model at the lowest effort. Neither opens anything: that takes the
//! job of the preview (`core/may_start.rs`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use kangentic_agent_claude::claude::cheap_start::PROGRAM;
use kangentic_agent_common::shared::inherited_session::is_of_a_session;

use super::data::TASK_TAG;
use crate::core::{home_folder, plain_path};

/// Only the supervisor sets it. Whatever else it says is the mock agent.
const WHICH: &str = "KANGENTIC_PREVIEW_AGENTS";
const REAL: &str = "real";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewAgents {
    Mock,
    Real,
}

impl PreviewAgents {
    /// What the supervisor picked for this program.
    pub fn here() -> Self {
        if std::env::var_os(WHICH).is_some_and(|which| which == REAL) {
            Self::Real
        } else {
            Self::Mock
        }
    }

    /// Gives the window what its agents need. Its core, the terminals and the agents have it from there.
    pub fn give(self, window: &mut Command, data: &Path) {
        without_the_session(window);
        window.env_remove(TASK_TAG);
        match self {
            Self::Real => {
                window.env(WHICH, REAL);
            }
            Self::Mock => {
                // So neither the mock agent nor a real one that somebody types in a terminal finds the user's.
                window.env("CLAUDE_CONFIG_DIR", Path::new(&home_folder(data)).join(".claude"));
                // It stays on the screen, works on each message and keeps its conversation, as a real one.
                window.envs([
                    ("MOCK_CLAUDE_TUI_REPAINT", "1"),
                    ("MOCK_CLAUDE_TURN_END", "1"),
                    ("MOCK_CLAUDE_TURN_ON_INPUT", "1"),
                    ("MOCK_CLAUDE_TRANSCRIPT_FOLDER", "w"),
                ]);
            }
        }
    }
}

/// Takes the variables away that name the account, the model and the hooks of the agent whose terminal this is. The tag of its
/// task stays, because the app of that task finds the preview by it.
pub fn without_the_session(command: &mut Command) {
    let names = std::env::vars_os().map(|(name, _)| name);
    for name in names.filter(|name| *name != TASK_TAG && is_of_a_session(&name.to_string_lossy())) {
        command.env_remove(name);
    }
}

/// The program of the mock agent, in the data of a preview.
pub fn mock_agent(data: &Path) -> PathBuf {
    let ending = if cfg!(windows) { ".cmd" } else { "" };
    plain_path(data)
        .join("mock-agent")
        .join(format!("{PROGRAM}{ending}"))
}

/// Writes it. On Windows it has the shape of the wrapper that the original's tests use, which the app knows how to read.
pub fn write_mock_agent(data: &Path, checkout: &Path) -> io::Result<PathBuf> {
    let program = mock_agent(data);
    if let Some(folder) = program.parent() {
        fs::create_dir_all(folder)?;
    }
    let script = plain_path(checkout)
        .join("tests")
        .join("fixtures")
        .join("mock-claude.js");
    let script = script.display();
    if cfg!(windows) {
        let script = script.to_string().replace('%', "%%");
        fs::write(&program, format!("@echo off\r\nnode \"{script}\" %*\r\n"))?;
    } else {
        fs::write(&program, format!("#!/bin/sh\nexec node \"{script}\" \"$@\"\n"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755))?;
        }
    }
    Ok(program)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use kangentic_agent_common::Platform;
    use kangentic_agent_common::agent::npm_shim_target::{NpmShims, batch_shim_environment_of};
    use kangentic_agent_common::files::SystemFiles;

    use super::*;

    /// What a command changes of its environment.
    fn changes(command: &Command) -> HashMap<String, Option<String>> {
        let text = |text: &std::ffi::OsStr| text.to_string_lossy().into_owned();
        let changes = command.get_envs();
        changes
            .map(|(name, value)| (text(name), value.map(text)))
            .collect()
    }

    // runs-here: no command in it is started.
    #[test]
    fn a_window_knows_its_agent_and_not_the_task_it_was_opened_from() {
        let data = Path::new("data");
        let mut mock = Command::new("window");
        PreviewAgents::Mock.give(&mut mock, data);
        let mock = changes(&mock);
        assert_eq!(mock[TASK_TAG], None);
        assert!(!mock.contains_key(WHICH) || mock[WHICH].is_none());
        let config = Path::new("data").join("home").join(".claude");
        assert_eq!(mock["CLAUDE_CONFIG_DIR"].as_deref(), config.to_str());

        let mut real = Command::new("window");
        PreviewAgents::Real.give(&mut real, data);
        let real = changes(&real);
        assert_eq!(real[WHICH].as_deref(), Some(REAL));
        assert!(real.get("CLAUDE_CONFIG_DIR").is_none_or(Option::is_none));
        assert!(!real.keys().any(|name| name.starts_with("MOCK_")));
    }

    /// A long prompt goes to the program behind a `.cmd`, which the app has to find.
    #[test]
    fn the_app_can_read_the_program_of_the_mock_agent() {
        let folder = tempfile::tempdir().unwrap();
        let checkout = folder.path().join("a checkout");
        let script = checkout.join("tests").join("fixtures").join("mock-claude.js");
        fs::create_dir_all(script.parent().unwrap()).unwrap();
        fs::write(&script, "").unwrap();
        let program = write_mock_agent(&folder.path().join("data"), &checkout).unwrap();
        assert_eq!(program, mock_agent(&folder.path().join("data")));
        if cfg!(windows) {
            let shims = NpmShims::new(&SystemFiles, Platform::current());
            let environment = batch_shim_environment_of(None);
            let direct = shims.direct_launch_of_batch_shim(&program.to_string_lossy(), &environment);
            assert_eq!(direct.unwrap().script.as_deref(), script.to_str());
        }
    }
}
