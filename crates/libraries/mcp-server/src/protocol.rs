//! The messages an agent sends, and the answers that need no tool to run.
//!
//! The shapes are those of `@modelcontextprotocol/sdk` 1.32.3, and so are the words. An agent reads the
//! issues of a malformed request as they are, so the schemas follow the library's key by key.

use std::mem;
use std::sync::LazyLock;

use serde_json::{Map, Value};

use crate::javascript::{OBJECT_MEMBERS, object};
use crate::schema::{
    ObjectSchema, Schema, SchemaExt, any_object, array, boolean, both, limited, literal, number,
    object as fields, one_of, record, string, union, unknown,
};
use crate::tool::{ToolResult, Tools};

const SERVER_NAME: &str = "kangentic";
const SERVER_VERSION: &str = "1.0.0";
pub(crate) const PROTOCOL_VERSIONS: [&str; 5] = [
    "2025-11-25",
    "2025-06-18",
    "2025-03-26",
    "2024-11-05",
    "2024-10-07",
];

pub(crate) const PARSE_ERROR: i32 = -32700;
pub(crate) const INVALID_REQUEST: i32 = -32600;
pub(crate) const CONNECTION_CLOSED: i32 = -32000;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const INTERNAL_ERROR: i32 = -32603;

/// A message that has the shape the protocol asks for.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Message {
    Request(Request),
    /// Takes back the request of this id.
    Cancel(Value),
    /// An `initialize` without an id. The library counts it as one that opens a connection, and answers
    /// nothing.
    Opening,
    /// A notification or an answer. Neither gets a reply.
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Request {
    pub(crate) id: Value,
    pub(crate) method: String,
    params: Option<Value>,
}

/// What a request comes to.
#[derive(Debug)]
pub(crate) enum Step {
    Answer(Reply),
    /// A tool has to run, with arguments that passed its checks.
    Call {
        name: String,
        arguments: Map<String, Value>,
    },
}

#[derive(Debug)]
pub(crate) enum Reply {
    Result(Value),
    Error { code: i32, message: String },
}

impl Reply {
    /// The whole message the agent gets.
    pub(crate) fn into_message(self, id: Value) -> Value {
        let version = Value::from("2.0");
        let message = match self {
            Self::Result(result) => object([("result", result), ("jsonrpc", version), ("id", id)]),
            Self::Error { code, message } => object([
                ("jsonrpc", version),
                ("id", id),
                ("error", error_member(code, &message)),
            ]),
        };
        Value::Object(message)
    }
}

/// An error that belongs to no request.
pub(crate) fn error_message(code: i32, message: &str) -> String {
    let message = object([
        ("jsonrpc", Value::from("2.0")),
        ("error", error_member(code, message)),
        ("id", Value::Null),
    ]);
    Value::Object(message).to_string()
}

fn error_member(code: i32, message: &str) -> Value {
    Value::Object(object([
        ("code", Value::from(code)),
        ("message", Value::from(message)),
    ]))
}

fn id() -> Schema {
    union([string().into(), number().int().into()])
}

fn meta() -> Schema {
    fields()
        .loose()
        .field("progressToken", id().optional())
        .field(
            "io.modelcontextprotocol/related-task",
            fields().field("taskId", string()).optional(),
        )
        .optional()
}

fn params() -> ObjectSchema {
    fields().field("_meta", meta())
}

/// Any request, notification, result or error.
struct MessageShapes {
    request: Schema,
    notification: Schema,
    result: Schema,
    error: Schema,
    cancel: Schema,
}

static MESSAGE_SHAPES: LazyLock<MessageShapes> = LazyLock::new(|| {
    let versioned = || fields().strict().field("jsonrpc", literal("2.0"));
    let error = fields()
        .field("code", number().int())
        .field("message", string())
        .field("data", unknown().optional());
    MessageShapes {
        request: versioned()
            .field("id", id())
            .field("method", string())
            .field("params", params().loose().optional())
            .into(),
        notification: versioned()
            .field("method", string())
            .field("params", params().loose().optional())
            .into(),
        result: versioned()
            .field("id", id())
            .field("result", params().loose())
            .into(),
        error: versioned()
            .field("id", id().optional())
            .field("error", error)
            .into(),
        cancel: params()
            .field("requestId", id().optional())
            .field("reason", string().optional())
            .into(),
    }
});

/// `message` as the protocol reads it, or `None` when it is none.
pub(crate) fn read(message: &Value) -> Option<Message> {
    let shapes = &*MESSAGE_SHAPES;
    let fits = |shape: &Schema| shape.check(message).is_ok();
    let text = |key: &str| {
        message
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    if fits(&shapes.request) {
        return Some(Message::Request(Request {
            id: message.get("id").cloned().unwrap_or_default(),
            method: text("method"),
            params: message.get("params").cloned(),
        }));
    }
    if fits(&shapes.notification) {
        if opens_connection(&text("method"), message.get("params")) {
            return Some(Message::Opening);
        }
        let cancelled = message
            .get("params")
            .filter(|_| text("method") == "notifications/cancelled")
            .and_then(|params| shapes.cancel.check(params).ok()?.get("requestId").cloned())
            // The library asks whether the id is truthy, so a request with the id 0 or an
            // empty text cannot be taken back.
            .filter(|id| id.as_i64() != Some(0) && id.as_str() != Some(""));
        return Some(cancelled.map_or(Message::Other, Message::Cancel));
    }
    (fits(&shapes.result) || fits(&shapes.error)).then_some(Message::Other)
}

/// The requests the server knows, each with what it asks of `params`.
struct RequestShapes {
    initialize: Schema,
    ping: Schema,
    list: Schema,
    call: Schema,
    /// Fits a request that asks to run as a task, which this server does not do.
    asks_for_task: Schema,
}

static REQUEST_SHAPES: LazyLock<RequestShapes> = LazyLock::new(|| {
    let request = |params: Schema| Schema::from(fields().field("params", params));
    RequestShapes {
        initialize: request(
            params()
                .field("protocolVersion", string())
                .field("capabilities", client_capabilities())
                .field("clientInfo", client_info())
                .into(),
        ),
        ping: request(params().optional()),
        list: request(params().field("cursor", string().optional()).optional()),
        call: request(
            params()
                .field("task", task().optional())
                .field("name", string())
                .field("arguments", record(string(), unknown()).optional())
                .into(),
        ),
        asks_for_task: request(fields().field("task", task()).into()),
    }
});

fn task() -> ObjectSchema {
    fields().field("ttl", number().optional())
}

fn client_capabilities() -> ObjectSchema {
    let flags = |keys: &[&str]| {
        keys.iter().fold(fields(), |shape, key| {
            shape.field(*key, any_object().optional())
        })
    };
    let form = both(
        fields().field("applyDefaults", boolean().optional()),
        record(string(), unknown()),
    );
    let elicitation = both(
        fields()
            .field("form", form.optional())
            .field("url", any_object().optional()),
        record(string(), unknown()).optional(),
    );
    let task_requests = fields()
        .loose()
        .field("sampling", flags(&["createMessage"]).loose().optional())
        .field("elicitation", flags(&["create"]).loose().optional());
    let tasks = flags(&["list", "cancel"])
        .loose()
        .field("requests", task_requests.optional());
    let by_name = || limited(record(string(), any_object()));
    fields()
        .field("experimental", by_name().optional())
        .field("sampling", flags(&["context", "tools"]).optional())
        .field("elicitation", elicitation.optional())
        .field(
            "roots",
            fields()
                .field("listChanged", boolean().optional())
                .optional(),
        )
        .field("tasks", tasks.optional())
        .field("extensions", by_name().optional())
}

fn client_info() -> ObjectSchema {
    let icon = fields()
        .field("src", string())
        .field("mimeType", string().optional())
        .field("sizes", limited(array(string())).optional())
        .field("theme", one_of(["light", "dark"]).optional());
    fields()
        .field("name", string())
        .field("title", string().optional())
        .field("icons", limited(array(icon)).optional())
        .field("version", string())
        .field("websiteUrl", string().optional())
        .field("description", string().optional())
}

impl Request {
    /// Whether the server has an answer for this method. One it does not know cannot be taken back.
    pub(crate) fn is_known(&self) -> bool {
        matches!(
            self.method.as_str(),
            "initialize" | "ping" | "tools/list" | "tools/call"
        )
    }

    /// Whether it opens a connection, with everything that takes.
    pub(crate) fn opens_connection(&self) -> bool {
        opens_connection(&self.method, self.params.as_ref())
    }

    fn checked(&self, shape: &Schema) -> Result<Map<String, Value>, Reply> {
        checked(self.params.as_ref(), shape)
    }

    fn asks_for_task(&self) -> bool {
        // Nearly no request does, so the arguments of a tool are not read for it.
        self.params
            .as_ref()
            .is_some_and(|params| params.get("task").is_some())
            && self.checked(&REQUEST_SHAPES.asks_for_task).is_ok()
    }

    /// Answers the request, or says which tool has to run.
    pub(crate) fn step(&self, tools: &Tools) -> Step {
        self.try_step(tools).unwrap_or_else(Step::Answer)
    }

    fn try_step(&self, tools: &Tools) -> Result<Step, Reply> {
        if !self.is_known() {
            return Err(Reply::Error {
                code: METHOD_NOT_FOUND,
                message: "Method not found".to_owned(),
            });
        }
        let shapes = &*REQUEST_SHAPES;
        if self.asks_for_task() {
            return Err(Reply::Error {
                code: INTERNAL_ERROR,
                message: format!(
                    "Server does not support task creation (required for {})",
                    self.method
                ),
            });
        }
        let result = match self.method.as_str() {
            "initialize" => welcome(&self.checked(&shapes.initialize)?, tools),
            "tools/list" => {
                self.checked(&shapes.list)?;
                let list = tools
                    .iter()
                    .map(|tool| tool.definition().to_json())
                    .collect();
                object([("tools", list)])
            }
            "tools/call" => return Ok(call(self.checked(&shapes.call)?, tools)),
            _ => {
                self.checked(&shapes.ping)?;
                Map::new()
            }
        };
        Ok(Step::Answer(Reply::Result(Value::Object(result))))
    }
}

fn opens_connection(method: &str, params: Option<&Value>) -> bool {
    method == "initialize" && checked(params, &REQUEST_SHAPES.initialize).is_ok()
}

/// `params` after the checks, or the answer that says what is wrong with it.
fn checked(params: Option<&Value>, shape: &Schema) -> Result<Map<String, Value>, Reply> {
    let mut request = Map::new();
    if let Some(params) = params {
        request.insert("params".to_owned(), params.clone());
    }
    match shape.check(&Value::Object(request)) {
        Ok(mut request) => Ok(match request.get_mut("params").map(Value::take) {
            Some(Value::Object(params)) => params,
            _ => Map::new(),
        }),
        Err(issues) => Err(Reply::Error {
            code: INTERNAL_ERROR,
            message: issues.to_json_text(),
        }),
    }
}

fn welcome(params: &Map<String, Value>, tools: &Tools) -> Map<String, Value> {
    let asked = params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let version = PROTOCOL_VERSIONS
        .into_iter()
        .find(|version| *version == asked)
        .unwrap_or(PROTOCOL_VERSIONS[0]);
    let changes = Value::Object(object([("listChanged", Value::from(true))]));
    let mut result = object([
        ("protocolVersion", Value::from(version)),
        ("capabilities", Value::Object(object([("tools", changes)]))),
        (
            "serverInfo",
            Value::Object(object([
                ("name", Value::from(SERVER_NAME)),
                ("version", Value::from(SERVER_VERSION)),
            ])),
        ),
    ]);
    if let Some(instructions) = &tools.instructions {
        result.insert(
            "instructions".to_owned(),
            Value::from(instructions.as_str()),
        );
    }
    result
}

fn call(mut params: Map<String, Value>, tools: &Tools) -> Step {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let refused = |problem: String| {
        let result = ToolResult::error(format!("MCP error {INVALID_PARAMS}: {problem}"));
        Step::Answer(Reply::Result(result.into_json()))
    };
    let Some(tool) = tools.by_name.get(&name) else {
        // The original looks a tool up in a plain object, so it takes `toString` for a tool that is off.
        let state = if OBJECT_MEMBERS.contains(&name.as_str()) {
            "disabled"
        } else {
            "not found"
        };
        return refused(format!("Tool {name} {state}"));
    };
    let Some(schema) = tool.definition().argument_schema() else {
        return Step::Call {
            name,
            arguments: Map::new(),
        };
    };
    let given = params
        .remove("arguments")
        .unwrap_or_else(|| Value::Object(Map::new()));
    match schema.check(&given) {
        // A tool's schema is an object, and so is what it gives back.
        Ok(mut checked) => Step::Call {
            name,
            arguments: checked.as_object_mut().map(mem::take).unwrap_or_default(),
        },
        Err(issues) => refused(format!(
            "Input validation error: Invalid arguments for tool {name}: {issues}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_tools;
    use serde_json::json;

    /// The app's handler of such a tool gets no arguments at all, whatever was sent.
    #[test]
    fn a_tool_without_a_schema_gets_no_arguments() {
        let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "bare", "arguments": { "any": 1 } } });
        let Some(Message::Request(request)) = read(&message) else {
            panic!("no request");
        };
        let step = request.step(&test_tools::all());
        assert!(
            matches!(&step, Step::Call { name, arguments } if name == "bare" && arguments.is_empty()),
            "{step:?}"
        );
    }
}
