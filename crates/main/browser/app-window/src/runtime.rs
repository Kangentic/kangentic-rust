//! The thread of the windows, its loop, and Tauri's way to both.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::{self, ThreadId};

use kangentic_browser_pane::WindowThread;
use raw_window_handle::{DisplayHandle, HandleError};
use tao::event::{Event, StartCause, WindowEvent as Happened};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopProxy, EventLoopWindowTarget};
#[cfg(target_os = "macos")]
use tao::platform::macos::{EventLoopExtMacOS as _, EventLoopWindowTargetExtMacOS as _};
use tao::platform::run_return::EventLoopExtRunReturn as _;
#[cfg(target_os = "linux")]
use tao::platform::unix::WindowExtUnix as _;
use tao::window::{Window, WindowId as LibraryId};
#[cfg(target_os = "macos")]
use tauri_runtime::ActivationPolicy;
use tauri_runtime::dpi::PhysicalPosition;
use tauri_runtime::monitor::Monitor;
use tauri_runtime::webview::{DetachedWebview, PendingWebview};
use tauri_runtime::window::{
    DetachedWindow, DetachedWindowWebview, PendingWindow, RawWindow, WindowEvent, WindowId,
};
use tauri_runtime::{
    DeviceEventFilter, Error, ExitRequestedEventAction, Result, RunEvent, RuntimeHandle,
    RuntimeInitArgs, UserEvent,
};
use tauri_utils::Theme;

use crate::page::{Page, Parts};
use crate::shapes::{monitor_at, monitor_from, theme_from, theme_of};
use crate::system;
use crate::window::{PageCalls, WindowCalls};

type Work = Box<dyn FnOnce() + Send>;
type Listener = Rc<dyn Fn(&WindowEvent)>;

/// Work that is done once. The library copies only a loop whose messages can be copied, and copies none of them itself.
#[derive(Clone)]
pub struct Once(Arc<Mutex<Option<Work>>>);

impl Once {
    fn new(work: Work) -> Self {
        Self(Arc::new(Mutex::new(Some(work))))
    }

    fn run(&self) {
        // Nothing under this lock can be left half written.
        let work = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(work) = work {
            work();
        }
    }
}

/// What the loop gets from other threads, and from its own for later.
#[derive(Clone)]
pub enum Message<T> {
    Work(Once),
    User(T),
    /// Asks the app first.
    Close(WindowId),
    Destroy(WindowId),
    /// Its page is closed, so the window can go too.
    Gone(WindowId),
    Exit(i32),
    /// Every page is closed, so the program can end.
    End(i32),
}

/// A window, on the thread that made it.
struct OneWindow {
    label: String,
    /// None once it is on its way out. The library says a last word of it after that.
    window: Option<Rc<Window>>,
    listeners: Vec<Listener>,
    page: Option<Arc<Page>>,
}

thread_local! {
    static WINDOWS: RefCell<HashMap<WindowId, OneWindow>> = RefCell::default();
    static IDS: RefCell<HashMap<LibraryId, WindowId>> = RefCell::default();
    /// What a window is made from, an `EventLoopWindowTarget` of the loop's own messages.
    static TARGET: RefCell<Option<Box<dyn Any>>> = const { RefCell::new(None) };
}

/// Reads or changes a window. `work` must not call the library, which may call the loop in between.
fn with<A>(id: WindowId, work: impl FnOnce(&mut OneWindow) -> A) -> Option<A> {
    WINDOWS.with(|windows| windows.borrow_mut().get_mut(&id).map(work))
}

fn window_of(id: WindowId) -> Result<Rc<Window>> {
    with(id, |window| window.window.clone())
        .flatten()
        .ok_or(Error::WindowNotFound)
}

/// The way to the thread of the windows, from any thread.
pub struct Way<T: UserEvent> {
    thread: ThreadId,
    proxy: EventLoopProxy<Message<T>>,
    next: Arc<AtomicU32>,
}

impl<T: UserEvent> Clone for Way<T> {
    fn clone(&self) -> Self {
        Self {
            thread: self.thread,
            proxy: self.proxy.clone(),
            next: Arc::clone(&self.next),
        }
    }
}

impl<T: UserEvent> fmt::Debug for Way<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Way").finish_non_exhaustive()
    }
}

impl<T: UserEvent> Way<T> {
    pub fn is_here(&self) -> bool {
        thread::current().id() == self.thread
    }

    pub fn send(&self, message: Message<T>) -> Result<()> {
        let sent = self.proxy.send_event(message);
        sent.map_err(|_| Error::EventLoopClosed)
    }

    /// At once on the thread of the windows, and soon from any other.
    pub fn run(&self, work: impl FnOnce() + Send + 'static) -> Result<()> {
        if self.is_here() {
            work();
            return Ok(());
        }
        self.send(Message::Work(Once::new(Box::new(work))))
    }

    /// Waits for the answer.
    fn answer<A: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<A> + Send + 'static,
    ) -> Result<A> {
        if self.is_here() {
            return work();
        }
        let (tell, told) = channel();
        self.send(Message::Work(Once::new(Box::new(move || {
            // Fails only when nobody waits any more.
            let _ = tell.send(work());
        }))))?;
        told.recv().map_err(|_| Error::FailedToReceiveMessage)?
    }

    /// Asks a window, and waits for its answer.
    pub fn ask<A: Send + 'static>(
        &self,
        id: WindowId,
        work: impl FnOnce(&Window) -> A + Send + 'static,
    ) -> Result<A> {
        self.answer(move || Ok(work(&*window_of(id)?)))
    }

    /// Tells a window. One that is gone does not hear it.
    pub fn tell(&self, id: WindowId, work: impl FnOnce(&Window) + Send + 'static) -> Result<()> {
        self.run(move || {
            if let Ok(window) = window_of(id) {
                work(&window);
            }
        })
    }

    /// What belongs to the thread of the windows and cannot leave it.
    pub fn here<A>(&self, id: WindowId, work: impl FnOnce(&Window) -> A) -> Result<A> {
        if !self.is_here() {
            return Err(Error::FailedToSendMessage);
        }
        Ok(work(&*window_of(id)?))
    }

    pub fn listen(&self, id: WindowId, listener: impl Fn(&WindowEvent) + Send + 'static) -> u32 {
        // Fails only when the loop is over, and then nothing happens to a window any more.
        let _ = self.run(move || {
            with(id, |window| window.listeners.push(Rc::new(listener)));
        });
        self.next()
    }

    fn next(&self) -> u32 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    /// The page of a window, which is the same for as long as the window is there.
    pub fn page(&self, id: WindowId) -> Result<Arc<Page>> {
        self.answer(move || {
            with(id, |window| window.page.clone())
                .flatten()
                .ok_or(Error::WindowNotFound)
        })
    }

    pub fn create<F: Fn(RawWindow<'_>) + Send + 'static>(
        &self,
        pending: PendingWindow<T, Windows<T>>,
        made: Option<F>,
    ) -> Result<DetachedWindow<T, Windows<T>>> {
        let id = WindowId::from(self.next());
        let label = pending.label.clone();
        let https = pending
            .webview
            .as_ref()
            .map(|page| page.webview_attributes.use_https_scheme);
        self.answer(move || make::<T, F>(id, pending, made))?;
        Ok(DetachedWindow {
            id,
            dispatcher: WindowCalls::new(id, self.clone()),
            webview: https.map(|use_https_scheme| DetachedWindowWebview {
                webview: DetachedWebview {
                    label: label.clone(),
                    dispatcher: PageCalls::new(id, self.clone()),
                },
                use_https_scheme,
            }),
            label,
        })
    }
}

/// What a page needs of what Tauri has for it. None for the blank page, which a Browser pane covers.
fn parts_of<T: UserEvent>(page: PendingWebview<T, Windows<T>>) -> Result<Option<Parts>> {
    if page.url == "about:blank" {
        return Ok(None);
    }
    let mut protocols = page.uri_scheme_protocols;
    let mut protocol = |name: &'static str| {
        let missing = || Error::CreateWebview(format!("Tauri gave no {name} protocol").into());
        protocols.remove(name).ok_or_else(missing)
    };
    let attributes = page.webview_attributes;
    Ok(Some(Parts {
        url: page.url,
        scripts: attributes
            .initialization_scripts
            .into_iter()
            .map(|script| script.script)
            .collect(),
        background: attributes
            .background_color
            .map(|color| [color.0, color.1, color.2]),
        files: protocol("tauri")?,
        calls: protocol("ipc")?,
        loads: page.on_page_load_handler,
        permits: page.permission_request_handler,
    }))
}

fn make<T: UserEvent, F: Fn(RawWindow<'_>)>(
    id: WindowId,
    pending: PendingWindow<T, Windows<T>>,
    made: Option<F>,
) -> Result<()> {
    let target = TARGET.with(|target| {
        let target = target.borrow();
        let target = target.as_ref()?;
        target
            .downcast_ref::<EventLoopWindowTarget<Message<T>>>()
            .cloned()
    });
    let window = pending
        .window_builder
        .build(&target.ok_or(Error::EventLoopClosed)?)?;
    if let Some(made) = made {
        made(RawWindow {
            #[cfg(target_os = "linux")]
            gtk_window: window.gtk_window(),
            #[cfg(target_os = "linux")]
            default_vbox: window.default_vbox(),
            _marker: &std::marker::PhantomData,
        });
    }
    let page = match pending.webview.map(parts_of).transpose()?.flatten() {
        Some(parts) => {
            let size = window.inner_size();
            let size = (size.width, size.height);
            let handle = system::handle_of(&window)?;
            Some(Page::open(&pending.label, handle, size, parts))
        }
        None => None,
    };
    IDS.with(|ids| ids.borrow_mut().insert(window.id(), id));
    let window = OneWindow {
        label: pending.label,
        window: Some(Rc::new(window)),
        listeners: Vec::new(),
        page,
    };
    WINDOWS.with(|windows| windows.borrow_mut().insert(id, window));
    Ok(())
}

/// Runs the panes' work on the thread of the windows. It can be handed out before the windows are there, and nobody
/// asks for one before that.
struct ThreadOfWindows;

static POST: OnceLock<Box<dyn Fn(Work) + Send + Sync>> = OnceLock::new();

impl WindowThread for ThreadOfWindows {
    fn run(&self, work: Box<dyn FnOnce() + Send>) {
        if let Some(post) = POST.get() {
            post(work);
        }
    }
}

/// The thread of the windows, for the browser that draws them.
#[must_use]
pub fn window_thread() -> Arc<dyn WindowThread> {
    Arc::new(ThreadOfWindows)
}

/// The app's windows: a runtime of Tauri's whose pages our own Chromium draws.
pub struct Windows<T: UserEvent> {
    events: EventLoop<Message<T>>,
    way: Way<T>,
}

impl<T: UserEvent> fmt::Debug for Windows<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Windows").finish_non_exhaustive()
    }
}

impl<T: UserEvent> Windows<T> {
    fn start(arguments: RuntimeInitArgs, any_thread: bool) -> Self {
        let events = system::events::<Message<T>>(arguments, any_thread);
        TARGET.set(Some(Box::new((*events).clone())));
        let way = Way {
            thread: thread::current().id(),
            proxy: events.create_proxy(),
            next: Arc::default(),
        };
        let post = way.clone();
        // Fails only for a second one in the same program, and there is none.
        let _ = POST.set(Box::new(move |work| {
            // Whoever waits for this work hears that it was dropped.
            let _ = post.send(Message::Work(Once::new(work)));
        }));
        Self { events, way }
    }
}

/// Tells the app and then who listens to the window.
fn tell<T: UserEvent>(hear: &mut dyn FnMut(RunEvent<T>), id: WindowId, event: &WindowEvent) {
    let Some((label, listeners)) = with(id, |window| {
        (window.label.clone(), window.listeners.clone())
    }) else {
        return;
    };
    hear(RunEvent::WindowEvent {
        label,
        event: event.clone(),
    });
    for listener in listeners {
        listener(event);
    }
}

/// Somebody wants the window closed, and the app may say no.
fn close_requested<T: UserEvent>(hear: &mut dyn FnMut(RunEvent<T>), way: &Way<T>, id: WindowId) {
    let Some((label, listeners)) = with(id, |window| {
        (window.label.clone(), window.listeners.clone())
    }) else {
        return;
    };
    let (signal_tx, answers) = channel();
    let event = WindowEvent::CloseRequested { signal_tx };
    for listener in listeners {
        listener(&event);
    }
    hear(RunEvent::WindowEvent { label, event });
    if answers.try_recv() != Ok(true) {
        destroy(way, id);
    }
}

/// The page first, while its window is still there. Chromium takes five seconds for a page whose window went before it.
fn destroy<T: UserEvent>(way: &Way<T>, id: WindowId) {
    let parts = with(id, |window| {
        let page = window.page.take();
        (window.label.clone(), window.window.clone(), page)
    });
    match parts {
        Some((label, Some(window), Some(page))) => {
            window.set_visible(false);
            let way = way.clone();
            page.close(&label, move || drop(way.send(Message::Gone(id))));
        }
        Some((_, Some(_), None)) => gone(id),
        _ => {}
    }
}

/// The library says `Destroyed` of it in one of the loop's next turns.
fn gone(id: WindowId) {
    let window = with(id, |window| window.window.take());
    drop(window);
}

/// Every page before the program ends. Chromium keeps its files for seconds when the windows go without a word, and what a
/// page has just stored may be lost.
fn close_all<T: UserEvent>(way: &Way<T>, code: i32) {
    let open: Vec<_> = WINDOWS.with(|windows| {
        let mut windows = windows.borrow_mut();
        let all = windows.values_mut();
        all.filter_map(|one| Some((one.label.clone(), one.window.clone(), one.page.take()?)))
            .collect()
    });
    if open.is_empty() {
        // It fails when the loop has ended, and then the program ends anyway.
        drop(way.send(Message::End(code)));
        return;
    }
    let left = Arc::new(AtomicUsize::new(open.len()));
    for (label, window, page) in open {
        if let Some(window) = window {
            window.set_visible(false);
        }
        let (left, way) = (Arc::clone(&left), way.clone());
        page.close(&label, move || {
            if left.fetch_sub(1, Ordering::AcqRel) == 1 {
                // As above.
                drop(way.send(Message::End(code)));
            }
        });
    }
}

/// Whether the app wants the program to go on.
fn is_exit_prevented<T: UserEvent>(hear: &mut dyn FnMut(RunEvent<T>), code: Option<i32>) -> bool {
    let (tx, answers) = channel();
    hear(RunEvent::ExitRequested { code, tx });
    matches!(answers.try_recv(), Ok(ExitRequestedEventAction::Prevent))
}

fn event_of(event: &Happened<'_>) -> Option<WindowEvent> {
    Some(match event {
        Happened::Resized(size) => WindowEvent::Resized(*size),
        Happened::Moved(position) => WindowEvent::Moved(*position),
        Happened::Focused(is_focused) => WindowEvent::Focused(*is_focused),
        Happened::ThemeChanged(theme) => WindowEvent::ThemeChanged(theme_from(*theme)),
        Happened::Destroyed => WindowEvent::Destroyed,
        Happened::ScaleFactorChanged {
            scale_factor,
            new_inner_size,
        } => WindowEvent::ScaleFactorChanged {
            scale_factor: *scale_factor,
            new_inner_size: **new_inner_size,
        },
        _ => return None,
    })
}

/// One turn of the loop.
fn turn<T: UserEvent>(
    hear: &mut dyn FnMut(RunEvent<T>),
    way: &Way<T>,
    event: Event<'_, Message<T>>,
    flow: &mut ControlFlow,
) {
    if !matches!(flow, ControlFlow::ExitWithCode(_)) {
        *flow = ControlFlow::Wait;
    }
    match event {
        Event::NewEvents(StartCause::Init) => hear(RunEvent::Ready),
        Event::NewEvents(StartCause::Poll) => hear(RunEvent::Resumed),
        Event::MainEventsCleared => hear(RunEvent::MainEventsCleared),
        Event::LoopDestroyed => hear(RunEvent::Exit),
        #[cfg(target_os = "macos")]
        Event::Opened { urls } => hear(RunEvent::Opened { urls }),
        #[cfg(target_os = "macos")]
        Event::Reopen {
            has_visible_windows,
            ..
        } => hear(RunEvent::Reopen {
            has_visible_windows,
        }),
        Event::UserEvent(message) => match message {
            Message::Work(work) => work.run(),
            Message::User(event) => hear(RunEvent::UserEvent(event)),
            Message::Close(id) => close_requested(hear, way, id),
            Message::Destroy(id) => destroy(way, id),
            Message::Gone(id) => gone(id),
            Message::Exit(code) => {
                if !is_exit_prevented(hear, Some(code)) {
                    close_all(way, code);
                }
            }
            Message::End(code) => *flow = ControlFlow::ExitWithCode(code),
        },
        Event::WindowEvent {
            window_id, event, ..
        } => {
            let id = IDS.with(|ids| ids.borrow().get(&window_id).copied());
            if let Some(id) = id
                && happened(hear, way, id, &event)
            {
                IDS.with(|ids| ids.borrow_mut().remove(&window_id));
                *flow = ControlFlow::Exit;
            }
        }
        _ => {}
    }
}

/// Whether the program ends with it.
fn happened<T: UserEvent>(
    hear: &mut dyn FnMut(RunEvent<T>),
    way: &Way<T>,
    id: WindowId,
    event: &Happened<'_>,
) -> bool {
    let page = with(id, |window| window.page.clone()).flatten();
    let has_no_keyboard = || {
        let window = with(id, |window| window.window.clone()).flatten();
        window.is_some_and(|window| system::gives_nobody_the_keyboard(&window))
    };
    match (event, page) {
        (Happened::Resized(size), Some(page)) => page.fill(size.width, size.height),
        (Happened::Focused(true), Some(page)) if has_no_keyboard() => {
            page.with(|pane| drop(pane.focus()));
        }
        _ => {}
    }
    if let Some(event) = event_of(event) {
        tell(hear, id, &event);
    }
    match event {
        Happened::CloseRequested => close_requested(hear, way, id),
        Happened::Destroyed => {
            let (was_there, is_last) = WINDOWS.with(|windows| {
                let mut windows = windows.borrow_mut();
                (windows.remove(&id).is_some(), windows.is_empty())
            });
            return was_there && is_last && !is_exit_prevented(hear, None);
        }
        _ => {}
    }
    false
}

impl<T: UserEvent> tauri_runtime::Runtime<T> for Windows<T> {
    type WindowDispatcher = WindowCalls<T>;
    type WebviewDispatcher = PageCalls<T>;
    type Handle = Handle<T>;
    type EventLoopProxy = Proxy<T>;

    fn new(arguments: RuntimeInitArgs) -> Result<Self> {
        Ok(Self::start(arguments, false))
    }

    #[cfg(target_os = "linux")]
    fn new_any_thread(arguments: RuntimeInitArgs) -> Result<Self> {
        Ok(Self::start(arguments, true))
    }

    fn create_proxy(&self) -> Proxy<T> {
        Proxy(self.way.clone())
    }

    fn handle(&self) -> Handle<T> {
        Handle(self.way.clone())
    }

    fn create_window<F: Fn(RawWindow<'_>) + Send + 'static>(
        &self,
        pending: PendingWindow<T, Self>,
        made: Option<F>,
    ) -> Result<DetachedWindow<T, Self>> {
        self.way.create(pending, made)
    }

    /// A window has the one page it is made with.
    fn create_webview(
        &self,
        _: WindowId,
        _: PendingWebview<T, Self>,
    ) -> Result<DetachedWebview<T, Self>> {
        Err(no_second_page())
    }

    fn primary_monitor(&self) -> Option<Monitor> {
        self.events.primary_monitor().as_ref().map(monitor_from)
    }

    fn monitor_from_point(&self, x: f64, y: f64) -> Option<Monitor> {
        let monitor = self.events.monitor_from_point(x, y);
        monitor.as_ref().map(monitor_from)
    }

    fn available_monitors(&self) -> Vec<Monitor> {
        let monitors = self.events.available_monitors();
        monitors.map(|monitor| monitor_from(&monitor)).collect()
    }

    fn cursor_position(&self) -> Result<PhysicalPosition<f64>> {
        let position = self.events.cursor_position();
        position.map_err(|_| Error::FailedToGetCursorPosition)
    }

    fn set_theme(&self, theme: Option<Theme>) {
        self.events.set_theme(theme.map(theme_of));
    }

    /// Windows alone has one.
    fn set_device_event_filter(&mut self, _: DeviceEventFilter) {}

    #[cfg(target_os = "macos")]
    fn set_activation_policy(&mut self, policy: ActivationPolicy) {
        self.events.set_activation_policy(system::policy_of(policy));
    }

    #[cfg(target_os = "macos")]
    fn set_activate_ignoring_other_apps(&mut self, ignore: bool) {
        self.events.set_activate_ignoring_other_apps(ignore);
    }

    #[cfg(target_os = "macos")]
    fn set_dock_visibility(&mut self, visible: bool) {
        self.events.set_dock_visibility(visible);
    }

    #[cfg(target_os = "macos")]
    fn show(&self) {
        self.events.show_application();
    }

    #[cfg(target_os = "macos")]
    fn hide(&self) {
        self.events.hide_application();
    }

    fn run_iteration<F: FnMut(RunEvent<T>) + 'static>(&mut self, mut hear: F) {
        let way = self.way.clone();
        self.events.run_return(|event, _, flow| {
            let is_done = matches!(event, Event::MainEventsCleared);
            turn(&mut hear, &way, event, flow);
            if is_done {
                *flow = ControlFlow::Exit;
            }
        });
    }

    fn run_return<F: FnMut(RunEvent<T>) + 'static>(mut self, mut hear: F) -> i32 {
        let way = self.way.clone();
        self.events
            .run_return(move |event, _, flow| turn(&mut hear, &way, event, flow))
    }

    fn run<F: FnMut(RunEvent<T>) + 'static>(self, mut hear: F) {
        let way = self.way;
        self.events
            .run(move |event, _, flow| turn(&mut hear, &way, event, flow))
    }
}

pub fn no_second_page() -> Error {
    Error::CreateWebview("a window has one page".into())
}

/// Sends the app's own events to the loop.
#[derive(Debug, Clone)]
pub struct Proxy<T: UserEvent>(Way<T>);

impl<T: UserEvent> tauri_runtime::EventLoopProxy<T> for Proxy<T> {
    fn send_event(&self, event: T) -> Result<()> {
        self.0.send(Message::User(event))
    }
}

#[derive(Debug, Clone)]
pub struct Handle<T: UserEvent>(Way<T>);

impl<T: UserEvent> Handle<T> {
    /// Asks what the windows are made from.
    fn ask<A: Send + 'static>(
        &self,
        work: impl FnOnce(&EventLoopWindowTarget<Message<T>>) -> A + Send + 'static,
    ) -> Result<A> {
        self.0.answer(move || {
            TARGET.with(|target| {
                let target = target.borrow();
                let target = target.as_ref().and_then(|target| target.downcast_ref());
                target.map(work).ok_or(Error::EventLoopClosed)
            })
        })
    }
}

impl<T: UserEvent> RuntimeHandle<T> for Handle<T> {
    type Runtime = Windows<T>;

    fn create_proxy(&self) -> Proxy<T> {
        Proxy(self.0.clone())
    }

    fn request_exit(&self, code: i32) -> Result<()> {
        self.0.send(Message::Exit(code))
    }

    fn create_window<F: Fn(RawWindow<'_>) + Send + 'static>(
        &self,
        pending: PendingWindow<T, Windows<T>>,
        made: Option<F>,
    ) -> Result<DetachedWindow<T, Windows<T>>> {
        self.0.create(pending, made)
    }

    fn create_webview(
        &self,
        _: WindowId,
        _: PendingWebview<T, Windows<T>>,
    ) -> Result<DetachedWebview<T, Windows<T>>> {
        Err(no_second_page())
    }

    fn run_on_main_thread<F: FnOnce() + Send + 'static>(&self, work: F) -> Result<()> {
        self.0.run(work)
    }

    fn display_handle(&self) -> std::result::Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: it holds no pointer, so there is nothing that could be gone before the handle is.
        Ok(unsafe { DisplayHandle::borrow_raw(system::display()) })
    }

    fn primary_monitor(&self) -> Result<Option<Monitor>> {
        self.ask(|target| target.primary_monitor().as_ref().map(monitor_from))
    }

    fn monitor_from_point(&self, x: f64, y: f64) -> Result<Option<Monitor>> {
        self.ask(move |target| target.monitor_from_point(x, y).as_ref().map(monitor_from))
    }

    fn available_monitors(&self) -> Result<Vec<Monitor>> {
        self.ask(|target| {
            let monitors = target.available_monitors();
            monitors.map(|monitor| monitor_from(&monitor)).collect()
        })
    }

    fn cursor_position(&self) -> Result<PhysicalPosition<f64>> {
        self.ask(|target| target.cursor_position().ok())?
            .ok_or(Error::FailedToGetCursorPosition)
    }

    fn set_theme(&self, theme: Option<Theme>) {
        // Fails only when the loop is over.
        let _ = self.ask(move |target| target.set_theme(theme.map(theme_of)));
    }

    fn set_device_event_filter(&self, _: DeviceEventFilter) {}

    #[cfg(target_os = "macos")]
    fn set_activation_policy(&self, policy: ActivationPolicy) -> Result<()> {
        self.ask(move |target| {
            target.set_activation_policy_at_runtime(system::policy_of(policy));
        })
    }

    #[cfg(target_os = "macos")]
    fn set_dock_visibility(&self, visible: bool) -> Result<()> {
        self.ask(move |target| target.set_dock_visibility(visible))
    }

    #[cfg(target_os = "macos")]
    fn show(&self) -> Result<()> {
        self.ask(|target| target.show_application())
    }

    #[cfg(target_os = "macos")]
    fn hide(&self) -> Result<()> {
        self.ask(|target| target.hide_application())
    }

    // These four are about what WebKit keeps, and there is none here.
    #[cfg(target_os = "macos")]
    fn fetch_data_store_identifiers<F: FnOnce(Vec<[u8; 16]>) + Send + 'static>(
        &self,
        hears: F,
    ) -> Result<()> {
        hears(Vec::new());
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn remove_data_store<F: FnOnce(Result<()>) + Send + 'static>(
        &self,
        _: [u8; 16],
        hears: F,
    ) -> Result<()> {
        hears(Err(Error::FailedToRemoveDataStore));
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn fetch_profile_identifiers<F: FnOnce(Vec<[u8; 16]>) + Send + 'static>(
        &self,
        _: Vec<std::path::PathBuf>,
        hears: F,
    ) -> Result<()> {
        self.fetch_data_store_identifiers(hears)
    }

    #[cfg(target_os = "macos")]
    fn remove_profile<F: FnOnce(Result<()>) + Send + 'static>(
        &self,
        _: Vec<std::path::PathBuf>,
        profile: [u8; 16],
        hears: F,
    ) -> Result<()> {
        self.remove_data_store(profile, hears)
    }
}

/// Where the point is, in the library's own pixels.
pub fn screen_with(
    window: &Window,
    position: PhysicalPosition<f64>,
) -> Option<tao::monitor::MonitorHandle> {
    monitor_at(window.available_monitors(), position.into())
}
