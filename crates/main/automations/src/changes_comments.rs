//! A comment that the user writes on lines in the Changes panel, sent to the task's agent:
//! `src/main/changes-comments/`.

mod payload;

use std::fmt;
use std::rc::Rc;

use kangentic_agent_common::Platform;
use kangentic_db_repositories::{SwimlaneRepository, TaskRepository};
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ChangesCommentInput, ChangesCommentResult, ChangesCommentResultOutcome, SwimlaneRole,
};

use crate::app::Failure;
use crate::held_messages::{
    HeldMessages, HoldOutcome, HoldTaskMessage, TaskSendTarget, task_send_target,
};
use crate::turn_app::{CommentHost, PasteOptions};

pub use payload::{
    CommentPayloadOptions, PICKED_DIFF_CUT_MARKER, PICKED_DIFF_INLINE_LIMIT,
    build_changes_comment_payload, cut_diff,
};

const MESSAGE_SLACK_CHARS: usize = 200;

/// The project a comment is sent in.
#[derive(Debug, Clone, Copy)]
pub struct CommentProject<'a> {
    pub id: &'a str,
    pub path: &'a str,
}

/// Sends comments.
#[derive(Clone)]
pub struct ChangesComments {
    pub held: Rc<HeldMessages>,
    pub host: Rc<dyn CommentHost>,
    pub paths: Platform,
}

/// The diff in a file of its own.
struct SpilledDiff {
    file: String,
    agent_path: String,
}

fn refusal(message: impl Into<String>) -> Failure {
    RefusalError::new(message).into()
}

fn checked(mut input: ChangesCommentInput) -> Result<ChangesCommentInput, Failure> {
    if js::trim(&input.comment).is_empty() {
        return Err(refusal("Write a message first"));
    }
    let is_hash = |commit: &String| {
        (4..=64).contains(&commit.len()) && commit.bytes().all(|byte| byte.is_ascii_hexdigit())
    };
    input.commit = Some(input.commit.flatten().filter(is_hash));
    Ok(input)
}

impl ChangesComments {
    /// `sendChangesComment`. `project` is the open one, unless the comment names another.
    ///
    /// # Errors
    /// With a refusal in words for the user, or when the database, the file or the paste fails.
    pub async fn send(
        &self,
        task_id: &str,
        input: ChangesCommentInput,
        project: Option<CommentProject<'_>>,
    ) -> Result<ChangesCommentResult, Failure> {
        let input = checked(input)?;
        let project = project
            .filter(|project| !project.id.is_empty() && !project.path.is_empty())
            .ok_or_else(|| refusal("No project is open"))?;
        let parts = &self.held.parts;
        let task = {
            let connection = parts.databases.get(project.id)?;
            let task = TaskRepository::new(&connection, &*parts.stamps).get_by_id(task_id)?;
            let task = task.ok_or_else(|| refusal("Task not found"))?;
            let columns = SwimlaneRepository::new(&connection, &*parts.stamps);
            let is_done = task.archived_at.is_some()
                || columns
                    .get_by_id(&task.swimlane_id)?
                    .is_some_and(|column| column.role == Some(SwimlaneRole::Done.into()));
            if is_done {
                let number = task.display_id;
                return Err(refusal(format!(
                    "Task #{number} is in Done, where no agent runs. Move it out of Done first."
                )));
            }
            task
        };
        let branch = task.branch_name.as_deref();
        let messages = &parts.messages.parts;
        let session_id = match task_send_target(&*messages.sessions, task_id) {
            TaskSendTarget::Paste { session_id } => session_id,
            TaskSendTarget::Hold {
                session_id,
                outcome,
            } => {
                let held = HoldTaskMessage {
                    project_id: project.id.to_owned(),
                    task_id: task_id.to_owned(),
                    message: self.inline_payload(&input, branch),
                    sent_to_session: session_id,
                    ..HoldTaskMessage::default()
                };
                return match self.held.hold(&held, None)? {
                    HoldOutcome::Held { .. } => Ok(ChangesCommentResult { outcome }),
                    HoldOutcome::Refused { error } => Err(refusal(error)),
                };
            }
        };
        let is_remote = self.host.is_remote_project(project.path);
        let is_long = js::length(&input.diff) > PICKED_DIFF_INLINE_LIMIT;
        let spilled = if is_long && !is_remote {
            Some(self.spill(project.path, &session_id, &input.diff).await?)
        } else {
            None
        };
        let payload = if is_remote {
            self.inline_payload(&input, branch)
        } else {
            let options = CommentPayloadOptions {
                branch,
                diff_file: spilled.as_ref().map(|spilled| spilled.agent_path.as_str()),
                diff_budget: None,
            };
            build_changes_comment_payload(&input, options)
        };
        let agent = messages.sessions.agent_name(&session_id);
        let options = PasteOptions {
            source: "changes-comment".to_owned(),
            bracketed: true,
            is_from_person: true,
            verifier: agent.and_then(|agent| self.host.paste_verifier(&agent)),
            ..PasteOptions::default()
        };
        let paste = messages.terminal.submit(&session_id, &payload, options);
        if let Err(error) = paste.await {
            if let Some(spilled) = spilled {
                self.host.remove_capture(&spilled.file).await;
            }
            let message = messages.paste_errors.sender_message(&*error);
            return Err(message.map_or(error, |message| refusal(message)));
        }
        Ok(ChangesCommentResult {
            outcome: ChangesCommentResultOutcome::Sent,
        })
    }

    /// The payload with the whole diff in it, cut to what a message can hold.
    fn inline_payload(&self, input: &ChangesCommentInput, branch: Option<&str>) -> String {
        let without_diff = ChangesCommentInput {
            diff: String::new(),
            ..input.clone()
        };
        let options = CommentPayloadOptions {
            branch,
            ..CommentPayloadOptions::default()
        };
        let used = js::length(&build_changes_comment_payload(&without_diff, options))
            + MESSAGE_SLACK_CHARS;
        let longest = self.held.parts.messages.parts.rules.longest_message();
        let options = CommentPayloadOptions {
            diff_budget: Some(longest.saturating_sub(used)),
            ..options
        };
        build_changes_comment_payload(input, options)
    }

    async fn spill(
        &self,
        project_path: &str,
        session_id: &str,
        diff: &str,
    ) -> Result<SpilledDiff, Failure> {
        let folder = self.host.capture_folder(project_path, session_id)?;
        let parts = &self.held.parts.messages.parts;
        let name = format!(
            "{}-{}-changes.txt",
            parts.timers.now_ms(),
            self.host.random_suffix()
        );
        let file = self.paths.join(&[&folder, &name]);
        self.host.write_capture(&file, diff).await?;
        let agent_folder = parts.sessions.command_folder(session_id);
        let agent_folder = agent_folder.as_deref().unwrap_or(project_path);
        let agent_path = self.host.path_for_agent(agent_folder, &file);
        let agent_path = agent_path.replace(self.paths.separator(), "/");
        Ok(SpilledDiff { file, agent_path })
    }
}

impl fmt::Debug for ChangesComments {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ChangesComments")
            .finish_non_exhaustive()
    }
}
