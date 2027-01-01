//! Opens, tracks, focuses and closes the windows, and keeps one built ahead of its open.

use std::cell::{RefCell, RefMut};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use indexmap::IndexMap;
use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_agent_common::Platform;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_browser_sessions::host::display_server::{DisplayServer, read_display_server};
use kangentic_shared_domain::i18n::{LOCALE_ARGUMENT_PREFIX, LocalizedText};
use kangentic_shared_domain::pop_out::{
    POPOUT_ARG_PREFIX, POPOUT_WARM_ARG_PREFIX, pop_out_instance_key, pop_out_surface,
    resolve_surface_title,
};
use kangentic_shared_types::{PopOutAdoption, PopOutDescriptor, PopOutKind, Session, ipc};
use serde_json::{Value, json};
use thiserror::Error;
use tokio::sync::oneshot;

use super::cascade::cascade_pop_out_position;
use super::placement::{PlacementInput, choose_pop_out_placement};
use super::window::{
    NewWindow, PopOutApp, PopOutPage, PopOutWindow, Rect, SavedBounds, WindowError, WindowEvent,
    WindowSystem,
};

/// Chromium's code for a load that was stopped, which is no failure of the page.
const CHROMIUM_ERR_ABORTED: i32 = -3;

const BOUNDS_SAVE_DEBOUNCE: Duration = Duration::from_millis(500);

/// How long an agent's resize is still the agent's once it is over, past the debounce.
const BOUNDS_SAVE_SETTLE: Duration = Duration::from_millis(250);

/// How long after a button's open the window's moves and resizes are the open's own. Some come late, as when a
/// display with another scale resizes the window once more.
const PLACEMENT_SETTLE: Duration = Duration::from_millis(1000);

/// How long a window has to be wanted before it is built ahead. A pane that opens and closes at once builds
/// none, and the next one does not compete with the window that just opened.
pub const PREWARM_BUILD_DELAY: Duration = Duration::from_millis(400);

/// How long the window built ahead is kept once nobody wants it.
pub const PREWARM_LINGER: Duration = Duration::from_secs(30);

/// How many windows built ahead may fail in a row before no more are built. It starts over when a window is
/// wanted again after none was, or when an open takes one.
pub const PREWARM_FAILURE_LIMIT: u32 = 2;

/// Why a window did not open. The typed descriptor rules out the original's other refusals.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PopOutError {
    #[error("Pop-out surface \"{0}\" requires {{ projectId, projectName }} params and no taskId")]
    NoProject(PopOutKind),
    #[error("PopOutWindowManager.open() called before configure()")]
    NotConfigured,
    #[error(transparent)]
    Window(#[from] WindowError),
}

/// What the manager works with.
pub struct PopOutServices {
    pub windows: Rc<dyn WindowSystem>,
    pub app: Rc<dyn PopOutApp>,
    /// The timers of the thread that owns the windows.
    pub timers: Rc<Timers>,
    pub reports: Arc<dyn ErrorReports>,
    pub platform: Platform,
    /// `__KANGENTIC_DEV__`
    pub is_dev_build: bool,
}

/// What the main window tells the manager when it is made.
pub struct OpenContext {
    /// The address of the development server. A built app has none.
    pub dev_server_url: Option<String>,
    pub vite_name: String,
    pub preload_path: String,
    /// Hears the keys of the open windows whenever they change.
    pub on_open_set_changed: Box<dyn Fn(Vec<String>)>,
    /// Whether the main window is there and the app is not quitting. A hidden window built after the main one
    /// closed would keep the app from quitting, so this is asked when one is about to be built.
    pub can_prewarm: Box<dyn Fn() -> bool>,
    /// For a preview that runs in the background: whether its main window is still minimized. Read in a
    /// development build only.
    pub stay_in_background: Option<Box<dyn Fn() -> bool>>,
}

/// How a window opens.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenOptions {
    /// `false` for an agent's open, which never takes the user's keyboard.
    pub focus: bool,
    /// What the opener already shows, for a window that was built ahead to draw first.
    pub seed: Option<Value>,
    /// The window whose "Open in new window" button was clicked. The new window opens on another display than
    /// that one where there is one, maximized, and at once.
    pub opener: Option<Rect>,
}

impl Default for OpenOptions {
    fn default() -> Self {
        Self {
            focus: true,
            seed: None,
            opener: None,
        }
    }
}

/// How to show a window once it may be shown.
#[derive(Debug, Clone, Copy)]
struct Reveal {
    take_focus: bool,
    maximize: bool,
    /// Shows it at once, as an empty frame in the theme's color.
    before_page_load: bool,
}

/// A window that was built and has not closed.
struct Built {
    kind: PopOutKind,
    window: Rc<dyn PopOutWindow>,
    /// The saved bounds it was built with.
    saved: Option<SavedBounds>,
    /// How often its page started to load. Past the first it reloads.
    navigations_started: u32,
    has_painted: bool,
    /// The page has something to show, and did not start to reload since.
    page_ready: bool,
    reveal: Option<Reveal>,
    revealed: bool,
    /// Until then a move or resize is the open's own, and is not saved.
    placement_settled_until: f64,
    /// Command Terminals to show once the page has loaded.
    held_reveals: Vec<Value>,
    was_opened: bool,
}

/// A window with an identity.
struct Opened {
    id: u32,
    descriptor: PopOutDescriptor,
    window: Rc<dyn PopOutWindow>,
    bounds_timer: Option<TimerId>,
    /// How many resizes of an agent are under way.
    agent_resizes: u32,
    agent_resize_settled_until: f64,
    /// For the page that was loading when the open took the window. The page of a reload gets none.
    loaded_page_seed: Option<Value>,
}

type AdoptionAnswer = oneshot::Sender<Option<PopOutAdoption>>;

/// The one hidden window that is built ahead.
struct Warm {
    id: u32,
    kind: PopOutKind,
    window: Rc<dyn PopOutWindow>,
    waiters: Vec<AdoptionAnswer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WarmTimer {
    Build,
    Release,
}

#[derive(Default)]
struct State {
    context: Option<Rc<OpenContext>>,
    /// By the id of the window's page.
    built: HashMap<u32, Built>,
    /// By the key of what each shows, in the order they opened.
    opened: IndexMap<String, Opened>,
    warm: Option<Warm>,
    /// Which pages want a window built ahead, and for how many of their panels.
    demand: IndexMap<u32, IndexMap<PopOutKind, u32>>,
    warm_timer: Option<(WarmTimer, TimerId)>,
    warm_failures: u32,
}

impl State {
    fn opened_by_id(&mut self, id: u32) -> Option<&mut Opened> {
        self.opened.values_mut().find(|opened| opened.id == id)
    }

    fn is_warm(&self, id: u32) -> bool {
        self.warm.as_ref().is_some_and(|warm| warm.id == id)
    }
}

/// The task a window belongs to, as its project and its id.
fn task_of(descriptor: &PopOutDescriptor) -> Option<(&str, &str)> {
    match descriptor {
        PopOutDescriptor::Changes(params)
        | PopOutDescriptor::Browser(params)
        | PopOutDescriptor::Shell(params) => Some((&params.project_id, &params.task_id)),
        PopOutDescriptor::ChangesFile(params) => Some((&params.project_id, &params.task_id)),
        PopOutDescriptor::TaskDetail(params) => Some((&params.project_id, &params.task_id)),
        PopOutDescriptor::Stats {}
        | PopOutDescriptor::Monitor {}
        | PopOutDescriptor::KnowledgeGraph {}
        | PopOutDescriptor::CommandTerminal(_)
        | PopOutDescriptor::Workflows(_) => None,
    }
}

fn answer_all(waiters: Vec<AdoptionAnswer>, adoption: Option<&PopOutAdoption>) {
    for waiter in waiters {
        // A page that went away does not listen any more.
        let _ = waiter.send(adoption.cloned());
    }
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// See the [module](super).
pub struct PopOutWindowManager {
    this: Weak<Self>,
    services: PopOutServices,
    load_reporter: ChokepointReporter,
    state: RefCell<State>,
}

impl PopOutWindowManager {
    #[must_use]
    pub fn new(services: PopOutServices) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            load_reporter: ChokepointReporter::new("pop_out_load", Arc::clone(&services.reports)),
            services,
            state: RefCell::default(),
        })
    }

    /// Never kept across a call to a window, a timer or the app: each of them can come back in here.
    fn state(&self) -> RefMut<'_, State> {
        self.state.borrow_mut()
    }

    fn settles_after(&self, duration: Duration) -> f64 {
        self.services.timers.now_ms() + milliseconds(duration)
    }

    /// Called again when macOS makes the main window anew.
    pub fn configure(&self, context: OpenContext) {
        self.state().context = Some(Rc::new(context));
        self.reconcile_warm(false);
    }

    /// The open window for a key.
    fn live(&self, key: &str) -> Option<Rc<dyn PopOutWindow>> {
        let window = self
            .state()
            .opened
            .get(key)
            .map(|opened| opened.window.clone())?;
        (!window.is_destroyed()).then_some(window)
    }

    /// Opens a window, or focuses the one that already shows the same. `None` when as many of its kind are open
    /// as may be.
    pub fn open(
        &self,
        descriptor: PopOutDescriptor,
        options: OpenOptions,
    ) -> Result<Option<Rc<dyn PopOutWindow>>, PopOutError> {
        let key = pop_out_instance_key(&descriptor);
        if let Some(window) = self.live(&key) {
            if !self.stays_in_background() {
                if window.is_minimized() {
                    window.restore();
                }
                if options.focus {
                    window.focus();
                }
            }
            return Ok(Some(window));
        }

        let kind = descriptor.kind();
        if matches!(&descriptor, PopOutDescriptor::CommandTerminal(params) if params.project_id.is_empty())
        {
            return Err(PopOutError::NoProject(kind));
        }
        let context = self
            .state()
            .context
            .clone()
            .ok_or(PopOutError::NotConfigured)?;
        let live_of_kind = self.live_count(kind);
        let cap = pop_out_surface(kind).max_instances;
        if cap.is_some_and(|cap| live_of_kind >= cap) {
            return Ok(None);
        }

        let title = resolve_surface_title(&descriptor).show();
        // Before any window is touched, so that nothing has to be undone when the displays cannot be read.
        let placed = match options.opener {
            Some(opener) => self.place_for_opener(kind, opener, live_of_kind)?,
            None => None,
        };

        let warm = self.take_warm(kind);
        let (id, window) = match &warm {
            Some(warm) => (warm.id, warm.window.clone()),
            None => {
                let who = STANDARD.encode(json!(descriptor).to_string());
                self.construct(
                    kind,
                    format!("{POPOUT_ARG_PREFIX}{who}"),
                    title.clone(),
                    &context,
                    placed,
                )?
            }
        };
        let is_adopted = warm.is_some();
        let saved = match self.dress(
            id,
            &window,
            is_adopted.then_some(title.as_str()),
            placed,
            live_of_kind,
        ) {
            Ok(saved) => saved,
            Err(error) => {
                // Nothing else can reach the window yet, and a hidden one would keep the app from quitting.
                if let Some(warm) = warm {
                    answer_all(warm.waiters, None);
                }
                if !window.is_destroyed() {
                    window.destroy();
                }
                if is_adopted {
                    self.reconcile_warm(false);
                }
                return Err(error.into());
            }
        };
        let is_button_open = options.opener.is_some();
        if is_button_open {
            let settled = self.settles_after(PLACEMENT_SETTLE);
            if let Some(built) = self.state().built.get_mut(&id) {
                built.placement_settled_until = settled;
            }
        }

        self.services.app.track_pop_out_opened();

        let opened = Opened {
            id,
            descriptor: descriptor.clone(),
            window: window.clone(),
            bounds_timer: None,
            agent_resizes: 0,
            agent_resize_settled_until: 0.0,
            loaded_page_seed: None,
        };
        {
            let mut state = self.state();
            state.opened.insert(key, opened);
            if let Some(built) = state.built.get_mut(&id) {
                built.was_opened = true;
            }
        }
        self.emit_open_set_changed();

        let reveal = Reveal {
            take_focus: options.focus,
            maximize: is_button_open || saved.is_some_and(|saved| saved.maximized),
            before_page_load: is_button_open,
        };
        if let Some(built) = self.state().built.get_mut(&id) {
            built.reveal = Some(reveal);
        }
        self.reveal_if_ready(id);

        if let Some(warm) = warm {
            // The page can ask more than once, and listens to its last ask only.
            if let Some(opened) = self.state().opened_by_id(id) {
                opened.loaded_page_seed.clone_from(&options.seed);
            }
            let adoption = PopOutAdoption {
                descriptor,
                seed: options.seed,
            };
            answer_all(warm.waiters, Some(&adoption));
        }
        self.reconcile_warm(true);
        Ok(Some(window))
    }

    /// Prepares a hidden window for its open, and gives the saved bounds that say whether it is maximized. A
    /// window that was built ahead also gets its `title`.
    fn dress(
        &self,
        id: u32,
        window: &Rc<dyn PopOutWindow>,
        title: Option<&str>,
        placed: Option<Rect>,
        live_of_kind: u32,
    ) -> Result<Option<SavedBounds>, WindowError> {
        let saved = match title {
            Some(title) => self.update_adopted(id, window, title, placed)?,
            None => self.state().built.get(&id).and_then(|built| built.saved),
        };
        // The saved bounds are the kind's, so each further window would cover the one before it.
        if live_of_kind > 0 && placed.is_none() {
            let bounds = window.bounds()?;
            let work_area = self.services.windows.work_area_matching(bounds)?;
            let (x, y) = cascade_pop_out_position(bounds, live_of_kind, work_area);
            window.set_position(x, y)?;
        }
        Ok(saved)
    }

    /// Brings a window that was built ahead up to date: the theme or the saved bounds may have changed.
    fn update_adopted(
        &self,
        id: u32,
        window: &Rc<dyn PopOutWindow>,
        title: &str,
        placed: Option<Rect>,
    ) -> Result<Option<SavedBounds>, WindowError> {
        window.set_title(title)?;
        window.set_background_color(&self.services.app.background_color())?;
        if let Some(placed) = placed {
            window.set_bounds(placed)?;
            // A move to a display with another scale can leave another size. Asked again on that display, the
            // window takes it.
            if !self.is_wayland() {
                let landed = window.bounds()?;
                #[expect(
                    clippy::float_cmp,
                    reason = "the original asks again for any difference"
                )]
                let differs = landed.width != placed.width || landed.height != placed.height;
                if differs {
                    window.set_bounds(placed)?;
                }
            }
            return Ok(None);
        }
        let (kind, built_with) = match self.state().built.get(&id) {
            Some(built) => (built.kind, built.saved),
            None => return Ok(None),
        };
        let saved = self.services.app.saved_bounds(kind);
        if let Some(saved) = saved
            && built_with.is_none_or(|built_with| built_with.bounds != saved.bounds)
        {
            window.set_bounds(saved.bounds)?;
        }
        Ok(saved)
    }

    /// There the compositor places the windows, and tells nobody where.
    fn is_wayland(&self) -> bool {
        let is_linux = self.services.platform == Platform::Linux;
        read_display_server(is_linux, &self.services.windows.display_platform())
            == DisplayServer::Wayland
    }

    /// Focuses an open window. With `terminal`, a Command Terminal's window also shows that one. `false` when
    /// the window is not open.
    pub fn focus(&self, descriptor: &PopOutDescriptor, terminal: Option<&Session>) -> bool {
        let Some(window) = self.live(&pop_out_instance_key(descriptor)) else {
            return false;
        };
        if let Some(terminal) = terminal {
            let terminal = json!(terminal);
            if window.is_loading_main_frame() {
                let id = window.web_contents_id();
                if let Some(built) = self.state().built.get_mut(&id) {
                    built.held_reveals.push(terminal);
                }
            } else {
                window.send(ipc::POPOUT_COMMAND_TERMINAL_REVEAL, &[terminal]);
            }
        }
        if !self.stays_in_background() {
            if window.is_minimized() {
                window.restore();
            }
            window.focus();
        }
        true
    }

    fn stays_in_background(&self) -> bool {
        if !self.services.is_dev_build {
            return false;
        }
        let context = self.state().context.clone();
        context.is_some_and(|context| {
            context
                .stay_in_background
                .as_ref()
                .is_some_and(|stays| stays())
        })
    }

    pub fn close(&self, descriptor: &PopOutDescriptor) {
        self.close_key(&pop_out_instance_key(descriptor));
    }

    fn close_key(&self, key: &str) {
        let Some((timer, window)) = self
            .state()
            .opened
            .get_mut(key)
            .map(|opened| (opened.bounds_timer.take(), opened.window.clone()))
        else {
            return;
        };
        if let Some(timer) = timer {
            self.services.timers.clear(timer);
        }
        if !window.is_destroyed() {
            window.close();
        }
    }

    /// Closes every window of a task whose work ended, each as the user would, and says how many.
    pub fn close_for_task(&self, project_id: &str, task_id: &str) -> usize {
        let of_task: Vec<_> = {
            let state = self.state();
            let opened = state.opened.iter();
            opened
                .filter(|(_, opened)| task_of(&opened.descriptor) == Some((project_id, task_id)))
                .map(|(key, opened)| (key.clone(), opened.window.clone()))
                .collect()
        };
        let mut closed = 0;
        for (key, window) in of_task {
            if !window.is_destroyed() {
                self.close_key(&key);
                closed += 1;
            }
        }
        closed
    }

    #[must_use]
    pub fn has(&self, descriptor: &PopOutDescriptor) -> bool {
        self.window_for(descriptor).is_some()
    }

    /// The open window that shows this.
    #[must_use]
    pub fn window_for(&self, descriptor: &PopOutDescriptor) -> Option<Rc<dyn PopOutWindow>> {
        self.live(&pop_out_instance_key(descriptor))
    }

    /// Until the hold is dropped, and a little longer, the window's resizes are an agent's and are not saved as
    /// the size the user chose.
    pub fn suppress_bounds_save(&self, descriptor: &PopOutDescriptor) -> BoundsSaveHold {
        let mut state = self.state();
        let opened = state.opened.get_mut(&pop_out_instance_key(descriptor));
        let window = opened.map(|opened| {
            opened.agent_resizes += 1;
            opened.id
        });
        BoundsSaveHold {
            manager: self.this.clone(),
            window,
        }
    }

    fn release_bounds_save(&self, id: u32) {
        let settled = self.settles_after(BOUNDS_SAVE_DEBOUNCE + BOUNDS_SAVE_SETTLE);
        if let Some(opened) = self.state().opened_by_id(id) {
            opened.agent_resizes = opened.agent_resizes.saturating_sub(1);
            opened.agent_resize_settled_until = settled;
        }
    }

    /// The keys of the open windows.
    #[must_use]
    pub fn list_open_keys(&self) -> Vec<String> {
        let opened: Vec<_> = {
            let state = self.state();
            let opened = state.opened.iter();
            opened
                .map(|(key, opened)| (key.clone(), opened.window.clone()))
                .collect()
        };
        let live = opened
            .into_iter()
            .filter(|(_, window)| !window.is_destroyed());
        live.map(|(key, _)| key).collect()
    }

    /// The windows that hear a message. The one built ahead hears only that the settings changed, for its theme:
    /// any other message would wake a page that shows nothing.
    #[must_use]
    pub fn windows_for_channel(&self, channel: &str) -> Vec<Rc<dyn PopOutWindow>> {
        let hears = |kind| pop_out_surface(kind).channels.contains(&channel);
        let mut windows: Vec<_> = {
            let state = self.state();
            let opened = state.opened.values();
            let opened = opened.filter(|opened| hears(opened.descriptor.kind()));
            let warm = state.warm.as_ref();
            let warm = warm.filter(|warm| channel == ipc::CONFIG_CHANGED && hears(warm.kind));
            opened
                .map(|opened| opened.window.clone())
                .chain(warm.map(|warm| warm.window.clone()))
                .collect()
        };
        windows.retain(|window| !window.is_destroyed());
        windows
    }

    /// Tells a page which window it is in. The page of the window that is built ahead waits until an open takes
    /// it. `None` for a page of no such window, and for one that went away meanwhile.
    pub fn await_adoption(
        &self,
        web_contents_id: u32,
    ) -> impl Future<Output = Option<PopOutAdoption>> + Send + 'static + use<> {
        let (answer, asked) = oneshot::channel();
        let opened = {
            let mut state = self.state();
            match &mut state.warm {
                Some(warm) if warm.id == web_contents_id => {
                    warm.waiters.push(answer);
                    None
                }
                _ => {
                    let opened = state.opened_by_id(web_contents_id).map(|opened| {
                        let adoption = PopOutAdoption {
                            descriptor: opened.descriptor.clone(),
                            seed: opened.loaded_page_seed.clone(),
                        };
                        (opened.window.clone(), adoption)
                    });
                    Some((answer, opened))
                }
            }
        };
        if let Some((answer, opened)) = opened {
            let live = opened.filter(|(window, _)| !window.is_destroyed());
            answer_all(vec![answer], live.map(|(_, adoption)| adoption).as_ref());
        }
        async move { asked.await.ok().flatten() }
    }

    /// One panel of a page says that an open of `kind` became likely, or stopped to be.
    pub fn set_prewarm_demand(&self, web_contents_id: u32, kind: PopOutKind, wanted: bool) {
        if !pop_out_surface(kind).prewarm {
            return;
        }
        {
            let mut state = self.state();
            let had_demand = !state.demand.is_empty();
            let kinds = state.demand.entry(web_contents_id).or_default();
            let count = kinds.get(&kind).copied().unwrap_or(0);
            let count = if wanted {
                count + 1
            } else {
                count.saturating_sub(1)
            };
            if count > 0 {
                kinds.insert(kind, count);
            } else {
                kinds.shift_remove(&kind);
            }
            if kinds.is_empty() {
                state.demand.shift_remove(&web_contents_id);
            }
            if !had_demand && !state.demand.is_empty() {
                state.warm_failures = 0;
            }
        }
        self.reconcile_warm(false);
    }

    /// Forgets what a page wanted. A page that reloads or dies never says so itself.
    pub fn clear_prewarm_demand(&self, web_contents_id: u32) {
        let removed = self.state().demand.shift_remove(&web_contents_id);
        if removed.is_some() {
            self.reconcile_warm(false);
        }
    }

    /// Destroys every window, the one built ahead included, before it returns. For when the main window closes
    /// and for the quit.
    pub fn destroy_all(&self) {
        // First, so that no window that closes below has a new one built.
        self.state().demand.clear();
        self.clear_warm_timer();
        let opened: Vec<_> = {
            let mut state = self.state();
            let opened = state.opened.values_mut();
            opened
                .map(|opened| (opened.bounds_timer.take(), opened.window.clone()))
                .collect()
        };
        for (timer, window) in opened {
            if let Some(timer) = timer {
                self.services.timers.clear(timer);
            }
            if !window.is_destroyed() {
                window.destroy();
            }
        }
        let forgotten = std::mem::take(&mut self.state().opened);
        drop(forgotten);
        self.release_warm();
        // A window that closed above may have set it.
        self.clear_warm_timer();
    }

    /// Builds one window and starts its page. `boot_argument` tells the page which window it is in.
    fn construct(
        &self,
        kind: PopOutKind,
        boot_argument: String,
        title: String,
        context: &OpenContext,
        placed: Option<Rect>,
    ) -> Result<(u32, Rc<dyn PopOutWindow>), WindowError> {
        let app = &self.services.app;
        let surface = pop_out_surface(kind);
        let is_mac = self.services.platform == Platform::MacOs;
        let saved = match placed {
            Some(_) => None,
            None => app.saved_bounds(kind),
        };
        let icon = app.icon_path();
        let bounds = placed.or(saved.map(|saved| saved.bounds));
        let default_size = surface.default_bounds;
        let mut additional_arguments = vec![boot_argument];
        if app.is_error_reporting_active() {
            additional_arguments.push("--kangentic-error-reporting".to_owned());
        }
        additional_arguments.push(format!(
            "{LOCALE_ARGUMENT_PREFIX}{}",
            kangentic_i18n::language().code()
        ));
        let window = self.services.windows.create(NewWindow {
            kind,
            title,
            icon: icon.clone(),
            position: bounds.map(|bounds| (bounds.x, bounds.y)),
            size: bounds.map_or(
                (
                    f64::from(default_size.width),
                    f64::from(default_size.height),
                ),
                |bounds| (bounds.width, bounds.height),
            ),
            min_size: surface.min_size,
            background_color: app.background_color(),
            traffic_light_position: is_mac.then_some((12, 12)),
            preload_path: context.preload_path.clone(),
            shows_web_pages: surface.needs_webview,
            additional_arguments,
        })?;

        let id = window.web_contents_id();
        let built = Built {
            kind,
            window: window.clone(),
            saved,
            navigations_started: 0,
            has_painted: false,
            page_ready: false,
            reveal: None,
            revealed: false,
            placement_settled_until: 0.0,
            held_reveals: Vec::new(),
            was_opened: false,
        };
        self.state().built.insert(id, built);

        app.mirror_renderer_console(&*window);
        // macOS takes the picture of the app itself.
        if !is_mac {
            window.set_icon(&icon);
        }
        app.apply_dev_taskbar_identity(&*window);
        window.load(match &context.dev_server_url {
            // The original asks whether the address is truthy.
            Some(server) if !server.is_empty() => PopOutPage::Url(format!("{server}#{kind}")),
            _ => PopOutPage::File {
                path: app.renderer_index_path(&context.vite_name),
                hash: kind.to_string(),
            },
        });
        Ok((id, window))
    }

    /// What the window library has to tell of a window. An event of a window that is not known does nothing.
    pub fn window_event(&self, web_contents_id: u32, event: WindowEvent) {
        let id = web_contents_id;
        let Some((kind, window)) = self
            .state()
            .built
            .get(&id)
            .map(|built| (built.kind, built.window.clone()))
        else {
            return;
        };
        match event {
            WindowEvent::ReadyToShow => {
                // The first paint of a page that began to reload says nothing about the page that loads now, and
                // the original listens to the first one only.
                let is_first_page = self.state().built.get_mut(&id).is_some_and(|built| {
                    let is_first_paint = !std::mem::replace(&mut built.has_painted, true);
                    is_first_paint && built.navigations_started <= 1
                });
                if is_first_page {
                    self.mark_page_ready(id);
                }
            }
            WindowEvent::FinishedLoading => {
                self.mark_page_ready(id);
                for terminal in self.take_held_reveals(id) {
                    if !window.is_destroyed() {
                        window.send(ipc::POPOUT_COMMAND_TERMINAL_REVEAL, &[terminal]);
                    }
                }
            }
            WindowEvent::StartedNavigation {
                is_main_frame,
                is_same_document,
            } => {
                if is_main_frame && !is_same_document {
                    self.page_starts_over(id);
                }
            }
            WindowEvent::FailedLoading {
                error_code,
                description,
                url,
                is_main_frame,
            } => {
                if is_main_frame && error_code != CHROMIUM_ERR_ABORTED {
                    tracing::error!(
                        "[pop-out] {kind} failed to load {url}: {error_code} {description}"
                    );
                    self.page_failed(id, kind, error_code);
                }
                // The original drops them at any failed load, that of a frame in the page included.
                self.take_held_reveals(id);
            }
            WindowEvent::RendererGone => {
                // A window outlives its page's process, so the hidden one has to be destroyed.
                if self.state().is_warm(id) {
                    self.fail_warm();
                }
            }
            WindowEvent::ContextMenu(params) => {
                self.services.app.show_text_context_menu(&*window, &params);
            }
            WindowEvent::Moved | WindowEvent::Resized => self.schedule_bounds_save(id),
            WindowEvent::Blurred => {
                let is_open = self.state().opened_by_id(id).is_some();
                if is_open && !window.is_destroyed() {
                    window.send(ipc::TRANSCRIBE_WINDOW_BLUR, &[]);
                }
            }
            WindowEvent::Closed => self.window_closed(id),
        }
    }

    fn take_held_reveals(&self, id: u32) -> Vec<Value> {
        let mut state = self.state();
        let built = state.built.get_mut(&id);
        built
            .map(|built| std::mem::take(&mut built.held_reveals))
            .unwrap_or_default()
    }

    fn page_starts_over(&self, id: u32) {
        let waiters = {
            let mut state = self.state();
            let Some(built) = state.built.get_mut(&id) else {
                return;
            };
            built.navigations_started += 1;
            built.page_ready = false;
            // The first load is the page an open's seed is for, even when the open came before this event.
            if built.navigations_started > 1
                && let Some(opened) = state.opened_by_id(id)
            {
                opened.loaded_page_seed = None;
            }
            match &mut state.warm {
                Some(warm) if warm.id == id => std::mem::take(&mut warm.waiters),
                _ => Vec::new(),
            }
        };
        answer_all(waiters, None);
    }

    fn page_failed(&self, id: u32, kind: PopOutKind, error_code: i32) {
        let is_warm = self.state().is_warm(id);
        let failed = Caught::named(
            "PopOutLoadFailedError",
            &format!("A pop-out window failed to load ({error_code})"),
        );
        let stage = if is_warm { "warm" } else { "open" };
        self.report(&failed, kind, stage, Some(error_code));
        if is_warm {
            self.fail_warm();
        } else {
            // Shown all the same, so that no open window stays invisible.
            self.mark_page_ready(id);
        }
    }

    fn report(&self, error: &Caught, kind: PopOutKind, stage: &str, error_code: Option<i32>) {
        let mut tags = IndexMap::from([("kind".to_owned(), kind.to_string())]);
        tags.extend(error_code.map(|code| ("error_code".to_owned(), code.to_string())));
        tags.insert("stage".to_owned(), stage.to_owned());
        let details = ChokepointDetails {
            tags,
            ..ChokepointDetails::default()
        };
        self.load_reporter.report(error, details);
    }

    fn window_closed(&self, id: u32) {
        let (warm, opened, was_opened) = {
            let mut state = self.state();
            let was_opened = state
                .built
                .remove(&id)
                .is_some_and(|built| built.was_opened);
            let warm = state.warm.take_if(|warm| warm.id == id);
            // By its id, not by its key: this can come late, when another window already has the key.
            let position = state.opened.values().position(|opened| opened.id == id);
            let opened = position.and_then(|position| state.opened.shift_remove_index(position));
            (warm, opened, was_opened)
        };
        if let Some(warm) = warm {
            answer_all(warm.waiters, None);
            self.reconcile_warm(false);
        }
        if was_opened {
            if let Some(timer) = opened.and_then(|(_, opened)| opened.bounds_timer) {
                self.services.timers.clear(timer);
            }
            self.emit_open_set_changed();
            // A kind that had as many windows as it may has room again.
            self.reconcile_warm(false);
        }
    }

    /// Saves where the user put a window, once it stays there.
    fn schedule_bounds_save(&self, id: u32) {
        let now = self.services.timers.now_ms();
        let earlier = {
            let mut state = self.state();
            let settled = state
                .built
                .get(&id)
                .map(|built| built.placement_settled_until);
            // Asked now and not when the save is due: the last event of an open would be saved otherwise.
            if settled.is_none_or(|settled| now < settled) {
                return;
            }
            let Some(opened) = state.opened_by_id(id) else {
                return;
            };
            opened.bounds_timer.take()
        };
        if let Some(earlier) = earlier {
            self.services.timers.clear(earlier);
        }
        let this = self.this.clone();
        let timer = self.services.timers.after(BOUNDS_SAVE_DEBOUNCE, move || {
            if let Some(manager) = this.upgrade() {
                manager.save_bounds(id);
            }
        });
        if let Some(opened) = self.state().opened_by_id(id) {
            opened.bounds_timer = Some(timer);
        }
    }

    fn save_bounds(&self, id: u32) {
        let now = self.services.timers.now_ms();
        let (kind, window) = {
            let mut state = self.state();
            let Some(opened) = state.opened_by_id(id) else {
                return;
            };
            opened.bounds_timer = None;
            // The saved size is the kind's, so an agent's would become the user's for every task.
            if opened.agent_resizes > 0 || now < opened.agent_resize_settled_until {
                return;
            }
            (opened.descriptor.kind(), opened.window.clone())
        };
        self.services.app.save_bounds(kind, &*window);
    }

    /// Where a button's open puts its window. `None` when there is no display.
    fn place_for_opener(
        &self,
        kind: PopOutKind,
        opener: Rect,
        live_of_kind: u32,
    ) -> Result<Option<Rect>, WindowError> {
        let surface = pop_out_surface(kind);
        let displays = self.services.windows.displays()?;
        let placement = choose_pop_out_placement(PlacementInput {
            displays: &displays,
            opener,
            saved: self
                .services
                .app
                .saved_bounds(kind)
                .map(|saved| saved.bounds),
            default_size: surface.default_bounds,
            min_size: surface.min_size,
        });
        Ok(placement.map(|placement| {
            let (x, y) = cascade_pop_out_position(
                placement.normal_bounds,
                live_of_kind,
                placement.work_area,
            );
            Rect {
                x,
                y,
                ..placement.normal_bounds
            }
        }))
    }

    fn mark_page_ready(&self, id: u32) {
        if let Some(built) = self.state().built.get_mut(&id) {
            built.page_ready = true;
        }
        self.reveal_if_ready(id);
    }

    /// Shows a window once, when it was asked to show and has a page or need not wait for one.
    fn reveal_if_ready(&self, id: u32) {
        let (window, reveal) = {
            let state = self.state();
            let Some(built) = state.built.get(&id) else {
                return;
            };
            match built.reveal {
                Some(reveal)
                    if !built.revealed && (built.page_ready || reveal.before_page_load) =>
                {
                    (built.window.clone(), reveal)
                }
                _ => return,
            }
        };
        if window.is_destroyed() {
            return;
        }
        let settled = self.settles_after(PLACEMENT_SETTLE);
        let in_background = self.stays_in_background();
        if let Some(built) = self.state().built.get_mut(&id) {
            built.revealed = true;
            if reveal.maximize && reveal.before_page_load && !in_background {
                built.placement_settled_until = settled;
            }
        }
        if in_background {
            window.show_minimized_inactive();
            return;
        }
        if reveal.maximize {
            window.maximize();
        }
        if reveal.take_focus {
            window.show();
            window.focus();
        } else {
            window.show_inactive();
        }
    }

    fn live_count(&self, kind: PopOutKind) -> u32 {
        let windows: Vec<_> = {
            let state = self.state();
            let of_kind = state.opened.values();
            let of_kind = of_kind.filter(|opened| opened.descriptor.kind() == kind);
            of_kind.map(|opened| opened.window.clone()).collect()
        };
        let live = windows.iter().filter(|window| !window.is_destroyed());
        live.map(|_| 1).sum()
    }

    fn take_warm(&self, kind: PopOutKind) -> Option<Warm> {
        let window = {
            let state = self.state();
            let warm = state.warm.as_ref().filter(|warm| warm.kind == kind)?;
            warm.window.clone()
        };
        if window.is_destroyed() {
            return None;
        }
        let mut state = self.state();
        state.warm_failures = 0;
        state.warm.take()
    }

    /// Which kind a window should be built ahead for now.
    fn wanted_warm_kind(&self) -> Option<PopOutKind> {
        let (context, wanted) = {
            let state = self.state();
            if state.warm_failures >= PREWARM_FAILURE_LIMIT {
                return None;
            }
            let kinds = state.demand.values().flat_map(IndexMap::keys).copied();
            (state.context.clone()?, kinds.collect::<Vec<_>>())
        };
        if wanted.is_empty() || !(context.can_prewarm)() {
            return None;
        }
        wanted.into_iter().find(|kind| {
            // No open could take it while as many are open as may be.
            let cap = pop_out_surface(*kind).max_instances;
            cap.is_none_or(|cap| self.live_count(*kind) < cap)
        })
    }

    /// Decides whether a window should be built ahead, or the one there is let go. It is called after everything
    /// that can change the answer, and only sets timers, so a burst of changes builds nothing.
    fn reconcile_warm(&self, restart_build_delay: bool) {
        let wanted = self.wanted_warm_kind();
        let warm_kind = || self.state().warm.as_ref().map(|warm| warm.kind);
        if let (Some(wanted), Some(warm)) = (wanted, warm_kind())
            && wanted != warm
        {
            self.release_warm();
        }
        match (warm_kind().is_some(), wanted.is_some()) {
            (true, true) | (false, false) => self.clear_warm_timer(),
            (true, false) => self.arm_warm_timer(WarmTimer::Release, PREWARM_LINGER, false),
            (false, true) => {
                self.arm_warm_timer(WarmTimer::Build, PREWARM_BUILD_DELAY, restart_build_delay);
            }
        }
    }

    /// Leaves a timer that already waits for the same, unless `restart`.
    fn arm_warm_timer(&self, purpose: WarmTimer, delay: Duration, restart: bool) {
        let armed = self.state().warm_timer.map(|(purpose, _)| purpose);
        if armed == Some(purpose) && !restart {
            return;
        }
        self.clear_warm_timer();
        let this = self.this.clone();
        let timer = self.services.timers.after(delay, move || {
            let Some(manager) = this.upgrade() else {
                return;
            };
            manager.state().warm_timer = None;
            match purpose {
                WarmTimer::Build => manager.build_warm_if_wanted(),
                WarmTimer::Release if manager.wanted_warm_kind().is_none() => {
                    manager.release_warm()
                }
                WarmTimer::Release => {}
            }
        });
        self.state().warm_timer = Some((purpose, timer));
    }

    fn clear_warm_timer(&self) {
        let timer = self.state().warm_timer.take();
        if let Some((_, timer)) = timer {
            self.services.timers.clear(timer);
        }
    }

    fn build_warm_if_wanted(&self) {
        let Some(kind) = self.wanted_warm_kind() else {
            return;
        };
        let context = {
            let state = self.state();
            match (&state.context, &state.warm) {
                (Some(context), None) => context.clone(),
                _ => return,
            }
        };
        let title = LocalizedText::from(pop_out_surface(kind).title).show();
        let argument = format!("{POPOUT_WARM_ARG_PREFIX}{kind}");
        match self.construct(kind, argument, title, &context, None) {
            Ok((id, window)) => {
                self.state().warm = Some(Warm {
                    id,
                    kind,
                    window,
                    waiters: Vec::new(),
                });
            }
            Err(error) => {
                // An open still builds its own window.
                self.state().warm_failures += 1;
                self.report(&Caught::named("Error", &error.0), kind, "warm_build", None);
            }
        }
    }

    /// The window built ahead died or did not load.
    fn fail_warm(&self) {
        self.state().warm_failures += 1;
        self.release_warm();
        self.reconcile_warm(false);
    }

    /// Destroys the window built ahead. It is forgotten first, so its own end changes nothing more.
    fn release_warm(&self) {
        let warm = self.state().warm.take();
        if let Some(warm) = warm {
            answer_all(warm.waiters, None);
            if !warm.window.is_destroyed() {
                warm.window.destroy();
            }
        }
    }

    fn emit_open_set_changed(&self) {
        let context = self.state().context.clone();
        if let Some(context) = context {
            (context.on_open_set_changed)(self.list_open_keys());
        }
    }
}

/// While this lives, a window's resizes are an agent's.
#[must_use = "the user's sizes are saved again once this is dropped"]
pub struct BoundsSaveHold {
    manager: Weak<PopOutWindowManager>,
    /// `None` when the window was not open.
    window: Option<u32>,
}

impl Drop for BoundsSaveHold {
    fn drop(&mut self) {
        if let (Some(manager), Some(window)) = (self.manager.upgrade(), self.window) {
            manager.release_bounds_save(window);
        }
    }
}
