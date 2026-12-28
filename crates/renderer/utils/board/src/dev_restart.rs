//! The restart of a development build, for a long run to keep up with changes.
//!
//! The development script builds the main process again when its sources change, and tells the window when
//! the result is not the one that runs. The window then shows a toast with a Restart button. A restart
//! pauses every agent, so it is always a person's press. Only a development build connects any of this.

use std::cell::RefCell;
use std::fmt;
use std::rc::{Rc, Weak};

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::activity_engine::is_active;
use kangentic_shared_types::{ActivityState, Session, SessionStatus};
use serde_json::Value;

use crate::open::{
    IpcFailureToastFields, PersistentToastInput, ToastAction, ToastActionIcon, ToastVariant, Toasts,
};
use crate::page::Spawn;
use crate::registration::Registration;

/// The script's message with the stale bundles, as `{ bundles: [...] }`.
pub const MAIN_STALE_EVENT: &str = "kangentic:main-stale";
/// Asks the script for them. A window sends it once it listens.
pub const MAIN_STALE_QUERY_EVENT: &str = "kangentic:main-stale-query";

/// What a restart needs from the window.
pub trait DevRestartHost: Toasts + Spawn {
    /// Asks main to restart the app.
    fn restart(&self) -> LocalBoxFuture<'static, Result<(), CaughtError>>;
}

type Requester = Rc<dyn Fn()>;

#[derive(Default)]
struct State {
    /// The toast on the screen.
    toast_id: Option<String>,
    /// The list the user closed the toast on. The same list does not bring it back.
    dismissed_for: Option<String>,
    /// Asks before a restart while an agent works. Only the main window has one, so it also says which
    /// window shows the toast.
    requester: Option<Requester>,
    /// The script's last answer.
    latest_stale_bundles: Vec<String>,
}

/// The restart of this window's app. A clone is the same one.
pub struct DevRestart<Host>(Rc<Inner<Host>>);

struct Inner<Host> {
    host: Rc<Host>,
    failure_fields: IpcFailureToastFields,
    state: RefCell<State>,
}

impl<Host> Clone for DevRestart<Host> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<Host> fmt::Debug for DevRestart<Host> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("DevRestart")
    }
}

/// The names in the script's message. Anything else in it is left out.
fn stale_bundles_of(data: &Value) -> Vec<String> {
    let bundles = data.get("bundles").and_then(Value::as_array);
    let names = bundles.into_iter().flatten().filter_map(Value::as_str);
    names.map(str::to_owned).collect()
}

/// How many agents are in the middle of a turn, which a restart interrupts.
#[must_use]
pub fn count_working_agents(
    sessions: &[Session],
    activity_of: impl Fn(&str) -> Option<ActivityState>,
) -> usize {
    let is_working = |session: &&Session| {
        session.status == SessionStatus::Running && is_active(activity_of(&session.id))
    };
    sessions.iter().filter(is_working).count()
}

impl<Host: DevRestartHost + 'static> DevRestart<Host> {
    #[must_use]
    pub fn new(host: Rc<Host>, failure_fields: IpcFailureToastFields) -> Self {
        Self(Rc::new(Inner {
            host,
            failure_fields,
            state: RefCell::default(),
        }))
    }

    /// Takes the script's message. Only the main window shows it.
    pub fn take_main_stale(&self, data: &Value) {
        let stale_bundles = stale_bundles_of(data);
        let has_requester = {
            let mut state = self.0.state.borrow_mut();
            state.latest_stale_bundles.clone_from(&stale_bundles);
            state.requester.is_some()
        };
        if has_requester {
            self.report_main_stale(&stale_bundles);
        }
    }

    /// Restarts now, and says so when main could not.
    pub async fn perform_dev_restart(&self) {
        if let Err(error) = self.0.host.restart().await {
            let title = t!("Couldn't restart Kangentic");
            let fields = (self.0.failure_fields)(&error);
            self.0.host.add_toast(fields.into_toast(title));
        }
    }

    /// What the toast and the shortcut call. It asks first when the main window is up.
    pub fn request_dev_restart(&self) {
        let requester = self.0.state.borrow().requester.clone();
        if let Some(requester) = requester {
            requester();
        } else {
            let restart = self.clone();
            let work = async move { restart.perform_dev_restart().await };
            self.0.host.spawn(work.boxed_local());
        }
    }

    /// Sets what asks before a restart, and shows the script's last answer. Dropping the registration
    /// takes it away, unless another one is set by then.
    pub fn set_dev_restart_requester(&self, requester: impl Fn() + 'static) -> Registration {
        let requester: Requester = Rc::new(requester);
        let latest = {
            let mut state = self.0.state.borrow_mut();
            state.requester = Some(Rc::clone(&requester));
            state.latest_stale_bundles.clone()
        };
        self.report_main_stale(&latest);
        let inner = Rc::downgrade(&self.0);
        Registration::new(move || {
            let Some(inner) = inner.upgrade() else { return };
            let mut state = inner.state.borrow_mut();
            let current = state.requester.as_ref();
            if current.is_some_and(|current| Rc::ptr_eq(current, &requester)) {
                state.requester = None;
            }
        })
    }

    /// Shows the toast for a list of stale bundles, and takes it down for an empty one: the app restarted,
    /// or the change went back.
    pub fn report_main_stale(&self, stale_bundles: &[String]) {
        let host = &self.0.host;
        if stale_bundles.is_empty() {
            let shown = {
                let mut state = self.0.state.borrow_mut();
                state.dismissed_for = None;
                state.toast_id.take()
            };
            if let Some(shown) = shown {
                host.dismiss_toast(&shown);
            }
            return;
        }
        let mut names = stale_bundles.to_vec();
        names.sort_unstable();
        let signature = names.join("\n");
        let (shown, was_dismissed) = {
            let state = self.0.state.borrow();
            let was_dismissed = state.dismissed_for.as_ref() == Some(&signature);
            (state.toast_id.clone(), was_dismissed)
        };
        if was_dismissed || shown.is_some_and(|shown| host.is_toast_shown(&shown)) {
            return;
        }
        // The toast holds these for as long as it shows, so they do not keep the window's state alive.
        let (on_click, on_dismiss) = (Rc::downgrade(&self.0), Rc::downgrade(&self.0));
        let toast_id = host.add_persistent_toast(PersistentToastInput {
            title: t!("Main process changed"),
            message: t!("Agents pause during a restart and resume after."),
            variant: ToastVariant::Info,
            action: Some(ToastAction {
                label: t!("Restart", context: "Action"),
                icon: Some(ToastActionIcon::Update),
                on_click: Rc::new(move || {
                    if let Some(inner) = Weak::upgrade(&on_click) {
                        Self(inner).request_dev_restart();
                    }
                }),
            }),
            on_dismiss: Some(Rc::new(move || {
                if let Some(inner) = Weak::upgrade(&on_dismiss) {
                    let mut state = inner.state.borrow_mut();
                    state.toast_id = None;
                    state.dismissed_for = Some(signature.clone());
                }
            })),
        });
        self.0.state.borrow_mut().toast_id = Some(toast_id);
    }
}
