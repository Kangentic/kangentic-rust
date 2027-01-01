//! The core of this computer, as `HostRouter` drives it.

use std::sync::{Arc, OnceLock, Weak};

use kangentic_remote_hosts::hosting::host_router::RoutedCore;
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

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use kangentic_agent_common::Platform;
    use kangentic_config::platform::{AppNapActivity, AppNapCalls, AppNapToken, NativeCallError};
    use kangentic_remote_link::link::PortListener;
    use kangentic_remote_link::protocol::messages::PortMessage;
    use serde_json::json;

    use super::*;
    use crate::core::tests::parts_with;
    use crate::entry::tests::{Programs, spawn_params};

    /// Counts how often App Nap was held off.
    #[derive(Clone, Default)]
    struct Held(Arc<AtomicUsize>);

    impl AppNapCalls for Held {
        fn begin(&self) -> Result<Box<dyn AppNapToken>, NativeCallError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(self.clone()))
        }
    }

    impl AppNapToken for Held {
        fn end(self: Box<Self>) -> Result<(), NativeCallError> {
            Ok(())
        }
    }

    /// Says only whether somebody listens to it.
    #[derive(Default)]
    struct Port(AtomicBool);

    impl RendererPort for Port {
        fn post_message(&self, _message: PortMessage) {}

        fn listen(&self, _listener: PortListener) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    /// The core does what it is told in order, so it has done all of it once this is answered.
    async fn pong(local: &LocalCore) {
        let answer = local.handle_request("ping", json!({})).await;
        assert_eq!(answer.unwrap(), Some("pong".into()));
    }

    #[tokio::test]
    async fn the_router_reaches_the_core_of_this_computer_for_each_thing_it_asks() {
        let held = Held::default();
        let calls = held.clone();
        let core = PtyHostCore::start(move || {
            let programs = Programs {
                flooded: Arc::default(),
            };
            let mut parts = parts_with(Arc::new(|_| {}), None, Box::new(programs));
            parts.deps.platform = Platform::MacOs;
            parts.create_app_nap = Some(Box::new(move |reporter, on_state_change| {
                AppNapActivity::new(Some(Box::new(calls)), reporter, Some(on_state_change))
            }));
            parts
        })
        .unwrap();
        let local = LocalCore {
            core,
            screens: Arc::default(),
        };

        let port = Arc::new(Port::default());
        local.attach_renderer_port(1, &(Arc::clone(&port) as Arc<dyn RendererPort>));
        local.note_remote_activity("far-session", "no such word");
        pong(&local).await;
        assert!(port.0.load(Ordering::SeqCst));
        assert_eq!(held.0.load(Ordering::SeqCst), 0);

        // A session on an SSH host that works keeps this computer awake too.
        local.note_remote_activity("far-session", "thinking");
        pong(&local).await;
        assert_eq!(held.0.load(Ordering::SeqCst), 1);

        assert_eq!(local.live_child_count(), 0);
        let started = local.handle_request("spawn", spawn_params("echo")).await;
        assert_eq!(started.unwrap().unwrap()["ok"], true);
        assert_eq!(local.live_child_count(), 1);
    }
}
