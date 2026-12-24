//! Where tasks can be imported from, and how each place is connected, named and drawn.

use dioxus::prelude::*;
use kangentic_i18n::{Message, msg, t};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    BoardConnectPrefill, ExternalSource, ImportSource, ImportSourceScopeKind, JiraAuthStatusReason, OrUnknown,
};
use kangentic_ui_common::vendor_mark::ArtifactPlatformLogo;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CIRCLE_DOT, CLOUD, SQUARE_KANBAN, TERMINAL};
use kangentic_ui_kit::link::Core;

use crate::asana::AsanaSetupDialog;
use crate::asking::ask;
use crate::bitbucket::BitbucketConnectDialog;
use crate::github_icon::GitHubIcon;
use crate::gitlab::GitLabConnectDialog;
use crate::jira::JiraConnectDialog;
use crate::linear::{LinearSetupDialog, LinearTeamPicker};
use crate::messages::{
    AskAsanaAuthStatus, AskBitbucketAuthStatus, AskGitLabAuthStatus, AskJiraAuthStatus, AskLinearAuthStatus,
    AskTrelloAuthStatus,
};
use crate::trello::trello_board_picker::TrelloBoardPicker;
use crate::trello::trello_setup_dialog::TrelloSetupDialog;

/// What a dialog that connects a tracker is given.
#[derive(Props, Clone, PartialEq)]
pub struct ProviderSetupDialogProps {
    pub onclose: EventHandler<()>,
    pub onsaved: EventHandler<()>,
    pub initial_error: Option<String>,
    /// What is known of a sign-in that stopped working.
    pub prefill: Option<BoardConnectPrefill>,
    /// A line above the fields.
    pub notice: Option<String>,
}

/// What a list to pick a source from is given.
#[derive(Props, Clone, PartialEq)]
pub struct SourcePickerProps {
    pub provider: &'static Provider,
    pub existing_sources: Vec<ImportSource>,
    /// The link of the one that was picked.
    pub onpick: EventHandler<String>,
    pub onopenexisting: EventHandler<ImportSource>,
    pub onback: EventHandler<()>,
    /// The sign-in stopped working. It hears why.
    pub onauthfailed: EventHandler<String>,
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthGap {
    /// No sign-in is saved.
    None,
    /// The text names no site, and more than one is connected.
    AmbiguousSite,
}

/// Whether a provider is connected.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProviderAuthStatus {
    pub connected: bool,
    pub reason: Option<AuthGap>,
    pub prefill: Option<BoardConnectPrefill>,
    pub read_only: bool,
}

/// A provider that needs a sign-in. Each has its own dialog and its own question about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignInKind {
    Asana,
    Jira,
    Linear,
    GitLab,
    Bitbucket,
    Trello,
}

impl SignInKind {
    /// The dialog that connects it.
    pub fn draw_setup_dialog(self, props: ProviderSetupDialogProps) -> Element {
        match self {
            Self::Asana => rsx! {
                AsanaSetupDialog { ..props }
            },
            Self::Jira => rsx! {
                JiraConnectDialog { ..props }
            },
            Self::Linear => rsx! {
                LinearSetupDialog { ..props }
            },
            Self::GitLab => rsx! {
                GitLabConnectDialog { ..props }
            },
            Self::Bitbucket => rsx! {
                BitbucketConnectDialog { ..props }
            },
            Self::Trello => rsx! {
                TrelloSetupDialog { ..props }
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderAuth {
    pub kind: SignInKind,
    /// Which sign-in it needs depends on the link, so it is asked about once there is one.
    pub checks_pasted_link: bool,
    /// A sign-in can be replaced while it still works.
    pub reconnect: bool,
}

impl ProviderAuth {
    const fn new(kind: SignInKind) -> Self {
        Self {
            kind,
            checks_pasted_link: false,
            reconnect: false,
        }
    }

    /// Whether a sign-in is saved. `target` is a link or a saved source, for a provider with one for each site.
    ///
    /// # Errors
    /// When the core refused, such as for a link of another kind of server.
    pub async fn status(
        self,
        core: &Core,
        target: Option<String>,
    ) -> Result<ProviderAuthStatus, CaughtError> {
        let connected = |connected: bool| ProviderAuthStatus {
            connected,
            ..ProviderAuthStatus::default()
        };
        Ok(match self.kind {
            SignInKind::Asana => connected(ask(core, AskAsanaAuthStatus {}).await?.connected),
            SignInKind::Linear => connected(ask(core, AskLinearAuthStatus {}).await?.connected),
            SignInKind::Trello => connected(ask(core, AskTrelloAuthStatus {}).await?.connected),
            SignInKind::Jira => {
                let status = ask(core, AskJiraAuthStatus { target }).await?;
                ProviderAuthStatus {
                    reason: status.reason.map(|reason| match reason {
                        JiraAuthStatusReason::None => AuthGap::None,
                        JiraAuthStatusReason::AmbiguousSite => AuthGap::AmbiguousSite,
                    }),
                    prefill: status.prefill,
                    ..connected(status.connected)
                }
            }
            SignInKind::GitLab => {
                let status = ask(core, AskGitLabAuthStatus { target }).await?;
                ProviderAuthStatus {
                    reason: status.reason.map(|_| AuthGap::None),
                    prefill: status.prefill,
                    read_only: status.read_only.unwrap_or_default(),
                    ..connected(status.connected)
                }
            }
            SignInKind::Bitbucket => {
                let status = ask(core, AskBitbucketAuthStatus { target }).await?;
                ProviderAuthStatus {
                    reason: status.reason.map(|_| AuthGap::None),
                    prefill: status.prefill,
                    ..connected(status.connected)
                }
            }
        })
    }
}

/// A list to pick a source from, in place of a link to paste.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourcePicker {
    LinearTeam,
    TrelloBoard,
}

impl SourcePicker {
    pub fn draw(self, props: SourcePickerProps) -> Element {
        match self {
            Self::LinearTeam => rsx! {
                LinearTeamPicker { ..props }
            },
            Self::TrelloBoard => rsx! {
                TrelloBoardPicker { ..props }
            },
        }
    }
}

/// A name that is the same in every language, or a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderText {
    Name(&'static str),
    Text(Message),
}

impl ProviderText {
    #[must_use]
    pub fn show(self) -> String {
        match self {
            Self::Name(name) => name.to_owned(),
            Self::Text(message) => message.show(),
        }
    }
}

/// The mark of a provider, in the size it has unless the caller names one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProviderMark {
    shape: MarkShape,
    size: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum MarkShape {
    GitHub,
    CircleDot,
    Cloud,
    SquareKanban,
    Terminal,
    Platform(&'static str),
}

impl ProviderMark {
    const fn new(shape: MarkShape, size: f64) -> Self {
        Self { shape, size }
    }

    const fn platform(id: &'static str, size: f64) -> Self {
        Self {
            shape: MarkShape::Platform(id),
            size,
        }
    }

    pub fn draw(self) -> Element {
        self.draw_sized(self.size)
    }

    pub fn draw_sized(self, size: f64) -> Element {
        let icon = match self.shape {
            MarkShape::GitHub => {
                return rsx! {
                    GitHubIcon { size }
                };
            }
            MarkShape::Platform(id) => {
                return rsx! {
                    ArtifactPlatformLogo { platform_id: id.to_owned(), size }
                };
            }
            MarkShape::CircleDot => CIRCLE_DOT,
            MarkShape::Cloud => CLOUD,
            MarkShape::SquareKanban => SQUARE_KANBAN,
            MarkShape::Terminal => TERMINAL,
        };
        rsx! {
            Icon { icon, size }
        }
    }
}

/// One kind of thing a provider has to import from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceTypeOption {
    pub value: ExternalSource,
    pub label: ProviderText,
    pub description: Message,
    pub placeholder: Option<&'static str>,
    pub hint: Option<Message>,
    pub icon: Option<ProviderMark>,
    pub picker: Option<SourcePicker>,
    /// The title of the dialog it is picked with, for a source that is a folder.
    pub folder_dialog_title: Option<Message>,
    pub field_label: Option<Message>,
    pub items_have_no_state: bool,
    pub multiline: bool,
    /// Somebody types its name.
    pub named: bool,
}

impl SourceTypeOption {
    const fn new(value: ExternalSource, label: Message, description: Message) -> Self {
        Self {
            value,
            label: ProviderText::Text(label),
            description,
            placeholder: None,
            hint: None,
            icon: None,
            picker: None,
            folder_dialog_title: None,
            field_label: None,
            items_have_no_state: false,
            multiline: false,
            named: false,
        }
    }
}

#[derive(Debug)]
pub struct Provider {
    pub id: &'static str,
    pub label: ProviderText,
    pub icon: ProviderMark,
    pub available: bool,
    pub coming_soon: bool,
    pub auth: Option<ProviderAuth>,
    pub source_types: &'static [SourceTypeOption],
}

impl PartialEq for Provider {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

const OBSIDIAN_FOLDER_DIALOG_TITLE: Message =
    msg!("Choose a folder in your Obsidian vault", context: "import folder dialog");
const SCRIPT_LABEL: Message = msg!("Script", context: "import provider");

const fn provider(
    id: &'static str,
    label: &'static str,
    icon: ProviderMark,
    auth: Option<ProviderAuth>,
    source_types: &'static [SourceTypeOption],
) -> Provider {
    Provider {
        id,
        label: ProviderText::Name(label),
        icon,
        available: true,
        coming_soon: false,
        auth,
        source_types,
    }
}

pub static PROVIDERS: [Provider; 10] = [
    provider(
        "github",
        "GitHub",
        ProviderMark::new(MarkShape::GitHub, 18.0),
        None,
        &[
            SourceTypeOption {
                placeholder: Some("https://github.com/owner/repo"),
                hint: Some(
                    msg!("Paste the full URL to your GitHub repository", context: "import source type"),
                ),
                icon: Some(ProviderMark::new(MarkShape::CircleDot, 16.0)),
                ..SourceTypeOption::new(
                    ExternalSource::GithubIssues,
                    msg!("Issues", context: "import source type"),
                    msg!("Import from a repository issue tracker", context: "import source type"),
                )
            },
            SourceTypeOption {
                placeholder: Some("https://github.com/orgs/owner/projects/1"),
                hint: Some(msg!("Paste the full URL to your GitHub Project", context: "import source type")),
                icon: Some(ProviderMark::new(MarkShape::SquareKanban, 16.0)),
                ..SourceTypeOption::new(
                    ExternalSource::GithubProjects,
                    msg!("Projects", context: "import source type"),
                    msg!("Import from a GitHub Project board", context: "import source type"),
                )
            },
        ],
    ),
    provider(
        "azure",
        "Azure DevOps",
        ProviderMark::new(MarkShape::Cloud, 18.0),
        None,
        &[SourceTypeOption {
            placeholder: Some("https://dev.azure.com/org/project"),
            hint: Some(msg!(
                "Paste any Azure DevOps project URL (boards, sprints, backlogs, etc.)",
                context: "import source type"
            )),
            icon: Some(ProviderMark::new(MarkShape::SquareKanban, 16.0)),
            ..SourceTypeOption::new(
                ExternalSource::AzureDevops,
                msg!("Work Items", context: "import source type"),
                msg!("Import from Azure DevOps boards", context: "import source type"),
            )
        }],
    ),
    provider(
        "asana",
        "Asana",
        ProviderMark::new(MarkShape::SquareKanban, 18.0),
        Some(ProviderAuth::new(SignInKind::Asana)),
        &[SourceTypeOption {
            placeholder: Some("https://app.asana.com/0/1234567890/list"),
            hint: Some(msg!(
                "Paste any Asana project URL (list, board, or calendar view).",
                context: "import source type"
            )),
            icon: Some(ProviderMark::new(MarkShape::SquareKanban, 16.0)),
            ..SourceTypeOption::new(
                ExternalSource::Asana,
                msg!("Project", context: "import source type"),
                msg!("Import tasks from an Asana project", context: "import source type"),
            )
        }],
    ),
    provider(
        "jira",
        "Jira",
        ProviderMark::platform("jira", 16.0),
        Some(ProviderAuth {
            checks_pasted_link: true,
            ..ProviderAuth::new(SignInKind::Jira)
        }),
        &[SourceTypeOption {
            placeholder: Some("https://your-site.atlassian.net/jira/software/projects/ENG/boards/12"),
            hint: Some(msg!("Paste a Jira link, or type JQL.", context: "import source type")),
            icon: Some(ProviderMark::platform("jira", 16.0)),
            ..SourceTypeOption::new(
                ExternalSource::Jira,
                msg!("Issues", context: "import source type"),
                msg!("Import from a Jira board, project, filter or search", context: "import source type"),
            )
        }],
    ),
    provider(
        "linear",
        "Linear",
        ProviderMark::platform("linear", 16.0),
        Some(ProviderAuth::new(SignInKind::Linear)),
        &[SourceTypeOption {
            placeholder: Some("https://linear.app/acme/team/ENG/all"),
            hint: Some(msg!("Paste the URL of any page in your Linear team.", context: "import source type")),
            icon: Some(ProviderMark::platform("linear", 16.0)),
            picker: Some(SourcePicker::LinearTeam),
            ..SourceTypeOption::new(
                ExternalSource::Linear,
                msg!("Team", context: "import source type"),
                msg!("Import issues from a Linear team", context: "import source type"),
            )
        }],
    ),
    provider(
        "gitlab",
        "GitLab",
        ProviderMark::platform("gitlab", 16.0),
        Some(ProviderAuth {
            checks_pasted_link: true,
            reconnect: true,
            ..ProviderAuth::new(SignInKind::GitLab)
        }),
        &[SourceTypeOption {
            placeholder: Some("https://gitlab.com/acme/web"),
            hint: Some(msg!("Paste a GitLab project, group or board link.", context: "import source type")),
            icon: Some(ProviderMark::platform("gitlab", 16.0)),
            ..SourceTypeOption::new(
                ExternalSource::Gitlab,
                msg!("Issues", context: "import source type"),
                msg!("Import from a GitLab project, group or board", context: "import source type"),
            )
        }],
    ),
    provider(
        "bitbucket",
        "Bitbucket",
        ProviderMark::platform("bitbucket", 16.0),
        Some(ProviderAuth {
            checks_pasted_link: true,
            reconnect: true,
            ..ProviderAuth::new(SignInKind::Bitbucket)
        }),
        &[SourceTypeOption {
            placeholder: Some("https://bitbucket.org/acme/web"),
            hint: Some(
                msg!("Paste a Bitbucket Cloud or Data Center repository link.", context: "import source type"),
            ),
            icon: Some(ProviderMark::platform("bitbucket", 16.0)),
            ..SourceTypeOption::new(
                ExternalSource::Bitbucket,
                msg!("Pull requests", context: "import source type"),
                msg!("Import open pull requests from a Bitbucket repository", context: "import source type"),
            )
        }],
    ),
    provider(
        "obsidian",
        "Obsidian",
        ProviderMark::platform("obsidian", 16.0),
        None,
        &[
            SourceTypeOption {
                folder_dialog_title: Some(OBSIDIAN_FOLDER_DIALOG_TITLE),
                ..SourceTypeOption::new(
                    ExternalSource::ObsidianNotes,
                    msg!("Notes", context: "import source type"),
                    msg!("Each note becomes a task", context: "import source type"),
                )
            },
            SourceTypeOption {
                folder_dialog_title: Some(OBSIDIAN_FOLDER_DIALOG_TITLE),
                ..SourceTypeOption::new(
                    ExternalSource::ObsidianChecklist,
                    msg!("Checklist items", context: "import source type"),
                    msg!("Each - [ ] line becomes a task", context: "import source type"),
                )
            },
        ],
    ),
    provider(
        "trello",
        "Trello",
        ProviderMark::platform("trello", 15.0),
        Some(ProviderAuth::new(SignInKind::Trello)),
        &[SourceTypeOption {
            placeholder: Some("https://trello.com/b/AbC123xy/sprint-board"),
            hint: Some(msg!("Paste the URL of a Trello board.", context: "import source type")),
            icon: Some(ProviderMark::platform("trello", 15.0)),
            picker: Some(SourcePicker::TrelloBoard),
            ..SourceTypeOption::new(
                ExternalSource::Trello,
                msg!("Board", context: "import source type"),
                msg!("Import cards from a Trello board", context: "import source type"),
            )
        }],
    ),
    Provider {
        id: "script",
        label: ProviderText::Text(SCRIPT_LABEL),
        icon: ProviderMark::new(MarkShape::Terminal, 16.0),
        available: true,
        coming_soon: false,
        auth: None,
        source_types: &[SourceTypeOption {
            field_label: Some(msg!("Script", context: "import source field")),
            placeholder: Some("node scripts/list-changes.js"),
            hint: Some(msg!(
                "Runs in the project folder with your terminal's shell and prints a JSON array of items with id and title.",
                context: "import source type"
            )),
            icon: Some(ProviderMark::new(MarkShape::Terminal, 16.0)),
            multiline: true,
            items_have_no_state: true,
            named: true,
            ..SourceTypeOption::new(
                ExternalSource::Script,
                SCRIPT_LABEL,
                msg!("A command that prints JSON tasks", context: "import source type"),
            )
        }],
    },
];

/// The provider and the kind of a source. Nothing for one a newer version saved.
fn find_source(source: &OrUnknown<ExternalSource>) -> Option<(&'static Provider, &'static SourceTypeOption)> {
    let source = source.known()?;
    PROVIDERS.iter().find_map(|provider| {
        let mut source_types = provider.source_types.iter();
        let source_type = source_types.find(|source_type| source_type.value == source)?;
        Some((provider, source_type))
    })
}

#[must_use]
pub fn get_source_type_option(source: &OrUnknown<ExternalSource>) -> Option<&'static SourceTypeOption> {
    find_source(source).map(|(_, source_type)| source_type)
}

#[must_use]
pub fn get_provider_for_source(source: &OrUnknown<ExternalSource>) -> Option<&'static Provider> {
    find_source(source).map(|(provider, _)| provider)
}

fn label_of_kind(provider: &str, source_type: &str) -> String {
    t!("{provider} {sourceType}", context: "import source", provider = provider, sourceType = source_type)
}

/// `GitHub Issues`
#[must_use]
pub fn get_source_label(source: &OrUnknown<ExternalSource>) -> String {
    let Some((provider, source_type)) = find_source(source) else {
        return source.as_str().to_owned();
    };
    let (provider, source_type) = (provider.label.show(), source_type.label.show());
    if provider == source_type {
        provider
    } else {
        label_of_kind(&provider, &source_type)
    }
}

/// The heading of the form for a new source. It names the kind only where the provider has more than one.
#[must_use]
pub fn get_source_form_title(provider: &Provider, source_type: &SourceTypeOption) -> String {
    if provider.source_types.len() > 1 {
        get_source_label(&source_type.value.into())
    } else {
        provider.label.show()
    }
}

/// What a saved source is: `GitLab Group on gitlab.example.com`.
#[must_use]
pub fn get_saved_source_label(source: &ImportSource) -> String {
    let provider = get_provider_for_source(&source.source);
    let label = match provider.zip(source.scope_kind.as_ref()) {
        Some((provider, scope_kind)) => {
            let scope_kind = match scope_kind {
                OrUnknown::Known(ImportSourceScopeKind::Project) => {
                    t!("Project", context: "import source type")
                }
                OrUnknown::Known(ImportSourceScopeKind::Group) => {
                    t!("Group", context: "import source type")
                }
                OrUnknown::Unknown(other) => other.clone(),
            };
            label_of_kind(&provider.label.show(), &scope_kind)
        }
        None => get_source_label(&source.source),
    };
    match source.host.as_deref().filter(|host| !host.is_empty()) {
        Some(host) => {
            t!("{sourceLabel} on {host}", context: "import source", sourceLabel = label, host = host)
        }
        None => label,
    }
}

/// The mark of a source. GitHub's stands in for a source nobody here knows.
pub fn get_source_icon(source: &OrUnknown<ExternalSource>, size: Option<f64>) -> Element {
    let icon = &get_provider_for_source(source).unwrap_or(&PROVIDERS[0]).icon;
    icon.draw_sized(size.unwrap_or(icon.size))
}

#[must_use]
pub fn get_provider_label(source: &str) -> String {
    match get_provider_for_source(&OrUnknown::from_text(source)) {
        Some(provider) => provider.label.show(),
        None => source.to_owned(),
    }
}
