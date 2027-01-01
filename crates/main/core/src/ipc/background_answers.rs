//! The runs of an agent that the app makes by itself: the check of a step, a task's name, a drafted text, a task's
//! summary and an answer about the project.
//!
//! They ask the same adapters as everything else. Where no agent starts those find no program, so there such a
//! run says that the agent is not installed.

use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use kangentic_accounts::service::accounts::AccountsOfApp;
use kangentic_accounts::service::{DoubtCause, resolve_background_run_account};
use kangentic_agent_common::agent::cli::agent_detector::{AgentInfo, DetectOptions};
use kangentic_agent_common::agent::prompt::answer_session::{AnswerSession, AnswerStreamEvent};
use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_agent_core::adapter::{self, AgentAdapter, Feature};
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_launch::accounts::AgentAccountSupport;
use kangentic_agent_launch::answer as launch;
use kangentic_agent_mcp_http::request::caller_url::append_answer_caller;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::app::{
    AgentRun, AnswerAgent, AnswerAgents, BackgroundAccounts, BackgroundRunAccount, Failure,
};
use kangentic_automations::{BackgroundCallMeta, BackgroundCalls};
use kangentic_config::outside::Later;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_ipc_handlers::register_all::ipc_context::IpcContext;
use kangentic_ipc_session_handlers::app_thread::{AppThread, app_thread};
use kangentic_ipc_task_lifecycle::app::ToolServer as _;
use kangentic_retrieval_index::answer::answer_run::{
    self as search, AnswerSearch, FindAnswerSearch, PickRunAccount,
};
use kangentic_retrieval_index::app as search_app;
use kangentic_retrieval_index::retrieval_service::{BackgroundCall, RecordCall, RunBackgroundCall};
use kangentic_shared_types::{AgentCallUsage, AgentCapabilities, AnswerCapabilities};

use crate::workflows::workflow_agents::{plain, secret};

/// What a run needs of the desk's thread.
struct OwnRuns {
    calls: BackgroundCalls,
    context: Rc<IpcContext>,
}

/// See the module. A copy is the same one.
#[derive(Clone)]
pub struct BackgroundAnswers {
    registry: Arc<AgentRegistry>,
    accounts: AccountsOfApp,
}

impl BackgroundAnswers {
    pub fn new(registry: &Arc<AgentRegistry>, accounts: &AccountsOfApp) -> Self {
        Self {
            registry: Arc::clone(registry),
            accounts: Arc::clone(accounts),
        }
    }

    /// What the search asks. Has to be called on the desk's thread, inside its `LocalSet`.
    pub fn for_search(&self, calls: &BackgroundCalls, context: &Rc<IpcContext>) -> AnswersOfSearch {
        let (desk, jobs) = app_thread::<OwnRuns>();
        let own = Rc::new(OwnRuns {
            calls: calls.clone(),
            context: Rc::clone(context),
        });
        tokio::task::spawn_local(async move { jobs.serve(&own).await });
        let (registry, accounts, asked) = (
            Arc::clone(&self.registry),
            self.accounts.clone(),
            desk.clone(),
        );
        AnswersOfSearch {
            agents: Arc::new(move || {
                let adapters = registry.adapters();
                adapters
                    .map(|adapter| {
                        Arc::new(Answerer(Arc::clone(adapter))) as Arc<dyn search::AnswerAgent>
                    })
                    .collect()
            }),
            search: Arc::new(move |project_id, chat_id| {
                let project = project_id.to_owned();
                let server = asked.ask(move |own| {
                    let server = own.context.connection(&project)?;
                    Some((server.url, server.token))
                });
                let (url, token) = server.flatten()?;
                Some(AnswerSearch {
                    url: append_answer_caller(&url, chat_id),
                    token: token.0,
                })
            }),
            accounts: Arc::new(move |agent, cli_path| {
                let (accounts, agent, cli_path) =
                    (accounts.clone(), agent.to_owned(), cli_path.to_owned());
                Box::pin(async move {
                    let account =
                        resolve_background_run_account(accounts.get(), &agent, &cli_path).await?;
                    Some(search::BackgroundRunAccount {
                        id: account.id,
                        env: account.env,
                    })
                })
            }),
            record_call: Arc::new(move |call, run| recorded(&desk, call, run)),
        }
    }
}

/// How the search has a question answered, and a summary written.
pub struct AnswersOfSearch {
    pub agents: search::AnswerAgents,
    pub search: FindAnswerSearch,
    pub accounts: PickRunAccount,
    pub record_call: RecordCall,
}

/// Runs a call that the desk writes down when it ends.
fn recorded(
    desk: &AppThread<OwnRuns>,
    call: BackgroundCall,
    run: RunBackgroundCall,
) -> Later<Result<String, search_app::Caught>> {
    let (tell, told) = tokio::sync::oneshot::channel();
    desk.tell(move |own| {
        let meta = BackgroundCallMeta {
            project_id: Some(call.project_id),
            job: call.job,
            task_id: call.task_id,
            swimlane_id: call.swimlane_id,
            agent: call.agent,
            requested_model: call.requested_model,
            effort: call.effort,
        };
        let started = own.calls.start(meta, |on_usage| async move {
            let answer = run(on_usage).await;
            // Whoever wrote the summary gets the error itself. The record needs its words.
            let words = answer.as_ref().err().map(|error| error.message.clone());
            // Nobody waits any more when this fails.
            let _ = tell.send(answer);
            words.map_or(Ok(()), |words| Err(words.into()))
        });
        drop(started.done);
    });
    Box::pin(async move {
        told.await.unwrap_or_else(|_| {
            Err(Box::new(CaughtError {
                name: Some("Error".to_owned()),
                message: "Kangentic is closing.".to_owned(),
                ..CaughtError::default()
            }))
        })
    })
}

impl AnswerAgents for BackgroundAnswers {
    fn list(&self) -> Vec<Rc<dyn AnswerAgent>> {
        let adapters = self.registry.adapters();
        adapters
            .map(|adapter| Rc::new(Answerer(Arc::clone(adapter))) as Rc<dyn AnswerAgent>)
            .collect()
    }
}

impl BackgroundAccounts for BackgroundAnswers {
    fn for_run<'a>(
        &'a self,
        agent: &'a str,
        cli_path: &'a str,
    ) -> LocalBoxFuture<'a, Option<BackgroundRunAccount>> {
        Box::pin(async move {
            let account =
                resolve_background_run_account(self.accounts.get(), agent, cli_path).await?;
            Some(BackgroundRunAccount {
                id: account.id,
                env: secret(account.env),
            })
        })
    }

    fn check_plan_after_failed_run(&self, account_id: &str) {
        if let Some(service) = self.accounts.get() {
            // It goes on when its answer is dropped, and reports its own failure.
            drop(service.check_plan_when_in_doubt(account_id, DoubtCause::FailedRun));
        }
    }
}

/// An agent, as a run of the app's own asks it.
struct Answerer(Arc<dyn AgentAdapter>);

fn has_no(adapter: &dyn AgentAdapter, feature: Feature) -> Caught {
    let message = format!(
        "adapter.{} is not a function ({})",
        feature.member(),
        adapter.name()
    );
    Caught::named("TypeError", &message)
}

/// A run that was stopped has an error of its own type here, and a name there.
fn failure(error: Caught) -> Failure {
    if error.error().name.as_deref() == Some("AbortError") {
        return AbortError.into();
    }
    error.into()
}

fn of_search(error: &Caught) -> search_app::Caught {
    Box::new(error.error().clone())
}

fn request_of(run: AgentRun) -> adapter::AnswerRequest {
    let on_usage = Mutex::new(run.on_usage);
    adapter::AnswerRequest {
        prompt: run.prompt,
        cli_path: run.cli_path,
        cwd: run.cwd,
        model: run.model,
        effort: run.effort,
        on_usage: Some(Arc::new(move |usage: AgentCallUsage| {
            let mut tell = on_usage.lock().unwrap_or_else(PoisonError::into_inner);
            tell(usage);
        })),
        run_directory: Some(run.run_directory),
        account_env: run.account_env.as_ref().map(plain).unwrap_or_default(),
        ..adapter::AnswerRequest::default()
    }
}

impl AnswerAgent for Answerer {
    fn name(&self) -> &str {
        self.0.name()
    }

    fn display_name(&self) -> &str {
        self.0.facts().display_name
    }

    fn answer_capabilities(&self) -> Option<&AnswerCapabilities> {
        self.0.facts().answer_capabilities.as_ref()
    }

    fn can_answer(&self) -> bool {
        self.0.has(Feature::AnswersFromContext)
    }

    fn can_summarize(&self) -> bool {
        self.0.has(Feature::Summarizes)
    }

    fn can_discover_capabilities(&self) -> bool {
        self.0.has(Feature::DiscoversCapabilities)
    }

    fn has_folder_accounts(&self) -> bool {
        matches!(self.0.accounts(), Some(AgentAccountSupport::Folder(_)))
    }

    fn detect<'a>(
        &'a self,
        override_path: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<AgentInfo, Failure>> {
        let detecting = self.0.detect(override_path, DetectOptions::default());
        Box::pin(async move { Ok(detecting.await.map_err(failure)?.as_ref().clone()) })
    }

    fn discover_capabilities<'a>(
        &'a self,
        cli_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<AgentCapabilities>, Failure>> {
        let asking = self.0.discover_capabilities(cli_path, false);
        Box::pin(async move { asking.await.map(Some).map_err(failure) })
    }

    fn answer(&self, run: AgentRun) -> LocalBoxFuture<'_, Result<String, Failure>> {
        match self.0.answer_from_context(request_of(run)) {
            Some(answering) => answering
                .map(|answer| answer.map_err(failure))
                .boxed_local(),
            None => Box::pin(async { Err(has_no(&*self.0, Feature::AnswersFromContext).into()) }),
        }
    }

    fn summarize(&self, run: AgentRun) -> LocalBoxFuture<'_, Result<String, Failure>> {
        match self.0.summarize(request_of(run)) {
            Some(answering) => answering
                .map(|answer| answer.map_err(failure))
                .boxed_local(),
            None => Box::pin(async { Err(has_no(&*self.0, Feature::Summarizes).into()) }),
        }
    }
}

fn retrieval(search: AnswerSearch) -> adapter::Retrieval {
    adapter::Retrieval {
        url: search.url,
        token: search.token,
    }
}

/// What a run tells, as an answer session tells it.
fn session_event(event: launch::AnswerStreamEvent) -> AnswerStreamEvent {
    match event {
        launch::AnswerStreamEvent::Text { text } => AnswerStreamEvent::Text { text },
        launch::AnswerStreamEvent::Tool { name } => AnswerStreamEvent::Tool { name },
    }
}

impl search::AnswerAgent for Answerer {
    fn name(&self) -> &str {
        self.0.name()
    }

    fn display_name(&self) -> &str {
        self.0.facts().display_name
    }

    fn supports_answer_from_context(&self) -> bool {
        self.0.has(Feature::AnswersFromContext)
    }

    fn answer_capabilities(&self) -> Option<&AnswerCapabilities> {
        self.0.facts().answer_capabilities.as_ref()
    }

    fn detect(&self, configured_path: Option<&str>) -> Later<AgentInfo> {
        let detecting = self.0.detect(configured_path, DetectOptions::default());
        Box::pin(async move {
            match detecting.await {
                Ok(info) => info.as_ref().clone(),
                Err(error) => {
                    tracing::warn!("[RETRIEVAL] could not look for the agent: {error}");
                    AgentInfo::default()
                }
            }
        })
    }

    fn discover_capabilities(&self, cli_path: &str) -> Later<Option<AgentCapabilities>> {
        if !self.0.has(Feature::DiscoversCapabilities) {
            return Box::pin(async { None });
        }
        let asking = self.0.discover_capabilities(cli_path, false);
        Box::pin(async move { asking.await.ok() })
    }

    fn answer_from_context(
        &self,
        request: search::AnswerRequest,
    ) -> Later<Result<String, search_app::Caught>> {
        let asked = self.0.answer_from_context(adapter::AnswerRequest {
            prompt: request.prompt,
            cli_path: request.cli_path,
            cwd: request.cwd,
            model: request.model,
            effort: request.effort,
            retrieval: request.search.map(retrieval),
            on_event: request.on_event.map(|hear| {
                let hear = Mutex::new(hear);
                Arc::new(move |event: launch::AnswerStreamEvent| {
                    let mut hear = hear.lock().unwrap_or_else(PoisonError::into_inner);
                    hear(session_event(event));
                }) as adapter::OnAnswerEvent
            }),
            on_usage: request.on_usage.map(|tell| {
                // It is told once, and an agent that says it twice is heard the first time.
                let tell = Mutex::new(Some(tell));
                Arc::new(move |usage: AgentCallUsage| {
                    let tell = tell.lock().unwrap_or_else(PoisonError::into_inner).take();
                    if let Some(tell) = tell {
                        tell(usage);
                    }
                }) as adapter::OnUsage
            }),
            run_directory: request.run_directory,
            account_env: request.account_env.unwrap_or_default(),
        });
        match asked {
            Some(answering) => {
                Box::pin(async move { answering.await.map_err(|error| of_search(&error)) })
            }
            None => {
                let error = of_search(&has_no(&*self.0, Feature::AnswersFromContext));
                Box::pin(async move { Err(error) })
            }
        }
    }

    fn open_answer_session(
        &self,
        input: search::AnswerSessionInput,
    ) -> Result<Option<Arc<dyn AnswerSession>>, search_app::Caught> {
        let opened = self.0.open_answer_session(adapter::AnswerSessionInput {
            cli_path: input.cli_path,
            cwd: input.cwd,
            run_directory: input.run_directory,
            model: input.model,
            effort: input.effort,
            retrieval: input.search.map(retrieval),
            account_env: input.account_env.unwrap_or_default(),
        });
        opened.transpose().map_err(|error| of_search(&error))
    }
}

#[cfg(test)]
mod tests {
    use kangentic_shared_types::BackgroundCallJob;
    use serde_json::json;

    use super::*;
    use crate::artifacts::design_app::gone::{Gone, gone};

    /// A run that was stopped is not told as a failure, and only the type of its error says so.
    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn whoever_asked_for_a_run_hears_its_words_and_gets_its_error() {
        let Gone { known, .. } = &gone().await;
        let adapter = known.registry.adapters().next().unwrap();
        let error = has_no(&**adapter, Feature::AnswersFromContext);
        let name = adapter.name();
        let words = format!("adapter.answerFromContext is not a function ({name})");
        let searched = of_search(&error);
        assert_eq!(searched.name.as_deref(), Some("TypeError"));
        assert_eq!(searched.message, words);
        assert_eq!(failure(error).to_string(), words);
        let stopped = failure(Caught::named("AbortError", "stopped"));
        assert!(stopped.is::<AbortError>());

        let (desk, _) = app_thread();
        let call = BackgroundCall {
            project_id: "project".to_owned(),
            job: BackgroundCallJob::TaskSummary,
            task_id: None,
            swimlane_id: None,
            agent: name.to_owned(),
            requested_model: None,
            effort: None,
        };
        let run: RunBackgroundCall = Box::new(|_| Box::pin(async { Ok("Yes".to_owned()) }));
        let unasked = recorded(&desk, call, run).await.unwrap_err();
        assert_eq!(unasked.message, "Kangentic is closing.");
        for told in [
            json!({ "kind": "text", "text": "Yes" }),
            json!({ "kind": "tool", "name": "Read" }),
        ] {
            let event = serde_json::from_value(told.clone()).unwrap();
            assert_eq!(json!(session_event(event)), told);
        }
    }
}
