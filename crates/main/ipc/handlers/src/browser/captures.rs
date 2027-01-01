//! The files of a session that a message to its agent names, such as the long diff of a comment.

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{Files as _, SystemFiles};
use kangentic_automations::turn_end::turn_app::CommentHost;
use kangentic_git_core::process::remote_git::RemoteGitResolver;
use kangentic_ipc_task_lifecycle::app::Failure;
use kangentic_ipc_task_lifecycle::files::session_captures::{path_for_agent, session_capture_dir};
use kangentic_protocol::crypto::random::{SystemRandom, random_array};
use kangentic_pty_lifecycle::terminal_submit::CommandVerifier;

use crate::browser::browser_payload::CaptureRules;

/// See the module. No agent of 0.74.0 tells whether it took a paste.
pub struct Captures {
    /// `remoteGitRunnerFor`. A project that cannot be looked up has a runner, whose every call fails.
    git_there: RemoteGitResolver,
}

impl Captures {
    pub fn new(git_there: RemoteGitResolver) -> Self {
        Self { git_there }
    }
}

fn write(file: &str, text: &str) -> Result<(), Failure> {
    SystemFiles.create_directories(&Platform::current().dirname(file))?;
    Ok(SystemFiles.write(file, text.as_bytes())?)
}

impl CommentHost for Captures {
    fn is_remote_project(&self, project_path: &str) -> bool {
        (self.git_there)(project_path).is_some()
    }

    fn paste_verifier(&self, _agent_name: &str) -> Option<CommandVerifier> {
        None
    }

    fn capture_folder(&self, project_path: &str, session_id: &str) -> Result<String, Failure> {
        session_capture_dir(&CaptureRules, Platform::current(), project_path, session_id)
    }

    fn path_for_agent(&self, agent_folder: &str, file: &str) -> String {
        path_for_agent(&CaptureRules, Platform::current(), agent_folder, file)
    }

    fn write_capture(
        &self,
        file: &str,
        text: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(std::future::ready(write(file, text)))
    }

    fn remove_capture(&self, file: &str) -> LocalBoxFuture<'static, ()> {
        if let Err(error) = SystemFiles.remove_file(file) {
            tracing::debug!("[changes-comment] {file} stays: {error}");
        }
        Box::pin(async {})
    }

    /// Without random bytes the name still has its time.
    fn random_suffix(&self) -> String {
        let bytes = random_array::<4>(&SystemRandom).unwrap_or_default();
        format!("{:08x}", u32::from_be_bytes(bytes))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[tokio::test]
    async fn a_long_diff_is_a_file_that_the_agent_finds_from_its_folder() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().display().to_string();
        let session = "11111111-2222-4333-8444-555555555555";
        let captures = Captures::new(Arc::new(|_| None));
        let folder = captures.capture_folder(&root, session).unwrap();
        let platform = Platform::current();
        let file = platform.join(&[&folder, &format!("{}.diff", captures.random_suffix())]);
        captures.write_capture(&file, "+one\n").await.unwrap();

        let named = captures.path_for_agent(&root, &file);
        assert_eq!(
            std::fs::read_to_string(project.path().join(&named)).unwrap(),
            "+one\n"
        );
        assert!(named.starts_with(".kangentic"), "{named}");
        captures.remove_capture(&file).await;
        assert!(!project.path().join(named).exists());
        assert!(captures.capture_folder(&root, "../elsewhere").is_err());
    }
}
