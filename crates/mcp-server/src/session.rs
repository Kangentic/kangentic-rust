//! Runs the messages of one HTTP request and collects their answers.
//!
//! `rmcp` runs the tool calls: all at once, each with a signal that says when its agent took it back.
//! What an agent can send and what it reads stays with [`crate::protocol`], because `rmcp` words both
//! another way.

use std::convert::Infallible;
use std::future::{Future, pending, ready};
use std::vec;

use rmcp::model::{
    CallToolRequest, CallToolRequestParams, CancelledNotification, CancelledNotificationParam,
    ClientNotification, ClientRequest, CustomResult, ErrorCode, ErrorData, InitializeResult, JsonRpcMessage,
    RequestId, ServerResult,
};
use rmcp::service::{
    NotificationContext, RequestContext, RxJsonRpcMessage, TxJsonRpcMessage, serve_directly,
};
use rmcp::transport::Transport;
use rmcp::{RoleServer, Service};
use serde_json::{Map, Value};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::protocol::{Message, Reply, Request, SharedTools, Step};
use crate::tool::{ToolCall, ToolResult};

/// The answer to the requests in `messages`: one message, or a list when there are several ids.
///
/// It never comes when a message of the same HTTP request takes one of them back, which is what the
/// original does. A tool that started runs to its end, whether or not anyone still waits for this.
pub(crate) async fn answer(tools: SharedTools, messages: Vec<Message>) -> Value {
    let (reply, answered) = oneshot::channel();
    // A task of its own, so that a client that hangs up does not stop a tool halfway.
    tokio::spawn(run(tools, messages, reply));
    match answered.await {
        Ok(answer) => answer,
        Err(_) => pending().await,
    }
}

async fn run(tools: SharedTools, messages: Vec<Message>, reply: oneshot::Sender<Value>) {
    let mut requests = Vec::new();
    let mut taken_back = Vec::new();
    for message in messages {
        match message {
            Message::Request(request) => requests.push(request),
            Message::Cancel(id) => taken_back.push(id),
            Message::Other => {}
        }
    }
    // The original keeps one signal per id, so only the last request of an id can be taken back.
    let is_taken_back = |index: usize, request: &Request| {
        let is_same = |later: &Request| later.is_known() && later.id == request.id;
        request.is_known() && taken_back.contains(&request.id) && !requests[index + 1..].iter().any(is_same)
    };
    let mut answers = Answers::new(&requests, reply);
    let mut calls = Vec::new();
    // It answers a method it does not know at once, before the requests it has to think about.
    let (known, unknown): (Vec<_>, Vec<_>) = requests
        .iter()
        .enumerate()
        .partition(|(_, request)| request.is_known());
    for (index, request) in unknown.into_iter().chain(known) {
        let is_taken_back = is_taken_back(index, request);
        match request.step(&tools) {
            Step::Answer(reply) if !is_taken_back => answers.add(&request.id, reply),
            Step::Answer(_) => {}
            Step::Call { name, arguments } => calls.push(Call {
                index,
                name,
                arguments,
                is_taken_back,
            }),
        }
    }
    if !calls.is_empty() {
        run_calls(tools, calls, |index, result| {
            if let Some(request) = requests.get(index) {
                answers.add(&request.id, Reply::Result(result));
            }
        })
        .await;
    }
}

/// The answers so far, one for each id.
struct Answers {
    by_id: Vec<(Value, Option<Value>)>,
    reply: Option<oneshot::Sender<Value>>,
}

impl Answers {
    fn new(requests: &[Request], reply: oneshot::Sender<Value>) -> Self {
        let mut by_id: Vec<(Value, Option<Value>)> = Vec::new();
        for request in requests {
            if !by_id.iter().any(|(id, _)| *id == request.id) {
                by_id.push((request.id.clone(), None));
            }
        }
        Self {
            by_id,
            reply: Some(reply),
        }
    }

    /// Keeps an answer, and sends them all once every id has one.
    fn add(&mut self, id: &Value, reply: Reply) {
        if let Some((id, answer)) = self.by_id.iter_mut().find(|(known, _)| known == id) {
            *answer = Some(reply.into_message(id.clone()));
        }
        if self.by_id.iter().any(|(_, answer)| answer.is_none()) {
            return;
        }
        if let Some(reply) = self.reply.take() {
            let mut answers: Vec<Value> = self
                .by_id
                .iter()
                .filter_map(|(_, answer)| answer.clone())
                .collect();
            let answer = if answers.len() == 1 {
                answers.remove(0)
            } else {
                Value::Array(answers)
            };
            // Nobody listens any more once the client hung up.
            let _ = reply.send(answer);
        }
    }
}

struct Call {
    index: usize,
    name: String,
    arguments: Map<String, Value>,
    is_taken_back: bool,
}

/// Runs the calls and reports each result, until every call that was not taken back has one.
async fn run_calls(tools: SharedTools, calls: Vec<Call>, mut report: impl FnMut(usize, Value)) {
    let mut open = calls.iter().filter(|call| !call.is_taken_back).count();
    let cancels: Vec<_> = calls
        .iter()
        .filter(|call| call.is_taken_back)
        .map(|call| {
            let params = CancelledNotificationParam::new(Some(rmcp_id(call.index)), None);
            JsonRpcMessage::notification(ClientNotification::CancelledNotification(
                CancelledNotification::new(params),
            ))
        })
        .collect();
    let requests = calls.into_iter().map(|call| {
        let params = CallToolRequestParams::new(call.name).with_arguments(call.arguments);
        JsonRpcMessage::request(
            ClientRequest::CallToolRequest(CallToolRequest::new(params)),
            rmcp_id(call.index),
        )
    });
    let messages: Vec<_> = requests.chain(cancels).collect();
    let (results, mut arrived) = mpsc::unbounded_channel();
    let all_answered = CancellationToken::new();
    let batch = Batch {
        messages: messages.into_iter(),
        results,
        all_answered: all_answered.clone(),
    };
    let running = serve_directly(ToolRunner { tools }, batch, None);
    while open > 0 {
        let Some((index, result)) = arrived.recv().await else {
            break;
        };
        open -= 1;
        report(index, result);
    }
    all_answered.cancel();
    if let Err(error) = running.waiting().await {
        tracing::error!(%error, "the tool calls of a request ended early");
    }
}

/// The number `rmcp` knows a call by. The agent's own ids may repeat, and may be a text.
fn rmcp_id(index: usize) -> RequestId {
    RequestId::Number(i64::try_from(index).unwrap_or(i64::MAX))
}

/// The tool calls of one HTTP request, as a connection `rmcp` reads from and writes to.
struct Batch {
    messages: vec::IntoIter<RxJsonRpcMessage<RoleServer>>,
    results: mpsc::UnboundedSender<(usize, Value)>,
    all_answered: CancellationToken,
}

impl Transport<RoleServer> for Batch {
    type Error = Infallible;

    fn send(
        &mut self,
        message: TxJsonRpcMessage<RoleServer>,
    ) -> impl Future<Output = Result<(), Infallible>> + Send + 'static {
        let sent = match message {
            JsonRpcMessage::Response(response) => match response.result {
                ServerResult::CustomResult(CustomResult(result)) => Some((response.id, result)),
                _ => None,
            },
            // `ToolRunner` answers every call with a result. An answer all the same, so nobody waits.
            JsonRpcMessage::Error(error) => error
                .id
                .map(|id| (id, ToolResult::error(error.error.message).to_json())),
            _ => None,
        };
        if let Some((RequestId::Number(id), result)) = sent
            && let Ok(index) = usize::try_from(id)
        {
            let _ = self.results.send((index, result));
        }
        ready(Ok(()))
    }

    async fn receive(&mut self) -> Option<RxJsonRpcMessage<RoleServer>> {
        if let Some(message) = self.messages.next() {
            return Some(message);
        }
        // The end of the messages would give the tools five more seconds, and some take minutes.
        self.all_answered.cancelled().await;
        None
    }

    async fn close(&mut self) -> Result<(), Infallible> {
        Ok(())
    }
}

struct ToolRunner {
    tools: SharedTools,
}

impl Service<RoleServer> for ToolRunner {
    async fn handle_request(
        &self,
        request: ClientRequest,
        context: RequestContext<RoleServer>,
    ) -> Result<ServerResult, ErrorData> {
        let ClientRequest::CallToolRequest(request) = request else {
            return Err(ErrorData::new(
                ErrorCode::METHOD_NOT_FOUND,
                "Method not found",
                None,
            ));
        };
        let tools = self.tools.clone();
        let call = ToolCall {
            arguments: request.params.arguments.unwrap_or_default(),
            cancelled: context.ct,
        };
        let name = request.params.name;
        // A task of its own, so that a panic in a tool becomes an answer.
        let work = tokio::spawn(async move {
            match tools.by_name.get(name.as_ref()) {
                Some(tool) => tool
                    .answer(call)
                    .await
                    .unwrap_or_else(|failure| ToolResult::error(failure.message())),
                None => ToolResult::error(format!("Tool {name} not found")),
            }
        });
        let result = work.await.unwrap_or_else(|error| {
            tracing::error!(%error, "a tool panicked");
            ToolResult::error("Internal error")
        });
        Ok(ServerResult::CustomResult(CustomResult::new(result.to_json())))
    }

    async fn handle_notification(
        &self,
        _: ClientNotification,
        _: NotificationContext<RoleServer>,
    ) -> Result<(), ErrorData> {
        Ok(())
    }

    /// Nobody asks: `initialize` never reaches `rmcp`.
    fn get_info(&self) -> InitializeResult {
        InitializeResult::default()
    }
}
