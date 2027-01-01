//! What the messages hand on to the app's windows and to whoever follows the list of agents.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use kangentic_accounts::service::config_changed::AccountsConfigChanges;
use kangentic_pop_out::{MessageTarget, WindowBroadcast};
use serde_json::{Value, json};

use super::desk::Bench;
use crate::sessions::parts::SessionWindows;
use crate::system::agents::InstalledAgentsNews;
use crate::system::{AppWindows, Broadcasts};

#[derive(Default)]
struct Main {
    closed: Cell<bool>,
    heard: RefCell<Vec<Value>>,
}

impl MessageTarget for Main {
    fn is_destroyed(&self) -> bool {
        self.closed.get()
    }

    fn send(&self, channel: &str, args: &[Value]) {
        self.heard.borrow_mut().push(json!([channel, args]));
    }
}

/// A broadcast is recorded for the pages that are not there yet, and a send to the main window is not.
#[test]
fn a_broadcast_goes_to_every_window_and_a_send_to_the_main_window_only() {
    let bench = Bench::new();
    let main = Rc::new(Main::default());
    let pushed: Rc<RefCell<Vec<Value>>> = Rc::default();
    let record = pushed.clone();
    let others = WindowBroadcast::new(
        bench.manager.clone(),
        Box::new(move |channel, args, _| record.borrow_mut().push(json!([channel, args]))),
    );
    let windows = AppWindows {
        main: main.clone(),
        others: Rc::new(others),
    };

    Broadcasts::broadcast(&windows, "one");
    SessionWindows::broadcast(&windows, "two", &[json!(2)]);
    SessionWindows::send(&windows, "three", &[json!(3)]);

    let [one, two, three] = [
        json!(["one", []]),
        json!(["two", [2]]),
        json!(["three", [3]]),
    ];
    assert_eq!(*main.heard.borrow(), [one.clone(), two.clone(), three]);
    assert_eq!(*pushed.borrow(), [one, two]);

    assert!(!windows.is_closed());
    main.closed.set(true);
    assert!(windows.is_closed());
}

#[test]
fn a_check_that_found_other_agents_tells_who_follows_the_accounts() {
    let changes = Arc::new(AccountsConfigChanges::default());
    let told = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&told);
    changes.set_listener(Some(Arc::new(move || {
        count.fetch_add(1, Ordering::Relaxed);
    })));

    InstalledAgentsNews::installed_agents_changed(&changes);

    assert_eq!(told.load(Ordering::Relaxed), 1);
}
