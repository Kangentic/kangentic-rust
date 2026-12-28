//! The verbs a phone can be granted.

use indexmap::IndexSet;

wire_enum! {
    /// Everything a phone may be allowed to ask for. There is no shell, file or command verb on purpose:
    /// it is absent from the protocol, not filtered out later.
    ///
    /// Append only. The phone and the desktop hold the same list in the same order.
    CapabilityVerb {
        ReadStream = "read-stream",
        ReadBoard = "read-board",
        ReadDiff = "read-diff",
        SendUserMessage = "send-user-message",
        MoveTask = "move-task",
        AnswerPermissionPrompt = "answer-permission-prompt",
        InteractiveTerminal = "interactive-terminal",
        BoardToolRead = "board-tool-read",
        BoardToolWrite = "board-tool-write",
        RegisterPush = "register-push",
        /// Starts or resumes a task's session in the column it is in. Never stops one.
        StartSession = "start-session",
        /// What the desktop's Pause button does. The conversation is kept.
        PauseSession = "pause-session",
        /// Starts or stops an agent at the project's root. The phone names no command, and the session
        /// ends with its agent, so no bare shell is left behind.
        CommandTerminal = "command-terminal",
        /// Carries bytes in, to a folder the desktop chooses. The phone names no path and reads nothing back.
        UploadAttachment = "upload-attachment",
    }
}

/// The verbs one phone holds, in the order they were granted. A verb that is not in it is refused.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapabilitySet(IndexSet<CapabilityVerb>);

impl CapabilitySet {
    /// Keeps the verbs this build knows, and drops every other name.
    pub fn from_names<Name: AsRef<str>>(names: impl IntoIterator<Item = Name>) -> Self {
        names
            .into_iter()
            .filter_map(|name| CapabilityVerb::from_wire(name.as_ref()))
            .collect()
    }

    #[must_use]
    pub fn contains(&self, verb: CapabilityVerb) -> bool {
        self.0.contains(&verb)
    }

    pub fn iter(&self) -> impl Iterator<Item = CapabilityVerb> + '_ {
        self.0.iter().copied()
    }

    #[must_use]
    pub fn to_vec(&self) -> Vec<CapabilityVerb> {
        self.iter().collect()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl FromIterator<CapabilityVerb> for CapabilitySet {
    fn from_iter<Verbs: IntoIterator<Item = CapabilityVerb>>(verbs: Verbs) -> Self {
        Self(verbs.into_iter().collect())
    }
}
