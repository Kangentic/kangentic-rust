//! The keys of a scene, as the whole page hears them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kangentic_shared_content::keybindings::combo_match::ComboKeyState;
use kangentic_ui_hooks::input::{Handler, InputEvent, InputKind, InputPage, InputTarget};
use kangentic_ui_stores::Subscription;
use kangentic_ui_utils_board::input::keybindings::ComboEvent;
use serde_json::json;

use super::stage::Scene;

struct Listener {
    id: u32,
    target: InputTarget,
    kind: InputKind,
    first: bool,
    run: Handler,
}

pub struct Keyboard {
    scene: Rc<Scene>,
    last_id: Cell<u32>,
    listeners: Rc<RefCell<Vec<Listener>>>,
}

struct Pressed<'a> {
    scene: &'a Scene,
    key: ComboKeyState,
    is_repeat: bool,
    is_stopped: Cell<bool>,
}

impl InputEvent for Pressed<'_> {
    fn input(&self) -> ComboEvent<'_> {
        ComboEvent::Key(&self.key)
    }
    fn is_repeat(&self) -> bool {
        self.is_repeat
    }
    fn time_stamp(&self) -> f64 {
        self.scene.now.get()
    }
    fn prevent_default(&self) {
        self.scene.note(json!(["prevented"]));
    }
    fn stop_propagation(&self) {
        self.is_stopped.set(true);
        self.scene.note(json!(["stopped"]));
    }
    fn page_event(&self) -> Option<&web_sys::Event> {
        None
    }
}

impl Keyboard {
    pub fn new(scene: Rc<Scene>) -> Self {
        Self {
            scene,
            last_id: Cell::default(),
            listeners: Rc::default(),
        }
    }

    /// Presses a key wherever the focus is: down from the window to the document, and up again.
    pub fn press(&self, key: ComboKeyState, is_repeat: bool) {
        let event = Pressed {
            scene: &self.scene,
            key,
            is_repeat,
            is_stopped: Cell::new(false),
        };
        let (window, document) = (InputTarget::Window, InputTarget::Document);
        for at in [
            (window, true),
            (document, true),
            (document, false),
            (window, false),
        ] {
            if event.is_stopped.get() {
                return;
            }
            let hears = |known: &&Listener| {
                known.kind == InputKind::KeyDown && (known.target, known.first) == at
            };
            let listeners: Vec<Handler> = {
                let listeners = self.listeners.borrow();
                let heard = listeners.iter().filter(hears);
                heard.map(|known| Rc::clone(&known.run)).collect()
            };
            listeners.into_iter().for_each(|run| run(&event));
        }
    }
}

impl InputPage for Keyboard {
    fn listen(
        &self,
        target: InputTarget,
        kind: InputKind,
        first: bool,
        run: Handler,
    ) -> Subscription {
        let id = self.last_id.get() + 1;
        self.last_id.set(id);
        self.listeners.borrow_mut().push(Listener {
            id,
            target,
            kind,
            first,
            run,
        });
        let listeners = Rc::clone(&self.listeners);
        Subscription::new(move || {
            let ended = {
                let mut listeners = listeners.borrow_mut();
                let place = listeners.iter().position(|known| known.id == id);
                place.map(|place| listeners.remove(place))
            };
            drop(ended);
        })
    }
}
