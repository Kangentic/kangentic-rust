//! The Design agents of the tasks, and what the artifacts hear of every agent. Only where `may_start.rs` lets agents
//! start.
//!
//! The rules are in `kangentic-artifacts`. `design_app.rs`, `design_adapters.rs`,
//! `design_store.rs` and `design_serves.rs` answer what they ask.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_artifacts::artifacts::design_agent::{DesignAgentParts, DesignAgents, StartWaits};
use kangentic_artifacts::artifacts::design_agent_conversation::{self, DesignAgentConversations};
use kangentic_artifacts::artifacts::design_agent_prompt::DesignAgentBriefs;
use kangentic_artifacts::artifacts::design_agent_resume_report::DesignAgentResumeReports;
use kangentic_artifacts::artifacts::design_agent_usage::DesignAgentUsage;
use kangentic_artifacts::artifacts::design_guide_delivery::DesignGuideDeliveries;
use kangentic_artifacts::delivery::answer_turns::AnswerTurns;
use kangentic_artifacts::delivery::guide_conversation_of;
use kangentic_artifacts::publish::publisher::ArtifactPublisher;
use kangentic_automations::turn_end::{
    OPENING_INPUT_WAIT_MS, OwnerTurns, TextObserver, TypedMessages,
};
use kangentic_design_serve::DesignServes;
use kangentic_design_serve::app_deps::{DesignServeApp, register_design_serve};
use kangentic_ipc_handlers::browser::browser_payload::CaptureRules;
use kangentic_ipc_handlers::register_all::ipc_context::IpcContext;
use kangentic_ipc_session_handlers::app_thread::app_thread;
use kangentic_ipc_task_lifecycle::files::session_file_delivery::SessionFiles;
use kangentic_pty_lifecycle::lifecycle::agent_output_tracker::AGENT_READY_CEILING_MS;
use kangentic_pty_sessions::events::{EventKind, ManagerEvent, Subscription};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_retrieval_index::worker::calls::RetrievalCalls;
use kangentic_retrieval_worker::agents::WorkerAgents;
use kangentic_workflows::Workflows;

use super::design_app::{DesignApp, DesignAppParts, Kept, OnDesk};
use super::design_serves::Builds;
use super::local_artifacts;
use crate::agent::agents::AgentSide;
use crate::agent::no_task_agents::PortsOfTasks;
use crate::agent::spawns::LiveStarts;
use crate::browser::browsers::BrowserSide;
use crate::desk::Desk;
use crate::git::GitSide;
use crate::outside::Log;
use crate::pty::live::LiveAgents;
use crate::shared::Shared;
use kangentic_pty_session_access::typing::{Later, milliseconds};

/// What [`DesignAgentSide::new`] is made of.
pub struct DesignAgentsFrom<'a> {
    pub context: &'a Rc<IpcContext>,
    pub live: &'a LiveAgents,
    pub started: &'a LiveStarts,
    pub known: &'a AgentSide,
    pub git: &'a GitSide,
    /// The search worker, which counts what an agent wrote.
    pub index: Arc<dyn RetrievalCalls>,
}

/// Made once for the whole core.
#[derive(Clone)]
pub struct DesignAgentSide {
    pub agents: Arc<DesignAgents>,
    pub usage: Arc<DesignAgentUsage>,
    /// Whether an agent has had its brief. The artifacts put it ahead of a message.
    pub briefs: Arc<DesignAgentBriefs>,
    /// Which conversation has the design guide.
    pub guides: Arc<DesignGuideDeliveries>,
    /// The builds that the agents look at.
    pub serves: DesignServes,
    pub app: DesignApp,
    on_desk: Rc<OnDesk>,
    manager: Rc<SessionManager>,
    typed: Rc<TypedMessages>,
    workflows: Later<Rc<Workflows>>,
    owner: Later<Rc<OwnerTurns>>,
    heard: Rc<RefCell<Vec<Subscription>>>,
}

impl DesignAgentSide {
    /// Has to be called on the desk's thread, inside its `LocalSet`.
    pub fn new(desk: &Desk, shared: &Shared, from: &DesignAgentsFrom<'_>) -> Self {
        let (live, starts) = (from.live, &from.started.spawns.engines.starts);
        let (workflows, owner) = (Later::default(), Later::default());
        let (thread, jobs) = app_thread::<OnDesk>();
        let on_desk = Rc::new(OnDesk {
            manager: Rc::clone(&live.side.manager),
            agents: live.agents.clone(),
            starts: starts.clone(),
            context: Rc::clone(from.context),
            tools_tried: shared.tools_tried.clone(),
            launches: Rc::clone(&live.side.launches),
            typing: Rc::clone(&shared.agents.typing),
            paste: Rc::clone(&shared.agents.paste),
            paste_errors: Rc::clone(&shared.agents.paste_errors),
            typed: Rc::clone(&live.typing.typed),
            owner: Rc::clone(&owner),
            files: Rc::new(SessionFiles {
                hosts: desk.hosts.project_hosts(),
                disk: Arc::new(SystemFiles),
                rules: Rc::new(CaptureRules),
                sessions: live.app.clone(),
                projects: Rc::new(shared.projects.clone()),
                timers: Rc::clone(&desk.timers),
            }),
            workflows: Rc::clone(&workflows),
            pulled: Kept::default(),
            delivered: Kept::default(),
            taps: Kept::default(),
        });
        tokio::task::spawn_local(jobs.serve(&on_desk));

        let app = DesignApp(Arc::new(DesignAppParts {
            desk: thread,
            sessions: live.afar.clone(),
            registry: Arc::clone(&from.known.registry),
            runtime: desk.runtime.clone(),
            projects: shared.projects.clone(),
            settings: shared.settings.clone(),
            worktrees: from.git.worktrees.clone(),
            artifacts: local_artifacts(&from.git.worktrees, desk.hosts.project_hosts()),
            hosts: desk.hosts.clone(),
            ports: PortsOfTasks {
                databases: Arc::clone(&desk.databases),
                listeners: Arc::clone(&desk.dev_ports),
            },
            index: Arc::clone(&from.index),
            remotes: WorkerAgents {
                registry: Arc::clone(&from.known.registry),
                places: from.known.targets.clone(),
            },
            browser: OnceLock::new(),
        }));
        let serves = DesignServes::new(Arc::new(Log));
        let all = Arc::new(app.clone());
        let for_serves: Arc<dyn DesignServeApp> = all.clone();
        register_design_serve(&serves, from.git.worktrees.git(), &for_serves);

        let databases = Arc::new(shared.projects.clone());
        let reporter = Arc::new(ChokepointReporter::new(
            design_agent_conversation::REPORT_SOURCE,
            Arc::new(Log),
        ));
        let briefs = Arc::<DesignAgentBriefs>::default();
        let asked = app.clone();
        let guides = Arc::new(DesignGuideDeliveries::new(
            databases.clone(),
            all.clone(),
            Box::new(move |session_id| Ok(guide_conversation_of(&asked, &asked, session_id))),
            Arc::new(Log),
        ));
        let usage = Arc::new(DesignAgentUsage::new(
            all.clone(),
            all.clone(),
            databases.clone(),
            Arc::clone(&reporter),
        ));
        let agents = DesignAgents::new(DesignAgentParts {
            databases: databases.clone(),
            projects: databases.clone(),
            settings: Arc::new(shared.settings.clone()),
            sessions: all.clone(),
            designers: all.clone(),
            places: all.clone(),
            builds: Arc::new(Builds(serves.clone())),
            host: all,
            files: Arc::new(SystemFiles),
            shims: Arc::clone(&starts.shims),
            conversations: Arc::new(DesignAgentConversations::new(
                databases,
                Arc::clone(&starts.cli_targets),
                Arc::clone(&reporter),
            )),
            usage: Arc::clone(&usage),
            briefs: Arc::clone(&briefs),
            guides: Arc::clone(&guides),
            resume_reports: Arc::new(DesignAgentResumeReports::new(Arc::new(Log))),
            reporter,
            platform: Platform::current(),
            runtime: desk.runtime.clone(),
            waits: StartWaits {
                agent_ready: Duration::from_millis(AGENT_READY_CEILING_MS),
                opening_input: milliseconds(OPENING_INPUT_WAIT_MS),
            },
        });
        Self {
            agents,
            usage,
            briefs,
            guides,
            serves,
            app,
            on_desk,
            manager: Rc::clone(&live.side.manager),
            typed: Rc::clone(&live.typing.typed),
            workflows,
            owner,
            heard: Rc::default(),
        }
    }

    /// Gives what was made later its place. The core has one of these, so nobody has set it.
    pub fn connect(&self, workflows: &Rc<Workflows>, browsers: &BrowserSide) {
        // Both are set once, here.
        let _ = self.workflows.set(Rc::clone(workflows));
        let _ = self.app.0.browser.set(Arc::clone(&browsers.designs));
    }

    /// What tells the owner's turns from the others is made with the ends of the turns.
    pub fn turn_ends_are_made(&self, owner: &Rc<OwnerTurns>) {
        // Set once, here.
        let _ = self.owner.set(Rc::clone(owner));
    }

    /// `registerDesignAgentLifecycle` and `registerDesignGuideDelivery`. The first one's builds listen since they were
    /// made.
    pub fn hear(&self) {
        let events = self.manager.events();
        let kinds = [
            EventKind::SessionChanged,
            EventKind::AgentSessionId,
            EventKind::IdleTimeout,
            EventKind::SessionRemoved,
            EventKind::TransientTurnEnded,
            EventKind::Activity,
            EventKind::Exit,
        ];
        let hear = |kind| {
            let agents = Arc::clone(&self.agents);
            events.on(kind, move |event| match event {
                ManagerEvent::SessionChanged { session_id, .. }
                | ManagerEvent::AgentSessionId { session_id, .. } => {
                    agents.session_changed(session_id)
                }
                ManagerEvent::IdleTimeout { session_id, .. } => agents.idle_timeout(session_id),
                ManagerEvent::SessionRemoved {
                    session_id,
                    session,
                } => {
                    agents.session_removed(session_id, Some(session));
                }
                ManagerEvent::TransientTurnEnded { session_id, .. } => {
                    agents.transient_turn_ended(session_id);
                }
                ManagerEvent::Activity {
                    session_id,
                    activity,
                    ..
                } => agents.activity_changed(session_id, *activity),
                ManagerEvent::Exit { session_id, .. } => agents.exited(session_id),
                _ => {}
            })
        };
        let mut heard = self.heard.borrow_mut();
        heard.extend(kinds.into_iter().map(hear));
        let guides = Arc::clone(&self.guides);
        heard.push(events.on(EventKind::Event, move |event| {
            if let ManagerEvent::Event { session_id, event } = event {
                guides.session_event(session_id, event);
            }
        }));
        let texts = GivenTexts(Arc::clone(&self.guides));
        self.typed.set_observer(Some(Rc::new(texts)));
    }

    /// `registerArtifactPublishing` and `registerArtifactAnswerTurns`. Has to come before whatever links an artifact by
    /// itself, so that a published link is its artifact's first.
    pub fn hear_for_artifacts(
        &self,
        live: &LiveAgents,
        shared: &Shared,
        (publisher, answers): (&Arc<ArtifactPublisher>, &Arc<AnswerTurns>),
    ) {
        let events = live.side.manager.events();
        let kinds = [
            EventKind::ArtifactLinks,
            EventKind::ArtifactPublishedWithoutLink,
            EventKind::TransientTurnEnded,
            EventKind::Exit,
            EventKind::SessionRemoved,
        ];
        let hear = |kind| {
            let (publisher, sessions) = (Arc::clone(publisher), Rc::downgrade(&live.side.manager));
            events.on(kind, move |event| match event {
                ManagerEvent::ArtifactLinks {
                    session_id, urls, ..
                } => publisher.on_links(session_id, urls),
                ManagerEvent::ArtifactPublishedWithoutLink { session_id } => {
                    publisher.on_publish_without_link(session_id);
                }
                ManagerEvent::TransientTurnEnded {
                    session_id,
                    turn_started_at,
                } => {
                    #[expect(clippy::cast_possible_truncation, reason = "a time in milliseconds")]
                    let started = turn_started_at.map(|at| at.get() as i64);
                    publisher.on_turn_ended(session_id, started);
                }
                ManagerEvent::Exit { session_id, .. } => {
                    let died = sessions
                        .upgrade()
                        .is_some_and(|sessions| sessions.agent_died_unasked(session_id));
                    publisher.on_session_gone(session_id, died);
                }
                ManagerEvent::SessionRemoved { session_id, .. } => {
                    publisher.on_session_gone(session_id, false);
                }
                _ => {}
            })
        };
        let mut heard = self.heard.borrow_mut();
        heard.extend(kinds.into_iter().map(hear));

        let kinds = [
            EventKind::Event,
            EventKind::TransientTurnEnded,
            EventKind::TurnEnded,
            EventKind::Exit,
            EventKind::SessionRemoved,
        ];
        let hear = |kind| {
            let answers = Arc::clone(answers);
            events.on(kind, move |event| match event {
                ManagerEvent::Event { session_id, event } => {
                    answers.on_session_event(session_id, event)
                }
                ManagerEvent::TransientTurnEnded { session_id, .. } => {
                    answers.on_turn_ended(session_id)
                }
                ManagerEvent::TurnEnded(turn) => answers.on_turn_ended(&turn.session_id),
                ManagerEvent::Exit { session_id, .. }
                | ManagerEvent::SessionRemoved { session_id, .. } => {
                    answers.on_session_gone(session_id);
                }
                _ => {}
            })
        };
        heard.extend(kinds.into_iter().map(hear));
        let answers = Arc::clone(answers);
        // It listens until the core ends, as in the original, so nobody takes it away.
        drop(
            shared
                .messaging
                .held
                .on_paste_entered(Rc::new(move |session_id, rows| {
                    answers.note_held_landed(session_id, rows);
                })),
        );
    }

    /// Stops hearing the sessions. Until then it holds what the agents ask the desk's thread for, because this side is
    /// gone once the core has started.
    pub fn ending(&self) -> impl FnOnce() + use<> {
        let (heard, on_desk) = (Rc::clone(&self.heard), Rc::clone(&self.on_desk));
        move || {
            drop(heard.take());
            drop(on_desk);
        }
    }
}

/// What the app itself typed into a terminal, of which some has the design guide in it.
struct GivenTexts(Arc<DesignGuideDeliveries>);

impl TextObserver for GivenTexts {
    fn given(&self, project_id: &str, session_id: &str, text: &str) {
        self.0.text_given(project_id, session_id, text);
    }

    fn not_delivered(&self, project_id: &str, session_id: &str, text: &str) {
        self.0.text_not_delivered(project_id, session_id, text);
    }
}
