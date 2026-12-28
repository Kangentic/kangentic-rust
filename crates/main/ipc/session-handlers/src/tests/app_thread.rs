//! The original has one thread, so there is nothing to record here.

use std::cell::RefCell;
use std::rc::Rc;
use std::thread;

use crate::app_thread::app_thread;

type App = RefCell<Vec<&'static str>>;

#[test]
fn answers_on_the_apps_own_thread_without_waiting_for_it() {
    let (handle, jobs) = app_thread::<App>();
    let count = |app: &Rc<App>| app.borrow().len();
    assert_eq!(handle.ask(count), None);

    let app = Rc::new(App::default());
    // Nobody polls this, as when the app's thread itself asks.
    let _serving = jobs.serve(&app);
    handle.tell(|app| app.borrow_mut().push("told"));
    assert_eq!(handle.ask(count), Some(1));

    drop(app);
    assert_eq!(handle.ask(count), None);
}

#[test]
fn answers_other_threads_in_the_order_they_ask() {
    let (handle, jobs) = app_thread::<App>();
    let app = Rc::new(App::default());
    let asking = thread::spawn(move || {
        handle.tell(|app| app.borrow_mut().push("first"));
        handle.tell(|app| app.borrow_mut().push("second"));
        handle.ask(|app| app.borrow().clone())
    });
    // It ends once the last handle is gone.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(jobs.serve(&app));
    assert_eq!(asking.join().unwrap(), Some(vec!["first", "second"]));
}

#[test]
fn leaves_no_thread_waiting_for_an_app_that_is_gone() {
    let (handle, jobs) = app_thread::<App>();
    drop(jobs);
    let asking = thread::spawn(move || handle.ask(|app| app.borrow().len()));
    assert_eq!(asking.join().unwrap(), None);
}
