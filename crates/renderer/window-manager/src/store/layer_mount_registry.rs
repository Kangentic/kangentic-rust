//! Which layers are on the page now. A layer keeps its windows while its view is closed.

use kangentic_ui_stores_board::{Shared, Store, Subscription, state};

use super::window_store::WindowManager;

state! {
    LayerMountsState, LayerMountsField {
        /// The id prefixes of the layers. Another list each time one comes or goes, so who listens always hears.
        mounted: Shared<Vec<&'static str>> = Mounted "mounted",
    }
}

/// A clone is the same one.
#[derive(Clone)]
pub struct LayerMounts(Store<LayerMountsState>);

impl Default for LayerMounts {
    fn default() -> Self {
        Self(Store::new(LayerMountsState::default()))
    }
}

impl LayerMounts {
    /// `markLayerMounted`: until what comes back is dropped.
    pub fn mark_mounted(&self, manager: &WindowManager) -> Subscription {
        let prefix = manager.options().id_prefix;
        self.0.set(|state| {
            state.mounted.change(|mounted| {
                if !mounted.contains(&prefix) {
                    mounted.push(prefix);
                }
            });
        });
        let mounts = self.0.clone();
        Subscription::new(move || {
            mounts.set(|state| {
                state
                    .mounted
                    .change(|mounted| mounted.retain(|other| *other != prefix));
            });
        })
    }

    #[must_use]
    pub fn is_mounted(&self, manager: &WindowManager) -> bool {
        self.0.get().mounted.contains(&manager.options().id_prefix)
    }

    /// `subscribeLayerMounts`
    pub fn subscribe(&self, listener: impl Fn() + 'static) -> Subscription {
        self.0.subscribe(move |_, _| listener())
    }
}
