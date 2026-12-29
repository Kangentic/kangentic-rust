//! Runs the messages of one HTTP request and collects their answers.
//!
//! `rmcp` runs the tool calls, all at once, and hands each its signal.
//! What an agent can send and what it reads stays with [`crate::protocol`], because `rmcp` words both
//! another way.

use std::convert::Infallible;
use std::future::{Future, pending, ready};
use std::vec;

use rmcp::model::{
    CallToolRequest, CallToolRequestParams, ClientNotification, ClientRequest, CustomResult,
    ErrorCode, ErrorData, InitializeResult, JsonRpcMessage, JsonRpcResponse, RequestId,
    ServerResult,
};
use rmcp::service::{
    NotificationContext, RequestContext, RxJsonRpcMessage, TxJsonRpcMessage, serve_directly,
};
use rmcp::transport::Transport;
use rmcp::{RoleServer, Service};
use serde_json::{Map, Value};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::protocol::{Message, Reply, Request, Step};
use crate::tool::{SharedTools, ToolCall, ToolResult};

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
            Message::Opening | Message::Other => {}
        }
    }
    // The original keeps one signal per id, so only the last request of an id can be taken back.
    let is_taken_back = |index: usize, request: &Request| {
        let is_same = |later: &Request| later.is_known() && later.id == request.id;
        request.is_known()
            && taken_back.contains(&request.id)
            && !requests[index + 1..].iter().any(is_same)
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

/// The answers so far, one for each id. The original keeps one per id too, so of two requests that share
/// an id only one is answered.
struct Answers {
    by_id: Vec<(Value, Option<Value>)>,
    sender: Option<oneshot::Sender<Value>>,
}

impl Answers {
    fn new(requests: &[Request], sender: oneshot::Sender<Value>) -> Self {
        let mut by_id: Vec<(Value, Option<Value>)> = Vec::new();
        for request in requests {
            if !by_id.iter().any(|(id, _)| *id == request.id) {
                by_id.push((request.id.clone(), None));
            }
        }
        Self {
            by_id,
            sender: Some(sender),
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
        if let Some(sender) = self.sender.take() {
            let mut answers: Vec<Value> = std::mem::take(&mut self.by_id)
                .into_iter()
                .filter_map(|(_, answer)| answer)
                .collect();
            let answer = if answers.len() == 1 {
                answers.remove(0)
            } else {
                Value::Array(answers)
            };
            // Nobody listens any more once the client hung up.
            let _ = sender.send(answer);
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
    let taken_back: Vec<usize> = calls
        .iter()
        .filter(|call| call.is_taken_back)
        .map(|call| call.index)
        .collect();
    let mut open = calls.len() - taken_back.len();
    let messages: Vec<_> = calls
        .into_iter()
        .map(|call| {
            let params = CallToolRequestParams::new(call.name).with_arguments(call.arguments);
            JsonRpcMessage::request(
                ClientRequest::CallToolRequest(CallToolRequest::new(params)),
                rmcp_id(call.index),
            )
        })
        .collect();
    let (results, mut arrived) = mpsc::unbounded_channel();
    let all_answered = CancellationToken::new();
    let batch = Batch {
        messages: messages.into_iter(),
        results,
        all_answered: all_answered.clone(),
    };
    let running = serve_directly(
        ToolRunner {
            tools,
            taken_back: taken_back.iter().copied().map(rmcp_id).collect(),
        },
        batch,
        None,
    );
    while open > 0
        && let Some((index, result)) = arrived.recv().await
    {
        if taken_back.contains(&index) {
            continue;
        }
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
            JsonRpcMessage::Response(JsonRpcResponse {
                id,
                result: ServerResult::CustomResult(CustomResult(result)),
                ..
            }) => Some((id, result)),
            // `ToolRunner` answers every call with a result. An answer all the same, so nobody waits.
            JsonRpcMessage::Error(error) => error
                .id
                .map(|id| (id, ToolResult::error(error.error.message).into_json())),
            _ => None,
        };
        if let Some((RequestId::Number(id), result)) = sent
            && let Ok(index) = usize::try_from(id)
        {
            // Nobody listens any more once every call that counts has its answer.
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
    taken_back: Vec<RequestId>,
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
        // The original reads the whole HTTP request before a tool starts, so a call it takes back starts
        // with its signal set.
        if self.taken_back.contains(&context.id) {
            context.ct.cancel();
        }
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
        Ok(ServerResult::CustomResult(CustomResult::new(
            result.into_json(),
        )))
    }

    async fn handle_notification(
        &self,
        _: ClientNotification,
        _: NotificationContext<RoleServer>,
    ) -> Result<(), ErrorData> {
        Ok(())
    }

    /// Nobody asks, because `initialize` never reaches `rmcp`.
    fn get_info(&self) -> InitializeResult {
        InitializeResult::default()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::protocol::read;
    use crate::schema::{object, string};
    use crate::{Definition, Tools};
    use rmcp::model::{InitializedNotification, ListToolsRequest};
    use serde_json::json;

    /// The original reads the whole HTTP request before a tool starts, so the first look at the signal
    /// already tells. Several threads and many rounds, because a signal that comes late is a race.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn only_the_call_taken_back_starts_with_its_signal_set() {
        for _ in 0..200 {
            let (said, mut heard) = mpsc::unbounded_channel();
            let tool = Definition::new("look")
                .arguments(object().field("name", string()))
                .run(move |call| {
                    let said = said.clone();
                    async move {
                        let is_cancelled = call.cancelled.is_cancelled();
                        said.send((call.arguments["name"].clone(), is_cancelled))?;
                        Ok(ToolResult::text("done"))
                    }
                });
            let mut tools = Tools::default();
            tools.add(tool).unwrap();
            let call = |id: u8, name: &str| json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": "look", "arguments": { "name": name } } });
            let cancel = json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 2 } });
            let messages = [call(1, "kept"), call(2, "taken back"), cancel];
            let messages = messages
                .iter()
                .map(|message| read(message).unwrap())
                .collect();
            let waiting = tokio::spawn(answer(Arc::new(tools), messages));
            let mut seen = [heard.recv().await.unwrap(), heard.recv().await.unwrap()];
            seen.sort_by_key(|(_, is_cancelled)| *is_cancelled);
            assert_eq!(seen, [(json!("kept"), false), (json!("taken back"), true)]);
            waiting.abort();
        }
    }

    /// The protocol lets none of these through today. If one ever gets there, it is answered, because the
    /// client would wait for ever.
    #[tokio::test]
    async fn what_no_tool_can_answer_is_an_error_and_never_silence() {
        let (results, mut arrived) = mpsc::unbounded_channel();
        let all_answered = CancellationToken::new();
        let gone = CallToolRequest::new(CallToolRequestParams::new("gone"));
        let messages: Vec<RxJsonRpcMessage<RoleServer>> = vec![
            JsonRpcMessage::notification(ClientNotification::InitializedNotification(
                InitializedNotification::default(),
            )),
            JsonRpcMessage::request(
                ClientRequest::ListToolsRequest(ListToolsRequest::default()),
                rmcp_id(4),
            ),
            JsonRpcMessage::request(ClientRequest::CallToolRequest(gone), rmcp_id(5)),
        ];
        let batch = Batch {
            messages: messages.into_iter(),
            results,
            all_answered: all_answered.clone(),
        };
        let runner = ToolRunner {
            tools: Arc::new(Tools::default()),
            taken_back: Vec::new(),
        };
        let running = serve_directly(runner, batch, None);
        let mut answers = [arrived.recv().await.unwrap(), arrived.recv().await.unwrap()];
        answers.sort_by_key(|(index, _)| *index);
        let error = |words: &str| ToolResult::error(words).into_json();
        assert_eq!(
            answers,
            [
                (4, error("Method not found")),
                (5, error("Tool gone not found"))
            ]
        );
        all_answered.cancel();
        running.waiting().await.unwrap();
        assert_eq!(arrived.recv().await, None);
    }

    /// The clock is paused, so the first call ends only once the second one's result has gone everywhere.
    #[tokio::test(start_paused = true)]
    async fn the_result_of_a_call_taken_back_is_never_the_answer() {
        let tool = Definition::new("look").run(|call| async move {
            if call.cancelled.is_cancelled() {
                return Ok(ToolResult::text("taken back"));
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            Ok(ToolResult::text("kept"))
        });
        let mut tools = Tools::default();
        tools.add(tool).unwrap();
        let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "look" } });
        // Of two requests with one id, the last is the one taken back.
        let cancel = json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 1 } });
        let messages = [&call, &call, &cancel].map(|message| read(message).unwrap());
        let answer = answer(Arc::new(tools), messages.into()).await;
        assert_eq!(answer["result"]["content"][0]["text"], "kept");
    }
}
