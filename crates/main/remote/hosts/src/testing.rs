//! What the tests of several modules share: the words of an error, and a host that answers from a list, as
//! `fixtures/host-access.ts` has them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use indexmap::IndexMap;
use kangentic_analytics::analytics::handled_report::RanForBucket;
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::{
    HostCommandRequest, HostCommandResult, HostFileWrite, HostWriteResult, JsonPatchRequest,
    JsonPatchResult, PathPresence, ReadFileResult, RemoveFilesResult,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use crate::error::{HostError, Result};
use crate::files::host_files::HostFiles;
use crate::files::host_transfer::{HostAccess, HostCommandAccess};
use crate::lock;
use crate::report::{ReportSource, Reporter};

pub fn sum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0, |total, byte| {
        (total * 31 + u64::from(*byte)) % 1_000_000_007
    })
}

pub fn describe_error(error: &HostError) -> Value {
    let mut told = json!({ "name": error.name(), "message": error.message() });
    if let Some(code) = error.code() {
        told["code"] = code.into();
    }
    if error.is_refusal() {
        told["refusal"] = true.into();
    }
    if let Some(cause) = &error.error.cause {
        told["cause"] = json!({ "name": cause.name, "message": cause.message });
    }
    told
}

pub fn outcome_of<T: Serialize>(outcome: &Result<T>) -> Map<String, Value> {
    let (key, value) = match outcome {
        Ok(returned) => ("returned", json!(returned)),
        Err(error) => ("threw", describe_error(error)),
    };
    Map::from_iter([(key.to_owned(), value)])
}

/// Everything that can go on now has gone on.
pub async fn settle() {
    for _ in 0..60 {
        tokio::task::yield_now().await;
    }
}

/// Runs a test outside `#[tokio::test]`, with the clock held.
pub fn run_in_order(test: impl Future<Output = ()>) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap();
    runtime.block_on(test);
}

/// Everything that can go on now has gone on, a long row of looks at the disk included.
pub async fn settle_in_order() {
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
}

/// A millisecond at a time, so each timer goes off at its own.
pub async fn advance(ms: u64) {
    for _ in 0..ms {
        tokio::time::advance(Duration::from_millis(1)).await;
        for _ in 0..4 {
            tokio::task::yield_now().await;
        }
    }
}

/// Reports nothing, as with error reports off.
pub struct NoReports;

impl Reporter for NoReports {
    fn report(&self, _: ReportSource, _: &HostError, _: &str, _: Option<RanForBucket>) -> bool {
        false
    }
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Reply {
    pub throws: Option<String>,
    pub holds: Option<u64>,
    pub at_most: Option<u64>,
    /// Git printed this many bytes, and the answer to a run ends with the first of them.
    pub prints: Option<u64>,
    /// Missing is 0, and `null` is no code.
    #[serde(deserialize_with = "present")]
    pub code: Option<Option<i64>>,
    pub stdout: Option<String>,
    pub stderr: String,
    pub timed_out: bool,
    pub error: Option<String>,
}

fn present<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<Option<i64>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

impl Reply {
    pub fn result(&self, stdout: String) -> Result<HostCommandResult> {
        if let Some(message) = &self.throws {
            return Err(HostError::new(message));
        }
        Ok(HostCommandResult {
            code: self.code.unwrap_or(Some(0)),
            stdout,
            stderr: self.stderr.clone(),
            timed_out: self.timed_out,
            error: self.error.clone(),
        })
    }
}

/// What a step says one answer is.
#[derive(Clone, Deserialize)]
pub struct Answer {
    pub value: Option<Value>,
    pub throws: Option<String>,
    /// The code of what it throws.
    pub code: Option<String>,
}

struct InTurn<Method> {
    next: HashMap<Method, VecDeque<Answer>>,
    always: HashMap<Method, Answer>,
    holding: HashSet<Method>,
    gates: VecDeque<oneshot::Sender<()>>,
}

/// Answers by method, which a test queues, holds and lets go.
pub struct Answers<Method>(Arc<Mutex<InTurn<Method>>>);

impl<Method> Clone for Answers<Method> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<Method> Default for Answers<Method> {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(InTurn {
            next: HashMap::new(),
            always: HashMap::new(),
            holding: HashSet::new(),
            gates: VecDeque::new(),
        })))
    }
}

impl<Method: Copy + Eq + Hash + Send + 'static> Answers<Method> {
    /// The next answer that was queued for the method, or else the `usual` one.
    pub fn ask<T: DeserializeOwned + Send + 'static>(
        &self,
        method: Method,
        usual: impl FnOnce() -> Result<Value> + Send + 'static,
    ) -> Later<Result<T>> {
        let gate = {
            let mut state = lock(&self.0);
            state.holding.contains(&method).then(|| {
                let (free, freed) = oneshot::channel();
                state.gates.push_back(free);
                freed
            })
        };
        let state = self.0.clone();
        let pick = move || {
            let queued = {
                let mut state = lock(&state);
                let next = state.next.get_mut(&method).and_then(VecDeque::pop_front);
                next.or_else(|| state.always.get(&method).cloned())
            };
            let answer = match queued {
                Some(Answer {
                    throws: Some(message),
                    code,
                    ..
                }) => {
                    let mut error = HostError::new(message);
                    error.error.code = code;
                    Err(error)
                }
                Some(Answer { value, .. }) => Ok(value.unwrap_or_default()),
                None => usual(),
            };
            answer.map(|value| serde_json::from_value(value).unwrap())
        };
        // An `await` in the original gives way once, however soon the answer is there.
        let Some(gate) = gate else {
            let (picked, turn) = (pick(), tokio::spawn(async {}));
            return Box::pin(async move {
                turn.await.unwrap();
                picked
            });
        };
        Box::pin(async move {
            gate.await.unwrap();
            pick()
        })
    }

    pub fn queue(&self, method: Method, answer: Answer, always: bool) {
        let mut state = lock(&self.0);
        if always {
            state.always.insert(method, answer);
        } else {
            state.next.entry(method).or_default().push_back(answer);
        }
    }

    pub fn hold(&self, method: Method) {
        lock(&self.0).holding.insert(method);
    }

    pub fn unhold(&self, method: Method) {
        lock(&self.0).holding.remove(&method);
    }

    /// Lets the oldest held call go on.
    pub fn free(&self) {
        let gate = lock(&self.0).gates.pop_front().unwrap();
        gate.send(()).unwrap();
    }
}

pub fn byte_at(index: u64) -> u8 {
    ((index * 31 + (index >> 8)) % 256) as u8
}

fn is_transfer_id(arg: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    arg.len() >= 10
        && arg.bytes().all(is_plain)
        && arg.bytes().any(|byte| byte.is_ascii_lowercase())
}

const SUMMED_SCRIPTS: [&str; 3] = ["kangentic-transfer", "kangentic-git", "kangentic-worktree"];

type OnAsked = Box<dyn Fn(usize) + Send + Sync>;

/// A host that gives one answer after the other, and the last one again and again.
#[derive(Default)]
pub struct FakeHost {
    pub replies: Vec<Reply>,
    pub asked: Mutex<Vec<Value>>,
    pub requests: Mutex<Vec<HostCommandRequest>>,
    ids: Mutex<Vec<String>>,
    pub on_asked: Option<OnAsked>,
    /// How long it takes to answer.
    pub takes: Duration,
    pub at_once: Mutex<(usize, usize)>,
}

impl FakeHost {
    pub fn new(replies: Vec<Reply>) -> Self {
        Self {
            replies,
            ..Self::default()
        }
    }

    pub fn asked(&self) -> Vec<Value> {
        lock(&self.asked).clone()
    }

    /// With its script and what it sends summed up, and a transfer's random name as `ID<n>`.
    fn summary(&self, request: &HostCommandRequest) -> Value {
        let mut ids = lock(&self.ids);
        let mut request = request.clone();
        let is_summed = request
            .args
            .get(2)
            .is_some_and(|name| SUMMED_SCRIPTS.contains(&name.as_str()));
        for (index, arg) in request.args.iter_mut().enumerate() {
            if index == 1 && is_summed {
                *arg = format!("script {}", sum(arg.as_bytes()));
            } else if is_transfer_id(arg) {
                if !ids.contains(arg) {
                    ids.push(arg.clone());
                }
                let place = ids.iter().position(|id| id == arg).unwrap();
                *arg = format!("ID{}", place + 1);
            }
        }
        if let Some(stdin) = &mut request.stdin {
            *stdin = format!("{}:{}", stdin.len(), sum(stdin.as_bytes()));
        }
        json!(request)
    }

    fn answer(&self, request: &HostCommandRequest) -> Result<HostCommandResult> {
        let count = {
            let summary = self.summary(request);
            let mut asked = lock(&self.asked);
            asked.push(summary);
            asked.len()
        };
        lock(&self.requests).push(request.clone());
        let reply = self.replies[(count - 1).min(self.replies.len() - 1)].clone();
        if let Some(on_asked) = &self.on_asked {
            on_asked(count);
        }
        let number = |index: usize| request.args[index].parse::<u64>().unwrap();
        if let Some(size) = reply.prints {
            let count = size.min(number(3)).min(reply.at_most.unwrap_or(size));
            let bytes: Vec<u8> = (0..count).map(byte_at).collect();
            let before = reply.stdout.as_deref().unwrap_or("KG:code:0\n");
            let bytes = STANDARD.encode(bytes);
            let stdout =
                format!("{before}KG:size:{size}\nKG:id:git-12-1700000000\nKG:out:{bytes}\n");
            return reply.result(stdout);
        }
        let stdout = match reply.holds {
            None => reply.stdout.clone().unwrap_or_else(|| "KG:ok\n".to_owned()),
            Some(size) => {
                let (offset, length) = (number(4), number(5));
                let count = length
                    .min(reply.at_most.unwrap_or(length))
                    .min(size.saturating_sub(offset));
                let bytes: Vec<u8> = (offset..offset + count).map(byte_at).collect();
                format!(
                    "welcome\nKG:size:{size}\nKG:out:{}\n",
                    STANDARD.encode(bytes)
                )
            }
        };
        reply.result(stdout)
    }
}

/// [`FakeHost`] as the code sees it.
#[derive(Clone)]
pub struct FakeAccess(pub Arc<FakeHost>);

impl HostCommandAccess for FakeAccess {
    fn run_command(&self, request: HostCommandRequest) -> Later<Result<HostCommandResult>> {
        let host = self.0.clone();
        Box::pin(async move {
            let answer = host.answer(&request);
            {
                let mut at_once = lock(&host.at_once);
                at_once.0 += 1;
                at_once.1 = at_once.1.max(at_once.0);
            }
            if host.takes.is_zero() {
                tokio::task::yield_now().await;
            } else {
                tokio::time::sleep(host.takes).await;
            }
            lock(&host.at_once).0 -= 1;
            answer
        })
    }
}

impl HostFiles for FakeAccess {
    fn read_file(&self, _host_path: &str) -> Later<Result<ReadFileResult>> {
        panic!("no test asks this")
    }

    fn json_patch(&self, _request: &JsonPatchRequest) -> Later<Result<JsonPatchResult>> {
        panic!("no test asks this")
    }

    fn write_files(&self, _files: Vec<HostFileWrite>) -> Later<Result<HostWriteResult>> {
        panic!("no test asks this")
    }

    fn remove_files_as(
        &self,
        _paths: Vec<String>,
        _expect: Option<IndexMap<String, String>>,
    ) -> Later<Result<RemoveFilesResult>> {
        panic!("no test asks this")
    }

    fn presence_of(&self, _paths: Vec<String>) -> Later<Result<Vec<PathPresence>>> {
        panic!("no test asks this")
    }
}

impl HostAccess for FakeAccess {
    fn host_id(&self) -> &str {
        "host-1"
    }

    fn path_presence(&self, _paths: Vec<String>) -> Later<Result<Vec<PathPresence>>> {
        panic!("no test asks this")
    }

    fn remove_files(&self, _paths: Vec<String>) -> Later<Result<RemoveFilesResult>> {
        panic!("no test asks this")
    }

    fn listening_ports(&self) -> Later<Result<Vec<u16>>> {
        panic!("no test asks this")
    }
}
