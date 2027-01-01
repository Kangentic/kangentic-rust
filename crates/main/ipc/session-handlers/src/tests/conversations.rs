//! The messages of `fixtures/record/hosts.ts` that read a conversation.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_config::outside::Later;
use kangentic_retrieval_index::remote_targets::{RemoteExecutionAgents, RemoteTargets};
use kangentic_retrieval_index::worker::calls::{
    CallError, CallTimeout, RetrievalCalls, WorkerFailure,
};
use kangentic_shared_types::ResolvedExecutionTarget;
use kangentic_workflows::agent::agent_app::Background;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::bench::{Answer, Bench, Values, replay};
use super::world::{FakeApp, World};
use crate::transcripts::{AgentNames, TranscriptMessages};

thread_local! {
    /// The app of the list that runs. The search worker's stand-in has to be `Send`, so it cannot hold the app.
    static APP: RefCell<Option<Rc<FakeApp>>> = const { RefCell::new(None) };
}

/// The search worker, which the app of this thread answers for.
pub(super) struct FakeIndex(&'static str);

impl FakeIndex {
    pub(super) fn of(fake: &Rc<FakeApp>) -> Arc<Self> {
        Self::named(fake, "ask-worker")
    }

    /// The one of a recorder that writes a question down under another name.
    pub(super) fn named(fake: &Rc<FakeApp>, name: &'static str) -> Arc<Self> {
        APP.set(Some(fake.clone()));
        Arc::new(Self(name))
    }
}

fn failure(message: String) -> CallError {
    if message.starts_with("unavailable") {
        return CallError::Unavailable(message);
    }
    CallError::Failed(WorkerFailure {
        message,
        name: None,
        code: None,
    })
}

impl RetrievalCalls for FakeIndex {
    fn send(
        &self,
        method: &'static str,
        params: Value,
        timeout: CallTimeout,
    ) -> Later<Result<Value, CallError>> {
        assert_eq!(timeout, CallTimeout::Interactive);
        let app = APP.with_borrow(|app| app.clone().unwrap());
        let reading = app.later(self.0, json!([method, params]));
        let (tell, told) = oneshot::channel();
        app.bench.spawn(Box::pin(async move {
            // The one who asked may be gone.
            let _ = tell.send(reading.await.map_err(|error| failure(error.to_string())));
        }));
        Box::pin(async move { told.await.unwrap() })
    }

    fn notify_running(&self, _: &'static str, _: Value) {
        unreachable!()
    }

    fn unavailable_reason(&self) -> Option<String> {
        unreachable!()
    }
}

impl RemoteExecutionAgents for FakeApp {
    fn names(&self) -> Vec<String> {
        let targets: RemoteTargets = self.quiet("targets", "").unwrap_or_default();
        targets.into_iter().map(|agent| agent.adapter).collect()
    }

    fn known_targets(&self, agent: &str) -> Vec<(String, ResolvedExecutionTarget)> {
        let targets: RemoteTargets = self.quiet("targets", "").unwrap_or_default();
        let known = targets.into_iter().find(|known| known.adapter == agent);
        known.map(|known| known.targets).unwrap_or_default()
    }

    fn adopt_targets(&self, _: &str, _: Vec<(String, ResolvedExecutionTarget)>) {
        unreachable!()
    }
}

impl AgentNames for FakeApp {
    fn display_name(&self, session_type: &str) -> Option<String> {
        (session_type == "claude_agent").then(|| "Claude Code".to_owned())
    }
}

fn app(bench: &Rc<Bench>, world: World) -> TranscriptMessages {
    let fake = FakeApp::new(bench, world);
    TranscriptMessages {
        repos: fake.repos(),
        sessions: fake.clone(),
        retrieval: FakeIndex::of(&fake),
        remote_agents: fake.clone(),
        names: fake.clone(),
        reports: fake,
    }
}

fn call(messages: &TranscriptMessages, method: &str, values: &Values<'_>) -> Answer {
    assert_eq!(method, "send");
    let (messages, channel) = (messages.clone(), values.text(0));
    if channel == "transcript:listSessions" {
        let project_id: Option<String> = values.get(2);
        let sessions = messages.sessions_of(&values.text(1), project_id.as_deref());
        return Answer::Now(sessions.map(|sessions| json!(sessions)));
    }
    let request: Value = values.get(1);
    Answer::later(async move {
        Ok(match channel.as_str() {
            "transcript:get" => json!(messages.get(&serde_json::from_value(request)?).await?),
            "transcript:page" => json!(messages.page(&request).await?),
            "transcript:locate" => json!(messages.locate(&request).await?),
            "transcript:timeline" => json!(messages.timeline(&request).await),
            other => panic!("nothing listens to {other}"),
        })
    })
}

#[test]
fn reads_conversations_through_the_search_worker() {
    replay("conversations", app, call);
}
