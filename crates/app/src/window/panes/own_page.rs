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

use crate::window::pages::MAIN;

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

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use kangentic_browser_pane::{PaneEvent, Tint, WindowHandle, cdp_events};

    use super::*;

    /// Writes down what reaches it.
    #[derive(Default)]
    struct Told(Mutex<Vec<&'static str>>);

    impl Told {
        fn note(&self, what: &'static str) {
            self.0.lock().unwrap().push(what);
        }
    }

    macro_rules! notes {
        ($($name:ident($($argument:ty),*);)*) => {
            $(fn $name(&self, $(_: $argument),*) -> Reply<()> {
                self.note(stringify!($name));
                Reply::ready(Ok(()))
            })*
        };
    }

    impl Pane for Told {
        notes! {
            place(Rect); cut(Vec<Rect>); show(); hide(); raise(); focus(); move_to(Place); window_moved(); close();
            navigate(&str); reload(); stop(); go_back(); go_forward(); set_zoom(f64); set_muted(bool);
            set_user_agent(&str); rest(bool); tab_into(bool); take_input(bool); tint(Tint);
        }
        fn state(&self) -> PaneState {
            self.note("state");
            PaneState::default()
        }
        fn send(&self, _: Option<&str>, _: &str, _: Value) -> Answer {
            self.note("send");
            Answer::from_text(Reply::ready(Ok("{}".to_owned())))
        }
        fn events(&self, _: &[&str]) -> Reply<CdpEvents> {
            self.note("events");
            Reply::ready(Ok(cdp_events(|| {}).1))
        }
    }

    struct Deaf;

    impl PaneClient for Deaf {
        fn event(&self, _: PaneEvent) {}
    }

    #[test]
    fn the_tools_read_and_drive_the_app_s_page_and_never_move_or_close_it() {
        let told = Arc::new(Told::default());
        let page = AppPage {
            page: Arc::<Told>::clone(&told),
            _client: Arc::new(Deaf),
        };
        let bounds = Rect::new(0, 0, 10, 10);
        drop([
            page.place(bounds),
            page.cut(vec![bounds]),
            page.show(),
            page.hide(),
            page.raise(),
            page.focus(),
            page.move_to(Place {
                window: WindowHandle(1),
                bounds,
                is_shown: false,
            }),
            page.window_moved(),
            page.navigate("https://example.com/"),
            page.reload(),
            page.stop(),
            page.go_back(),
            page.go_forward(),
            page.set_zoom(2.0),
            page.set_muted(true),
            page.set_user_agent("other"),
            page.rest(true),
            page.tab_into(false),
            page.take_input(false),
            page.tint(Tint {
                color: [0; 3],
                opacity: 1.0,
                fade: Duration::ZERO,
            }),
            page.close(),
        ]);
        assert_eq!(*told.0.lock().unwrap(), Vec::<&str>::new());
        page.state();
        drop(page.send(None, "Page.captureScreenshot", Value::Null));
        drop(page.events(&["Page.loadEventFired"]));
        drop(page);
        assert_eq!(*told.0.lock().unwrap(), ["state", "send", "events"]);
    }
}
