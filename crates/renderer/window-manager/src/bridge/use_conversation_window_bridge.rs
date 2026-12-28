//! Opens the window of the conversation that the session store names.
//!
//! The name says "show this one now". Taking it back closes nothing: a project switch does that, and the window
//! comes back with the layout of its project.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::use_hook;
use kangentic_artifact_viewer::bridge::messages::analytics::TrackFeatureUsed;
use kangentic_ui_hooks::reactive::{use_effect_with, use_store};

use crate::app::WindowsApp;
use crate::store::types::WindowContentKind;
use crate::store::window_store::OpenWindow;

/// What [`use_conversation_window_bridge`] does, and the window it opened last.
pub struct ConversationWindowBridge {
    app: WindowsApp,
    window_id: RefCell<Option<String>>,
}

impl ConversationWindowBridge {
    #[must_use]
    pub fn new(app: WindowsApp) -> Rc<Self> {
        Rc::new(Self {
            app,
            window_id: RefCell::default(),
        })
    }

    /// The session store names a conversation, maybe the same one again, or none.
    pub fn conversation_named(&self, session_id: Option<&str>) {
        let Some(session_id) = session_id else {
            self.window_id.replace(None);
            return;
        };
        let app = &self.app;
        // The main process counts it once a day.
        drop(app.ask(TrackFeatureUsed {
            feature: "conversation_viewer".to_owned(),
        }));
        let tab = app.sessions.get().conversation_tab.clone();
        let id = app.layers.board.open_window(OpenWindow {
            kind: Some(WindowContentKind::Conversation),
            anchor: session_id.to_owned(),
            session_id: Some(session_id.to_owned()),
            title: "Conversation".to_owned(),
            conversation_tab: tab.as_deref().cloned(),
            ..OpenWindow::default()
        });
        self.window_id.replace(Some(id));
        if tab.is_some() {
            app.sessions.set(|state| state.conversation_tab = None);
        }
    }

    /// Takes the name back once the window is closed.
    pub fn windows_changed(&self, session_id: Option<&str>) {
        let id = self.window_id.borrow().clone();
        let (Some(_), Some(id)) = (session_id, id) else {
            return;
        };
        if self.app.layers.board.get().window(&id).is_none() {
            self.window_id.replace(None);
            self.app.host.clear_conversation();
        }
    }
}

pub fn use_conversation_window_bridge(app: &WindowsApp) {
    let bridge = use_hook(|| ConversationWindowBridge::new(app.clone()));
    let session_id = use_store(&app.sessions, |state| state.conversation_session_id.clone());
    // Each request has a number of its own, so asking for the one that is open brings it to the front.
    let request_id = use_store(&app.sessions, |state| state.conversation_request_id);
    let windows = use_store(app.layers.board.store(), |state| state.windows.clone());
    let named = Rc::clone(&bridge);
    use_effect_with((session_id.clone(), request_id), move |(session_id, _)| {
        named.conversation_named(session_id.as_deref());
        None
    });
    use_effect_with((windows, session_id), move |(_, session_id)| {
        bridge.windows_changed(session_id.as_deref());
        None
    });
}
