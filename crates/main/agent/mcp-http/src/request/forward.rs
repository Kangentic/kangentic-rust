//! Tools that work in one project, most of which only hand their arguments to a command.

use std::sync::Arc;

use kangentic_mcp_server::schema::{Schema, SchemaExt, string};
use kangentic_mcp_server::{Definition, ToolCall, ToolResult};
use kangentic_shared_domain::js::{stringify_pretty, trim};
use serde_json::{Map, Value};

use crate::js::Arguments;
use crate::request::context::CallFacts;
use crate::request::handler_helpers::{
    Annotate, BOARD_SELECTOR_DESCRIPTION, PROJECT_SELECTOR_DESCRIPTION, with_annotated_project,
};
use crate::request::project_resolver::{RequestResolver, ResolvedProject};
use crate::request::toolbox::{Answer, Toolbox};

/// The argument `project`, which names the project a call works on.
pub(crate) fn project_selector() -> Schema {
    string().optional().describe(PROJECT_SELECTOR_DESCRIPTION)
}

/// The argument `board`, which names one board of that project.
pub(crate) fn board_selector() -> Schema {
    string().optional().describe(BOARD_SELECTOR_DESCRIPTION)
}

/// The answer when a command failed. An error it does not give is JavaScript's `undefined` in the text.
pub(crate) fn failed(words: &str, error: Option<String>) -> ToolResult {
    ToolResult::error(format!(
        "{words}: {}",
        error.as_deref().unwrap_or("undefined")
    ))
}

/// What a command gets for an argument the agent left out or gave as `null`.
enum Missing {
    /// The argument as it arrived: nothing at all, or `null`.
    AsGiven,
    Instead(Value),
}

/// How the tool answers with what the command says.
enum Reply {
    /// `callHandler`, with the error of a command that failed and does not say why.
    Message(&'static str),
    /// The command's data as JSON, with the words before the error of one that failed.
    Data(&'static str),
    /// The command's message, with the words before the error of one that failed, and what to say when a
    /// command has no message.
    MessageOr(&'static str, &'static str),
}

/// The command behind a tool, and which arguments it gets, in the order it gets them.
pub(crate) struct Forward {
    command: &'static str,
    params: Vec<(&'static str, Missing)>,
    facts: CallFacts,
    annotate: Annotate,
    reply: Reply,
}

impl Forward {
    /// `fallback` is the error of a command that failed and does not say why.
    pub(crate) fn to(command: &'static str, fallback: &'static str) -> Self {
        Self {
            command,
            params: Vec::new(),
            facts: CallFacts::default(),
            annotate: Annotate::OtherProjects,
            reply: Reply::Message(fallback),
        }
    }

    /// `name`, for each of these.
    pub(crate) fn pass<const COUNT: usize>(mut self, names: [&'static str; COUNT]) -> Self {
        self.params
            .extend(names.map(|name| (name, Missing::AsGiven)));
        self
    }

    /// `name: name ?? null`, for each of these.
    pub(crate) fn or_null<const COUNT: usize>(mut self, names: [&'static str; COUNT]) -> Self {
        self.params
            .extend(names.map(|name| (name, Missing::Instead(Value::Null))));
        self
    }

    /// `name: name ?? value`
    pub(crate) fn or(mut self, name: &'static str, value: impl Into<Value>) -> Self {
        self.params.push((name, Missing::Instead(value.into())));
        self
    }

    /// Who calls, for the commands that ask.
    pub(crate) fn by(mut self, facts: &CallFacts) -> Self {
        self.facts = facts.clone();
        self
    }

    /// The answer names its project, the caller's own included.
    pub(crate) fn always_annotated(mut self) -> Self {
        self.annotate = Annotate::Always;
        self
    }

    /// The answer is the command's data. The fallback becomes the words before its error.
    pub(crate) fn replies_with_data(mut self) -> Self {
        if let Reply::Message(words) = self.reply {
            self.reply = Reply::Data(words);
        }
        self
    }

    /// The answer is the command's message, else `nothing`. The fallback becomes the words before its error.
    pub(crate) fn replies_with_message_or(mut self, nothing: &'static str) -> Self {
        if let Reply::Message(words) = self.reply {
            self.reply = Reply::MessageOr(words, nothing);
        }
        self
    }

    fn params_of(&self, mut arguments: Map<String, Value>) -> Map<String, Value> {
        let given = |(name, missing): &(&'static str, Missing)| {
            let value = match (arguments.shift_remove(*name), missing) {
                (None | Some(Value::Null), Missing::Instead(value)) => value.clone(),
                (value, _) => value?,
            };
            Some(((*name).to_owned(), value))
        };
        self.params.iter().filter_map(given).collect()
    }

    async fn answer(&self, call: ToolCall, project: &ResolvedProject) -> ToolResult {
        let mut facts = self.facts.clone();
        if call
            .arguments
            .text("project")
            .is_some_and(|project| !trim(project).is_empty())
        {
            facts.own_board_task_id = None;
        }
        let params = self.params_of(call.arguments);
        match self.reply {
            Reply::Message(fallback) => project.call(self.command, params, facts, fallback).await,
            Reply::Data(words) => {
                let response = project.run(self.command, params, facts).await;
                if response.success {
                    ToolResult::text(stringify_pretty(&response.data))
                } else {
                    failed(words, response.error)
                }
            }
            Reply::MessageOr(words, nothing) => {
                let response = project.run(self.command, params, facts).await;
                if response.success {
                    ToolResult::text(response.message.unwrap_or_else(|| nothing.to_owned()))
                } else {
                    failed(words, response.error)
                }
            }
        }
    }
}

impl Forward {
    /// Calls the command in the project the call names.
    pub(crate) async fn run(&self, resolver: &RequestResolver, call: ToolCall) -> Answer {
        let selector = call.arguments.text("project").map(str::to_owned);
        with_annotated_project(
            resolver,
            selector.as_deref(),
            self.annotate,
            |project| async move { Ok(self.answer(call, &project).await) },
        )
        .await
    }
}

impl Toolbox {
    /// Adds a tool that works in the project its argument `project` names.
    pub(crate) fn add_in_project<Run, Work>(
        &mut self,
        resolver: &Arc<RequestResolver>,
        definition: Definition,
        annotate: Annotate,
        run: Run,
    ) where
        Run: Fn(ToolCall, ResolvedProject) -> Work + Send + Sync + 'static,
        Work: Future<Output = Answer> + Send + 'static,
    {
        let (resolver, run) = (Arc::clone(resolver), Arc::new(run));
        self.add(definition, move |call| {
            let (resolver, run) = (Arc::clone(&resolver), Arc::clone(&run));
            async move {
                let selector = call.arguments.text("project").map(str::to_owned);
                with_annotated_project(&resolver, selector.as_deref(), annotate, |project| {
                    run(call, project)
                })
                .await
            }
        });
    }

    /// Adds a tool that hands its arguments to a command.
    pub(crate) fn forward(
        &mut self,
        resolver: &Arc<RequestResolver>,
        definition: Definition,
        forward: Forward,
    ) {
        let (resolver, forward) = (Arc::clone(resolver), Arc::new(forward));
        self.add(definition, move |call| {
            let (resolver, forward) = (Arc::clone(&resolver), Arc::clone(&forward));
            async move { forward.run(&resolver, call).await }
        });
    }
}
