//! Names a Command Terminal from the first thing the user asks in it.

use std::collections::HashSet;
use std::fmt::Display;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};

use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::{EventType, PromptReason, Session, SessionEvent};

use crate::js;
use crate::launch::SummarizeSlots;

/// The sessions and the agent that gives the name.
pub trait TerminalNamerHost: Sync {
    /// The Automation agent, ready to be asked.
    type Agent: Send + Sync;
    type Failure: Display + Send;

    fn session(&self, session_id: &str) -> Option<Session>;

    /// `setCommandTerminalLabel`
    fn set_label(&self, session_id: &str, label: &str);

    /// The Automation agent of this project, or `None` when there is none to ask.
    fn resolve_naming_agent(
        &self,
        project_id: Option<&str>,
    ) -> impl Future<Output = Result<Option<Self::Agent>, Self::Failure>> + Send;

    /// How many names and summaries the user allows in an hour.
    fn rate_limit(&self) -> f64;

    fn now_ms(&self) -> i64;

    /// `runNamingCall`, recorded as the job `terminal_name` of this project, with no task.
    fn run_naming_call(
        &self,
        agent: &Self::Agent,
        prompt: &str,
        project_id: Option<&str>,
    ) -> impl Future<Output = Result<Option<String>, Self::Failure>> + Send;
}

/// A terminal to name. Give it to [`CommandTerminalNamer::name`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamingJob {
    session_id: String,
    project_id: String,
    prompt: String,
}

#[derive(Debug, Default)]
struct Attempts {
    session_ids: HashSet<String>,
    is_disposed: bool,
}

/// Asks for one name for each Command Terminal. The app has one, and hands it every session's events.
#[derive(Debug)]
pub struct CommandTerminalNamer<Host> {
    host: Host,
    slots: Arc<SummarizeSlots>,
    attempts: Mutex<Attempts>,
}

impl<Host: TerminalNamerHost> CommandTerminalNamer<Host> {
    #[must_use]
    pub fn new(host: Host, slots: Arc<SummarizeSlots>) -> Self {
        Self {
            host,
            slots,
            attempts: Mutex::default(),
        }
    }

    fn attempts(&self) -> std::sync::MutexGuard<'_, Attempts> {
        self.attempts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends the naming. A name that is still being asked for is not used.
    pub fn dispose(&self) {
        let mut attempts = self.attempts();
        attempts.is_disposed = true;
        attempts.session_ids.clear();
    }

    pub fn on_session_removed(&self, session_id: &str) {
        self.attempts().session_ids.remove(session_id);
    }

    /// The name to ask for after this event: only for the first prompt of a terminal that has none.
    #[must_use]
    pub fn on_event(&self, session_id: &str, event: &SessionEvent) -> Option<NamingJob> {
        if event.r#type != EventType::Prompt {
            return None;
        }
        let mut attempts = self.attempts();
        if attempts.is_disposed || attempts.session_ids.contains(session_id) {
            return None;
        }
        let prompt = js::trim(event.detail.as_deref().unwrap_or_default());
        if prompt.is_empty() || prompt == PromptReason::PtyActivity.as_str() {
            return None;
        }
        let session = self.host.session(session_id)?;
        if !is_command_terminal_session(&session) {
            return None;
        }
        attempts.session_ids.insert(session_id.to_owned());
        let label = session.command_terminal_label.flatten();
        let has_name = label.is_some_and(|label| !label.is_empty());
        (!has_name && session.command_terminal_named_by_user != Some(true)).then(|| NamingJob {
            session_id: session_id.to_owned(),
            project_id: session.project_id,
            prompt: prompt.to_owned(),
        })
    }

    /// Asks the agent for the name, and gives it to the terminal.
    pub async fn name(&self, job: NamingJob) {
        if let Err(failure) = self.try_name(&job).await {
            let session = js::first_units(&job.session_id, 8);
            tracing::warn!("[COMMAND_TERMINAL] naming {session} failed: {failure}");
        }
    }

    async fn try_name(&self, job: &NamingJob) -> Result<(), Host::Failure> {
        // The original's `?? null` keeps an empty id as it is.
        let project_id = Some(job.project_id.as_str());
        let Some(agent) = self.host.resolve_naming_agent(project_id).await? else {
            return Ok(());
        };
        if !self
            .slots
            .try_acquire(self.host.rate_limit(), self.host.now_ms())
        {
            return Ok(());
        }
        let title = self
            .host
            .run_naming_call(&agent, &job.prompt, project_id)
            .await?;
        if let Some(title) = title.filter(|title| !title.is_empty() && !self.attempts().is_disposed)
        {
            self.host.set_label(&job.session_id, &title);
        }
        Ok(())
    }
}
