//! The rights a page asks Chromium for, as the pane names them. No Chromium here, so it can be tested.

use kangentic_browser_pane::PermissionKind;

/// Chromium's bits for what a page asks (`cef_permission_request_types_t`).
const PROMPTS: [(u32, PermissionKind); 14] = [
    (1 << 2, PermissionKind::Camera),
    (1 << 4, PermissionKind::ClipboardRead),
    (1 << 7, PermissionKind::LocalFonts),
    (1 << 8, PermissionKind::Geolocation),
    (1 << 12, PermissionKind::Microphone),
    (1 << 13, PermissionKind::Midi),
    (1 << 14, PermissionKind::MultipleDownloads),
    (1 << 15, PermissionKind::Notifications),
    (1 << 23, PermissionKind::WindowManagement),
    (1 << 24, PermissionKind::FileAccess),
    (1 << 28, PermissionKind::OtherSensors),
    (1 << 25, PermissionKind::Unknown),
    (1 << 26, PermissionKind::Unknown),
    (1 << 27, PermissionKind::Unknown),
];

/// All that a page asks for at once. When the pane has a name for none of it, that is asked, and refused.
pub(crate) fn prompt_kinds(requested: u32) -> Vec<PermissionKind> {
    let known = PROMPTS.iter().filter(|(bit, _)| requested & bit != 0);
    let mut kinds: Vec<_> = known.map(|(_, kind)| *kind).collect();
    if kinds.is_empty() {
        kinds.push(PermissionKind::Unknown);
    }
    kinds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_right_that_chromium_asks_for_keeps_its_meaning() {
        let clipboard = 1 << 4;
        assert_eq!(prompt_kinds(clipboard), [PermissionKind::ClipboardRead]);
        let camera_and_microphone = (1 << 2) | (1 << 12);
        assert_eq!(
            prompt_kinds(camera_and_microphone),
            [PermissionKind::Camera, PermissionKind::Microphone]
        );
        let notifications = 1 << 15;
        assert_eq!(prompt_kinds(notifications), [PermissionKind::Notifications]);
        let idle_detection = 1 << 11;
        assert_eq!(prompt_kinds(idle_detection), [PermissionKind::Unknown]);
        assert_eq!(prompt_kinds(0), [PermissionKind::Unknown]);
    }
}
