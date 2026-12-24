//! The windows a click outside them closes (`light-dismiss/resolve-targets.ts`).

use kangentic_shared_types::WindowLightDismiss;

use crate::store::types::WindowMap;

#[must_use]
pub fn resolve_light_dismiss_targets(
    policy: WindowLightDismiss,
    windows: &WindowMap,
    focused_window_id: Option<&str>,
) -> Vec<String> {
    let mut ids: Vec<String> = windows
        .iter()
        .filter(|(_, window)| !window.is_dormant())
        .map(|(id, _)| id.clone())
        .collect();
    match policy {
        WindowLightDismiss::Off => return Vec::new(),
        WindowLightDismiss::Single if ids.len() != 1 => ids.clear(),
        WindowLightDismiss::Focused => ids.retain(|id| Some(id.as_str()) == focused_window_id),
        WindowLightDismiss::Single | WindowLightDismiss::All => {}
    }
    ids
}
