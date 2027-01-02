//! The one thread that everything of the app runs on, as the original's main process does.
//!
//! It has a runtime and a [`LocalSet`] of its own, because most handlers are not `Send`. A message is begun when it
//! comes and runs up to its first wait. Then the next one begins, and the two overlap from there on.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::future::{Future, poll_fn};
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::{Pin, pin};
use std::rc::Rc;
#[cfg(windows)]
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::Poll;
use std::thread;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, join_all};
use kangentic_activity_tracking::{Clock, SystemClock, Timers};
use kangentic_agent_core::agent_ahead;
use kangentic_config::config::app_config;
use kangentic_config::disk::LocalDisk;
use kangentic_config::outside::SafeWrite;
use kangentic_core_link::{Failure, LinkError, Request, Services, WindowId};
use kangentic_database::{Stamps, SystemStamps};
use kangentic_diagnostics::logs::ipc_recorder::SAFE_CHANNELS;
use kangentic_diagnostics::memory::host_memory_census::ReportedCensus;
use kangentic_ipc_handlers::register_all::ipc_context::Registration;
use kangentic_ipc_handlers::register_all::listeners;
use kangentic_ipc_handlers::register_all::messages::{Answering, Answers};
use kangentic_ipc_task_lifecycle::app::OpenProject as _;
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::SenderPage;
use kangentic_program::{identity, place::original_program, shipped};
use kangentic_run_guard::RunGuard;
use kangentic_shared_types::{IpcLogEntryError, ipc};
use kangentic_startup::news::NobodyWorks;
use kangentic_startup::running::updates::updater_deps;
use kangentic_startup::start::BootSettle;
use kangentic_startup::updater::{InstallRecordFile, UpdaterDeps};
use kangentic_updates::{News, NewsParts, ThisProgram};
use kangentic_window_api::messages::own::CrashReport;
use kangentic_window_api::messages::projects::OnPathMissing;
use kangentic_workflows::app::Databases;
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::task::LocalSet;

use kangentic_pty_host::client::transport::HostTransport;

use super::agent::agent_parts::AgentParts;
use super::agent::agents::AgentSide;
use super::agent::starting::Starting;
use super::agent::tools::ServerLater;
use super::desk::{Desk, DeskError, Disks, Result};
use super::diagnostics::memory_census::census;
use super::diagnostics::stretches;
use super::git::NoUsage;
use super::git::folder_check::{LooksAhead, OfMessage};
use super::ipc::first_board;
use super::ipc::program_answers;
use super::log::Records;
use super::outside::LogUntilQuit;
use super::paths::{Allowed, check_paths};
use super::projects::{NothingRuns, tools_file};
use super::pty::handover::Earlier;
use super::pty::live::LiveAgents;
use super::reports;
use super::shared::{AppProjects, OnTheDesk, Shared};
use super::startup::app_program::{
    AgentsOfProgram, AppProgram, DeskTasks, ProgramFrom, carries_on, facts, is_test,
    keep_the_first_version,
};
use super::startup::awake::Awake;
use super::startup::home_install;
use super::startup::own_homes::OwnHomes;
use super::startup::quit::{EndingRuns, LastNumbers, Quit};
use super::startup::services::{AGENT_AHEAD, OPEN_PROJECT, PROGRAM, TOOL_SERVER};
use super::transition_engine::parts::{PartsOfCore, Started};
use crate::messages::{FirstBoard, PageFailed, PageHears};
use crate::page_logged::PageLogged;
use crate::page_logged::{take_seen_by_core, take_window_kind};
use kangentic_agent_no_agents::no_agents::NoAgents;
use kangentic_window::desktop::PageNumbers;
use kangentic_window::link::WindowLink;
use kangentic_window::pushes::{Pushes, values_of};
#[cfg(windows)]
use kangentic_window::waiting_window::WaitingWindow;
use kangentic_window_link::{ClaimPage, Happened, SecondStart};

/// The settings, in the data folder.
const SETTINGS_FILE: &str = "config.json";

/// What is left of a message after its first wait.
type Rest = Option<LocalBoxFuture<'static, ()>>;
type Begin = Box<dyn FnOnce(&Rc<Desk>, &Handlers) -> Rest + Send>;

enum Job {
    /// The name is for the watch over the thread.
    Begin(&'static str, OfMessage, Begin),
    /// Closes the databases, says so and ends the thread.
    End(oneshot::Sender<()>),
    #[cfg(test)]
    Break,
}

type HandlerOf<R> = Rc<dyn Fn(SenderPage, R) -> Answering<<R as Request>::Answer>>;

type OnPageLeft = Box<dyn Fn(u32)>;

type StartOfService = Box<dyn FnOnce()>;

/// Says whether there was a window to show.
type OnSecondStart = Box<dyn Fn() -> bool>;

#[derive(Default)]
struct Handlers {
    /// By the name of their message. Each is a [`HandlerOf`] that message.
    by_name: HashMap<&'static str, Box<dyn Any>>,
    page_left: Vec<OnPageLeft>,
    at_the_end: Vec<Box<dyn FnOnce()>>,
    /// What waits for the first board, by its name in `SERVICES`.
    services: RefCell<HashMap<&'static str, StartOfService>>,
    second_start: Option<OnSecondStart>,
}

impl Handlers {
    /// What the handler of a message says to this page. None when nobody here answers it.
    fn ask<R: Request>(&self, page: SenderPage, asked: R) -> Option<Answering<R::Answer>> {
        let handler = self.by_name.get(R::NAME)?.downcast_ref::<HandlerOf<R>>()?;
        Some(handler(page, asked))
    }
}

type Registering =
    Box<dyn FnOnce(&mut Services, &DeskThread) -> std::result::Result<(), LinkError> + Send>;

/// Takes the handlers of the app's parts while they are made on the thread.
#[derive(Default)]
pub struct Registry {
    handlers: Handlers,
    registering: Vec<Registering>,
}

impl Answers for Registry {
    fn answer<R: Request>(
        &mut self,
        handler: impl Fn(SenderPage, R) -> Answering<R::Answer> + 'static,
    ) {
        let handler: HandlerOf<R> = Rc::new(handler);
        self.handlers.by_name.insert(R::NAME, Box::new(handler));
        // A name that is there twice is refused by `Services`.
        self.registering.push(Box::new(|services, thread| {
            let thread = thread.clone();
            services.answer(move |window, asked: R| thread.message(window, asked))
        }));
    }
}

impl Registry {
    /// `webContents.once('destroyed')`: `left` hears the number of every page that is gone.
    pub fn when_a_page_leaves(&mut self, left: impl Fn(u32) + 'static) {
        self.handlers.page_left.push(Box::new(left));
    }

    /// `start` runs once the first board can be used. `name` is the one in `SERVICES`.
    pub fn after_the_board(&mut self, name: &'static str, start: impl FnOnce() + 'static) {
        self.handlers
            .services
            .get_mut()
            .insert(name, Box::new(start));
    }

    /// `end` runs before the databases are closed.
    pub fn at_the_end(&mut self, end: impl FnOnce() + 'static) {
        self.handlers.at_the_end.push(Box::new(end));
    }

    /// `app.on('second-instance')`
    pub fn when_started_again(&mut self, show: impl Fn() -> bool + 'static) {
        self.handlers.second_start = Some(Box::new(show));
    }
}

/// Which connection has which page. It keeps its number until it is gone.
#[derive(Default)]
struct Pages {
    ids: HashMap<WindowId, u32>,
    numbers: PageNumbers,
}

impl Pages {
    fn of(&mut self, window: WindowId) -> u32 {
        *self.ids.entry(window).or_insert_with(|| {
            let number = self.numbers.next();
            // A window beside the main one has claimed its own before it asks for anything.
            self.numbers.main.store(number, Ordering::Relaxed);
            number
        })
    }
}

/// Ends the core when a panic ends the thread, because nothing answers without it. The window then starts another core, as
/// after a crash. A panic in a request, a task or a timer is caught before and ends nothing.
struct EndsTheCore {
    stop: Arc<Notify>,
    is_broken: Arc<AtomicBool>,
}

impl Drop for EndsTheCore {
    fn drop(&mut self) {
        if thread::panicking() {
            crate::failures::panic_ends_this_program();
            self.is_broken.store(true, Ordering::Release);
            self.stop.notify_one();
        }
    }
}

/// The way to the thread. The thread ends with its last owner.
#[derive(Clone)]
pub struct DeskThread {
    jobs: mpsc::UnboundedSender<Job>,
    is_broken: Arc<AtomicBool>,
    pub pushes: Pushes,
    /// The way to the window's program.
    window: WindowLink,
    /// Whether agents run in this core.
    pub has_sessions: bool,
    /// Whether it has SSH hosts and phones.
    pub reaches_others: bool,
    /// The variables of the core.
    pub homes: OwnHomes,
    /// Asks the core to end.
    pub stop: Arc<Notify>,
    /// Whether a newer version takes the place of this one right away.
    pub is_replaced: Arc<AtomicBool>,
    records: Records,
    looks_ahead: LooksAhead,
    pages: Arc<Mutex<Pages>>,
    registering: Arc<Mutex<Vec<Registering>>>,
    /// The next window. The core of a test has none.
    #[cfg(windows)]
    waiting: Arc<OnceLock<WaitingWindow>>,
}

/// The handlers, as the first board's message asks them.
struct AskHere<'a> {
    handlers: &'a Handlers,
    page: SenderPage,
}

impl first_board::Asks for AskHere<'_> {
    fn ask<R: Request>(&self, asked: R) -> Option<Answering<R::Answer>> {
        self.handlers.ask(self.page, asked)
    }
}

/// What the thread says once it is ready.
struct Begun {
    pushes: Pushes,
    window: WindowLink,
    looks_ahead: LooksAhead,
    registering: Vec<Registering>,
    has_sessions: bool,
    reaches_others: bool,
    homes: OwnHomes,
}

type Ready = Result<Begun>;

impl DeskThread {
    /// Without the log of the process.
    #[cfg(test)]
    pub fn start(guard: &RunGuard, runtime: Handle) -> io::Result<Self> {
        let records = Records::new(guard, runtime.clone());
        Self::start_with(guard, runtime, &records, None)
    }

    /// Opens the databases before it returns. When that fails, [`Pushes`] says why to every window. `earlier` are the agents
    /// of the version before this one, which it goes on with.
    pub fn start_with(
        guard: &RunGuard,
        runtime: Handle,
        records: &Records,
        earlier: Option<Earlier>,
    ) -> io::Result<Self> {
        Self::start_on(guard, runtime, records, (Disks::default(), earlier))
    }

    /// [`DeskThread::start_with`] over these disks.
    pub fn start_on(
        guard: &RunGuard,
        runtime: Handle,
        records: &Records,
        (disks, earlier): (Disks, Option<Earlier>),
    ) -> io::Result<Self> {
        let (jobs, waiting) = mpsc::unbounded_channel::<Job>();
        let (ready, is_ready) = std::sync::mpsc::channel::<Ready>();
        let guard = guard.clone();
        let pages = Pages::default();
        let numbers = pages.numbers.clone();
        let stop = Arc::<Notify>::default();
        let is_replaced = Arc::<AtomicBool>::default();
        let of_core = OfCore {
            numbers,
            stop: Arc::clone(&stop),
            is_replaced: Arc::clone(&is_replaced),
            records: records.clone(),
            disks,
            earlier,
        };
        let is_broken = Arc::<AtomicBool>::default();
        let ends_the_core = EndsTheCore {
            stop: Arc::clone(&stop),
            is_broken: Arc::clone(&is_broken),
        };
        thread::Builder::new()
            .name("desk".to_owned())
            .spawn(move || {
                let _ends_the_core = ends_the_core;
                run(&guard, runtime, of_core, waiting, &ready);
            })?;
        let ready = is_ready
            .recv()
            .map_err(|_| io::Error::other("the core's thread ended while it started"))?;
        let begun = ready.map_err(io::Error::other)?;
        Ok(Self {
            jobs,
            is_broken,
            pushes: begun.pushes,
            window: begun.window,
            has_sessions: begun.has_sessions,
            reaches_others: begun.reaches_others,
            homes: begun.homes,
            stop,
            is_replaced,
            records: records.clone(),
            looks_ahead: begun.looks_ahead,
            pages: Arc::new(Mutex::new(pages)),
            registering: Arc::new(Mutex::new(begun.registering)),
            #[cfg(windows)]
            waiting: Arc::default(),
        })
    }

    /// From now on a window can leave one behind that waits for the next start. Call it before [`Self::register`].
    #[cfg(windows)]
    pub fn keep_one_ready(&self, waiting: WaitingWindow) {
        // There is one core in a process, so this is the first time.
        let _ = self.waiting.set(waiting);
    }

    /// Puts the messages that the app's parts answer into `services`. Only the first call has any.
    pub fn register(&self, services: &mut Services) -> std::result::Result<(), LinkError> {
        let mut registering = self
            .registering
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *registering)
            .into_iter()
            .try_for_each(|register| register(services, self))?;
        self.window.register(services)?;
        let thread = self.clone();
        services.answer(move |window, asked: ClaimPage| {
            let claimed = thread.claim_page(window, &asked);
            async move { claimed }
        })?;
        let thread = self.clone();
        services.answer(move |window, _: PageHears| {
            let page = thread.page_of(window).id;
            thread.window.happened(Some(page), Happened::Hears);
            async { Ok(()) }
        })?;
        // It gets no number of a page. A connection without one is taken for the main window from its first question on.
        let thread = self.clone();
        services.answer(move |_, SecondStart {}| {
            thread.begin(SecondStart::NAME, None, |_, handlers| {
                let is_shown = handlers.second_start.as_ref().is_some_and(|show| show());
                Some(Box::pin(std::future::ready(Ok(is_shown))))
            })
        })?;
        #[cfg(windows)]
        if let Some(waiting) = self.waiting.get() {
            waiting.register(services)?;
        }
        let mirror = Arc::clone(&self.records.diagnostics);
        services.answer(move |_, line: PageLogged| {
            mirror.mirror.write_renderer(&line.level, &line.text);
            async { Ok(()) }
        })?;
        let crashes = Arc::clone(&self.records.diagnostics.crashes);
        services.answer(move |_, mut report: CrashReport| {
            let window_kind = take_window_kind(&mut report.record);
            let is_seen = take_seen_by_core(&mut report.record);
            // Only the app's own pages have a way to the core.
            crashes.page_reported(&report.record, true);
            reports::page_reported(&report.record, window_kind, is_seen);
            async { Ok(()) }
        })?;
        services.answer(move |_, failed: PageFailed| {
            reports::page_failed(failed);
            async { Ok(()) }
        })?;
        let thread = self.clone();
        services.on_window_gone(move |window| {
            thread.window.connection_ended(window);
            #[cfg(windows)]
            if let Some(waiting) = thread.waiting.get() {
                waiting.window_gone(window);
            }
            thread.window_left(window);
        });
        Ok(())
    }

    /// A message for a handler of the [`Registry`].
    fn message<R: Request>(
        &self,
        window: WindowId,
        asked: R,
    ) -> impl Future<Output = std::result::Result<R::Answer, Failure>> + Send + use<R> {
        let records = Arc::clone(&self.records.diagnostics);
        let call = records.recorder.begin().map(|call| {
            let is_read = SAFE_CHANNELS.contains(&R::NAME);
            let asked = is_read.then(|| values_of(&json!(asked)));
            (call, asked.unwrap_or_default())
        });
        let answering = self.answer(self.page_of(window), asked);
        async move {
            let answer = answering.await;
            if let Some((call, asked)) = call {
                let failed = answer.as_ref().err().map(|failure| IpcLogEntryError {
                    name: failure.name.clone(),
                    message: failure.message.clone(),
                });
                let said = || (asked, answer.as_ref().ok().map(|answer| json!(answer)));
                records.recorder.finish(call, R::NAME, said, failed);
            }
            answer
        }
    }

    /// What the handler of a message says to this page.
    pub fn answer<R: Request>(
        &self,
        page: SenderPage,
        asked: R,
    ) -> impl Future<Output = std::result::Result<R::Answer, Failure>> + Send + use<R> {
        let told = serde_json::to_value(&asked).map(Arc::new);
        let ahead = told.as_ref().ok().cloned();
        self.begin(R::NAME, ahead.as_ref(), move |desk, handlers| {
            let allowed = Allowed {
                paths: desk.databases.paths(),
                has_hosts: desk.hosts.get().is_some(),
            };
            let checked = told.map_err(DeskError::from);
            let checked = checked.and_then(|told| Ok(check_paths(allowed, R::NAME, &told)?));
            if let Err(refused) = checked {
                return Some(Box::pin(std::future::ready(Err(refused.into()))));
            }
            let reports = Rc::clone(&desk.message_reports);
            // A part of the handler can run right here, before anybody waits for its answer.
            let began = reports.begin();
            let answering = handlers.ask(page, asked)?;
            Some(Box::pin(async move {
                reports.run(R::NAME, began, answering).await
            }))
        })
    }

    /// Whether a panic has ended the thread.
    pub fn is_broken(&self) -> bool {
        self.is_broken.load(Ordering::Acquire)
    }

    /// Ends the thread with a panic that nothing catches.
    #[cfg(test)]
    pub fn break_it(&self) {
        self.jobs.send(Job::Break).unwrap();
    }

    /// The names of the messages that a part of the core answers.
    #[cfg(test)]
    pub async fn answered(&self) -> Vec<&'static str> {
        let names = self.begin("a test", None, |_, handlers| {
            let names = handlers.by_name.keys().copied().collect();
            Some(Box::pin(std::future::ready(Ok(names))))
        });
        names.await.unwrap()
    }

    /// What a preview says to one of its own messages. No other core knows them.
    #[cfg(all(test, feature = "devtools"))]
    pub fn ask_as_a_preview<R: Request>(
        &self,
        page: SenderPage,
        asked: R,
    ) -> impl Future<Output = std::result::Result<R::Answer, Failure>> + Send + use<R> {
        use kangentic_ipc_handlers::register_all::messages::link_failure;
        self.begin(R::NAME, None, move |desk, _| {
            let mut registry = Registry::default();
            desk.developer.answer_as_a_preview(&mut registry);
            let answering = registry.handlers.ask(page, asked)?;
            Some(Box::pin(async move {
                answering.await.map_err(|error| link_failure(&*error))
            }))
        })
    }

    /// Starts a service of the core. The second time there is nothing to start.
    pub fn start_service(&self, name: &'static str) {
        // Nobody waits for it.
        drop(self.begin(name, None, move |_, handlers| {
            let start = handlers.services.borrow_mut().remove(name);
            if let Some(start) = start {
                start();
            }
            Some(Box::pin(std::future::ready(Ok(()))))
        }));
    }

    /// Everything the first board asks for, read in one piece of work. One that fails is left out, and the page hears why
    /// when it asks.
    pub fn first_board(
        &self,
        window: WindowId,
    ) -> impl Future<Output = std::result::Result<FirstBoard, Failure>> + Send + use<> {
        let page = self.page_of(window);
        self.begin("the first board", None, move |desk, handlers| {
            // First, so that a change after it shows.
            let pushes = desk.pushes.count();
            let reading = first_board::questions(desk.open_now.id(), &AskHere { handlers, page });
            Some(Box::pin(async move {
                let answers = join_all(reading).await.into_iter().flatten().collect();
                Ok(FirstBoard { pushes, answers })
            }))
        })
    }

    /// Only the window that this core has opened gets the number it was opened with.
    fn claim_page(&self, window: WindowId, asked: &ClaimPage) -> std::result::Result<(), Failure> {
        let is_open = self.window.standing(Some(asked.page)).is_some();
        if asked.run != self.window.run() || !is_open {
            return Err(Failure::new(
                "RefusalError",
                "this core has not opened that window",
            ));
        }
        let mut pages = self.pages.lock().unwrap_or_else(PoisonError::into_inner);
        pages.ids.insert(window, asked.page);
        Ok(())
    }

    fn page_of(&self, window: WindowId) -> SenderPage {
        let mut pages = self.pages.lock().unwrap_or_else(PoisonError::into_inner);
        SenderPage {
            id: pages.of(window),
            is_destroyed: false,
        }
    }

    /// Tells those who keep something for a page that it is gone.
    fn window_left(&self, window: WindowId) {
        let mut pages = self.pages.lock().unwrap_or_else(PoisonError::into_inner);
        // One that asked for nothing here has no number.
        let Some(page) = pages.ids.remove(&window) else {
            return;
        };
        drop(pages);
        // Nobody waits for the answer.
        drop(self.begin("a page that left", None, move |_, handlers| {
            for left in &handlers.page_left {
                left(page);
            }
            Some(Box::pin(std::future::ready(Ok(()))))
        }));
    }

    /// The work is in the queue when this returns, so two calls are begun in their order. The folders of `asked` are looked at
    /// meanwhile.
    fn begin<T, W>(
        &self,
        name: &'static str,
        asked: Option<&Arc<Value>>,
        work: W,
    ) -> impl Future<Output = std::result::Result<T, Failure>> + Send + use<T, W>
    where
        T: Send + 'static,
        W: FnOnce(
                &Rc<Desk>,
                &Handlers,
            ) -> Option<LocalBoxFuture<'static, std::result::Result<T, Failure>>>
            + Send
            + 'static,
    {
        let (answer, answered) = oneshot::channel();
        let begin: Begin = Box::new(move |desk, handlers| {
            // One request that panics is one failed request, as an error in a handler of the original is.
            let begun = catch_unwind(AssertUnwindSafe(|| work(desk, handlers)));
            let answering = match begun {
                Ok(Some(answering)) => AssertUnwindSafe(answering).catch_unwind(),
                Ok(None) | Err(_) => {
                    // Fails only when nobody waits for the answer any more, here and below.
                    let _ = answer.send(Err(DeskError::Broken.into()));
                    return None;
                }
            };
            Some(Box::pin(async move {
                let done = answering.await;
                let _ = answer.send(done.unwrap_or_else(|_| Err(DeskError::Broken.into())));
            }))
        });
        let of_message = self.looks_ahead.look(name, asked);
        let queued = self.jobs.send(Job::Begin(name, of_message, begin));
        async move {
            queued.map_err(|_| Failure::from(DeskError::Stopped))?;
            answered
                .await
                .map_err(|_| Failure::from(DeskError::Stopped))?
        }
    }

    /// Work with no wait in it.
    #[cfg(test)]
    pub fn ask<T, W>(
        &self,
        work: W,
    ) -> impl Future<Output = std::result::Result<T, Failure>> + Send + use<T, W>
    where
        T: Send + 'static,
        W: FnOnce(&Desk) -> Result<T> + Send + 'static,
    {
        self.begin("a test", None, move |desk, _| {
            let done = work(desk).map_err(Failure::from);
            Some(Box::pin(std::future::ready(done)))
        })
    }

    /// Returns once everything that was asked before is begun and the databases are closed. What waits for something
    /// else then is given up, as in a program that ends. What is asked after this is refused.
    pub async fn finish(&self) {
        let (closed, is_closed) = oneshot::channel();
        if self.jobs.send(Job::End(closed)).is_ok() {
            let _ = is_closed.await;
        }
    }
}

/// The start of the core, as the sessions tell of it.
struct StartOfCore(Rc<BootSettle>);

impl listeners::BootSettle for StartOfCore {
    fn note_agent_starting(&self) {
        self.0.note_agent_starting();
    }

    fn settled(&self) -> LocalBoxFuture<'static, ()> {
        self.0.when_settled()
    }
}

/// What the thread shares with the rest of the core.
struct OfCore {
    numbers: PageNumbers,
    stop: Arc<Notify>,
    is_replaced: Arc<AtomicBool>,
    records: Records,
    disks: Disks,
    earlier: Option<Earlier>,
}

/// The body of the thread.
fn run(
    guard: &RunGuard,
    link: Handle,
    of_core: OfCore,
    waiting: mpsc::UnboundedReceiver<Job>,
    ready: &std::sync::mpsc::Sender<Ready>,
) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let runtime = match runtime {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = ready.send(Err(error.into()));
            return;
        }
    };
    let clock = Rc::new(SystemClock::default());
    let timers = Rc::new(Timers::new(clock.clone()));
    let local = LocalSet::new();
    let _runtime = runtime.enter();
    let made = {
        let _local = local.enter();
        make(guard, link, &timers, of_core)
    };
    let (desk, mut handlers, program, takes_over) = match made {
        Ok(Made {
            desk,
            registry,
            program,
            takes_over,
            has_sessions,
            reaches_others,
            homes,
        }) => {
            let _ = ready.send(Ok(Begun {
                pushes: desk.pushes.clone(),
                window: desk.window.clone(),
                looks_ahead: LooksAhead::new(AppProjects::new(&desk), desk.runtime.clone()),
                registering: registry.registering,
                has_sessions,
                reaches_others,
                homes,
            }));
            (desk, registry.handlers, program, takes_over)
        }
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let work = async {
        // Before the first message, so that nobody takes a task whose agent works for one that has none.
        if let Some(takes_over) = takes_over {
            takes_over.await;
        }
        let ended = serve(&desk, &handlers, waiting).await;
        // While the timers still run, which the wait for the terminals needs. It says itself that the core ends.
        program.end().await;
        desk.quitting.set();
        desk.boot.dispose();
        ended
    };
    let ended = {
        // Work that the accounts give to the runtime itself runs on this thread too, and starts more for this set.
        let _local = local.enter();
        runtime.block_on(with_timers(&local, &timers, &*clock, work))
    };
    // First what still waits for something, because it may hold a database.
    drop(local);
    for end in std::mem::take(&mut handlers.at_the_end) {
        end();
    }
    drop(handlers);
    desk.close();
    drop(desk);
    if let Some(closed) = ended {
        // Fails only when nobody waits for it any more.
        let _ = closed.send(());
    }
}

/// What the thread runs with.
struct Made {
    desk: Rc<Desk>,
    registry: Registry,
    program: Rc<AppProgram>,
    /// Goes on with the agents of the earlier version.
    takes_over: Option<LocalBoxFuture<'static, ()>>,
    has_sessions: bool,
    reaches_others: bool,
    homes: OwnHomes,
}

fn make(guard: &RunGuard, link: Handle, timers: &Rc<Timers>, of_core: OfCore) -> Result<Made> {
    let OfCore {
        numbers,
        stop,
        is_replaced,
        records,
        disks,
        earlier,
    } = of_core;
    let settings_existed = guard.data_dir().join(SETTINGS_FILE).exists();
    let desk = Rc::new(Desk::on_disks(guard, link, Rc::clone(timers), disks)?);
    records.follow(&desk);
    desk.developer.begin(&desk, &records, &stop);
    desk.pushes.write_down(Arc::clone(&records.diagnostics));
    keep_the_first_version(&desk, settings_existed);
    let folder = desk.databases.paths().config_dir().to_owned();
    let starting = Starting::new(guard, &folder)?;
    // Before anything can start an agent.
    desk.boot.begin();
    let known = AgentSide::new(&starting, &folder, Arc::new(desk.boot.anywhere()))?;
    // What each agent answered on an earlier start. It is read when somebody asks for the list.
    let probes = folder.join("agent-probe-cache.json");
    known.detection.store.enable(&probes.to_string_lossy());
    let server = ServerLater::default();
    let live = match starting.may_start {
        Some(may_start) => Some(LiveAgents::new(
            may_start,
            (guard, server.clone(), &records),
            earlier,
            &desk,
            &starting,
            &known,
        )?),
        None => None,
    };
    if let Some(live) = &live {
        let boot: Rc<dyn listeners::BootSettle> = Rc::new(StartOfCore(Rc::clone(&desk.boot)));
        listeners::count_starting_agents(live.side.manager.events(), &boot, &OnTheDesk);
    }
    let mut none = AgentParts::none(NoAgents);
    none.runtime = Rc::new(NothingRuns::new(&desk));
    let agents = match &live {
        Some(live) => live.parts(none, &desk),
        None => none,
    };
    let mut shared = Shared::new(&desk, numbers, agents);
    if let Some(live) = &live {
        shared.agents.background_messages = live.background_messages(&shared.messaging.messages);
    }
    let registration = Registration::default();
    let mut started = None;
    let mut config = None;
    registration.register(
        Rc::new(shared.window.clone()),
        Some(Rc::new(server.clone())),
        |context| {
            started = Some(
                PartsOfCore::new(
                    &desk,
                    &mut shared,
                    context,
                    (&starting, &known),
                    live.as_ref(),
                )
                .map(PartsOfCore::start),
            );
            config = Some(tools_file(&shared, context));
        },
    );
    let Started {
        mut registry,
        projects,
        tools,
        metrics,
        design_usage,
        workflows,
        http,
        progress,
        stop_scripts,
        removed_worktrees,
        retrieval,
        answer_sessions,
        browsers,
        spares,
    } = started.ok_or(DeskError::Broken)??;
    server.is(&tools.server);
    let has_sessions = live.is_some();
    // A start of an agent looks for its program first, so its account and its files wait too. Its command names the tool
    // server, so that has to listen by then. Nobody has looked yet, because making the parts does no work.
    let (homes, tried) = (known.homes.clone(), tools.tried.clone());
    known
        .detection
        .set_wait_before_detection(Some(Arc::new(move || {
            let (homes, tried) = (homes.clone(), tried.clone());
            Box::pin(async move {
                homes.settled().await;
                if has_sessions {
                    tried.wait().await;
                }
            })
        })));
    let takes_over = live.as_ref().and_then(|live| {
        let earlier = live.side.earlier.take()?;
        let (side, agents) = (&live.side, live.agents.clone());
        let (manager, host) = (Rc::clone(&side.manager), Arc::clone(&side.host));
        let (desk, tools) = (Rc::clone(&desk), tools.clone());
        let taking = async move {
            // The host tells its news from here on.
            host.start();
            let databases = AppProjects::new(&desk);
            let server_again = async |earlier| tools.start_again(&desk, earlier).await;
            let rows = (&databases as &dyn Databases, &SystemStamps as &dyn Stamps);
            earlier
                .take_over(&manager, agents, rows, server_again)
                .await;
        };
        Some(Box::pin(taking) as LocalBoxFuture<'static, ()>)
    });
    let quit_cause = Arc::clone(&records.reports.quit_cause);
    let configs = desk.configs.clone();
    let deps = match &live {
        Some(live) => updater_deps(configs, || true, Rc::clone(&live.side.manager), progress),
        // Without agents nothing waits, and nothing restarts by itself.
        None => UpdaterDeps {
            is_auto_update_enabled: Box::new(move || app_config(&configs.load()).auto_update),
            agents: Rc::new(NobodyWorks),
        },
    };
    let executable = original_program().unwrap_or_default();
    let resources = shipped::folder(&executable, std::env::consts::OS);
    let installs = InstallRecordFile::new(
        desk.databases.paths().config_dir(),
        Arc::new(LocalDisk),
        Arc::clone(&desk.writer) as Arc<dyn SafeWrite>,
    );
    if let Some(home) = home_install::here() {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the clock gives whole milliseconds"
        )]
        home.note_first_launch(&installs, desk.timers.now_ms() as i64);
    }
    let news = Rc::new(News::new(NewsParts {
        program: ThisProgram {
            resources,
            executable,
            title: identity::TITLE,
            apple_team: identity::APPLE_TEAM,
        },
        http,
        off_main: Arc::clone(&starting.off_main),
        quit_cause: Arc::clone(&quit_cause),
        deps,
        runtime: desk.runtime.clone(),
        timers: Rc::clone(&desk.timers),
        tasks: Rc::new(DeskTasks),
        usage: Arc::new(NoUsage),
        reports: Arc::new(LogUntilQuit(Arc::clone(&desk.quitting))),
        record: Rc::new(installs),
        home: home_install::here(),
        data: desk.databases.paths().config_dir().into(),
        is_test: is_test(),
    }));
    let kept = live.as_ref().map(|live| {
        let terminals: Arc<dyn HostTransport> = live.side.host.clone();
        (&live.side.manager, terminals)
    });
    let awake = Awake::new(&desk, retrieval, kept);
    let agents = live.as_ref().zip(stop_scripts).zip(removed_worktrees);
    let agents = agents.map(
        |((live, stop_scripts), removed_worktrees)| AgentsOfProgram {
            removed_worktrees,
            sessions: Rc::clone(&live.side.manager),
            stop_scripts,
            launches: Rc::clone(&live.side.launches),
            host_reports: Arc::clone(&live.side.host_reports),
            census: Arc::new(census(
                Some(Arc::clone(&live.side.host)),
                &known.registry,
                &desk.databases,
                Arc::new(ReportedCensus::new(records.reports.reporting.clone())),
            )),
        },
    );
    let usage = LastNumbers {
        metrics,
        design_agents: design_usage,
    };
    let program = AppProgram::new(ProgramFrom {
        desk: &desk,
        shared: &shared,
        projects: projects.clone(),
        workflows,
        agents,
        homes: known.homes.clone(),
        awake,
        quit: Quit::new(
            &desk,
            live,
            usage,
            (&shared.agents.browser_holds, browsers.clone()),
            EndingRuns {
                spares,
                answers: answer_sessions,
                programs: Arc::clone(&known.runs),
            },
            (&news, &quit_cause),
        ),
        browsers,
        news: Rc::clone(&news),
        quit_cause,
        stop,
        is_replaced,
        records,
        off_main: Arc::clone(&starting.off_main),
    });
    program_answers::answer(&mut registry, &program, &news);
    let shows = Rc::clone(&program);
    registry.when_started_again(move || shows.second_start());
    desk.developer.answer(&mut registry);
    let begins = Rc::clone(&program);
    registry.after_the_board(PROGRAM, move || begins.start());
    // The program opens the project of a new preview, and with `--fresh` there is none. A core that carries on shows it at
    // once, because a page that hears of no project closes its board.
    let first = match (facts().is_preview(), carries_on()) {
        (false, _) => desk.first_project(),
        (true, true) => desk.last_project(),
        (true, false) => Ok(None),
    };
    let shown = first.map_err(|error| error.to_string()).map(|first| {
        let first = first?;
        let shown = projects.show_first(&first.id);
        Some((shown.map_err(|error| error.to_string()), first))
    });
    match shown {
        Ok(None) => {}
        // The page has a dialog for it, which opens as soon as somebody can use it.
        Ok(Some((Err(why), missing))) if why.contains(ipc::PROJECT_PATH_MISSING_PREFIX) => {
            tracing::error!("[start] the project did not open: {why}");
            let pushes = desk.pushes.clone();
            let missing = OnPathMissing { project: missing };
            registry.after_the_board(OPEN_PROJECT, move || pushes.send(&missing));
        }
        Err(why) => desk.pushes.unread(why),
        Ok(Some((Err(why), _))) => desk.pushes.no_project(why),
        Ok(Some((Ok(_), first))) => {
            if has_sessions {
                let (agents, configs, project) = (
                    Arc::clone(&known.registry),
                    desk.configs.clone(),
                    first.clone(),
                );
                registry.after_the_board(AGENT_AHEAD, move || {
                    agent_ahead::look(&agents, &configs, &project)
                });
            }
            let first = first.id;
            let open_now = desk.open_now.clone();
            registry.after_the_board(OPEN_PROJECT, move || {
                // A person may have opened another one meanwhile, or closed this one.
                if open_now.id().as_deref() == Some(&*first)
                    && let Err(error) = projects.open_at_start(&first)
                {
                    tracing::error!("[start] the project did not open: {error}");
                }
            });
        }
    }
    if let Some(config) = config {
        let desk = Rc::clone(&desk);
        registry.after_the_board(TOOL_SERVER, move || tools.start(&desk, config));
    }
    Ok(Made {
        desk,
        registry,
        program,
        takes_over,
        has_sessions,
        reaches_others: starting.reaches_others(),
        homes: known.homes,
    })
}

/// Begins one message after the other. Gives back who waits for the end, and nobody when all owners are gone.
async fn serve(
    desk: &Rc<Desk>,
    handlers: &Handlers,
    mut waiting: mpsc::UnboundedReceiver<Job>,
) -> Option<oneshot::Sender<()>> {
    while let Some(job) = waiting.recv().await {
        let (name, of_message, begin) = match job {
            Job::Begin(name, of_message, begin) => (name, of_message, begin),
            Job::End(closed) => return Some(closed),
            #[cfg(test)]
            Job::Break => panic!("a panic that nothing catches"),
        };
        // The messages after it wait too, because they are begun in their order. All else on this thread goes on.
        desk.board_files.before_next_message().await;
        let checked = of_message.checked(name).await;
        if let Some(rest) = checked.part(|| stretches::part(name, || begin(desk, handlers))) {
            let mut rest = Box::pin(named(name, checked.rest(rest)));
            if poll_once(&mut rest).await.is_pending() {
                tokio::task::spawn_local(rest);
            }
        }
        // What it left for later begins before the next message, as a `setImmediate` of the original does. Else a page that
        // asks at once gets the columns that a new project's board file is about to replace, and the file is applied over
        // what the page changed. The work with that file goes to another thread, so the next message waits for it above.
        tokio::task::yield_now().await;
    }
    None
}

async fn poll_once(work: &mut Pin<Box<impl Future<Output = ()>>>) -> Poll<()> {
    poll_fn(|context| Poll::Ready(work.as_mut().poll(context))).await
}

/// Work whose steps the watch over the thread knows by this name.
pub(crate) fn named(
    name: &'static str,
    mut work: LocalBoxFuture<'static, ()>,
) -> impl Future<Output = ()> {
    poll_fn(move |context| stretches::part(name, || work.as_mut().poll(context)))
}

/// Runs `work` and the set, and each timer when its time has come. A timer is set by something that runs here, so it is
/// enough to look for the next one after each turn.
pub(crate) async fn with_timers<T>(
    local: &LocalSet,
    timers: &Timers,
    clock: &dyn Clock,
    work: impl Future<Output = T>,
) -> T {
    let mut work = pin!(local.run_until(work));
    let mut alarm = pin!(tokio::time::sleep(std::time::Duration::ZERO));
    poll_fn(|context| {
        loop {
            let polled = stretches::turn(|| {
                stretches::part("a timer", || {
                    let _local = local.enter();
                    // The panic has written its message to the log. The other timers go on.
                    while catch_unwind(AssertUnwindSafe(|| timers.run_due())).is_err() {}
                });
                work.as_mut().poll(context)
            });
            if let Poll::Ready(done) = polled {
                return Poll::Ready(done);
            }
            let Some(next) = timers.next_deadline() else {
                return Poll::Pending;
            };
            let wait = next.saturating_sub(clock.elapsed());
            alarm.as_mut().reset(tokio::time::Instant::now() + wait);
            if Pin::new(&mut alarm).as_mut().poll(context).is_pending() {
                return Poll::Pending;
            }
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    // runs-here: the core is a thread of this test, over a temp folder
    #[tokio::test]
    async fn a_core_that_cannot_make_its_parts_does_not_start() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        // Its own short files go in a folder of this name.
        let in_the_way = guard.data_dir().join("temp");
        std::fs::write(&in_the_way, "").unwrap();
        assert!(DeskThread::start(&guard, Handle::current()).is_err());
        std::fs::remove_file(in_the_way).unwrap();
        assert!(DeskThread::start(&guard, Handle::current()).is_ok());
    }

    /// Nothing else would wake the thread for it.
    #[tokio::test(start_paused = true)]
    async fn a_timer_that_came_due_during_the_work_runs_at_once() {
        let clock = Rc::new(SystemClock::default());
        let timers = Rc::new(Timers::new(clock.clone()));
        let of_work = Rc::clone(&timers);
        let (tell, told) = oneshot::channel();
        let work = async move {
            of_work.after(Duration::ZERO, move || tell.send(()).unwrap());
            thread::sleep(Duration::from_millis(5));
            told.await.unwrap();
        };
        let local = LocalSet::new();
        let turns = with_timers(&local, &timers, &*clock, work);
        let done = tokio::time::timeout(Duration::from_secs(1), turns).await;
        done.expect("the timer runs");
    }
}
