//! The link to the paired phones, for the whole core: only in the test container. A preview has agents, and no link.
//!
//! [`PhonesLater`] is there from the start, for the parts that tell a phone something. The link itself is made after the
//! board, because it loads the certificates of the computer, and what a page asks waits for it. The quit ends it.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use kangentic_agent_core::project_context::AppAgents;
use kangentic_analytics::outside::SystemFiles;
use kangentic_ipc_session_handlers::system::settings::{self, WantedMobileBridge};
use kangentic_ipc_task_handlers::mobile_bridge::{MobileBridgeMessages, MobileNews, WebRelays};
use kangentic_ipc_task_handlers::sessions::session_resume_on_open::ResumesOnOpen;
use kangentic_ipc_task_handlers::sessions::session_start::SessionStarts;
use kangentic_ipc_task_handlers::task_move::TaskMover;
use kangentic_mobile_bridge::app::PhoneApp;
use kangentic_mobile_bridge::board_event_bus::{BoardChanged, BoardEventBus};
use kangentic_mobile_bridge::desktop::{
    DesktopBoards, DesktopDiffs, DesktopPullRequests, DesktopWorkflows,
};
use kangentic_mobile_bridge::desktop_actions::{
    DesktopMessages, DesktopPaste, DesktopTasks, DesktopTerminals, DesktopTools,
};
use kangentic_mobile_bridge::listeners::Listening;
use kangentic_mobile_bridge::phone_tasks::{PhoneActions, PhoneUploads};
use kangentic_mobile_bridge::service::push::{AutomationRequest, WaitingWorkflowTask};
use kangentic_mobile_bridge::service::{
    BridgeContext, BridgeNotice, MobileBridge, MobileBridgeConfig,
};
use kangentic_mobile_bridge::transcripts::Transcripts;
use kangentic_mobile_bridge_relay::push::notifier::WorkflowCompleteNotice;
use kangentic_mobile_bridge_relay::uploads::store::UploadStore;
use kangentic_retrieval_index::worker::calls::RetrievalCalls;
use kangentic_shared_types::{NotificationInput, WorkflowCompletedEvent, ipc};
use kangentic_workflows::turn::turn_app::PhoneTaskNotice;
use serde_json::json;
use tokio::sync::watch;

use crate::agent::spawns::LiveStarts;
use crate::agent::tools::ToolSide;
use crate::desk::Desk;
use crate::git::GitHandlers;
use crate::ipc::session_messages::{pauses, resumes, task_sessions};
use crate::pty::command_terminals::CommandTerminalSide;
use crate::pty::live::LiveAgents;
use crate::remote::phones::answers::AnsweredLater;
use crate::remote::phones::outside::{PhonesOutside, uploads};
use crate::shared::{Facts, OnTheDesk, Shared};
use crate::transition_engine::parts::Sides;
use kangentic_window::pushes::Pushes;

mod answers;
mod outside;

/// The link, for the parts that are made before it. A copy is the same one. Without a link nothing is told.
#[derive(Clone, Default)]
pub struct PhonesLater(Rc<Later>);

#[derive(Default)]
struct Later {
    link: OnceCell<Rc<MobileBridge>>,
    /// Whether the link has been made, or never will be.
    has_begun: watch::Sender<bool>,
    /// What the settings said last. The link begins with it.
    wanted: RefCell<Option<WantedMobileBridge>>,
    /// The parts with threads of their own ask for it.
    uploads: Arc<OnceLock<UploadStore>>,
    /// The app quits, so no link is made any more.
    is_disposed: Cell<bool>,
}

impl PhonesLater {
    /// `mobileBridgeService.dispose()`. The quit calls it before it waits for the terminals. A second call does nothing.
    pub fn dispose(&self) {
        self.0.is_disposed.set(true);
        if let Some(link) = self.link() {
            link.dispose();
        }
    }

    fn link(&self) -> Option<&Rc<MobileBridge>> {
        self.0.link.get()
    }

    /// Waits until the link is there. `None` when it could not be made.
    async fn begun(&self) -> Option<Rc<MobileBridge>> {
        // It fails only once nobody has the sender, which is here.
        let _ = self.0.has_begun.subscribe().wait_for(|begun| *begun).await;
        self.link().cloned()
    }

    /// Whether a phone still has a use for this folder of an upload. It can be asked from any thread.
    pub fn holds_upload(&self) -> impl Fn(&str) -> bool + Send + Sync + use<> {
        let uploads = Arc::clone(&self.0.uploads);
        move |folder| {
            uploads
                .get()
                .is_some_and(|uploads| uploads.holds_folder(folder))
        }
    }

    /// The computer has slept.
    pub fn resume(&self, reason: &str) {
        if let Some(link) = self.link() {
            link.resume_all_sessions(reason);
        }
    }

    /// Somebody is at the computer again.
    pub fn probe(&self, reason: &str) {
        if let Some(link) = self.link() {
            link.probe_all_presence(reason);
        }
    }

    pub fn automation(&self, input: &NotificationInput) {
        if let Some(link) = self.link() {
            link.notify_automation(AutomationRequest {
                project_id: input.project_id.clone(),
                task_id: input.task_id.clone(),
                title: input.title.clone(),
                body: input.body.clone(),
            });
        }
    }

    pub fn workflow_task(&self, notice: &PhoneTaskNotice) {
        if let Some(link) = self.link() {
            link.notify_workflow_task(WaitingWorkflowTask {
                project_id: notice.project_id.clone(),
                task_id: notice.task_id.clone(),
                detail: notice.detail.clone(),
                waiting_session_id: notice.waiting_session_id.clone(),
            });
        }
    }

    pub fn workflow_completed(&self, event: &WorkflowCompletedEvent) {
        if let Some(link) = self.link() {
            let count = json!(event.task_count).as_u64();
            link.notify_workflow_complete(WorkflowCompleteNotice {
                project_id: event.project_id.clone(),
                workflow_id: event.workflow_id.clone(),
                title: event.title.clone(),
                task_count: count
                    .and_then(|count| count.try_into().ok())
                    .unwrap_or_default(),
            });
        }
    }
}

impl settings::MobileBridge for PhonesLater {
    fn reconcile(&self, wanted: WantedMobileBridge) {
        match self.link() {
            Some(link) => link.reconcile(config_of(wanted)),
            None => drop(self.0.wanted.replace(Some(wanted))),
        }
    }
}

fn config_of(wanted: WantedMobileBridge) -> MobileBridgeConfig {
    MobileBridgeConfig {
        enabled: wanted.enabled,
        relay_url: wanted.relay_url,
    }
}

/// What [`PhoneSide::new`] is made of.
pub struct PhonesFrom<'a> {
    pub live: &'a LiveAgents,
    pub started: &'a LiveStarts,
    pub sides: &'a Sides<'a>,
    pub handlers: &'a GitHandlers,
    pub moves: &'a Rc<TaskMover>,
    pub terminals: &'a CommandTerminalSide,
    pub tools: &'a ToolSide,
    /// The search worker, which reads what an agent wrote.
    pub index: Arc<dyn RetrievalCalls>,
}

/// Made once for the whole core.
pub struct PhoneSide {
    pub messages: Rc<MobileBridgeMessages>,
    later: PhonesLater,
    outside: PhonesOutside,
    context: RefCell<Option<BridgeContext>>,
    heard: Rc<RefCell<Option<Listening<BridgeNotice>>>>,
}

impl PhoneSide {
    /// Has to be called on the desk's thread, inside its `LocalSet`.
    pub fn new(desk: &Desk, shared: &Shared, from: &PhonesFrom<'_>) -> Self {
        let later = shared.phones.clone();
        let outside = PhonesOutside::new(desk, &from.sides.git.clients.services);
        let events = Rc::new(BoardEventBus::new());
        let telling = Rc::clone(&events);
        shared.board.listen(move |project_id, change| {
            telling.emit(&BoardChanged {
                project_id: project_id.to_owned(),
                change: change.change,
                ids: change.ids.clone(),
            });
        });
        let app = phone_app(desk, shared, from, &outside, &events);
        // The core makes them once.
        let _ = later.0.uploads.set(app.actions.uploads.store.clone());
        #[cfg(test)]
        for_tests::keep(&app);
        let context = BridgeContext {
            app,
            watched_sessions: Rc::clone(&from.live.app) as _,
            spawn_progress: Rc::clone(&from.sides.starts.git.progress),
        };
        let pushes = desk.pushes.clone();
        Self {
            messages: Rc::new(MobileBridgeMessages {
                service: Rc::new(AnsweredLater(later.clone())),
                relays: Rc::new(WebRelays(Arc::clone(&from.sides.git.clients.services.http))),
                clock: Rc::clone(&outside.app_clock),
                window: Rc::new(shared.window.clone()),
                send: Rc::new(move |news| send(&pushes, news)),
            }),
            later,
            outside,
            context: RefCell::new(Some(context)),
            heard: Rc::default(),
        }
    }

    /// `mobileBridgeService.reconcile` of the start.
    pub fn wants(&self, wanted: WantedMobileBridge) {
        settings::MobileBridge::reconcile(&self.later, wanted);
    }

    /// Makes the link and brings it to what the settings say, once the board can be used.
    pub fn begin(&self) -> impl FnOnce() + use<> {
        let (later, outside) = (self.later.clone(), self.outside.clone());
        let (messages, heard) = (Rc::clone(&self.messages), Rc::clone(&self.heard));
        let context = self.context.take();
        move || {
            let context = context.filter(|_| !later.0.is_disposed.get());
            match context.map(|context| outside.link(context)) {
                Some(Ok(link)) => {
                    heard.replace(Some(
                        link.on_notice(move |notice| messages.tell(&news_of(notice))),
                    ));
                    if let Some(wanted) = later.0.wanted.take() {
                        link.reconcile(config_of(wanted));
                    }
                    // The core makes it once.
                    let _ = later.0.link.set(link);
                }
                Some(Err(error)) => {
                    tracing::error!("[mobile-bridge] the link could not be made: {error}")
                }
                None => {}
            }
            later.0.has_begun.send_replace(true);
        }
    }

    /// For a core that ends without a quit.
    pub fn ending(&self) -> impl FnOnce() + use<> {
        let (later, heard) = (self.later.clone(), Rc::clone(&self.heard));
        move || {
            drop(heard.take());
            later.dispose();
        }
    }
}

fn news_of(notice: &BridgeNotice) -> MobileNews {
    match notice {
        BridgeNotice::StateChanged => MobileNews::StateChanged,
        BridgeNotice::TerminalStreamsChanged(ids) => {
            MobileNews::TerminalStreamsChanged(ids.clone())
        }
        BridgeNotice::PairingSas(payload) => MobileNews::PairingSas(payload.clone()),
        BridgeNotice::PairingConfirmed(payload) => MobileNews::PairingConfirmed(payload.clone()),
        BridgeNotice::PairingEnded(payload) => MobileNews::PairingEnded(payload.clone()),
    }
}

fn send(pushes: &Pushes, news: &MobileNews) {
    match news {
        MobileNews::PairingSas(payload) => {
            pushes.send_on(ipc::MOBILE_PAIRING_SAS, &[json!(payload)])
        }
        MobileNews::PairingConfirmed(payload) => {
            pushes.send_on(ipc::MOBILE_PAIRING_CONFIRMED, &[json!(payload)]);
        }
        MobileNews::PairingEnded(payload) => {
            pushes.send_on(ipc::MOBILE_PAIRING_ENDED, &[json!(payload)])
        }
        MobileNews::StateChanged => pushes.send_on(ipc::MOBILE_STATE_CHANGED, &[]),
        MobileNews::TerminalStreamsChanged(ids) => {
            pushes.send_on(ipc::MOBILE_TERMINAL_STREAMS_CHANGED, &[json!(ids)]);
        }
    }
}

/// The app as a phone sees it.
fn phone_app(
    desk: &Desk,
    shared: &Shared,
    from: &PhonesFrom<'_>,
    outside: &PhonesOutside,
    events: &Rc<BoardEventBus>,
) -> PhoneApp {
    let git = from.sides.git;
    let agents = Arc::clone(&from.sides.agents.registry);
    let diffs = git.worktrees.git().clone();
    PhoneApp {
        boards: Rc::new(DesktopBoards {
            repos: shared.repos(),
            global: Rc::new(Arc::clone(&desk.databases)),
            settings: Rc::new(desk.configs.clone()),
            board_settings: Rc::new(desk.board_files.clone()),
            slots: Rc::clone(&shared.agents.slots),
            spawn_progress: Rc::clone(&from.sides.starts.git.progress),
        }),
        sessions: Rc::clone(&from.live.side.manager) as _,
        workflows: Rc::new(DesktopWorkflows(Rc::clone(&from.sides.workflows.workflows))),
        diffs: Rc::new(DesktopDiffs::new(
            diffs,
            Arc::clone(&git.watcher_of_phones),
            Rc::new(OnTheDesk),
        )),
        pull_requests: Rc::new(DesktopPullRequests {
            links: Rc::new(git.links.clone()),
            delivery: Rc::new(from.handlers.pull_requests.agents.clone()),
            facts: Rc::new(Facts),
        }),
        transcripts: Rc::new(Transcripts::new(
            Arc::clone(&from.index),
            Arc::new(AppAgents(agents)),
        )),
        actions: actions(desk, shared, from, outside),
        board_events: Rc::clone(events),
        background: Rc::new(OnTheDesk),
        clock: Rc::clone(&outside.app_clock),
        timers: Rc::clone(&desk.timers),
        spans: Rc::default(),
        reports: Rc::clone(&outside.phone_reports) as _,
    }
}

fn actions(
    desk: &Desk,
    shared: &Shared,
    from: &PhonesFrom<'_>,
    outside: &PhonesOutside,
) -> PhoneActions {
    let (live, sides) = (from.live, from.sides);
    let tasks = task_sessions(shared, &sides.board.settings.reconcile);
    let resumes = resumes(shared, sides.starts, from.started, Rc::clone(&tasks));
    let terminal = Rc::clone(&live.typing.paste.0);
    PhoneActions {
        tasks: Rc::new(DesktopTasks {
            mover: TaskMover::clone(from.moves),
            starts: SessionStarts {
                opens: ResumesOnOpen::new(resumes.clone(), Rc::new(shared.workflows.clone())),
                resumes,
                sessions: Rc::clone(&shared.agents.sessions),
                background: Rc::new(OnTheDesk),
            },
            pauses: pauses(shared, live, tasks),
            checkouts: Rc::clone(&from.handlers.diffs),
        }),
        messages: Rc::new(DesktopMessages {
            held: Rc::clone(&shared.messaging.held),
            terminal: Rc::clone(&terminal),
        }),
        terminals: Rc::new(DesktopTerminals {
            terminals: Rc::clone(&from.terminals.terminals),
            history: Rc::clone(&from.terminals.history),
        }),
        tools: Rc::new(DesktopTools {
            open: Rc::new(shared.projects.open.clone()),
            contexts: from.tools.app.clone(),
            app_of: Rc::clone(&from.tools.commands),
        }),
        uploads: PhoneUploads {
            store: uploads(desk, outside),
            files: Arc::new(SystemFiles),
            sessions: Arc::new(DesktopPaste::new(
                Rc::clone(&live.side.manager),
                terminal,
                Arc::clone(&sides.agents.registry),
                Rc::new(OnTheDesk),
            )),
        },
    }
}

/// What the link asks the app through, for a test that asks as a phone does.
#[cfg(test)]
pub mod for_tests {
    use std::rc::Weak;

    use kangentic_mobile_bridge::app::PhonePullRequests;
    use kangentic_mobile_bridge::phone_tasks::{PhoneTasks, PhoneTerminals, PhoneTools};

    use super::*;

    /// The link alone keeps them, as in the app.
    struct Kept {
        tasks: Weak<dyn PhoneTasks>,
        terminals: Weak<dyn PhoneTerminals>,
        tools: Weak<dyn PhoneTools>,
        pull_requests: Weak<dyn PhonePullRequests>,
    }

    pub struct AsAPhone {
        pub tasks: Rc<dyn PhoneTasks>,
        pub terminals: Rc<dyn PhoneTerminals>,
        pub tools: Rc<dyn PhoneTools>,
        pub pull_requests: Rc<dyn PhonePullRequests>,
    }

    thread_local! {
        static KEPT: RefCell<Option<Kept>> = const { RefCell::new(None) };
    }

    pub fn keep(app: &PhoneApp) {
        let kept = Kept {
            tasks: Rc::downgrade(&app.actions.tasks),
            terminals: Rc::downgrade(&app.actions.terminals),
            tools: Rc::downgrade(&app.actions.tools),
            pull_requests: Rc::downgrade(&app.pull_requests),
        };
        KEPT.replace(Some(kept));
    }

    /// `None` on the desk of a core without a link to the phones.
    pub fn as_a_phone() -> Option<AsAPhone> {
        KEPT.with_borrow(|kept| {
            let kept = kept.as_ref()?;
            Some(AsAPhone {
                tasks: kept.tasks.upgrade()?,
                terminals: kept.terminals.upgrade()?,
                tools: kept.tools.upgrade()?,
                pull_requests: kept.pull_requests.upgrade()?,
            })
        })
    }
}
