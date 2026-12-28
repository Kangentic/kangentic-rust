//! What the permissions of a phone are called: `mobile-permission-labels.ts`.

use kangentic_i18n::{Message, msg};
use kangentic_shared_types::{MobileAccessLevel, MobileCapabilityVerb};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MobilePermissionLabel {
    pub name: Message,
    pub description: Message,
}

/// `MOBILE_PERMISSION_LABELS`
#[must_use]
pub fn mobile_permission_label(verb: MobileCapabilityVerb) -> MobilePermissionLabel {
    use MobileCapabilityVerb as Verb;
    let (name, description) = match verb {
        Verb::ReadStream => (
            msg!("Agent output"),
            msg!("Watch a task's conversation and terminal live"),
        ),
        Verb::ReadBoard => (msg!("Boards"), msg!("See columns, tasks and the backlog")),
        Verb::ReadDiff => (msg!("Changes"), msg!("Read a task's diff")),
        Verb::BoardToolRead => (
            msg!("Task details"),
            msg!("Search and read tasks, workflows and stats"),
        ),
        Verb::RegisterPush => (
            msg!("Notifications"),
            msg!("Get a push when an agent needs you"),
        ),
        Verb::SendUserMessage => (msg!("Messages"), msg!("Send an agent a message")),
        Verb::AnswerPermissionPrompt => (
            msg!("Permission prompts"),
            msg!("Allow or deny what an agent asks to run"),
        ),
        Verb::InteractiveTerminal => (
            msg!("Terminal input"),
            msg!("Type keys into an agent's terminal"),
        ),
        Verb::MoveTask => (msg!("Moving tasks"), msg!("Move a task to another column")),
        Verb::StartSession => (
            msg!("Starting agents"),
            msg!("Start or resume a task's agent"),
        ),
        Verb::PauseSession => (
            msg!("Pausing agents"),
            msg!("Pause a task's agent, keeping its conversation"),
        ),
        Verb::BoardToolWrite => (
            msg!("Task edits"),
            msg!("Create, edit and delete tasks; pause workflows"),
        ),
        Verb::CommandTerminal => (
            msg!("Command Terminals"),
            msg!("Start and stop a project's Command Terminal"),
        ),
        Verb::UploadAttachment => (
            msg!("File uploads"),
            msg!("Attach a photo or file to a task or agent"),
        ),
    };
    MobilePermissionLabel { name, description }
}

/// A group of permissions: what a phone can see, or what it can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MobilePermissionGroup {
    View,
    Control,
}

impl MobilePermissionGroup {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::Control => "control",
        }
    }

    /// The name and what it covers: `MOBILE_PERMISSION_GROUP_LABELS`.
    #[must_use]
    pub fn labels(self) -> (Message, Message) {
        match self {
            Self::View => (
                msg!("View", context: "phone permission group"),
                msg!("Watch agents, boards and changes"),
            ),
            Self::Control => (
                msg!("Control", context: "phone permission group"),
                msg!("Act on agents, tasks and this computer"),
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MobileAccessLevelOption {
    pub level: MobileAccessLevel,
    pub label: Message,
    pub tip: Message,
}

/// `MOBILE_ACCESS_LEVEL_OPTIONS`
#[must_use]
pub fn mobile_access_level_options() -> [MobileAccessLevelOption; 3] {
    [
        MobileAccessLevelOption {
            level: MobileAccessLevel::View,
            label: msg!("View only"),
            tip: msg!("Watch agents and get notifications, nothing more"),
        },
        MobileAccessLevelOption {
            level: MobileAccessLevel::Full,
            label: msg!("Full control"),
            tip: msg!("Everything, including what later updates add"),
        },
        MobileAccessLevelOption {
            level: MobileAccessLevel::Custom,
            label: msg!("Custom", context: "phone permissions"),
            tip: msg!("Choose each permission"),
        },
    ]
}

#[cfg(test)]
mod tests {
    use kangentic_port_fixtures::load;
    use serde_json::json;

    use super::*;

    #[test]
    fn the_permissions_have_the_names_of_the_original() {
        let mut verbs = MobileCapabilityVerb::ALL.to_vec();
        verbs.sort_by_key(|verb| verb.as_str());
        let verbs = verbs.into_iter().map(|verb| {
            let label = mobile_permission_label(verb);
            json!([verb.as_str(), label.name.show(), label.description.show()])
        });
        let groups = [MobilePermissionGroup::View, MobilePermissionGroup::Control].map(|group| {
            let (name, scope) = group.labels();
            json!([group.as_str(), name.show(), scope.show()])
        });
        let levels = mobile_access_level_options().map(|option| {
            json!([
                option.level.as_str(),
                option.label.show(),
                option.tip.show()
            ])
        });
        let labels =
            json!({ "verbs": verbs.collect::<Vec<_>>(), "groups": groups, "levels": levels });
        load(env!("CARGO_MANIFEST_DIR"), "permission-labels")[0].assert_returns(&labels);
    }
}
