//! The line of the terminals to their sessions.
//!
//! No session runs yet, so it has no port: what is typed waits, and a scrollback is asked of the core. Who starts
//! the agents gives [`PtyPortClient::attach`] a port of the core, in place of [`NoPort`].

use std::cell::OnceCell;
use std::rc::Rc;

use kangentic_artifact_viewer::bridge::messages::sessions::GetScrollback;
use kangentic_artifact_viewer::bridge::pty_port::{PtyPort, PtyPortClient};
use kangentic_shared_domain::pty::ToPtyHostPortMessage;
use kangentic_ui_app::terminal_page::SessionLine;
use kangentic_ui_helpers_board::page::Spawn;
use kangentic_ui_kit::link::Core;

/// There is none.
enum NoPort {}

impl PtyPort for NoPort {
    fn send(&self, _: &ToPtyHostPortMessage) {
        match *self {}
    }

    fn close(&self) {
        match *self {}
    }
}

/// The page has one, for as long as it is there.
pub fn session_line(core: Core, spawn: Rc<dyn Spawn>) -> Rc<dyn SessionLine> {
    // The answer goes to the line that asked, so the line holds itself.
    let line: Rc<OnceCell<PtyPortClient<NoPort>>> = Rc::default();
    let asks = Rc::clone(&line);
    let client = PtyPortClient::new(
        move |session_id: &str, request_id| {
            let (core, asks) = (core.clone(), Rc::clone(&asks));
            let session_id = session_id.to_owned();
            spawn.spawn(Box::pin(async move {
                let message = GetScrollback {
                    session_id,
                    request_id,
                };
                let reply = core.request(&message).await;
                if let Some(client) = asks.get() {
                    client.app_answered(request_id, reply.map_err(|failure| failure.message));
                }
            }));
        },
        |told| tracing::warn!("{told}"),
    );
    Rc::new(line.get_or_init(|| client).clone())
}
