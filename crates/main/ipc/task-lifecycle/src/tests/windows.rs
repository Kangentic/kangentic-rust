//! A terminal's browser in a window of its own, with the app's real manager of windows on a made-up desktop.

use kangentic_pop_out::OpenOptions;
use kangentic_shared_types::{PopOutDescriptor, PopOutTaskParams};

use super::desk::Bench;
use crate::tasks::task_windows::PopOutWindows;

/// Closing the browser of one owner closes its window, and leaves the window of another owner open.
#[test]
fn the_browser_window_of_one_owner_is_closed_alone() {
    let desk = Bench::new();
    for owner in ["one", "two"] {
        let browser = PopOutDescriptor::Browser(PopOutTaskParams {
            project_id: "p".to_owned(),
            task_id: owner.to_owned(),
        });
        let options = OpenOptions {
            focus: false,
            ..OpenOptions::default()
        };
        assert!(desk.manager.open(browser, options).unwrap().is_some());
    }
    let windows: &dyn PopOutWindows = &*desk.manager;
    assert!(windows.has_browser("p", "one"));

    windows.close_browser("p", "one").unwrap();

    assert!(!windows.has_browser("p", "one"));
    assert!(windows.has_browser("p", "two"));
}
