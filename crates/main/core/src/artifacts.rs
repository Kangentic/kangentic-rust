//! The Artifacts view: what a task's folder of artifacts holds, the server that shows them, and the design guide.

pub mod design_adapters;
pub mod design_agents;
pub mod design_app;
pub mod design_serves;
pub mod design_store;

use std::collections::HashSet;
use std::io;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::Duration;

use async_trait::async_trait;
use kangentic_agent_commands::app::{ArtifactTools, ViewerPictures};
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_app_traits::PartError;
use kangentic_artifacts::actions::ArtifactActions;
use kangentic_artifacts::artifacts::design_agent::send::DesignAgentGateway;
use kangentic_artifacts::artifacts::design_agent_prompt::DesignAgentBriefs;
use kangentic_artifacts::artifacts::design_guide_delivery::{
    DesignGuideDeliveries, GuideConversation,
};
use kangentic_artifacts::artifacts::design_guide_store::DesignGuideStore;
use kangentic_artifacts::artifacts::domain_report::ArtifactDomainReports;
use kangentic_artifacts::artifacts::linking::{ArtifactLinks, ArtifactLinksParts};
use kangentic_artifacts::delivery::answer_turns::AnswerTurns;
use kangentic_artifacts::delivery::builds::ArtifactBuilds;
use kangentic_artifacts::delivery::delivery_order::DeliveryOrder;
use kangentic_artifacts::delivery::notes_relay::{
    AppDesigner, NotesRelay, RelayDesigner, relay_reporter,
};
use kangentic_artifacts::delivery::{ArtifactDeliveries, DeliveryParts};
use kangentic_artifacts::design_kit::KitLocks;
use kangentic_artifacts::error::Result;
use kangentic_artifacts::files::local::{LocalDisk, PatientDisk};
use kangentic_artifacts::originals::claude::ClaudeLayoutReports;
use kangentic_artifacts::originals::conversions::FileConversions;
use kangentic_artifacts::originals::link::LinkOriginals;
use kangentic_artifacts::outside::{
    self as store, HeldFor, Machine, ProjectArtifactIndex, ViewWindows,
};
use kangentic_artifacts::page::browser::HiddenPages;
use kangentic_artifacts::pictures::picture::{
    ENCODE_TIMEOUT, HeifDecoder, HeifImage, PICTURE_THREAD_TIMEOUT, PictureThreads, PictureWorker,
};
use kangentic_artifacts::pictures::{ArtifactPictures, CaptureOrder, PicturePngs};
use kangentic_artifacts::publish::build::PublishBuilder;
use kangentic_artifacts::publish::buttons::PublishButtonsShown;
use kangentic_artifacts::publish::publisher::ArtifactPublisher;
use kangentic_artifacts::publish::wiring::{AppPublishHost, AppPublishParts};
use kangentic_artifacts::server::ArtifactServers;
use kangentic_artifacts::server::site::ViewerFolder;
use kangentic_artifacts::service::LocalArtifacts;
use kangentic_automations::held_messages::{HeldMessages, HoldOutcome, HoldTaskMessage};
use kangentic_git_worktrees::disk::DiskError;
use kangentic_git_worktrees::worktrees::{DirectoryMoves, Worktrees};
use kangentic_ipc_handlers::register_all::messages::caught;
use kangentic_ipc_session_handlers::app_thread::{AppThread, app_thread};
use kangentic_ipc_task_handlers::app::{PageEvent, RaisedWindow};
use kangentic_ipc_task_handlers::local_artifacts::{
    AppArtifacts, ArtifactParts, ArtifactWindows, LocalArtifactMessages, SenderPages, TaskDesigner,
};
use kangentic_ipc_task_handlers::projects::directory_move::FolderRenames;
use kangentic_ipc_task_lifecycle::files::clipboard_image::PastedImages;
use kangentic_mobile_bridge_relay::uploads::sweep::SweepOutside;
use kangentic_protocol::crypto::random::SystemRandom;
use kangentic_pty_sessions::registry::is_synthetic_session_event;
use kangentic_remote_hosts::files::host_transfer::ProjectHosts;
use kangentic_shared_types::{ArtifactImportProgress, ipc};
use kangentic_startup::files::OwnFiles;
use serde_json::{Value, json};

use super::artifacts::design_agents::DesignAgentSide;
use super::browser::browsers::BrowserSide;
use super::git::GitSide;
use super::outside::Log;
use super::reports;
use super::shared::{MainPage, OnTheDesk, Shared};
use super::transition_engine::board::BoardSide;
use crate::shipped::{VIEWER_FOLDER, beside_this_program};
use kangentic_agent_no_agents::no_design_agent::NoDesignAgent;
use kangentic_window::desktop::PageNumbers;
use kangentic_window::link::WindowLink;
use kangentic_window::pushes::Pushes;

/// The artifacts, once for the whole app.
pub struct ArtifactSide {
    pub messages: Rc<LocalArtifactMessages>,
    pub guide: Arc<DesignGuideStore>,
    /// The same artifacts, for the agents' tools.
    pub tools: ArtifactTools,
    /// Puts what an agent published on its task.
    pub links: Arc<ArtifactLinks>,
    /// Hears of a link that an agent published, and of the end of its turn.
    pub publisher: Arc<ArtifactPublisher>,
    /// The turns that work on what was sent.
    pub answers: Arc<AnswerTurns>,
    /// Sends a message to a Design agent, for another agent.
    pub gateway: Option<Arc<DesignAgentGateway>>,
    /// What draws a saved artifact.
    #[cfg_attr(
        not(feature = "devtools"),
        expect(dead_code, reason = "only the tools for developers ask it")
    )]
    pub pictures: Arc<ArtifactPictures>,
    #[cfg_attr(
        not(feature = "devtools"),
        expect(dead_code, reason = "only the tools for developers ask it")
    )]
    pub pngs: Arc<PicturePngs>,
    servers: Arc<ArtifactServers>,
    gone: GonePages,
}

/// The clock and the random bytes of this computer.
fn machine() -> Machine {
    Machine {
        clock: Arc::new(SystemClock),
        random: Arc::new(SystemRandom),
    }
}

impl ArtifactSide {
    /// Has to be called on the desk's thread.
    pub fn new(
        shared: &Shared,
        git: &GitSide,
        board: &BoardSide,
        designs: Option<&DesignAgentSide>,
        browsers: &BrowserSide,
    ) -> Self {
        let artifacts = &board.artifacts;
        let platform = Platform::current();
        let log = Arc::new(Log);
        let databases = Arc::new(shared.projects.clone());
        let settings = Arc::new(shared.settings.clone());
        let announcements = Arc::new(shared.announcements.clone());
        let views = Arc::new(Views {
            pushes: shared.announcements.pushes.clone(),
            link: shared.desktop.link.clone(),
            numbers: shared.desktop.numbers.clone(),
        });
        let sessions = Arc::clone(&shared.agents.of_links);
        let AgentsOfArtifacts {
            designer,
            agents,
            terminals,
            files,
            briefs,
            guides,
        } = AgentsOfArtifacts::new(shared, designs);
        let locks = Arc::new(shared.locks.clone());
        let pages = Arc::new(HiddenPages::new(Arc::clone(&browsers.lanes)));
        let (order, captures) = (DeliveryOrder::default(), Arc::<CaptureOrder>::default());
        let buttons = Arc::<PublishButtonsShown>::default();
        let answers = Arc::new(AnswerTurns::new(
            Arc::clone(&agents),
            views.clone(),
            is_synthetic_session_event,
        ));
        let servers = Arc::new(ArtifactServers::new(
            viewer_folder(platform),
            machine(),
            log.clone(),
        ));
        let threads = Arc::new(PictureThreads::new(
            Arc::new(PictureWorker {
                decoder: Arc::new(NoHeifDecoder),
            }),
            PICTURE_THREAD_TIMEOUT,
            ENCODE_TIMEOUT,
        ));

        // A link asks the publisher whether it is its own, and the publisher has the links tell the board.
        let publisher_later = Arc::<OnceLock<Weak<ArtifactPublisher>>>::default();
        let asked = Arc::clone(&publisher_later);
        let links = Arc::new(ArtifactLinks::new(ArtifactLinksParts {
            databases: databases.clone(),
            projects: databases.clone(),
            sessions: sessions.clone(),
            announcements: announcements.clone(),
            domain_reports: Arc::new(ArtifactDomainReports::new(log.clone(), reports::claim_site)),
            is_publish_link: Box::new(move |session_id, url| {
                let publisher = asked.get().and_then(Weak::upgrade);
                publisher.is_some_and(|publisher| publisher.is_publish_link(session_id, url))
            }),
            reports: log.clone(),
        }));
        let (announcing, linking) = (Arc::clone(&links), Arc::clone(&links));
        let host = AppPublishHost::new(AppPublishParts {
            sessions: sessions.clone(),
            databases: databases.clone(),
            terminals: Arc::clone(&terminals),
            windows: views.clone(),
            buttons: Arc::clone(&buttons),
            briefs: Arc::clone(&briefs),
            artifacts: artifacts.clone(),
            announce: Box::new(move |project_id, task_id| {
                announcing.announce_changed(project_id, task_id)
            }),
            machine: machine(),
            reports: log.clone(),
            messages: log.clone(),
        });
        let publisher = ArtifactPublisher::new(Arc::new(host), order.clone());
        // Nobody else sets it.
        let _ = publisher_later.set(Arc::downgrade(&publisher));

        let builds = Arc::<ArtifactBuilds>::default();
        let deliveries = ArtifactDeliveries::new(DeliveryParts {
            order: order.clone(),
            artifacts: artifacts.clone(),
            builds: Arc::clone(&builds),
            answers: Arc::clone(&answers),
            agents,
            sessions,
            terminals,
            held: Arc::new(HeldOnTheDesk::new(&shared.messaging.held)),
            files,
            images: Arc::new(PastedOnThisComputer(git.temp_directory.clone())),
            serves: Arc::new(board.serves.clone()),
            databases: databases.clone(),
            settings: settings.clone(),
            briefs,
            guides,
            machine: machine(),
            reports: log.clone(),
        });
        let gateway = |designs: &DesignAgentSide| {
            DesignAgentGateway::new(Arc::clone(&designs.agents), Arc::clone(&deliveries) as _)
        };
        let relayed: Arc<dyn RelayDesigner> = match designs {
            Some(designs) => Arc::new(AppDesigner {
                agents: Arc::clone(&designs.agents),
                gateway: gateway(designs),
            }),
            None => Arc::new(NoDesignAgent),
        };
        let gateway = designs.map(|designs| Arc::new(gateway(designs)));
        let actions = ArtifactActions {
            artifacts: artifacts.clone(),
            servers: Arc::clone(&servers),
            locks: locks.clone(),
            machine: machine(),
        };
        let work = AppArtifacts {
            actions: actions.clone(),
            databases: databases.clone(),
            pictures: Arc::new(ArtifactPictures::new(
                pages.clone(),
                captures.clone(),
                log.clone(),
            )),
            pngs: Arc::new(PicturePngs::new(Arc::clone(&threads), log.clone())),
            deliveries,
            publisher: Arc::clone(&publisher),
            builder: PublishBuilder::new(pages.clone(), captures, machine()),
            links: Arc::new(LinkOriginals::new(
                pages.clone(),
                PicturePngs::new(Arc::clone(&threads), log.clone()),
                ClaudeLayoutReports::new(log.clone()),
            )),
            conversions: Arc::new(FileConversions::new(platform, threads, log.clone())),
            disk: Arc::new(SystemFiles),
        };
        let actions = Arc::new(actions);
        let tools = ArtifactTools {
            builds,
            kit_locks: Arc::<KitLocks>::default(),
            conversions: Arc::clone(&work.conversions),
            // An agent names what it saves by its path.
            disk: Arc::new(OwnFiles(shared.projects.databases.paths().guard().clone())),
            // The commands take the index of their own project in place of this one.
            index: Arc::new(ProjectArtifactIndex {
                databases: databases.clone(),
                project_id: String::new(),
            }),
            pictures: Rc::new(ViewerPictures {
                actions: Arc::clone(&actions),
                pictures: Arc::clone(&work.pictures),
                pngs: Arc::clone(&work.pngs),
            }),
            served_builds: Rc::new(board.serves.clone()),
            notes_relay: Rc::new(NotesRelay {
                designer: relayed,
                projects: databases.clone(),
                databases: databases.clone(),
                artifacts: artifacts.clone(),
                deliveries: Arc::clone(&work.deliveries),
                reporter: relay_reporter(log),
            }),
            actions,
        };
        let (pictures, pngs) = (Arc::clone(&work.pictures), Arc::clone(&work.pngs));
        let gone = GonePages::default();
        let messages = LocalArtifactMessages::new(
            ArtifactParts {
                work: Arc::new(work),
                designer,
                order,
                projects: databases.clone(),
                databases,
                locks,
                pages: Arc::new(ImportingPages {
                    gone: gone.clone(),
                    windows: views.as_ref().clone(),
                }),
                clock: Arc::new(SystemClock),
                platform,
                changed: artifacts.changed().clone(),
                announce: Arc::new(move |project_id, task_id| {
                    links.announce_changed(project_id, task_id)
                }),
            },
            ArtifactWindows {
                views,
                viewers: Arc::new(browsers.viewers()),
                guests: Arc::clone(&browsers.live_links),
                buttons,
                clipboard: Rc::new(shared.desktop.clone()),
                main_window: Rc::new(shared.window.clone()),
                announcements: announcements.clone(),
                background: Rc::new(OnTheDesk),
            },
        );
        Self {
            messages: Rc::new(messages),
            guide: Arc::new(DesignGuideStore::new(settings, announcements)),
            tools,
            links: linking,
            publisher,
            answers,
            gateway,
            pictures,
            pngs,
            servers,
            gone,
        }
    }

    /// What has to hear that a page is gone.
    pub fn page_left(&self) -> impl Fn(u32) + 'static {
        let (messages, gone) = (Rc::clone(&self.messages), self.gone.clone());
        move |page| {
            gone.add(page);
            messages.page_event(page, PageEvent::Destroyed);
        }
    }

    /// Closes the server.
    pub fn ending(&self) -> impl FnOnce() + 'static {
        let servers = Arc::clone(&self.servers);
        move || servers.close()
    }
}

/// What the artifacts ask of the agents that run.
struct AgentsOfArtifacts {
    designer: Arc<dyn TaskDesigner>,
    agents: Arc<dyn store::TaskAgents>,
    terminals: Arc<dyn store::AgentTerminals>,
    files: Arc<dyn store::SessionFiles>,
    briefs: Arc<DesignAgentBriefs>,
    guides: Arc<DesignGuideDeliveries>,
}

impl AgentsOfArtifacts {
    fn new(shared: &Shared, designs: Option<&DesignAgentSide>) -> Self {
        if let Some(designs) = designs {
            let app = Arc::new(designs.app.clone());
            return Self {
                designer: Arc::new(Arc::clone(&designs.agents)),
                agents: app.clone(),
                terminals: app.clone(),
                files: app,
                briefs: Arc::clone(&designs.briefs),
                guides: Arc::clone(&designs.guides),
            };
        }
        let nobody = Arc::new(NoDesignAgent);
        let no_conversation = |_: &str| {
            Ok(GuideConversation {
                id: None,
                reports_compaction: false,
            })
        };
        Self {
            designer: nobody.clone(),
            agents: nobody.clone(),
            terminals: nobody.clone(),
            files: nobody,
            briefs: Arc::default(),
            guides: Arc::new(DesignGuideDeliveries::new(
                Arc::new(shared.projects.clone()),
                Arc::clone(&shared.agents.of_links),
                Box::new(no_conversation),
                Arc::new(Log),
            )),
        }
    }
}

/// The saved artifacts of every project. All of them are on this computer.
pub fn local_artifacts(worktrees: &Worktrees, hosts: ProjectHosts) -> LocalArtifacts {
    let platform = Platform::current();
    LocalArtifacts::new(
        hosts,
        LocalDisk {
            disk: Arc::new(SystemFiles),
            patient: Arc::new(PatientFiles {
                worktrees: worktrees.clone(),
                moves: FolderRenames {
                    disk: Arc::new(SystemFiles),
                },
            }),
            platform,
            machine: machine(),
        },
        Arc::new(Log),
    )
}

/// `TRANSIENT_RETRY_DELAYS_MS`
const RENAME_DELAYS: [Duration; 3] = [
    Duration::from_millis(100),
    Duration::from_millis(200),
    Duration::from_millis(400),
];

/// Tries again after each delay, for as long as the failure is one that passes.
async fn patiently<Trying: Future<Output = io::Result<()>>>(
    try_it: impl Fn() -> Trying,
    is_transient: impl Fn(&io::Error) -> bool,
) -> io::Result<()> {
    let mut delays = RENAME_DELAYS.iter();
    loop {
        let Err(error) = try_it().await else {
            return Ok(());
        };
        match delays.next().filter(|_| is_transient(&error)) {
            Some(delay) => tokio::time::sleep(*delay).await,
            None => return Err(error),
        }
    }
}

/// Moves and deletes that wait for a program that has the file open.
struct PatientFiles {
    worktrees: Worktrees,
    moves: FolderRenames,
}

#[async_trait]
impl PatientDisk for PatientFiles {
    async fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        let is_transient = |error: &io::Error| {
            let error = DiskError::new(error, "rename", from);
            self.moves.is_transient(error.code())
        };
        patiently(|| tokio::fs::rename(from, to), is_transient).await
    }

    async fn delete_tree(&self, path: &str) -> io::Result<()> {
        let deleted = SweepOutside::delete_tree(&self.worktrees, path.as_ref()).await;
        deleted.map(drop).map_err(io::Error::other)
    }
}

/// The folder of the viewer page, beside the program. The server answers without it, but not for that page.
fn viewer_folder(platform: Platform) -> ViewerFolder {
    let folder = beside_this_program()
        .map(|folder| folder.join(VIEWER_FOLDER))
        .ok();
    ViewerFolder {
        root: folder.map(|folder| folder.display().to_string()),
        platform,
        files: Arc::new(SystemFiles),
    }
}

/// The library that reads HEIC files is not picked yet, so each of them is one that cannot be read.
struct NoHeifDecoder;

impl HeifDecoder for NoHeifDecoder {
    fn images<'a>(&self, _bytes: &'a [u8]) -> Option<Vec<Box<dyn HeifImage + 'a>>> {
        None
    }
}

/// The pages that are gone. No number is given twice.
#[derive(Clone, Default)]
struct GonePages(Arc<Mutex<HashSet<u32>>>);

impl GonePages {
    fn add(&self, page: u32) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(page);
    }

    fn has(&self, page: u32) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&page)
    }
}

/// How far a file is goes to every window, because a push has no single receiver here. Each import has an id of its own,
/// and a window that did not start it does not know the id.
struct ImportingPages {
    gone: GonePages,
    windows: Views,
}

impl SenderPages for ImportingPages {
    fn is_gone(&self, page_id: u32) -> bool {
        self.gone.has(page_id)
    }

    fn import_progress(&self, _page_id: u32, progress: &ArtifactImportProgress) {
        self.windows
            .broadcast(ipc::ARTIFACTS_IMPORT_PROGRESS, json!(progress));
    }
}

/// The windows, each by the number of its page.
#[derive(Clone)]
struct Views {
    pushes: Pushes,
    link: WindowLink,
    numbers: PageNumbers,
}

impl ViewWindows for Views {
    fn broadcast(&self, channel: &str, event: Value) {
        self.pushes.send_on(channel, &[event]);
    }

    fn is_on_screen(&self, window_id: u32) -> bool {
        let is_main = window_id == self.numbers.main.load(Ordering::Relaxed);
        let standing = self.link.standing((!is_main).then_some(window_id));
        standing.is_some_and(|standing| !standing.minimized)
    }
}

/// The core never brings a window to the front. A window that hears of a request does it itself.
impl RaisedWindow for MainPage {
    fn stays_in_background(&self) -> bool {
        true
    }

    fn is_minimized(&self) -> bool {
        false
    }

    fn restore(&self) {}

    fn focus(&self) {}
}

/// The pictures somebody pasted. They are in the core's own folder for short-lived files.
struct PastedOnThisComputer(String);

impl PastedOnThisComputer {
    fn pictures(&self) -> PastedImages {
        PastedImages::new(Arc::new(SystemFiles), Platform::current(), &self.0)
    }
}

#[async_trait]
impl store::PastedImages for PastedOnThisComputer {
    fn is_pasted_image(&self, path: &str) -> bool {
        self.pictures().is_pasted_image(path)
    }

    async fn read(&self, path: &str) -> Option<Vec<u8>> {
        let (folder, path) = (self.0.clone(), path.to_owned());
        let read = tokio::task::spawn_blocking(move || Self(folder).pictures().read(&path));
        read.await.ok().flatten()
    }
}

/// The messages that wait for an agent live on the desk's thread, and are asked from any.
struct HeldOnTheDesk(AppThread<HeldMessages>);

impl HeldOnTheDesk {
    fn new(held: &Rc<HeldMessages>) -> Self {
        let (thread, jobs) = app_thread();
        tokio::task::spawn_local(jobs.serve(held));
        Self(thread)
    }
}

/// The row that holds the message, or why none does. `None` is a desk that is gone.
fn held_row(held: Option<Result<HoldOutcome>>) -> Result<String> {
    match held {
        Some(Ok(HoldOutcome::Held { row_id, .. })) => Ok(row_id),
        Some(Ok(HoldOutcome::Refused { error })) => Err(PartError::Refused(error)),
        Some(Err(error)) => Err(error),
        None => Err(PartError::Refused("Kangentic is closing.".to_owned())),
    }
}

impl store::HeldMessages for HeldOnTheDesk {
    fn hold(&self, held_for: &HeldFor, message: &str) -> Result<String> {
        let message = HoldTaskMessage {
            project_id: held_for.project_id.clone(),
            task_id: held_for.task_id.clone(),
            message: message.to_owned(),
            sent_to_session: held_for.sent_to_session.clone(),
            ..HoldTaskMessage::default()
        };
        let held = self.0.ask(move |held| {
            let held = held.hold(&message, None);
            held.map_err(|error| PartError::from(caught(&*error)))
        });
        held_row(held)
    }

    fn hand_over(&self, held_for: &HeldFor) {
        let HeldFor {
            project_id,
            task_id,
            sent_to_session,
        } = held_for.clone();
        self.0
            .tell(move |held| held.hand_over(&project_id, &task_id, sent_to_session.as_deref()));
    }

    fn is_claimed(&self, task_id: &str, row_id: &str) -> bool {
        let (task_id, row_id) = (task_id.to_owned(), row_id.to_owned());
        let is_claimed = self
            .0
            .ask(move |held| held.is_row_claimed(&task_id, &row_id));
        is_claimed.unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::path::Path;

    use kangentic_artifacts::pictures::picture::{PictureLimits, decode_heic};
    use kangentic_core_link::{Role, Services, Update, Window, claim};
    use kangentic_run_guard::RunGuard;
    use tokio::time::Instant;

    use super::*;
    use crate::artifacts::design_app::gone::{Gone, gone};
    use crate::tests::pushes_heard::heard;
    use kangentic_window::link::News;
    use kangentic_window_link::{Happened, Standing, WindowAsks, WindowHappened, WindowStands};

    /// The end of a publish is told in a notice when no window on the screen shows its button.
    // runs-here: the window's program is a connection of this test
    #[tokio::test(flavor = "multi_thread")]
    async fn a_window_that_is_minimized_or_crashed_shows_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (link, mut news) = WindowLink::new(Arc::new(kangentic_browser_pane::UnavailablePanes));
        let mut services = Services::new();
        link.register(&mut services).unwrap();
        let gone = link.clone();
        services.on_window_gone(move |window| gone.connection_ended(window));
        let claim = claim(&guard, Role::Core).unwrap();
        tokio::spawn(claim.serve(services, std::future::pending()));
        let program = Window::connect(&guard, Role::Core).await.unwrap();
        let mut asks = program.follow::<WindowAsks>().await.unwrap();
        assert!(matches!(asks.next().await.unwrap(), Update::Whole { .. }));

        let numbers = PageNumbers::default();
        numbers.main.store(1, Ordering::Relaxed);
        let views = Views {
            pushes: Pushes::default(),
            link,
            numbers,
        };
        for minimized in [true, false] {
            let now = Standing {
                minimized,
                ..Standing::default()
            };
            let stands = WindowStands { page: None, now };
            program.request(&stands).await.unwrap();
            assert_eq!(views.is_on_screen(1), !minimized);
        }

        drop((asks, program));
        let closed = News::Happened(WindowHappened {
            page: None,
            what: Happened::Closed,
        });
        let ends = async { while news.recv().await.unwrap() != closed {} };
        let ended = tokio::time::timeout(Duration::from_secs(30), ends).await;
        assert!(ended.is_ok(), "nobody hears that the window is gone");
        assert!(!views.is_on_screen(1));
    }

    /// A note that nobody holds is not told as held.
    #[test]
    fn a_core_that_ends_holds_no_message() {
        let held = HeldOnTheDesk(app_thread().0);
        let held_for = HeldFor {
            project_id: "project".to_owned(),
            task_id: "task".to_owned(),
            sent_to_session: None,
        };
        let refused = store::HeldMessages::hold(&held, &held_for, "Go on");
        assert_eq!(refused.unwrap_err().to_string(), "Kangentic is closing.");
        assert!(!store::HeldMessages::is_claimed(&held, "task", "row"));
    }

    /// Whoever sent the note reads why it was not kept.
    #[test]
    fn a_message_that_is_not_held_says_why() {
        let refusal = "The task is in Done.";
        let refused = HoldOutcome::Refused {
            error: refusal.to_owned(),
        };
        let failure = PartError::Refused(refusal.to_owned());
        for outcome in [Ok(refused), Err(failure)] {
            let told = held_row(Some(outcome)).unwrap_err();
            assert_eq!(told.to_string(), refusal);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_file_that_is_open_elsewhere_is_moved_when_it_is_closed() {
        let busy = || io::Error::from(io::ErrorKind::PermissionDenied);
        let moved_after = async |failures: u32, is_transient: bool| {
            let (tried, start) = (Cell::new(0), Instant::now());
            let try_it = || {
                tried.set(tried.get() + 1);
                std::future::ready(if tried.get() > failures {
                    Ok(())
                } else {
                    Err(busy())
                })
            };
            let moved = patiently(try_it, |_| is_transient).await.is_ok();
            (moved, tried.get(), start.elapsed().as_millis())
        };
        assert_eq!(moved_after(0, true).await, (true, 1, 0));
        assert_eq!(moved_after(3, true).await, (true, 4, 700));
        assert_eq!(moved_after(9, true).await, (false, 4, 700));
        assert_eq!(moved_after(9, false).await, (false, 1, 0));
    }

    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn a_folder_of_artifacts_is_moved_and_one_that_is_gone_fails() {
        let Gone { app, folder, .. } = &gone().await;
        let files = PatientFiles {
            worktrees: app.0.worktrees.clone(),
            moves: FolderRenames {
                disk: Arc::new(SystemFiles),
            },
        };
        let [from, to] = ["from", "to"].map(|name| folder.path().join(name));
        std::fs::create_dir(&from).unwrap();
        std::fs::write(from.join("page.html"), "a page").unwrap();
        let text = |path: &Path| path.to_string_lossy().into_owned();
        files.rename(&text(&from), &text(&to)).await.unwrap();
        let moved = std::fs::read_to_string(to.join("page.html"));
        assert_eq!(moved.unwrap(), "a page");
        assert!(!from.exists());
        let asked_at = std::time::Instant::now();
        let failed = files.rename(&text(&from), &text(&to)).await.unwrap_err();
        assert_eq!(failed.kind(), io::ErrorKind::NotFound);
        assert!(asked_at.elapsed() < RENAME_DELAYS[2], "it was tried again");
    }

    /// An agent can name any path of this computer.
    #[tokio::test]
    async fn only_a_pasted_picture_is_read() {
        let folder = tempfile::tempdir().unwrap();
        let pasted = folder.path().join("kangentic-clipboard");
        std::fs::create_dir(&pasted).unwrap();
        let [there, gone, elsewhere] = [
            pasted.join("pasted-image-1.png"),
            pasted.join("pasted-image-2.png"),
            folder.path().join("pasted-image-3.png"),
        ];
        std::fs::write(&there, "one").unwrap();
        std::fs::write(&elsewhere, "three").unwrap();
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let pictures = PastedOnThisComputer(text(folder.path()));
        for (path, is_pasted, read) in [
            (&there, true, Some(b"one".to_vec())),
            (&gone, true, None),
            (&elsewhere, false, None),
        ] {
            let path = text(path);
            let told = store::PastedImages::is_pasted_image(&pictures, &path);
            assert_eq!(told, is_pasted, "{path}");
            let bytes = store::PastedImages::read(&pictures, &path).await;
            assert_eq!(bytes, read, "{path}");
        }
    }

    #[test]
    fn a_picture_in_the_format_of_a_phone_is_said_to_be_unreadable() {
        let heic = b"\0\0\0\x18ftypheic";
        let failed = decode_heic(&NoHeifDecoder, heic, PictureLimits::default());
        assert_eq!(
            failed.unwrap_err().to_string(),
            "The HEIC could not be read."
        );
    }

    /// An import into a page that is gone is called off.
    #[tokio::test]
    async fn an_import_tells_the_windows_how_far_it_is_and_knows_the_pages_that_are_gone() {
        let (link, _news) = WindowLink::new(Arc::new(kangentic_browser_pane::UnavailablePanes));
        let pushes = Pushes::default();
        let gone = GonePages::default();
        let pages = ImportingPages {
            gone: gone.clone(),
            windows: Views {
                pushes: pushes.clone(),
                link,
                numbers: PageNumbers::default(),
            },
        };
        assert!(!pages.is_gone(7));
        gone.add(7);
        assert!(pages.is_gone(7) && !pages.is_gone(8));

        let progress = json!({ "importId": "i", "sentBytes": 1, "totalBytes": 2 });
        let made = serde_json::from_value(progress.clone()).unwrap();
        let heard = heard(&pushes, 1, || pages.import_progress(8, &made)).await;
        let channel = ipc::ARTIFACTS_IMPORT_PROGRESS.to_owned();
        assert_eq!(heard, [(channel, json!({ "progress": progress }))]);
    }
}
