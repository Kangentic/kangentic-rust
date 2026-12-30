//! The page of the main window as a [`Pane`], for the tools for developers.
//!
//! The page is the app's. It was there before this and stays after it, so everything that would close, hide or move a
//! pane does nothing here, and neither does what would load another page over the app.

use std::sync::Arc;

use kangentic_app_window::page;
use kangentic_browser_pane::{
    Answer, CdpEvents, Pane, PaneClient, PaneError, PaneState, Place, Rect, Reply, reply,
};
use kangentic_browser_pane_link::{MAIN_WINDOW, OwnPages};
use serde_json::Value;

use crate::pages::MAIN;

/// Gives the page of the main window and no other.
pub fn own_pages() -> OwnPages {
    Arc::new(|window, client| {
        if window != MAIN_WINDOW {
            return Reply::ready(Err(PaneError::BadWindow));
        }
        let Some(page) = page(MAIN) else {
            return Reply::ready(Err(PaneError::Closed));
        };
        page.follow(&client);
        let (to, answer) = reply();
        // A page that never opens drops this, and the answer is that it is closed.
        page.with(move |page| {
            let page: Arc<dyn Pane> = Arc::new(AppPage {
                page: Arc::clone(page),
                _client: client,
            });
            to.send(Ok(page));
        });
        answer
    })
}

/// Dropping it lets go of the page and leaves it as it is.
struct AppPage {
    page: Arc<dyn Pane>,
    /// It hears what the page does as long as this is here.
    _client: Arc<dyn PaneClient>,
}

/// What a pane can be told and the app's own page is not.
fn left_alone() -> Reply<()> {
    Reply::ready(Ok(()))
}

impl Pane for AppPage {
    fn state(&self) -> PaneState {
        self.page.state()
    }

    fn send(&self, session: Option<&str>, method: &str, params: Value) -> Answer {
        self.page.send(session, method, params)
    }

    fn events(&self, methods: &[&str]) -> Reply<CdpEvents> {
        self.page.events(methods)
    }

    fn place(&self, _: Rect) -> Reply<()> {
        left_alone()
    }

    fn cut(&self, _: Vec<Rect>) -> Reply<()> {
        left_alone()
    }

    fn show(&self) -> Reply<()> {
        left_alone()
    }

    fn hide(&self) -> Reply<()> {
        left_alone()
    }

    fn raise(&self) -> Reply<()> {
        left_alone()
    }

    fn focus(&self) -> Reply<()> {
        left_alone()
    }

    fn move_to(&self, _: Place) -> Reply<()> {
        left_alone()
    }

    fn window_moved(&self) -> Reply<()> {
        left_alone()
    }

    fn close(&self) -> Reply<()> {
        left_alone()
    }

    fn navigate(&self, _: &str) -> Reply<()> {
        left_alone()
    }

    fn reload(&self) -> Reply<()> {
        left_alone()
    }

    fn stop(&self) -> Reply<()> {
        left_alone()
    }

    fn go_back(&self) -> Reply<()> {
        left_alone()
    }

    fn go_forward(&self) -> Reply<()> {
        left_alone()
    }

    fn set_zoom(&self, _: f64) -> Reply<()> {
        left_alone()
    }

    fn set_muted(&self, _: bool) -> Reply<()> {
        left_alone()
    }

    fn set_user_agent(&self, _: &str) -> Reply<()> {
        left_alone()
    }
}
