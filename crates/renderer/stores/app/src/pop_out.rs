//! Which parts of the app are in windows of their own: `pop-out-store.ts`.

use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::pop_out::pop_out_instance_key;
use kangentic_shared_types::PopOutDescriptor;

use crate::handle::{handle, state};
use crate::window::{Answer, Window};
use crate::{Ids, Running, Shared};

/// What the pop-outs need besides [`Window`].
pub trait PopOutWindow: Window {
    /// `popOut.listOpen`
    fn open_pop_outs(&self) -> Answer<Vec<String>>;
}

state! {
    /// The windows of their own that are open, by [`pop_out_instance_key`].
    PopOutState,
    /// The parts of [`PopOutState`].
    PopOutField {
        open_instance_keys: Ids = OpenInstanceKeys "openInstanceKeys",
    }
}

impl PopOutState {
    pub fn set_open(&mut self, keys: impl IntoIterator<Item = String>) {
        self.open_instance_keys = Shared::new(keys.into_iter().collect());
    }

    #[must_use]
    pub fn is_open(&self, window: &PopOutDescriptor) -> bool {
        self.open_instance_keys
            .contains(&pop_out_instance_key(window))
    }
}

handle! {
    /// The pop-outs a window knows of.
    PopOuts: PopOutState, PopOutField, PopOutWindow, ()
}

impl PopOuts {
    pub fn load_open(&self) -> Running<Result<(), CaughtError>> {
        let this = self.clone();
        self.start(async move {
            let keys = this.window().open_pop_outs().await?;
            this.set(|state| state.set_open(keys));
            Ok(())
        })
    }
}
