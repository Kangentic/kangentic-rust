//! How a tool is declared, and what it answers with.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use indexmap::IndexMap;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use tokio_util::sync::CancellationToken;

use crate::javascript::object;
use crate::schema::ObjectSchema;
#[cfg(test)]
use crate::schema::object as object_schema;

type Answer = Result<ToolResult, ToolFailure>;
type Running = Pin<Box<dyn Future<Output = Answer> + Send>>;
/// Reads the JSON of a request.
type Look = Box<dyn FnOnce(&Value) + Send + Sync>;
type Handler = Arc<dyn Fn(ToolCall) -> Running + Send + Sync>;
/// The tools of a request, shared by the calls that run at the same time.
pub(crate) type SharedTools = Arc<Tools>;

/// What a tool tells an agent about itself. [`Definition::run`] makes a [`Tool`] of it.
///
/// ```
/// use kangentic_mcp_server::schema::{SchemaExt, object, string};
/// use kangentic_mcp_server::{Access, Definition, ToolResult};
///
/// #[derive(serde::Deserialize)]
/// struct Arguments {
///     name: String,
/// }
///
/// let tool = Definition::new("greet")
///     .description("Greets someone.")
///     .arguments(object().field("name", string().min(1).describe("Who to greet.")))
///     .access(Access::ReadOnly)
///     .run(|call| async move {
///         let Arguments { name } = call.parse()?;
///         Ok(ToolResult::text(format!("Hello {name}")))
///     });
/// assert_eq!(tool.definition().name(), "greet");
/// ```
#[derive(Debug, Clone)]
pub struct Definition {
    name: String,
    title: Option<String>,
    description: Option<String>,
    arguments: Option<ObjectSchema>,
    access: Option<Access>,
    is_always_loaded: bool,
}

/// Whether a tool changes anything. An agent that plans may call a reading tool without asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    ReadOnly,
    Mutating,
}

impl Definition {
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            title: None,
            description: None,
            arguments: None,
            access: None,
            is_always_loaded: false,
        }
    }

    /// The name a person reads.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// The arguments it takes. A tool without them ignores whatever it is sent.
    #[must_use]
    pub fn arguments(mut self, arguments: ObjectSchema) -> Self {
        self.arguments = Some(arguments);
        self
    }

    #[must_use]
    pub fn access(mut self, access: Access) -> Self {
        self.access = Some(access);
        self
    }

    /// Asks Claude Code to keep the tool in the agent's context from the start.
    #[must_use]
    pub fn always_loaded(mut self) -> Self {
        self.is_always_loaded = true;
        self
    }

    /// The tool that answers a call with `handler`. It gets arguments that passed the checks.
    #[must_use]
    pub fn run<Run, Work>(self, handler: Run) -> Tool
    where
        Run: Fn(ToolCall) -> Work + Send + Sync + 'static,
        Work: Future<Output = Answer> + Send + 'static,
    {
        Tool {
            definition: self,
            handler: Arc::new(move |call| Box::pin(handler(call))),
        }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.access == Some(Access::ReadOnly)
    }

    #[must_use]
    pub fn argument_schema(&self) -> Option<&ObjectSchema> {
        self.arguments.as_ref()
    }

    /// The tool's entry in the list an agent asks for.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut entry = object([("name", Value::from(self.name.as_str()))]);
        let mut set = |key: &str, value: Value| entry.insert(key.to_owned(), value);
        if let Some(title) = &self.title {
            set("title", Value::from(title.as_str()));
        }
        if let Some(description) = &self.description {
            set("description", Value::from(description.as_str()));
        }
        let no_arguments = || {
            object([
                ("type", Value::from("object")),
                ("properties", Value::Object(Map::new())),
            ])
            .into()
        };
        set(
            "inputSchema",
            self.arguments
                .as_ref()
                .map_or_else(no_arguments, ObjectSchema::to_json_schema),
        );
        if let Some(access) = self.access {
            let is_read_only = Value::from(access == Access::ReadOnly);
            set(
                "annotations",
                object([
                    ("readOnlyHint", is_read_only.clone()),
                    ("idempotentHint", is_read_only),
                ])
                .into(),
            );
        }
        set(
            "execution",
            object([("taskSupport", Value::from("forbidden"))]).into(),
        );
        if self.is_always_loaded {
            set(
                "_meta",
                object([("anthropic/alwaysLoad", Value::from(true))]).into(),
            );
        }
        Value::Object(entry)
    }
}

/// A tool an agent can call.
#[derive(Clone)]
pub struct Tool {
    definition: Definition,
    handler: Handler,
}

impl fmt::Debug for Tool {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Tool")
            .field("definition", &self.definition)
            .finish_non_exhaustive()
    }
}

impl Tool {
    #[must_use]
    pub fn definition(&self) -> &Definition {
        &self.definition
    }

    /// The same tool, telling the agent something else about itself.
    #[must_use]
    pub fn redefine(mut self, change: impl FnOnce(Definition) -> Definition) -> Self {
        self.definition = change(self.definition);
        self
    }

    /// The same tool with `around` in between. `around` gets each call, and the tool to pass it on to.
    #[must_use]
    pub fn wrap<Around, Work>(self, around: Around) -> Self
    where
        Around: Fn(ToolCall, Next) -> Work + Send + Sync + 'static,
        Work: Future<Output = Answer> + Send + 'static,
    {
        let next = Next(self.handler);
        self.definition.run(move |call| around(call, next.clone()))
    }

    pub(crate) async fn answer(&self, call: ToolCall) -> Answer {
        (self.handler)(call).await
    }
}

/// The tool a wrapper stands in front of.
#[derive(Clone)]
pub struct Next(Handler);

impl Next {
    /// Passes a call on.
    ///
    /// # Errors
    /// When the tool failed.
    pub async fn run(&self, call: ToolCall) -> Answer {
        (self.0)(call).await
    }
}

/// One call of a tool.
#[derive(Debug, Clone)]
pub struct ToolCall {
    /// The arguments after the checks, with defaults filled in. A key the schema does not name is gone,
    /// unless the schema keeps those.
    pub arguments: Map<String, Value>,
    /// Whether the agent took the call back, in the HTTP request that holds the call. It is set before the
    /// tool starts or never, as in the original, where a request of its own takes nothing back and neither
    /// does hanging up. The tool still runs to its end.
    pub cancelled: CancellationToken,
}

impl ToolCall {
    /// The arguments as a type of the tool's own.
    ///
    /// # Errors
    /// When the type asks for something the tool's schema does not promise.
    pub fn parse<T: DeserializeOwned>(&self) -> Result<T, ToolFailure> {
        Ok(T::deserialize(&self.arguments)?)
    }
}

/// Why a tool could not answer. The agent reads the text. Any error turns into one with `?`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolFailure(String);

impl ToolFailure {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    #[must_use]
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl<E: std::error::Error> From<E> for ToolFailure {
    fn from(error: E) -> Self {
        Self(error.to_string())
    }
}

/// What a tool answers with.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolResult {
    /// What the agent reads, in order.
    pub content: Vec<Content>,
    /// The same answer as data, for a client that takes it.
    pub structured: Option<Map<String, Value>>,
    /// Notes for the client itself.
    pub meta: Option<Map<String, Value>>,
    /// Whether the call failed. `None` leaves the key out, as most of the app's tools do.
    pub is_error: Option<bool>,
}

/// One part of an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Text(String),
    /// A picture in base64.
    Image {
        data: String,
        mime_type: String,
    },
    Link(ResourceLink),
}

/// A file the client can fetch by itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResourceLink {
    pub uri: String,
    pub name: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub mime_type: Option<String>,
}

impl ToolResult {
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content: vec![Content::Text(text.into())],
            ..Self::default()
        }
    }

    /// An answer that says the call failed.
    #[must_use]
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            is_error: Some(true),
            ..Self::text(text)
        }
    }

    pub(crate) fn into_json(self) -> Value {
        let mut result = Map::new();
        if let Some(meta) = self.meta {
            result.insert("_meta".to_owned(), Value::Object(meta));
        }
        result.insert(
            "content".to_owned(),
            self.content.into_iter().map(Content::into_json).collect(),
        );
        if let Some(structured) = self.structured {
            result.insert("structuredContent".to_owned(), Value::Object(structured));
        }
        if let Some(is_error) = self.is_error {
            result.insert("isError".to_owned(), Value::from(is_error));
        }
        Value::Object(result)
    }
}

impl Content {
    fn into_json(self) -> Value {
        let part = match self {
            Self::Text(text) => {
                object([("type", Value::from("text")), ("text", Value::from(text))])
            }
            Self::Image { data, mime_type } => object([
                ("type", Value::from("image")),
                ("data", Value::from(data)),
                ("mimeType", Value::from(mime_type)),
            ]),
            Self::Link(link) => {
                let mut part = object([("name", Value::from(link.name))]);
                let members = [
                    ("title", link.title),
                    ("uri", Some(link.uri)),
                    ("description", link.description),
                    ("mimeType", link.mime_type),
                    ("type", Some("resource_link".to_owned())),
                ];
                for (key, member) in members {
                    if let Some(member) = member {
                        part.insert(key.to_owned(), Value::from(member));
                    }
                }
                part
            }
        };
        Value::Object(part)
    }
}

/// Everything one caller gets: its tools, and the instructions its agent reads first.
#[derive(Default)]
pub struct Tools {
    pub(crate) instructions: Option<String>,
    pub(crate) by_name: IndexMap<String, Tool>,
    pub(crate) on_message: Option<Look>,
}

/// Two tools of one name.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("Tool {0} is already registered")]
pub struct DuplicateTool(pub String);

impl Tools {
    #[must_use]
    pub fn new(instructions: impl Into<String>) -> Self {
        Self {
            instructions: Some(instructions.into()),
            ..Self::default()
        }
    }

    /// Adds a tool at the end of the list.
    ///
    /// # Errors
    /// When there is one of that name.
    pub fn add(&mut self, tool: Tool) -> Result<(), DuplicateTool> {
        let name = tool.definition.name.clone();
        if self.by_name.contains_key(&name) {
            return Err(DuplicateTool(name));
        }
        self.by_name.insert(name, tool);
        Ok(())
    }

    /// Hands over the JSON of a POST, before the protocol checks it and before any tool runs. So `look` also
    /// sees a message that is then refused. A request with a wrong token, a project nobody knows or broken
    /// JSON never gets here.
    ///
    /// It runs on a thread that serves other requests too, so it must not block.
    #[must_use]
    pub fn on_message(mut self, look: impl FnOnce(&Value) + Send + Sync + 'static) -> Self {
        self.on_message = Some(Box::new(look));
        self
    }

    pub fn iter(&self) -> impl Iterator<Item = &Tool> {
        self.by_name.values()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::string;

    #[test]
    fn a_name_is_taken_once() {
        let tool = |words: &'static str| {
            Definition::new("a").run(move |_| async move { Ok(ToolResult::text(words)) })
        };
        let mut tools = Tools::new("Words.");
        assert_eq!(tools.add(tool("first")), Ok(()));
        assert_eq!(
            tools.add(tool("second")),
            Err(DuplicateTool("a".to_owned()))
        );
        assert_eq!(tools.iter().count(), 1);
    }

    /// `agent-mcp-http` asks both before it gives a tool to the workflow agent.
    #[test]
    fn a_tool_says_its_name_and_whether_it_only_reads() {
        let tool = |definition: Definition| {
            definition.run(|_| async { Ok(ToolResult::text("never runs")) })
        };
        let reads = tool(Definition::new("reads").access(Access::ReadOnly));
        let changes = tool(Definition::new("changes").access(Access::Mutating));
        let silent = tool(Definition::new("silent"));
        let said = [reads, changes, silent].map(|tool| {
            let definition = tool.definition();
            (definition.name().to_owned(), definition.is_read_only())
        });
        let expected = [("reads", true), ("changes", false), ("silent", false)];
        assert_eq!(said, expected.map(|(name, reads)| (name.to_owned(), reads)));
    }

    #[test]
    fn a_tool_prints_what_it_says_about_itself() {
        let tool = Definition::new("greet").run(|_| async { Ok(ToolResult::text("Hello")) });
        let printed = format!("{tool:?}");
        assert!(printed.starts_with("Tool {"), "{printed}");
        assert!(printed.contains("\"greet\""), "{printed}");
    }

    /// What `agent-mcp-http` does to a tool of the workflow agent.
    #[tokio::test]
    async fn a_redefined_tool_keeps_its_work() {
        #[derive(serde::Deserialize)]
        struct Arguments {
            title: String,
        }
        let tool = Definition::new("name")
            .description("Before.")
            .arguments(object_schema().field("project", string()))
            .run(|call| async move { Ok(ToolResult::text(call.parse::<Arguments>()?.title)) })
            .redefine(|definition| {
                let arguments = definition
                    .argument_schema()
                    .cloned()
                    .unwrap_or_else(object_schema);
                definition
                    .description("After.")
                    .arguments(arguments.omit("project"))
            });
        let entry = tool.definition().to_json();
        assert_eq!(entry["description"], "After.");
        assert_eq!(
            entry["inputSchema"]["properties"],
            Value::Object(Map::new())
        );

        let call = |arguments| ToolCall {
            arguments: object([arguments]),
            cancelled: CancellationToken::new(),
        };
        let title = tool.answer(call(("title", Value::from("a")))).await;
        assert_eq!(title, Ok(ToolResult::text("a")));
        let failure = tool
            .answer(call(("title", Value::from(1))))
            .await
            .unwrap_err();
        assert!(
            failure.message().contains("expected a string"),
            "{failure:?}"
        );
    }
}
