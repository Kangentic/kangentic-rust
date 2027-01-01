//! A clicked link that goes to a pane in a window of its own: the cases of `pop-out-link-relay.test.ts`.

use std::sync::Arc;

use kangentic_browser_sessions::pane::pop_out::relay_link_to_pop_out;

use crate::app_windows::{FakeAppWindow, FakePopOuts};

const LINK: &str = "https://example.com/docs";
const SENT: &str = "navigate task-1 https://example.com/docs";

fn with_window() -> (Arc<FakeAppWindow>, FakePopOuts) {
    let (window, windows) = (FakeAppWindow::sized(1280.0, 800.0), FakePopOuts::default());
    windows.add("proj-1", "task-1", &window);
    (window, windows)
}

#[test]
fn sends_the_link_to_its_owners_window_and_raises_it() {
    let (window, windows) = with_window();
    assert!(relay_link_to_pop_out(&windows, "proj-1", "task-1", LINK));
    assert_eq!(window.did(), [SENT]);
    assert_eq!(windows.did(), ["focus task-1"]);
}

#[test]
fn holds_the_link_until_the_window_has_loaded() {
    for closes_first in [false, true] {
        let (window, windows) = with_window();
        window.change(|window| window.is_loading = true);
        assert!(relay_link_to_pop_out(&windows, "proj-1", "task-1", LINK));
        assert_eq!(window.did(), Vec::<String>::new());
        assert_eq!(windows.did(), ["focus task-1"]);
        window.change(|window| window.is_destroyed = closes_first);
        window.finish_load();
        assert_eq!(window.did().len(), usize::from(!closes_first));
    }
}

#[test]
fn sends_nothing_without_a_window_or_a_web_page() {
    let (window, windows) = with_window();
    for url in ["file:///etc/passwd", "javascript:alert(1)", "not a url", ""] {
        assert!(!relay_link_to_pop_out(&windows, "proj-1", "task-1", url));
    }
    assert!(!relay_link_to_pop_out(&windows, "", "task-1", LINK));
    assert!(!relay_link_to_pop_out(&windows, "proj-1", "", LINK));
    assert!(!relay_link_to_pop_out(&windows, "proj-1", "task-2", LINK));
    window.change(|window| window.is_destroyed = true);
    assert!(!relay_link_to_pop_out(&windows, "proj-1", "task-1", LINK));
    assert_eq!(window.did(), Vec::<String>::new());
    assert_eq!(windows.did(), Vec::<String>::new());
}
