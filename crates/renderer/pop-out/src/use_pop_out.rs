use kangentic_artifact_viewer::bridge::messages::pop_out;
use kangentic_shared_domain::pop_out::pop_out_instance_key;
use kangentic_shared_types::PopOutDescriptor;

use super::app::{PopOutApp, use_pop_out_app};
use kangentic_ui_stores_board::screen::use_picked;

/// One window of its own, open or not.
#[derive(Clone, PartialEq)]
pub struct PopOut {
    pub is_open: bool,
    app: PopOutApp,
    descriptor: PopOutDescriptor,
}

#[must_use]
pub fn use_pop_out(descriptor: &PopOutDescriptor) -> PopOut {
    let app = use_pop_out_app();
    let stores = app.stores.clone();
    let is_open = use_picked(pop_out_instance_key(descriptor), move |key| {
        stores.open_pop_outs().contains(key)
    });
    PopOut {
        is_open,
        app,
        descriptor: descriptor.clone(),
    }
}

impl PopOut {
    pub fn open(&self) {
        drop(self.app.ask(pop_out::Open {
            descriptor: self.descriptor.clone(),
            seed: None,
        }));
    }

    pub fn close(&self) {
        let descriptor = self.descriptor.clone();
        drop(self.app.ask(pop_out::Close { descriptor }));
    }

    pub fn focus(&self) {
        let descriptor = self.descriptor.clone();
        drop(self.app.ask(pop_out::Focus { descriptor }));
    }
}
