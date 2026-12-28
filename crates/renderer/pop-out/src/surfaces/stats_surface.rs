use std::cell::{Cell, RefCell};
use std::future::poll_fn;
use std::rc::Rc;
use std::task::{Poll, Waker};

use futures_util::future::join;
use kangentic_artifact_viewer::bridge::messages::sessions;

use crate::app::PopOutApp;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::{Life, Screens};

/// The dashboard opens with the usual settings when they take longer than this.
const CONFIG_WAIT_CEILING_MS: u32 = 2_000;

/// Something that happens once, and work that waits for it.
#[derive(Default)]
struct Once {
    is_over: Cell<bool>,
    waits: RefCell<Option<Waker>>,
}

impl Once {
    fn happen(&self) {
        self.is_over.set(true);
        if let Some(waits) = self.waits.take() {
            waits.wake();
        }
    }

    async fn wait(&self) {
        poll_fn(|context| {
            if self.is_over.get() {
                return Poll::Ready(());
            }
            self.waits.replace(Some(context.waker().clone()));
            Poll::Pending
        })
        .await;
    }
}

/// Waits until the settings are loaded, the window closes, or it took too long.
async fn config_landed(app: PopOutApp, life: Life) {
    if app.stores.is_config_loaded() {
        return;
    }
    let landed = Rc::new(Once::default());
    let (loads, window) = (Rc::clone(&landed), app.clone());
    let screens = Screens::here();
    let loading = app.stores.on_config_change(Box::new(move || {
        let _screens = screens.enter();
        if window.stores.is_config_loaded() {
            loads.happen();
        }
    }));
    let rings = Rc::clone(&landed);
    let ceiling = app
        .stores
        .set_timer(CONFIG_WAIT_CEILING_MS, Box::new(move || rings.happen()));
    let ends = Rc::clone(&landed);
    life.keep(Subscription::new(move || ends.happen()));
    landed.wait().await;
    app.stores.clear_timer(ceiling);
    drop(loading);
}

pub(crate) fn bootstrap(app: &PopOutApp, life: &Life) {
    app.stores.load_projects();
    let ready = join(
        app.stores.load_current_project(),
        config_landed(app.clone(), life.clone()),
    );
    let (window, opens_in) = (app.clone(), life.clone());
    drop(app.start(async move {
        ready.await;
        if !opens_in.is_over() {
            window.stores.open_usage_dashboard();
        }
    }));
    let window = app.clone();
    app.hear(life, move |usage: sessions::OnUsage| {
        window.stores.enqueue_usage(&usage.session_id, usage.data);
    });
}
