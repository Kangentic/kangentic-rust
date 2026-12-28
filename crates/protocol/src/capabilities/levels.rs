//! The permission levels the settings show, and the verbs behind each.

use std::collections::HashSet;

use super::verbs::CapabilityVerb;

wire_enum! {
    /// Full control and View only are fixed sets. Custom is any other set.
    MobileAccessLevel {
        Full = "full",
        View = "view",
        Custom = "custom",
    }
}

/// What a View only phone holds: it watches agents, boards and changes, and gets a push when an agent
/// needs it. The desktop grants exactly this set at every launch.
///
/// Every verb is either here or in [`MOBILE_CONTROL_VERBS`], never in both.
pub const MOBILE_VIEW_VERBS: [CapabilityVerb; 5] = [
    CapabilityVerb::ReadStream,
    CapabilityVerb::ReadBoard,
    CapabilityVerb::ReadDiff,
    CapabilityVerb::BoardToolRead,
    CapabilityVerb::RegisterPush,
];

/// Everything that acts, in the order the Edit phone dialog lists it.
pub const MOBILE_CONTROL_VERBS: [CapabilityVerb; 9] = [
    CapabilityVerb::SendUserMessage,
    CapabilityVerb::AnswerPermissionPrompt,
    CapabilityVerb::InteractiveTerminal,
    CapabilityVerb::MoveTask,
    CapabilityVerb::StartSession,
    CapabilityVerb::PauseSession,
    CapabilityVerb::BoardToolWrite,
    CapabilityVerb::CommandTerminal,
    CapabilityVerb::UploadAttachment,
];

/// The verbs a level grants, or `None` for Custom, which has no fixed set.
#[must_use]
pub const fn capabilities_for_level(level: MobileAccessLevel) -> Option<&'static [CapabilityVerb]> {
    match level {
        MobileAccessLevel::Full => Some(CapabilityVerb::ALL),
        MobileAccessLevel::View => Some(&MOBILE_VIEW_VERBS),
        MobileAccessLevel::Custom => None,
    }
}

/// Whether two lists hold the same verbs, whatever their order and repeats. Takes names, because a grant
/// from a newer desktop can hold one this build does not know.
#[must_use]
pub fn same_verb_set<Left: AsRef<str>, Right: AsRef<str>>(left: &[Left], right: &[Right]) -> bool {
    let left: HashSet<&str> = left.iter().map(AsRef::as_ref).collect();
    let right: HashSet<&str> = right.iter().map(AsRef::as_ref).collect();
    left == right
}

/// The level a set of verbs reads as: a fixed level when it matches exactly, and Custom otherwise.
#[must_use]
pub fn level_for_capabilities<Name: AsRef<str>>(verbs: &[Name]) -> MobileAccessLevel {
    if same_verb_set(verbs, CapabilityVerb::ALL) {
        MobileAccessLevel::Full
    } else if same_verb_set(verbs, &MOBILE_VIEW_VERBS) {
        MobileAccessLevel::View
    } else {
        MobileAccessLevel::Custom
    }
}
