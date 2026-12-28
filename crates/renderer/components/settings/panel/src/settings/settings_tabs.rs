//! The tabs of the settings panel.

use kangentic_i18n::{Message, msg};

/// A tab, by the id the original gives it.
macro_rules! tabs {
    ($($tab:ident $id:literal $label:literal $category:ident $($tier:ident)?;)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum SettingsTab {
            $($tab,)+
        }

        impl SettingsTab {
            /// `SETTINGS_TABS`: in the order the panel lists them.
            pub const ALL: &[Self] = &[$(Self::$tab,)+];

            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$tab => $id,)+
                }
            }

            /// `TAB_LABELS`
            #[must_use]
            pub const fn label(self) -> Message {
                match self {
                    $(Self::$tab => msg!($label),)+
                }
            }

            #[must_use]
            pub const fn category(self) -> SettingsTabCategory {
                match self {
                    $(Self::$tab => SettingsTabCategory::$category,)+
                }
            }

            /// Which group of the system's tabs it stands in. A project's tab is in none.
            #[must_use]
            pub const fn tier(self) -> Option<SettingsTabTier> {
                match self {
                    $(Self::$tab => tier!($($tier)?),)+
                }
            }
        }
    };
}

macro_rules! tier {
    () => {
        None
    };
    ($tier:ident) => {
        Some(SettingsTabTier::$tier)
    };
}

tabs! {
    General "general" "General" Project;
    Theme "theme" "Theme" Project;
    Agent "agent" "Agent" Project;
    Git "git" "Git" Project;
    Browser "browser" "Browser" Project;
    Shortcuts "shortcuts" "Shortcuts" Project;
    BoardPrompts "boardPrompts" "Prompts" Project;
    Accounts "accounts" "Accounts" System Core;
    Board "board" "Board" System Core;
    Task "task" "Task" System Core;
    Changes "changes" "Changes" System Core;
    Terminal "terminal" "Terminal" System Core;
    Behavior "behavior" "Behavior" System Core;
    Performance "performance" "Performance" System Core;
    Hotkeys "hotkeys" "Hotkeys" System Core;
    Notifications "notifications" "Notifications" System Core;
    Language "language" "Language" System Core;
    Workflows "workflows" "Workflows" System Advanced;
    Dictation "dictation" "Dictation" System Advanced;
    KnowledgeGraph "knowledgeGraph" "Knowledge Graph" System Advanced;
    McpServer "mcpServer" "MCP Server" System Advanced;
    BrowserAutomation "browserAutomation" "Browser automation" System Advanced;
    Artifacts "artifacts" "Artifacts" System Advanced;
    Mobile "mobile" "Mobile Devices" System Advanced;
    Ssh "ssh" "SSH" System Advanced;
    Privacy "privacy" "Privacy" System Other;
    Developer "developer" "Developer" System Other;
}

impl SettingsTab {
    /// The tab with this id, when there is one.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|tab| tab.as_str() == id)
    }
}

/// Whose settings a tab holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTabCategory {
    /// Saved per project, and hidden with no project open.
    Project,
    /// The person's own, for every project.
    System,
}

impl SettingsTabCategory {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::System => "system",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTabTier {
    Core,
    Advanced,
    Other,
}

impl SettingsTabTier {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Advanced => "advanced",
            Self::Other => "other",
        }
    }

    /// `TIER_LABELS`: the heading over the group. The first group has none.
    #[must_use]
    pub const fn label(self) -> Option<Message> {
        match self {
            Self::Core => None,
            Self::Advanced => Some(msg!("Advanced", context: "settings group")),
            Self::Other => Some(msg!("Other", context: "settings group")),
        }
    }
}
