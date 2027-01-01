//! The names of the Command Terminals, which the Automation agent gives after the first prompt.
//!
//! `CommandTerminalNamer` of `kangentic-agent-launch` is for a host with threads of its own. What it asks lives on the
//! desk's thread, so [`Naming`] hands each question over.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::Timers;
use kangentic_agent_launch::launch::SummarizeSlots;
use kangentic_agent_launch::terminal_namer::{CommandTerminalNamer, TerminalNamerHost};
use kangentic_automations::NamingCall;
use kangentic_ipc_session_handlers::app_thread::{AppThread, app_thread};
use kangentic_ipc_session_handlers::system::agents::{AppNamingAgent, AskForName, NamingAgent};
use kangentic_pty_sessions::events::{EventKind, ManagerEvent, Subscription};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_shared_types::{BackgroundCallJob, Session};
use kangentic_workflows::agent::agent_app::{Background as _, Settings as _};
use kangentic_workflows::app::Projects as _;
use tokio::sync::oneshot;

use crate::desk::Desk;
use crate::git::Writers;
use crate::pty::live::LiveAgents;
use crate::shared::{AppProjects, AppSettings, OnTheDesk, Shared};

/// What the names are made of, on the desk's thread.
struct NamingDesk {
    manager: Rc<SessionManager>,
    projects: AppProjects,
    settings: AppSettings,
    agent: Rc<AppNamingAgent>,
    timers: Rc<Timers>,
    /// The agents that were found and not asked yet.
    found: RefCell<HashMap<u64, AskForName>>,
    next: Cell<u64>,
}

impl NamingDesk {
    fn keep(&self, ask: AskForName) -> u64 {
        let ticket = self.next.get();
        self.next.set(ticket + 1);
        self.found.borrow_mut().insert(ticket, ask);
        ticket
    }

    /// `None` when Settings names no agent that can do it.
    async fn resolve(&self, project_id: Option<String>) -> Result<Option<u64>, String> {
        let project = match project_id.filter(|id| !id.is_empty()) {
            Some(id) => self.projects.get(&id).map_err(|error| error.to_string())?,
            None => None,
        };
        let path = project.map(|project| project.path);
        let resolved = self.agent.resolve(path.as_deref()).await;
        Ok(resolved.ok().map(|ask| self.keep(ask)))
    }

    async fn ask(
        &self,
        ticket: u64,
        prompt: String,
        project_id: Option<String>,
    ) -> Result<Option<String>, String> {
        let Some(ask) = self.found.borrow_mut().remove(&ticket) else {
            return Ok(None);
        };
        let call = NamingCall {
            project_id,
            job: BackgroundCallJob::TerminalName,
            task_id: None,
        };
        ask(prompt, call)
            .await
            .map(Some)
            .map_err(|error| error.to_string())
    }
}

/// An agent that was found. One that is never asked is forgotten with this.
struct Ticket {
    number: u64,
    desk: AppThread<NamingDesk>,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        let number = self.number;
        self.desk.tell(move |desk| {
            desk.found.borrow_mut().remove(&number);
        });
    }
}

struct Naming(AppThread<NamingDesk>);

impl Naming {
    /// Work of the desk's thread, for one of its questions that takes a while.
    async fn wait_for<
        T: Send + 'static,
        Work: Future<Output = Result<Option<T>, String>> + 'static,
    >(
        &self,
        work: impl FnOnce(Rc<NamingDesk>) -> Work + Send + 'static,
    ) -> Result<Option<T>, String> {
        let (tell, told) = oneshot::channel();
        self.0.tell(move |desk| {
            let work = work(Rc::clone(desk));
            OnTheDesk.spawn(Box::pin(async move {
                // Nobody waits any more when this fails.
                let _ = tell.send(work.await);
            }));
        });
        // The core is ending when nobody answers.
        told.await.unwrap_or(Ok(None))
    }
}

impl TerminalNamerHost for Naming {
    type Agent = Ticket;
    type Failure = String;

    fn session(&self, session_id: &str) -> Option<Session> {
        let id = session_id.to_owned();
        self.0
            .ask(move |desk| desk.manager.sessions().session(&id))?
    }

    fn set_label(&self, session_id: &str, label: &str) {
        let (id, label) = (session_id.to_owned(), label.to_owned());
        self.0.tell(move |desk| {
            desk.manager.set_command_terminal_label(&id, &label);
        });
    }

    async fn resolve_naming_agent(
        &self,
        project_id: Option<&str>,
    ) -> Result<Option<Ticket>, String> {
        let project_id = project_id.map(str::to_owned);
        let found = self.wait_for(move |desk| async move { desk.resolve(project_id).await });
        Ok(found.await?.map(|number| Ticket {
            number,
            desk: self.0.clone(),
        }))
    }

    fn rate_limit(&self) -> f64 {
        let limit = self
            .0
            .ask(|desk| desk.settings.global().auto_name_rate_limit_per_hour.get());
        limit.unwrap_or_default()
    }

    fn now_ms(&self) -> i64 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a whole number of milliseconds"
        )]
        let now = self.0.ask(|desk| desk.timers.now_ms() as i64);
        now.unwrap_or_default()
    }

    async fn run_naming_call(
        &self,
        agent: &Ticket,
        prompt: &str,
        project_id: Option<&str>,
    ) -> Result<Option<String>, String> {
        let ticket = agent.number;
        let (prompt, project_id) = (prompt.to_owned(), project_id.map(str::to_owned));
        self.wait_for(move |desk| async move { desk.ask(ticket, prompt, project_id).await })
            .await
    }
}

/// The app's one namer. A copy is the same one.
#[derive(Clone)]
pub struct TerminalNames {
    namer: Rc<CommandTerminalNamer<Naming>>,
    /// The namer only knows the way to it.
    _desk: Rc<NamingDesk>,
}

impl TerminalNames {
    /// Has to be called on the desk's thread, inside its `LocalSet`.
    pub fn new(desk: &Desk, shared: &Shared, live: &LiveAgents, writers: &Writers) -> Self {
        let (thread, jobs) = app_thread::<NamingDesk>();
        let naming = Rc::new(NamingDesk {
            manager: Rc::clone(&live.side.manager),
            projects: shared.projects.clone(),
            settings: shared.settings.clone(),
            agent: Rc::new(AppNamingAgent {
                agent: Rc::clone(&writers.agent),
                settings: Rc::new(shared.settings.clone()),
            }),
            timers: Rc::clone(&desk.timers),
            found: RefCell::default(),
            next: Cell::default(),
        });
        OnTheDesk.spawn(Box::pin(jobs.serve(&naming)));
        let slots: Arc<SummarizeSlots> = Arc::clone(&writers.slots);
        Self {
            namer: Rc::new(CommandTerminalNamer::new(Naming(thread), slots)),
            _desk: naming,
        }
    }

    pub fn hear(&self, manager: &SessionManager) -> [Subscription; 2] {
        [EventKind::Event, EventKind::SessionRemoved].map(|kind| {
            let namer = Rc::clone(&self.namer);
            manager.events().on(kind, move |event| match event {
                ManagerEvent::Event { session_id, event } => {
                    if let Some(job) = namer.on_event(session_id, event) {
                        let namer = Rc::clone(&namer);
                        OnTheDesk.spawn(Box::pin(async move { namer.name(job).await }));
                    }
                }
                ManagerEvent::SessionRemoved { session_id, .. } => {
                    namer.on_session_removed(session_id)
                }
                _ => {}
            })
        })
    }

    pub fn dispose(&self) {
        self.namer.dispose();
    }
}
