//! The core of this computer, as `HostRouter` drives it.

use std::sync::Arc;

use kangentic_remote_hosts::host_router::RoutedCore;
use kangentic_remote_link::Later;
use kangentic_remote_link::helper::helper_server::PtyCore as _;
use kangentic_remote_link::link::RendererPort;
use kangentic_remote_link::link::remote_link::Answer;
use kangentic_remote_link::protocol::messages::PtyCommand;
use kangentic_shared_types::ActivityState;
use serde_json::Value;

use crate::core::handle::PtyHostCore;

pub(super) struct LocalCore(pub PtyHostCore);

impl RoutedCore for LocalCore {
    fn handle_command(&self, command: &PtyCommand) {
        self.0.handle_command(command.clone());
    }

    fn handle_request(&self, method: &str, params: Value) -> Later<Answer> {
        self.0.handle_request(method, params)
    }

    fn attach_renderer_port(&self, renderer_id: u64, port: &Arc<dyn RendererPort>) {
        self.0.attach_renderer_port(renderer_id, Arc::clone(port));
    }

    fn note_remote_activity(&self, session_id: &str, activity: &str) {
        if let Ok(activity) = serde_json::from_value::<ActivityState>(activity.into()) {
            self.0.note_remote_activity(session_id, activity);
        }
    }

    fn note_remote_session_ended(&self, session_id: &str) {
        self.0.note_remote_session_ended(session_id);
    }

    fn live_child_count(&self) -> usize {
        self.0.live_child_count()
    }
}
