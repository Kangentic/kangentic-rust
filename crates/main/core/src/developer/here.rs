//! The tools for developers, over what the core has running. No part of the app is made a second time for them.

use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::thread::ThreadId;

use indexmap::IndexMap;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_agent_core::server::DevtoolsRegister;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_database::SystemStamps;
use kangentic_devtools::app_data::AppData;
use kangentic_devtools::artifact_picture::SavedArtifactBoards;
use kangentic_devtools::cookie_jars::CookieJars;
use kangentic_devtools::lag::host::{LagJournalHost, LagJournalHostParts};
use kangentic_devtools::lag::stall_profiler::{
    StallProfiler, StallProfilerParts, stall_profile_directory,
};
use kangentic_devtools::preview::clones::PreviewClones;
use kangentic_devtools::preview::{WorktreeTask, preview_task_label};
use kangentic_devtools::seed::{SeedParts, Seeds, SystemChance};
use kangentic_devtools::server::app::AppContext;
use kangentic_devtools::server::{InspectionParts, InspectionServer, frame_rows};
use kangentic_devtools::spawn_tracer::TracedProcesses;
use kangentic_devtools::terminal::composed_width_sampler::ComposedSampleSource;
use kangentic_devtools_screens::install::{Launch, SystemMachinery, TerminalRecorders};
use kangentic_diagnostics::clock::SystemMeasuringClock;
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_diagnostics::memory::host_memory_census::CensusReports;
use kangentic_ipc_session_handlers::app_thread::app_thread;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::outside::WorktreePreviews;
use kangentic_pty_screen_grid::ScreenGrid;
use kangentic_pty_sessions::terminal_trace::TerminalTrace;
use kangentic_startup::program::{Later, Program};
use kangentic_startup::quit::clean_up::StepError;
use kangentic_startup::running::developer::ToolsForDevelopers;
use kangentic_startup::running::outside::DeveloperTools as _;
use kangentic_startup::start::StartupTimer;
use kangentic_startup::worktree_task::find_task_by_worktree_path;
use kangentic_task_detail::DetailOwnerRegistry;
use tokio::runtime::Handle;
use tokio::sync::Notify;

use super::context::{
    CommandsOfAgents, JarsOfPanes, StartOfWorkflowAgents, TimerLater, TimesOfTheApp,
};
use super::inspected::{OnDesk, RunningCore, TraceAfar};
use super::menus::{self, OpenMenus};
use super::page::{self, FolderOfTheApp, PageOfTheWindow};
use super::previews::{self, StopsOfPreviews, ToolsLater};
use super::seeds::{self, AppForSeeds, ArtifactsForSeeds, IndexForSeeds, PreviewFiller};
use super::sessions::SessionsForTools;
use super::{DeveloperFrom, StartsPrograms, TracesOfSessions, traces};
use crate::agent::agents::home_folder;
use crate::desk::Desk;
use crate::diagnostics::memory_census::census;
use crate::log::Records;
use crate::outside::{FoldersOfReports, Log};
use crate::shared::OpenNow;
use crate::startup::app_program::{carries_on, facts, previewed_worktree, started_for};
use crate::startup::from_app::from_app;
use crate::thread::Registry;
use kangentic_agent_preview_limits::agents::PreviewAgents;

/// Times the starts of programs on the desk's thread. A start elsewhere holds up no window, and the original does not see
/// those of its other processes either.
struct StartsOfTheDesk {
    desk: ThreadId,
    timed: TracedProcesses,
}

impl Processes for StartsOfTheDesk {
    fn spawn(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child {
        if std::thread::current().id() == self.desk {
            return self.timed.spawn(command, args, options);
        }
        self.timed.inner.spawn(command, args, options)
    }

    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        self.timed.inner.signal(target, signal)
    }

    fn end_tree(&self, pid: u32) -> Child {
        self.timed.inner.end_tree(pid)
    }
}

/// A census that a developer asks for is reported nowhere.
struct SendsNothing;

impl CensusReports for SendsNothing {
    fn report(&self, _: &Tags) -> bool {
        false
    }

    fn keep_on_scope(&self, _: &Tags) {}

    fn report_failure(&self, _: &Caught) {}
}

/// What the desk has by the time the core is made.
struct Begun {
    records: Records,
    stop: Arc<Notify>,
    open: OpenNow,
}

/// What is there once all parts of the core are made.
struct Made {
    tools: Rc<ToolsForDevelopers>,
    /// The port's own data folder. The original looks in the one of the installed app.
    config_dir: PathBuf,
    filler: Rc<PreviewFiller>,
    /// Kept, because the handles to it lead nowhere without it.
    _on_desk: Rc<OnDesk>,
}

#[derive(Default)]
struct Inside {
    begun: OnceCell<Begun>,
    trace: OnceCell<Rc<TerminalTrace>>,
    sessions: Rc<OnceLock<SessionsForTools>>,
    later: Arc<OnceLock<ToolsLater>>,
    timer: Arc<TimerLater>,
    menus: Arc<OpenMenus>,
    made: OnceCell<Made>,
    is_installed: Cell<bool>,
    /// A project opened before the program had installed the tools.
    owes_refresh: Cell<bool>,
}

/// See the module above. A copy is the same one.
#[derive(Clone, Default)]
pub struct Developer(Rc<Inside>);

/// Without a preview around it no page is ever behind.
fn page_behind() -> Arc<dyn Fn() -> Option<String> + Send + Sync> {
    match from_app().page_behind {
        Some(asks) => Arc::from(asks(facts().launch.dev_restart_file.as_deref())),
        None => Arc::new(|| None),
    }
}

impl Developer {
    /// Before any part of the core is made.
    pub fn begin(&self, desk: &Desk, records: &Records, stop: &Arc<Notify>) {
        // The core is made once.
        let _ = self.0.begun.set(Begun {
            records: records.clone(),
            stop: Arc::clone(stop),
            open: desk.open_now.clone(),
        });
    }

    /// Has to be called on the desk's thread.
    pub fn times_starts(programs: StartsPrograms) -> StartsPrograms {
        Arc::new(StartsOfTheDesk {
            desk: std::thread::current().id(),
            timed: TracedProcesses {
                inner: programs,
                monitor: Arc::clone(LagMonitor::global()),
                clock: Arc::new(SystemMeasuringClock::default()),
                // The original reads it from the stack of JavaScript.
                describe_caller: Arc::new(|| None),
                platform: Platform::current(),
            },
        })
    }

    fn trace(&self) -> Rc<TerminalTrace> {
        let trace = self
            .0
            .trace
            .get_or_init(|| Rc::new(TerminalTrace::new(true)));
        Rc::clone(trace)
    }

    pub fn traces(&self) -> TracesOfSessions {
        let begun = self.0.begun.get();
        begun.map_or_else(TracesOfSessions::none, |begun| {
            traces::of_sessions(self.trace(), &begun.records)
        })
    }

    pub fn detail_owners(&self) -> DetailOwnerRegistry {
        DetailOwnerRegistry::with_log(Arc::new(SystemClock))
    }

    pub fn previews(&self) -> Option<Rc<dyn WorktreePreviews>> {
        Some(Rc::new(StopsOfPreviews(Rc::clone(&self.0.sessions))))
    }

    pub fn tools_of_agents(&self) -> Option<DevtoolsRegister> {
        previews::tools_of_agents(Arc::clone(&self.0.later))
    }

    /// Makes the tools. Nothing runs before [`install`](Self::install).
    pub fn parts_are_made(&self, from: &DeveloperFrom<'_>) {
        let Some(begun) = self.0.begun.get() else {
            return;
        };
        let _ = self.0.later.set(ToolsLater {
            itself: Arc::clone(&from.tools.itself),
            guard: from.desk.databases.paths().guard().clone(),
        });
        if let Some(live) = from.live {
            let _ = self.0.sessions.set(SessionsForTools {
                sessions: live.afar.clone(),
                host: Arc::clone(&live.side.host),
            });
        }
        let _ = self.0.made.set(self.make(begun, from));
    }

    fn make(&self, begun: &Begun, from: &DeveloperFrom<'_>) -> Made {
        let desk = from.desk;
        let mut facts = facts();
        // The tools look for the lockfile there, also when the core carries on and opens nothing.
        facts.launch.folder = started_for();
        let paths = desk.databases.paths();
        let config_dir = paths.config_dir().display().to_string();
        // Both are folders inside the port's own data folder.
        let home = home_folder(paths.config_dir());
        let on_desk = Rc::new(OnDesk {
            trace: self.trace(),
            listening: RefCell::default(),
            workflows: Rc::clone(&from.sides.workflows.workflows),
            details: Rc::clone(from.details),
            server: Rc::clone(&from.tools.listening.server),
        });
        let (thread, jobs) = app_thread();
        tokio::task::spawn_local(jobs.serve(&on_desk));
        let data = AppData {
            databases: Arc::clone(&desk.databases),
            stamps: Arc::new(SystemStamps),
            dev_ports: Arc::clone(&desk.dev_ports),
            roots: Arc::new(FoldersOfReports),
            log: Arc::new(Log),
        };
        let page = Arc::<PageOfTheWindow>::default();
        let folder = FolderOfTheApp {
            started_for: facts.launch.folder.clone(),
            open: desk.open_now.clone(),
        };
        page::follow(
            &page,
            &from.shared.desktop,
            &desk.window,
            &folder,
            &desk.runtime,
        );
        let sessions = self.0.sessions.get().cloned();
        let app = RunningCore {
            page: Arc::clone(&page),
            desk: thread.clone(),
            settings: desk.configs.clone(),
            facts: facts.clone(),
            open: desk.open_now.clone(),
            folder,
            sessions: sessions.clone().map(Arc::new),
            context: AppContext {
                data: data.clone(),
                workflow_start: Arc::new(StartOfWorkflowAgents {
                    desk: thread.clone(),
                    settings: desk.configs.clone(),
                }),
                commands: Arc::new(CommandsOfAgents(from.tools.contexts.clone())),
                artifacts: Arc::new(SavedArtifactBoards {
                    actions: from.artifacts.tools.actions.as_ref().clone(),
                    pictures: Arc::clone(&from.artifacts.pictures),
                    pngs: Arc::clone(&from.artifacts.pngs),
                }),
            },
            itself: Arc::clone(&from.tools.itself),
            retrieval: from.sides.search.calls.clone(),
            window: desk.window.clone(),
            runtime: desk.runtime.clone(),
            menus: Arc::clone(&self.0.menus),
            stop: Arc::clone(&begun.stop),
        };
        let machinery = self.machinery(begun, from, app, (&config_dir, sessions));
        let clones = previews::clones(
            data.clone(),
            Arc::clone(&from.starting.off_main),
            Arc::new(previews::TrustOfAgents(Arc::clone(
                &from.sides.agents.registry,
            ))),
        );
        let clones = match PreviewAgents::here() {
            PreviewAgents::Mock => clones,
            PreviewAgents::Real => clones.without_plan_mode(),
        };
        let seeds = Seeds::new(SeedParts {
            clones: clones.clone(),
            app: Arc::new(AppForSeeds {
                open: desk.open_now.clone(),
                settings: desk.configs.clone(),
                agents: Arc::clone(&from.sides.agents.registry),
                desk: thread,
            }),
            index: Arc::new(IndexForSeeds {
                calls: from.sides.search.calls.clone(),
                index: Arc::clone(&from.sides.search.index),
                engine: Arc::clone(&from.sides.search.engine),
            }),
            chance: Arc::new(SystemChance),
            transcripts: Arc::new(SystemFiles),
            home,
            time_zone: TimeZone::system(),
            // The original copies from the app its owner uses, which the port never opens.
            real_app: None,
        });
        let filler = Rc::new(PreviewFiller {
            seeds: Arc::new(seeds),
            clones,
            artifacts: ArtifactsForSeeds {
                data,
                locks: Arc::new(from.shared.locks.clone()),
                links: Arc::clone(&from.artifacts.links),
                artifacts: from.sides.board.artifacts.clone(),
                conversions: Arc::clone(&from.artifacts.tools.conversions),
            },
            memory: Arc::clone(&begun.records.host_memory),
            workflows: Rc::clone(&from.sides.workflows.workflows),
            // The start names it for the first core of a preview. One that carries on has no such start.
            folder: previewed_worktree()
                .filter(|_| carries_on())
                .map_or_else(OnceCell::new, OnceCell::from),
        });
        let registering = Rc::clone(&filler);
        let tools = ToolsForDevelopers::new(
            facts,
            desk.configs.clone(),
            Arc::new(machinery),
            Handle::current(),
            Box::new(move |folder| {
                // The start says it once.
                let _ = registering.folder.set(folder.to_owned());
                Ok(())
            }),
        );
        Made {
            tools,
            config_dir: paths.config_dir().to_owned(),
            filler,
            _on_desk: on_desk,
        }
    }

    /// The parts that run: the server, the journal, the profiler and what listens to the terminals.
    fn machinery(
        &self,
        begun: &Begun,
        from: &DeveloperFrom<'_>,
        app: RunningCore,
        (config_dir, sessions): (&str, Option<SessionsForTools>),
    ) -> SystemMachinery {
        let platform = Platform::current();
        let page = Arc::clone(&app.page);
        let queue = begun.records.diagnostics.queue.clone();
        let monitor = Arc::clone(LagMonitor::global());
        let profiles = stall_profile_directory(config_dir, platform);
        let stall_profiler = Arc::new(StallProfiler::new(StallProfilerParts {
            // V8 writes such a profile, and the port has no V8.
            profiles: None,
            monitor: Arc::clone(&monitor),
            clock: Arc::new(SystemMeasuringClock::default()),
            files: Arc::new(SystemFiles),
            platform,
            directory: profiles.clone(),
        }));
        let shown = Arc::clone(&page);
        let journal = Arc::new(LagJournalHost::new(LagJournalHostParts {
            monitor: Arc::clone(&monitor),
            stall_profiler: Arc::clone(&stall_profiler),
            startup: Arc::clone(&self.0.timer) as _,
            page: Arc::new(move || shown.driver()),
            queue: queue.clone(),
            files: Arc::new(SystemFiles),
            clock: Arc::new(SystemClock),
        }));
        let launch = Launch {
            config_dir: config_dir.to_owned(),
            platform,
            started_at_ms: Timestamp::now().as_millisecond(),
            pid: std::process::id(),
            version: app.facts.version.clone(),
            runs_on: IndexMap::new(),
        };
        let terminals = TerminalRecorders::new(
            Arc::new(TraceAfar(app.desk.clone())),
            Arc::new(move || {
                let sessions = sessions.clone()?;
                Some(Arc::new(sessions) as Arc<dyn ComposedSampleSource>)
            }),
            queue,
            &launch,
            Arc::new(SystemClock),
            from.desk.runtime.clone(),
        );
        let census = census(
            self.0
                .sessions
                .get()
                .map(|sessions| Arc::clone(&sessions.host)),
            &from.sides.agents.registry,
            &from.desk.databases,
            Arc::new(SendsNothing),
        );
        let server = InspectionServer::new(
            Arc::new(app),
            InspectionParts {
                cookie_jars: CookieJars {
                    profiles: Arc::new(JarsOfPanes(Arc::clone(&from.browsers.jars))),
                    files: Arc::new(SystemFiles),
                    clock: Arc::new(SystemClock),
                    platform,
                    user_data: config_dir.to_owned(),
                },
                monitor,
                stall_profiler: Arc::clone(&stall_profiler),
                journal: Arc::clone(&journal),
                census: Some(Arc::new(census)),
                processor_times: Arc::new(TimesOfTheApp(Arc::clone(&from.tools.itself))),
                frame_rows: Arc::new(|frame, columns, rows| {
                    frame_rows(ScreenGrid::new, frame, columns, rows)
                }),
                files: Arc::new(SystemFiles),
                clock: Arc::new(SystemClock),
                platform,
                profile_directory: profiles,
                page_behind: page_behind(),
            },
        );
        SystemMachinery {
            launch,
            attach: Box::new(move |is_wanted| page.attach(is_wanted)),
            terminals,
            journal,
            stall_profiler,
            server,
            lockfiles: previews::lockfiles(),
            runtime: Handle::current(),
            server_runtime: from.desk.runtime.clone(),
        }
    }

    /// What the window's program tells, and a preview's own messages. Everywhere else those are unknown, as in the
    /// original.
    pub fn answer(&self, to: &mut Registry) {
        menus::answer(to, &self.0.menus);
        if facts().launch.is_ephemeral {
            self.answer_as_a_preview(to);
        }
    }

    pub fn answer_as_a_preview(&self, to: &mut Registry) {
        if let Some(made) = self.0.made.get() {
            seeds::answer(to, &made.filler);
        }
    }

    pub fn times_the_start(&self, timer: &Arc<StartupTimer>) {
        self.0.timer.is(timer);
    }

    pub fn install(&self, program: &Rc<Program>) -> Result<(), StepError> {
        let Some(made) = self.0.made.get() else {
            return Ok(());
        };
        made.tools.install(program)?;
        self.0.is_installed.set(true);
        if self.0.owes_refresh.take() {
            self.refresh();
        }
        Ok(())
    }

    /// A project opened or a setting changed.
    pub fn refresh(&self) {
        if !self.0.is_installed.get() {
            self.0.owes_refresh.set(true);
            return;
        }
        if let (Some(made), Some(begun)) = (self.0.made.get(), self.0.begun.get()) {
            made.tools.refresh(Some(&begun.open));
        }
    }

    pub fn quit(&self) {
        if let Some(made) = self.0.made.get() {
            self.0.is_installed.set(false);
            made.tools.quit();
        }
    }

    pub fn register_preview_tools(&self, folder: &str) -> Result<(), StepError> {
        match self.0.made.get() {
            Some(made) => made.tools.register_preview_tools(folder),
            None => Ok(()),
        }
    }

    fn clones(&self) -> Option<PreviewClones> {
        self.0.made.get().map(|made| made.filler.clones.clone())
    }

    pub fn create_preview_clone(&self, folder: &str) -> Later<String> {
        let (clones, folder) = (self.clones(), folder.to_owned());
        Box::pin(async move {
            let clones = clones.ok_or("the tools for developers are not made yet")?;
            Ok(clones.create(&folder).await?.path)
        })
    }

    pub fn fill_preview_clone(&self, path: &str) -> Later<()> {
        let (clones, path) = (self.clones(), path.to_owned());
        Box::pin(async move {
            if let Some(clones) = clones {
                clones.fill(&path).await;
            }
            Ok(())
        })
    }

    pub fn preview_task_label(&self, folder: &str) -> Option<String> {
        let made = self.0.made.get()?;
        preview_task_label(folder, |path| {
            let found = find_task_by_worktree_path(&made.config_dir, path)?;
            Some(WorktreeTask {
                title: found.title,
                display_id: found.display_id,
            })
        })
    }
}
