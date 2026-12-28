//! What the core tells the page by itself. The page follows the core once, and hands each push to who listens on
//! its channel.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_core_link::Update;
use kangentic_ui_kit::link::{Core, Following};
use kangentic_ui_pop_out::app::Pushes;
use kangentic_ui_pop_out::page::PopOutPage;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::Screens;
use serde_json::Value;

use crate::messages::{AppPushes, MAIN_PAGE, PageHears, SentPush};
use crate::window_arguments::page_hears;

/// Why no project is open, when one could not be opened.
pub static TROUBLE: GlobalSignal<Option<String>> = Signal::global(|| None);

struct Listener {
    number: u64,
    channel: &'static str,
    hear: Rc<dyn Fn(Value)>,
}

#[derive(Default)]
struct Listeners {
    list: RefCell<Vec<Listener>>,
    last: Cell<u64>,
}

impl Listeners {
    fn tell(&self, push: &SentPush) {
        // One of them can start or end another, so none is held while they run.
        let hears: Vec<_> = {
            let list = self.list.borrow();
            let on_channel = list
                .iter()
                .filter(|listener| listener.channel == push.channel);
            on_channel
                .map(|listener| Rc::clone(&listener.hear))
                .collect()
        };
        for hear in hears {
            hear(push.params.clone());
        }
    }
}

/// The pushes of the core, for as long as the page lives.
pub struct CorePushes {
    /// The page's own number.
    number: u32,
    page: Rc<dyn PopOutPage>,
    listeners: Rc<Listeners>,
    following: RefCell<Option<Following>>,
}

impl CorePushes {
    pub fn new(number: u32, page: Rc<dyn PopOutPage>) -> Self {
        Self {
            number,
            page,
            listeners: Rc::default(),
            following: RefCell::default(),
        }
    }

    /// Starts to follow. `on_missed` runs when the page has missed pushes, because the core is another one or the
    /// page fell behind. The first whole state is the start itself, and what starts then loads its own lists.
    pub fn follow(&self, core: &Core, on_missed: impl Fn() + 'static) {
        let listeners = Rc::clone(&self.listeners);
        let screens = Screens::here();
        let has_started = Cell::new(false);
        let (number, page) = (self.number, Rc::clone(&self.page));
        let tells = core.clone();
        let following = core.follow::<AppPushes>(move |update| {
            let _here = screens.enter();
            match update {
                Update::Whole { state, .. } => {
                    *TROUBLE.write() = state.trouble;
                    if has_started.replace(true) {
                        on_missed();
                    } else if number != MAIN_PAGE {
                        let tells = tells.clone();
                        screens.spawn(async move {
                            // Fails only when the core is gone, and this window goes with it.
                            let _ = tells.request(&PageHears {}).await;
                        });
                    }
                }
                Update::Change { change, .. } => {
                    if page_hears(number, &page.window_start(), &change) {
                        listeners.tell(&change);
                    }
                }
            }
        });
        self.following.replace(Some(following));
    }
}

impl Pushes for CorePushes {
    fn hear(&self, channel: &'static str, listener: Box<dyn Fn(Value)>) -> Subscription {
        let number = self.listeners.last.get() + 1;
        self.listeners.last.set(number);
        self.listeners.list.borrow_mut().push(Listener {
            number,
            channel,
            hear: Rc::from(listener),
        });
        let listeners = Rc::downgrade(&self.listeners);
        Subscription::new(move || {
            if let Some(listeners) = listeners.upgrade() {
                let mut list = listeners.list.borrow_mut();
                list.retain(|listener| listener.number != number);
            }
        })
    }
}
