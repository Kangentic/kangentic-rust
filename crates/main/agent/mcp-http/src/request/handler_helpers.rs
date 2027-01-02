//! `handler-helpers.ts`: how a tool runs a command in a project, and how its answer names that project.

use std::sync::atomic::{AtomicU32, Ordering};

use kangentic_mcp_server::{Content, ToolResult};
use kangentic_shared_domain::js::{length, stringify};
use serde_json::{Map, Value};

use crate::error::ToolError;
use crate::js::cut;
use crate::request::context::{CallFacts, CommandResponse};
use crate::request::project_mention::{MentionCandidate, ProjectMention, find_project_mentions};
use crate::request::project_resolver::{RequestResolver, ResolvedProject, Unresolved};
use crate::request::toolbox::Answer;

/// What the argument `project` of a tool is for.
pub const PROJECT_SELECTOR_DESCRIPTION: &str = "Project name (case-insensitive) or id. Set it whenever the request names another registered project; omit for the active one. Phrasings: PROJECT ROUTING RULE in the server instructions. Names: kangentic_list_projects.";

/// What the argument `board` of a tool is for.
pub const BOARD_SELECTOR_DESCRIPTION: &str =
    "Board name or id, in a project with several boards. Names: kangentic_list_projects.";

const MAX_TASK_CREATE_PER_LAUNCH: u32 = 500;

/// Counts the tasks agents create, so one that loops cannot fill the board. The app has one of these.
#[derive(Debug)]
pub struct TaskCounter {
    limit: u32,
    count: AtomicU32,
}

impl Default for TaskCounter {
    fn default() -> Self {
        Self::new(MAX_TASK_CREATE_PER_LAUNCH)
    }
}

impl TaskCounter {
    #[must_use]
    pub const fn new(limit: u32) -> Self {
        Self {
            limit,
            count: AtomicU32::new(0),
        }
    }

    /// Counts one more task. `false` when the limit is reached.
    #[must_use]
    pub fn try_reserve(&self) -> bool {
        self.count
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |count| {
                (count < self.limit).then_some(count + 1)
            })
            .is_ok()
    }

    #[must_use]
    pub const fn limit(&self) -> u32 {
        self.limit
    }
}

impl ResolvedProject {
    /// `runHandler`: runs a command. One that fails is reported, and answers with its error.
    pub async fn run(
        &self,
        command: &str,
        params: Map<String, Value>,
        mut facts: CallFacts,
    ) -> CommandResponse {
        facts.own_board_task_id.clone_from(&self.own_board_task_id);
        let refused = |error: String| CommandResponse {
            error: Some(error),
            ..CommandResponse::default()
        };
        let Some(answer) = self.context.run(command, params, facts) else {
            return refused(format!("Unknown command: {command}"));
        };
        answer.await.unwrap_or_else(|error| {
            self.reports.command_failed(command, error.caught());
            refused(error.to_string())
        })
    }

    /// `callHandler`: runs a command and answers with what it says. `fallback` is the error of a command
    /// that failed and does not say why.
    pub async fn call(
        &self,
        command: &str,
        params: Map<String, Value>,
        facts: CallFacts,
        fallback: &str,
    ) -> ToolResult {
        let response = self.run(command, params, facts).await;
        if !response.success {
            return ToolResult::error(response.error.unwrap_or_else(|| fallback.to_owned()));
        }
        let mut result =
            ToolResult::text(response.message.unwrap_or_else(|| match &response.data {
                Value::Null => "{}".to_owned(),
                data => stringify(data),
            }));
        if let Some(picture) = response.picture {
            result.content.push(Content::Image {
                data: picture.base64,
                mime_type: picture.mime_type,
            });
        }
        result
    }
}

/// Whether an answer names its project when it is the caller's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Annotate {
    #[default]
    OtherProjects,
    Always,
}

/// Runs `work` in the project a call names. An answer from another project than the caller's says so.
///
/// # Errors
/// When the projects cannot be read, or `work` fails.
pub async fn with_project<Work>(
    resolver: &RequestResolver,
    selector: Option<&str>,
    work: impl FnOnce(ResolvedProject) -> Work,
) -> Answer
where
    Work: Future<Output = Answer>,
{
    with_annotated_project(resolver, selector, Annotate::OtherProjects, work).await
}

/// [`with_project`], with a say in when the answer names the project.
///
/// # Errors
/// When the projects cannot be read, or `work` fails.
pub async fn with_annotated_project<Work>(
    resolver: &RequestResolver,
    selector: Option<&str>,
    annotate: Annotate,
    work: impl FnOnce(ResolvedProject) -> Work,
) -> Answer
where
    Work: Future<Output = Answer>,
{
    let project = match resolver.resolve_project(selector) {
        Ok(project) => project,
        Err(Unresolved::Refused(why)) => return Ok(ToolResult::error(why)),
        Err(Unresolved::Failed(error)) => return Err(error),
    };
    let result = work(project.clone()).await?;
    if project.is_default && annotate == Annotate::OtherProjects {
        return Ok(result);
    }
    Ok(annotate_with_project(result, &project))
}

/// Puts words after the first text of an answer. An error stays as it is.
#[must_use]
pub fn append_notice_line(mut result: ToolResult, notice: &str) -> ToolResult {
    if result.is_error == Some(true) {
        return result;
    }
    match result.content.first_mut() {
        Some(Content::Text(text)) => {
            text.push_str("\n\n");
            text.push_str(notice);
        }
        _ => result.content.push(Content::Text(notice.to_owned())),
    }
    result
}

/// A project's name for one line of text: no line break or closing bracket, and 60 characters at most.
#[must_use]
pub fn sanitize_project_name(name: &str) -> String {
    let stripped = name.replace(['\r', '\n', ']'], " ");
    if length(&stripped) > 60 {
        format!("{}...", cut(&stripped, 57))
    } else {
        stripped
    }
}

/// The other projects the text of a new task names.
///
/// # Errors
/// When the projects cannot be read.
pub fn detect_cross_project_mention(
    resolver: &RequestResolver,
    title: &str,
    description: &str,
) -> Result<Vec<ProjectMention>, ToolError> {
    let projects = resolver.list_projects()?;
    let candidates: Vec<_> = projects
        .iter()
        .map(|project| MentionCandidate {
            name: &project.name,
            is_active: project.is_active,
        })
        .collect();
    Ok(find_project_mentions(&candidates, title, description))
}

fn annotate_with_project(mut result: ToolResult, project: &ResolvedProject) -> ToolResult {
    let prefix = format!(
        "[Project: {} ({})]",
        sanitize_project_name(&project.project_name),
        cut(&project.project_id, 8)
    );
    match result.content.first_mut() {
        Some(Content::Text(text)) => *text = format!("{prefix}\n{text}"),
        _ => result.content.insert(0, Content::Text(prefix)),
    }
    result
}
