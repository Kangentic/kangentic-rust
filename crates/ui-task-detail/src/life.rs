use std::rc::Rc;

use dioxus::prelude::use_hook;
use kangentic_ui_stores_board::screen::Life;

/// Says whether the component is still there, for work that goes on without it.
pub fn use_life() -> Life {
    let (life, _) = use_hook(|| {
        let life = Life::default();
        (life.clone(), Rc::new(life.end_on_drop()))
    });
    life
}
