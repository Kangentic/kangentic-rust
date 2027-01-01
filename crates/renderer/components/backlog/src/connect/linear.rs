//! The two Linear screens, which the crate with a task's window has. It builds on this one, so the app hands
//! them over.

use dioxus::prelude::*;

use crate::import::import_providers::{ProviderSetupDialogProps, SourcePickerProps};

/// Give it to everything below with `use_context_provider`. Without it, neither shows.
#[derive(Clone, Copy)]
pub struct LinearScreens {
    /// `LinearSetupDialog`
    pub setup_dialog: fn(ProviderSetupDialogProps) -> Element,
    /// `LinearTeamPicker`
    pub team_picker: fn(SourcePickerProps) -> Element,
}

fn use_linear_screens() -> Option<LinearScreens> {
    use_hook(try_consume_context::<LinearScreens>)
}

/// Draws the handed over component as its own, so its hooks are this one's.
#[expect(
    non_snake_case,
    reason = "a component with the properties of every such dialog"
)]
pub fn LinearSetupDialog(props: ProviderSetupDialogProps) -> Element {
    match use_linear_screens() {
        Some(screens) => (screens.setup_dialog)(props),
        None => VNode::empty(),
    }
}

/// See [`LinearSetupDialog`].
#[expect(
    non_snake_case,
    reason = "a component with the properties of every such list"
)]
pub fn LinearTeamPicker(props: SourcePickerProps) -> Element {
    match use_linear_screens() {
        Some(screens) => (screens.team_picker)(props),
        None => VNode::empty(),
    }
}
