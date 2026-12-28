//! The core of this computer, as `HostRouter` drives it.

use std::sync::{Arc, OnceLock, Weak};

use kangentic_remote_hosts::host_router::RoutedCore;
use kangentic_remote_link::Later;
use kangentic_remote_link::helper::helper_server::PtyCore as _;
use kangentic_remote_link::link::RendererPort;
use kangentic_remote_link::link::remote_link::Answer;
use kangentic_remote_link::protocol::messages::PtyCommand;
use kangentic_shared_types::ActivityState;
use serde_json::Value;

use super::remote_screens::RemoteScreens;
use crate::core::handle::PtyHostCore;

pub(super) struct LocalCore {
    pub core: PtyHostCore,
    /// What shows the hosts' terminals. It is made from the router, which has this.
    pub screens: Arc<OnceLock<Weak<RemoteScreens>>>,
}

impl RoutedCore for LocalCore {
    fn handle_command(&self, command: &PtyCommand) {
        self.core.handle_command(command.clone());
    }

    fn handle_request(&self, method: &str, params: Value) -> Later<Answer> {
        self.core.handle_request(method, params)
    }

    fn attach_renderer_port(&self, renderer_id: u64, port: &Arc<dyn RendererPort>) {
        self.core
            .attach_renderer_port(renderer_id, Arc::clone(port));
    }

    fn note_remote_activity(&self, session_id: &str, activity: &str) {
        if let Ok(activity) = serde_json::from_value::<ActivityState>(activity.into()) {
            self.core.note_remote_activity(session_id, activity);
        }
    }

    fn note_remote_session_ended(&self, session_id: &str) {
        self.core.note_remote_session_ended(session_id);
        if let Some(screens) = self.screens.get().and_then(Weak::upgrade) {
            screens.session_ended(session_id);
        }
    }

    fn live_child_count(&self) -> usize {
        self.core.live_child_count()
    }
}
