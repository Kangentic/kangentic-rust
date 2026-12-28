//! Which terminals draw with WebGL, which is many times faster than the page's own text, and how one gets it
//! back after the graphics card dropped it.
//!
//! The browser engine refuses new WebGL for a while after two losses, so an attachment tries again on a
//! schedule that outlasts that, and never stops. The engine also allows a page only so many at a time and drops
//! the oldest without a word, so at most [`WEBGL_ATTACH_BUDGET`] terminals have one. The rest are suspended,
//! and [`WebglAttachments::apply_plan`] gives it to the ones used last.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::GpuGraphicsStatus;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_board::terminal_grid_registry::TerminalTrace;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::page::{TimerId, Timers};
use crate::registration::{Listeners, Registration};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TerminalRendererType {
    Webgl,
    Dom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalRendererStatus {
    pub renderer: TerminalRendererType,
    pub context_loss_count: u32,
    /// How many tries in a row have failed.
    pub failed_attempts: usize,
    pub retry_armed: bool,
    /// Whether it goes without WebGL because others have it. That is no failure.
    pub suspended_by_budget: bool,
}

const NOT_ATTACHED: TerminalRendererStatus = TerminalRendererStatus {
    renderer: TerminalRendererType::Dom,
    context_loss_count: 0,
    failed_attempts: 0,
    retry_armed: false,
    suspended_by_budget: false,
};

/// How long to wait after each failure. The last one repeats for good.
pub const DEFAULT_RETRY_DELAYS_MS: [f64; 6] =
    [2_000.0, 10_000.0, 30_000.0, 30_000.0, 60_000.0, 120_000.0];

/// The most terminals with WebGL at a time, half of what the browser engine allows a page.
pub const WEBGL_ATTACH_BUDGET: usize = 8;

/// A terminal's WebGL renderer.
pub trait WebglAddon {
    /// Forgets the characters it has drawn, after a font change.
    fn clear_texture_atlas(&self);
    fn dispose(&self);
}

/// Makes a WebGL renderer and puts it into the terminal. It calls its argument when it loses the graphics
/// card. `None` when either step failed, with nothing left behind.
pub type CreateWebglAddon = Box<dyn Fn(Box<dyn Fn()>) -> Option<Rc<dyn WebglAddon>>>;

pub struct AttachWebglOptions {
    pub create_addon: CreateWebglAddon,
    /// [`DEFAULT_RETRY_DELAYS_MS`] in the app, and also when this is empty.
    pub retry_delays_ms: Vec<f64>,
    /// [`WEBGL_ATTACH_BUDGET`] in the app.
    pub attach_budget: usize,
    /// Hears of every change of renderer. The page's text has wider cells than WebGL's.
    pub on_renderer_change: Option<Box<dyn Fn(TerminalRendererType)>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AcquisitionFailure {
    ContextLoss,
    ReInitFailed,
    Unavailable,
}

impl AcquisitionFailure {
    const fn code(self) -> &'static str {
        match self {
            Self::ContextLoss => "context-loss",
            Self::ReInitFailed => "re-init-failed",
            Self::Unavailable => "unavailable",
        }
    }
}

struct GraphicsSupport {
    is_webgl_unavailable: bool,
    webgl_feature_status: String,
}

struct Page {
    timers: Rc<dyn Timers>,
    trace: Rc<TerminalTrace>,
    failures: Rc<RendererFailures>,
    graphics: RefCell<GraphicsSupport>,
    statuses: RefCell<IndexMap<String, Rc<RefCell<TerminalRendererStatus>>>>,
    attachments: RefCell<IndexMap<String, Rc<Attachment>>>,
    reserved: RefCell<IndexSet<String>>,
    listeners: Listeners,
}

impl Page {
    fn is_webgl_unavailable(&self) -> bool {
        self.graphics.borrow().is_webgl_unavailable
    }

    fn count_live(&self) -> usize {
        let statuses = self.statuses.borrow();
        let live = statuses
            .values()
            .filter(|status| status.borrow().renderer == TerminalRendererType::Webgl);
        self.reserved.borrow().len() + live.count()
    }
}

/// The WebGL renderers of one page. A clone is the same page.
#[derive(Clone)]
pub struct WebglAttachments(Rc<Page>);

impl WebglAttachments {
    #[must_use]
    pub fn new(
        timers: Rc<dyn Timers>,
        trace: Rc<TerminalTrace>,
        failures: Rc<RendererFailures>,
    ) -> Self {
        let graphics = GraphicsSupport {
            is_webgl_unavailable: false,
            webgl_feature_status: "unknown".to_owned(),
        };
        Self(Rc::new(Page {
            timers,
            trace,
            failures,
            graphics: RefCell::new(graphics),
            statuses: RefCell::default(),
            attachments: RefCell::default(),
            reserved: RefCell::default(),
            listeners: Listeners::default(),
        }))
    }

    /// Takes in what the main process knows of the graphics card. Without a usable one no terminal ever tries.
    pub fn set_graphics_support(&self, status: &GpuGraphicsStatus) {
        self.0.graphics.replace(GraphicsSupport {
            is_webgl_unavailable: status.software_rendering || !status.webgl_available,
            webgl_feature_status: status.webgl_feature_status.clone(),
        });
    }

    /// Counts a WebGL drawing that is no terminal, the Knowledge Graph's, against the budget until the answer
    /// is dropped.
    pub fn reserve_context(&self, key: &str) -> Registration {
        self.0.reserved.borrow_mut().insert(key.to_owned());
        self.0.listeners.call_all();
        let (page, key) = (Rc::clone(&self.0), key.to_owned());
        Registration::new(move || {
            let was_reserved = page.reserved.borrow_mut().shift_remove(&key);
            if was_reserved {
                page.listeners.call_all();
            }
        })
    }

    #[must_use]
    pub fn reservation_count(&self) -> usize {
        self.0.reserved.borrow().len()
    }

    /// Calls `listener` when the plan has to be made again.
    pub fn on_changed(&self, listener: impl Fn() + 'static) -> Registration {
        self.0.listeners.add(listener)
    }

    /// Takes WebGL from some terminals and then gives it to others.
    pub fn apply_plan<'a>(
        &self,
        attach_keys: impl IntoIterator<Item = &'a str>,
        suspend_keys: impl IntoIterator<Item = &'a str>,
    ) {
        for key in suspend_keys {
            if let Some(attachment) = self.attachment(key) {
                attachment.suspend();
            }
        }
        for key in attach_keys {
            if let Some(attachment) = self.attachment(key) {
                attachment.resume();
            }
        }
    }

    /// Says that a terminal's font changed.
    pub fn font_changed(&self, key: &str) {
        let addon = self
            .attachment(key)
            .and_then(|attachment| attachment.current_addon());
        if let Some(addon) = addon {
            addon.clear_texture_atlas();
        }
    }

    fn attachment(&self, key: &str) -> Option<Rc<Attachment>> {
        self.0.attachments.borrow().get(key).cloned()
    }

    /// Gives a terminal WebGL when there is room, until the answer is dropped.
    ///
    /// As in the original, dropping the answer forgets the key even when a second terminal has it by then.
    pub fn attach(&self, key: &str, options: AttachWebglOptions) -> Registration {
        let page = Rc::clone(&self.0);
        let status = Rc::new(RefCell::new(NOT_ATTACHED));
        page.statuses
            .borrow_mut()
            .insert(key.to_owned(), Rc::clone(&status));
        let key = key.to_owned();
        if page.is_webgl_unavailable() {
            if let Some(on_change) = &options.on_renderer_change {
                on_change(TerminalRendererType::Dom);
            }
            return Registration::new(move || {
                page.statuses.borrow_mut().shift_remove(&key);
            });
        }

        let attachment = Rc::new_cyclic(|this: &Weak<Attachment>| Attachment {
            this: this.clone(),
            page: Rc::clone(&page),
            key: key.clone(),
            options,
            status,
            current: RefCell::default(),
            last_attempt: Cell::new(0),
            retry_timer: Cell::new(None),
            is_disposed: Cell::new(false),
            is_suspended: Cell::new(false),
        });
        if page.count_live() >= attachment.options.attach_budget {
            attachment.is_suspended.set(true);
            attachment.status.borrow_mut().suspended_by_budget = true;
        } else if !attachment.try_attach() {
            attachment.record_failure_and_arm(AcquisitionFailure::Unavailable);
        }
        page.attachments
            .borrow_mut()
            .insert(key.clone(), Rc::clone(&attachment));
        page.listeners.call_all();
        Registration::new(move || {
            attachment.is_disposed.set(true);
            attachment.clear_retry_timer();
            attachment.dispose_current();
            let removed = page.attachments.borrow_mut().shift_remove(&key);
            drop(removed);
            page.statuses.borrow_mut().shift_remove(&key);
            page.listeners.call_all();
        })
    }

    /// Every terminal's renderer, for the inspection tools.
    #[must_use]
    pub fn report(&self) -> IndexMap<String, TerminalRendererStatus> {
        let statuses = self.0.statuses.borrow();
        statuses
            .iter()
            .map(|(key, status)| (key.clone(), status.borrow().clone()))
            .collect()
    }
}

struct Attachment {
    this: Weak<Self>,
    page: Rc<Page>,
    key: String,
    options: AttachWebglOptions,
    status: Rc<RefCell<TerminalRendererStatus>>,
    /// The renderer in the terminal, with the number of the attempt that made it.
    current: RefCell<Option<(u64, Rc<dyn WebglAddon>)>>,
    last_attempt: Cell<u64>,
    retry_timer: Cell<Option<TimerId>>,
    is_disposed: Cell<bool>,
    is_suspended: Cell<bool>,
}

impl Attachment {
    fn retry_delays_ms(&self) -> &[f64] {
        match self.options.retry_delays_ms.as_slice() {
            [] => &DEFAULT_RETRY_DELAYS_MS,
            delays => delays,
        }
    }

    fn delay_ms(&self, failures: usize) -> f64 {
        let delays = self.retry_delays_ms();
        let index = failures.min(delays.len()).saturating_sub(1);
        delays.get(index).copied().unwrap_or_default()
    }

    fn current_addon(&self) -> Option<Rc<dyn WebglAddon>> {
        self.current
            .borrow()
            .as_ref()
            .map(|(_, addon)| Rc::clone(addon))
    }

    fn dispose_current(&self) {
        let current = self.current.take();
        if let Some((_, addon)) = current {
            addon.dispose();
        }
    }

    fn flip_renderer(&self, renderer: TerminalRendererType) {
        let before = std::mem::replace(&mut self.status.borrow_mut().renderer, renderer);
        if before != renderer
            && let Some(on_change) = &self.options.on_renderer_change
        {
            on_change(renderer);
        }
    }

    fn trace(&self, event: &str, detail: serde_json::Value) {
        self.page
            .trace
            .trace_with(Some(&self.key), event, || detail);
    }

    fn clear_retry_timer(&self) {
        if let Some(timer) = self.retry_timer.take() {
            self.page.timers.clear_timeout(timer);
        }
        self.status.borrow_mut().retry_armed = false;
    }

    fn arm_retry_timer(&self, delay_ms: f64) {
        self.clear_retry_timer();
        let this = self.this.clone();
        let retry = move || {
            if let Some(attachment) = this.upgrade() {
                attachment.retry();
            }
        };
        let timer = self.page.timers.set_timeout(delay_ms, Box::new(retry));
        self.retry_timer.set(Some(timer));
        self.status.borrow_mut().retry_armed = true;
    }

    fn try_attach(&self) -> bool {
        let addon = if self.page.is_webgl_unavailable() {
            None
        } else {
            let attempt = self.last_attempt.get() + 1;
            self.last_attempt.set(attempt);
            let this = self.this.clone();
            let on_context_loss = move || {
                if let Some(attachment) = this.upgrade() {
                    attachment.context_lost(attempt);
                }
            };
            let addon = (self.options.create_addon)(Box::new(on_context_loss));
            addon.map(|addon| (attempt, addon))
        };
        if addon.is_none() {
            self.flip_renderer(TerminalRendererType::Dom);
            return false;
        }
        *self.current.borrow_mut() = addon;
        self.flip_renderer(TerminalRendererType::Webgl);
        self.status.borrow_mut().failed_attempts = 0;
        true
    }

    fn record_failure_and_arm(&self, failure: AcquisitionFailure) {
        if self.page.is_webgl_unavailable() {
            self.clear_retry_timer();
            return;
        }
        let (failures, context_losses) = {
            let mut status = self.status.borrow_mut();
            status.failed_attempts += 1;
            (status.failed_attempts, status.context_loss_count)
        };
        let delay_ms = self.delay_ms(failures);
        let scheduled = self.retry_delays_ms().len();
        let key = &self.key;
        if failures <= scheduled {
            let what = match failure {
                AcquisitionFailure::ContextLoss => format!("WebGL context lost ({context_losses})"),
                AcquisitionFailure::ReInitFailed => "WebGL re-init failed".to_owned(),
                AcquisitionFailure::Unavailable => "WebGL unavailable".to_owned(),
            };
            tracing::warn!("[terminal-webgl] {what} for {key}; retrying in {delay_ms}ms");
        } else if failures == scheduled + 1 {
            tracing::warn!(
                "[terminal-webgl] WebGL still unavailable for {key}; retrying every {delay_ms}ms"
            );
            self.report_fallback(failure, context_losses);
        }
        self.arm_retry_timer(delay_ms);
    }

    fn report_fallback(&self, failure: AcquisitionFailure, context_losses: u32) {
        let fallback = CaughtError {
            name: Some("WebglFallbackError".to_owned()),
            message: "A terminal fell back to the DOM renderer".to_owned(),
            code: None,
            errno: None,
            syscall: None,
            stack: None,
        };
        let facts = IndexMap::from([
            ("failure".to_owned(), failure.code().into()),
            ("contextLosses".to_owned(), context_losses.into()),
            (
                "featureStatus".to_owned(),
                self.page
                    .graphics
                    .borrow()
                    .webgl_feature_status
                    .clone()
                    .into(),
            ),
        ]);
        let contexts = IndexMap::from([("webgl".to_owned(), facts)]);
        self.page.failures.report_renderer_failure(
            "terminal",
            "webgl_fallback",
            &fallback,
            contexts,
        );
    }

    fn retry(&self) {
        self.retry_timer.set(None);
        self.status.borrow_mut().retry_armed = false;
        if self.is_disposed.get() || self.is_suspended.get() {
            return;
        }
        if self.page.count_live() >= self.options.attach_budget {
            // With nobody to make a plan it would stay without WebGL for good.
            if self.page.listeners.is_empty() {
                self.arm_retry_timer(self.delay_ms(usize::MAX));
                return;
            }
            self.is_suspended.set(true);
            self.status.borrow_mut().suspended_by_budget = true;
            self.trace(
                "webgl-suspend",
                json!({ "reason": "budget", "from": "retry" }),
            );
            self.page.listeners.call_all();
            return;
        }
        let attempt = self.status.borrow().failed_attempts + 1;
        let attached = self.try_attach();
        self.trace(
            "webgl-retry",
            json!({ "attempt": attempt, "attached": attached }),
        );
        if attached {
            tracing::warn!("[terminal-webgl] WebGL renderer recovered for {}", self.key);
            return;
        }
        self.record_failure_and_arm(AcquisitionFailure::ReInitFailed);
    }

    fn context_lost(&self, attempt: u64) {
        let is_current = self
            .current
            .borrow()
            .as_ref()
            .is_some_and(|(current, _)| *current == attempt);
        if self.is_disposed.get() || self.is_suspended.get() || !is_current {
            return;
        }
        self.dispose_current();
        self.flip_renderer(TerminalRendererType::Dom);
        self.status.borrow_mut().context_loss_count += 1;
        self.record_failure_and_arm(AcquisitionFailure::ContextLoss);
    }

    fn suspend(&self) {
        if self.is_disposed.get() || self.is_suspended.replace(true) {
            return;
        }
        self.clear_retry_timer();
        self.dispose_current();
        self.flip_renderer(TerminalRendererType::Dom);
        self.status.borrow_mut().suspended_by_budget = true;
        self.trace("webgl-suspend", json!({ "reason": "budget" }));
    }

    fn resume(&self) {
        if self.is_disposed.get() || !self.is_suspended.replace(false) {
            return;
        }
        self.status.borrow_mut().suspended_by_budget = false;
        let attached = self.try_attach();
        self.trace("webgl-resume", json!({ "attached": attached }));
        if !attached {
            self.record_failure_and_arm(AcquisitionFailure::Unavailable);
        }
    }
}
