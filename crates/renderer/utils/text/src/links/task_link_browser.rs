//! Opens a link in the Browser pane of its task, wherever that is: in a task window, in a window of its own, or
//! in a task window that opens for it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kangentic_shared_domain::pop_out::pop_out_instance_key;
use kangentic_shared_types::{PopOutDescriptor, PopOutTaskParams};
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;

use crate::links::pop_out_link_browser::{PopOutBrowsers, PopOutLinkBrowser};
use crate::page::{TimerId, Timers};
use crate::registration::{Listeners, Registration};
use crate::terminal::terminal_links::link_targets::TerminalLinkBrowser;

/// How long a link waits for its task's Browser pane before the default browser gets it.
pub const PENDING_TASK_LINK_MS: f64 = 4000.0;

/// What the window's stores say of tasks and their panes.
pub trait TaskBrowserStores {
    fn is_pop_out_window(&self) -> bool;
    /// `config.browser.enabled`, which counts as on when it is not there.
    fn is_browser_enabled(&self) -> bool;
    fn has_open_project(&self) -> bool;
    /// The project of the task's session, while that runs.
    fn running_session_project_id(&self, task_id: &str) -> Option<String>;
    /// Whether the window with this key is open. See [`pop_out_instance_key`].
    fn is_popped_out(&self, instance_key: &str) -> bool;
    fn set_detail_task_id(&self, task_id: &str);
}

struct PendingTaskLink {
    url: String,
    timer: TimerId,
}

pub struct TaskLinkBrowsers {
    stores: Rc<dyn TaskBrowserStores>,
    pop_outs: Rc<dyn PopOutBrowsers>,
    timers: Rc<dyn Timers>,
    spawn: Rc<dyn Spawn>,
    failures: Rc<RendererFailures>,
    browsers: RefCell<HashMap<String, Rc<dyn TerminalLinkBrowser>>>,
    listeners: Listeners,
    pending: RefCell<HashMap<String, PendingTaskLink>>,
}

impl TaskLinkBrowsers {
    /// The page has one of these.
    #[must_use]
    pub fn new(
        stores: Rc<dyn TaskBrowserStores>,
        pop_outs: Rc<dyn PopOutBrowsers>,
        timers: Rc<dyn Timers>,
        spawn: Rc<dyn Spawn>,
        failures: Rc<RendererFailures>,
    ) -> Rc<Self> {
        Rc::new(Self {
            stores,
            pop_outs,
            timers,
            spawn,
            failures,
            browsers: RefCell::default(),
            listeners: Listeners::default(),
            pending: RefCell::default(),
        })
    }

    fn take_pending(&self, task_id: &str) -> Option<String> {
        let pending = self.pending.borrow_mut().remove(task_id)?;
        self.timers.clear_timeout(pending.timer);
        Some(pending.url)
    }

    /// Adds the Browser pane of a task, and opens the link that waited for it.
    pub fn register(
        self: &Rc<Self>,
        task_id: &str,
        browser: Rc<dyn TerminalLinkBrowser>,
    ) -> Registration {
        let replaced = self
            .browsers
            .borrow_mut()
            .insert(task_id.to_owned(), Rc::clone(&browser));
        drop(replaced);
        self.listeners.call_live();
        if let Some(waiting) = self.take_pending(task_id) {
            browser.open(&waiting);
        }
        let (all, task_id) = (Rc::clone(self), task_id.to_owned());
        Registration::new(move || {
            let is_same = matches!(all.browsers.borrow().get(&task_id), Some(own) if Rc::ptr_eq(own, &browser));
            if is_same {
                all.browsers.borrow_mut().remove(&task_id);
                all.listeners.call_live();
            }
        })
    }

    /// The task's Browser pane in this window.
    #[must_use]
    pub fn browser_of(&self, task_id: Option<&str>) -> Option<Rc<dyn TerminalLinkBrowser>> {
        let task_id = task_id.filter(|task_id| !task_id.is_empty())?;
        self.browsers.borrow().get(task_id).cloned()
    }

    /// The project of a task whose Browser pane this window can bring up.
    fn reachable_project(&self, task_id: &str) -> Option<String> {
        let is_reachable = !self.stores.is_pop_out_window()
            && self.stores.is_browser_enabled()
            && self.stores.has_open_project();
        is_reachable.then(|| self.stores.running_session_project_id(task_id))?
    }

    /// Whether a link of this task can open in the Kangentic browser.
    #[must_use]
    pub fn is_available(&self, task_id: Option<&str>) -> bool {
        let task_id = task_id.filter(|task_id| !task_id.is_empty());
        self.browser_of(task_id).is_some()
            || task_id.is_some_and(|task_id| self.reachable_project(task_id).is_some())
    }

    /// Calls `listener` when a pane comes or goes. [`is_available`](Self::is_available) also changes with the
    /// stores, so a screen follows those too.
    pub fn subscribe(&self, listener: impl Fn() + 'static) -> Registration {
        self.listeners.add(listener)
    }

    /// Opens a link in the task's Browser pane. False when it has none, and the caller opens it elsewhere.
    ///
    /// With no pane yet, the task's window opens, and the link waits for the pane in it. `open_external` opens the
    /// default browser when none comes.
    #[must_use]
    pub fn open(
        self: &Rc<Self>,
        task_id: &str,
        url: &str,
        open_external: Rc<dyn Fn(&str)>,
    ) -> bool {
        if let Some(browser) = self.browser_of(Some(task_id)) {
            browser.open(url);
            return true;
        }
        let Some(project_id) = self.reachable_project(task_id) else {
            return false;
        };
        let pane = PopOutDescriptor::Browser(PopOutTaskParams {
            project_id: project_id.clone(),
            task_id: task_id.to_owned(),
        });
        if self.stores.is_popped_out(&pop_out_instance_key(&pane)) {
            let browser = PopOutLinkBrowser {
                browsers: Rc::clone(&self.pop_outs),
                spawn: Rc::clone(&self.spawn),
                failures: Rc::clone(&self.failures),
                project_id,
                owner_key: task_id.to_owned(),
                open_external,
            };
            browser.open(url);
            return true;
        }
        self.take_pending(task_id);
        let (all, waiting_task) = (Rc::clone(self), task_id.to_owned());
        let give_up = move || {
            if let Some(url) = all.take_pending(&waiting_task) {
                open_external(&url);
            }
        };
        let timer = self
            .timers
            .set_timeout(PENDING_TASK_LINK_MS, Box::new(give_up));
        let pending = PendingTaskLink {
            url: url.to_owned(),
            timer,
        };
        self.pending
            .borrow_mut()
            .insert(task_id.to_owned(), pending);
        self.stores.set_detail_task_id(task_id);
        true
    }
}
