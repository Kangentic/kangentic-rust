//! The five steps, and where each one points.

use kangentic_i18n::{Message, msg, t};
use kangentic_shared_types::{OnboardingStepKey, Swimlane, SwimlaneRole};
use kangentic_ui_stores::Shared;

use super::use_walkthrough_activation::StepOpens;

/// One step of the welcome screen, with the hint it shows on the screen it opens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WalkthroughStepDefinition {
    pub key: OnboardingStepKey,
    pub label: Message,
    pub description: Message,
    /// The step opens a dialog, and its hint waits for that.
    pub opens_dialog: bool,
}

pub const WALKTHROUGH_STEPS: [WalkthroughStepDefinition; 5] = [
    WalkthroughStepDefinition {
        key: OnboardingStepKey::DefaultsChosen,
        label: msg!("Choose your defaults"),
        description: msg!("Set the agent, model, effort, or permission mode new tasks inherit."),
        opens_dialog: true,
    },
    WalkthroughStepDefinition {
        key: OnboardingStepKey::BoardShaped,
        label: msg!("Shape your board"),
        description: msg!("Rename columns, change their colors and icons, or add your own."),
        opens_dialog: true,
    },
    WalkthroughStepDefinition {
        key: OnboardingStepKey::TaskCreated,
        label: msg!("Create a task"),
        description: msg!("Say what you want done in a sentence or two."),
        opens_dialog: true,
    },
    WalkthroughStepDefinition {
        key: OnboardingStepKey::DraggedToAutoSpawnLane,
        label: msg!("Drag it to a column that starts an agent"),
        description: msg!("Dropping a task in a column that starts an agent runs it."),
        opens_dialog: false,
    },
    WalkthroughStepDefinition {
        key: OnboardingStepKey::TaskDetailOpened,
        label: msg!("Open the task"),
        description: msg!("Watch the agent work, read its output, and steer it."),
        opens_dialog: false,
    },
];

/// How many steps there are: `ONBOARDING_STEP_COUNT`.
pub const ONBOARDING_STEP_COUNT: usize = WALKTHROUGH_STEPS.len();

/// Which steps are done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OnboardingProgress([bool; ONBOARDING_STEP_COUNT]);

impl OnboardingProgress {
    #[must_use]
    pub fn of(is_done: impl Fn(OnboardingStepKey) -> bool) -> Self {
        Self(WALKTHROUGH_STEPS.map(|step| is_done(step.key)))
    }

    #[must_use]
    pub fn is_done(self, key: OnboardingStepKey) -> bool {
        let mut steps = WALKTHROUGH_STEPS.iter().zip(self.0);
        steps.any(|(step, is_done)| step.key == key && is_done)
    }

    #[must_use]
    pub fn done_count(self) -> usize {
        self.0.into_iter().filter(|is_done| *is_done).count()
    }

    #[must_use]
    pub fn is_complete(self) -> bool {
        self.done_count() == ONBOARDING_STEP_COUNT
    }
}

/// The step with this key.
#[must_use]
pub fn step_of(key: OnboardingStepKey) -> Option<&'static WalkthroughStepDefinition> {
    WALKTHROUGH_STEPS.iter().find(|step| step.key == key)
}

/// The column the board manager opens on: the one that starts an agent, or the first one.
fn initial_board_manager_lane_id(
    swimlanes: &[Shared<Swimlane>],
    auto_spawn_lane: Option<&Swimlane>,
) -> Option<String> {
    if let Some(lane) = auto_spawn_lane {
        return Some(lane.id.clone());
    }
    let shown = swimlanes
        .iter()
        .filter(|lane| !lane.is_ghost && !lane.is_archived);
    // The first of two at the same place, as a stable sort leaves them.
    let first =
        shown.min_by(|first, second| first.position.get().total_cmp(&second.position.get()));
    first.map(|lane| lane.id.clone())
}

/// The methods that ask about a column take the one that starts an agent, which is `resolveAutoSpawnLane` of
/// the board.
impl WalkthroughStepDefinition {
    /// What the step opens.
    #[must_use]
    pub fn opens(
        self,
        swimlanes: &[Shared<Swimlane>],
        auto_spawn_lane: Option<&Swimlane>,
    ) -> StepOpens {
        match self.key {
            OnboardingStepKey::DefaultsChosen => StepOpens::ProjectSettings("agent"),
            OnboardingStepKey::BoardShaped => {
                StepOpens::BoardManager(initial_board_manager_lane_id(swimlanes, auto_spawn_lane))
            }
            OnboardingStepKey::TaskCreated => StepOpens::NewTask,
            OnboardingStepKey::DraggedToAutoSpawnLane | OnboardingStepKey::TaskDetailOpened => {
                StepOpens::Nothing
            }
        }
    }

    /// What the hint points at, as a selector of the page.
    #[must_use]
    pub fn target_selector(
        self,
        swimlanes: &[Shared<Swimlane>],
        auto_spawn_lane: Option<&Swimlane>,
    ) -> Option<String> {
        let column = |lane: &Swimlane| format!("[data-swimlane-id=\"{}\"]", lane.id);
        match self.key {
            OnboardingStepKey::DefaultsChosen | OnboardingStepKey::BoardShaped => None,
            OnboardingStepKey::TaskCreated => {
                Some("[data-testid=\"swimlane-add-task\"]".to_owned())
            }
            OnboardingStepKey::DraggedToAutoSpawnLane => {
                let is_source = |lane: &&Shared<Swimlane>| {
                    let role = lane.role.as_ref().and_then(|role| role.known());
                    role == Some(SwimlaneRole::Todo) && !lane.is_ghost
                };
                let source = swimlanes.iter().find(is_source).map(|lane| &**lane);
                let columns: Vec<String> = [source, auto_spawn_lane]
                    .into_iter()
                    .flatten()
                    .map(column)
                    .collect();
                (!columns.is_empty()).then(|| columns.join(", "))
            }
            OnboardingStepKey::TaskDetailOpened => Some(auto_spawn_lane.map_or_else(
                || "[data-task-id]".to_owned(),
                |lane| format!("{} [data-task-id]", column(lane)),
            )),
        }
    }

    #[must_use]
    pub fn callout_title(self, auto_spawn_lane: Option<&Swimlane>) -> String {
        match self.key {
            OnboardingStepKey::DefaultsChosen => t!("Set your defaults"),
            OnboardingStepKey::BoardShaped => t!("Make the board yours"),
            OnboardingStepKey::TaskCreated => t!("Add your first task"),
            OnboardingStepKey::DraggedToAutoSpawnLane => match auto_spawn_lane {
                Some(lane) => t!("Drag a task into {laneName}", laneName = &lane.name),
                None => t!("Drag a task into a column that starts an agent"),
            },
            OnboardingStepKey::TaskDetailOpened => t!("Open the task"),
        }
    }

    #[must_use]
    pub fn callout_body(self, auto_spawn_lane: Option<&Swimlane>) -> String {
        match self.key {
            OnboardingStepKey::DefaultsChosen => t!(
                "Every task starts with these unless a column overrides them. Change any one and this step is done."
            ),
            OnboardingStepKey::BoardShaped => t!(
                "Rename a column, or give it a different icon, color, or agent. Click any column header to open this again."
            ),
            OnboardingStepKey::TaskCreated => t!(
                "Tasks start from this button. An agent can also create them for you through Kangentic's MCP server."
            ),
            OnboardingStepKey::DraggedToAutoSpawnLane => match auto_spawn_lane {
                Some(lane) => t!(
                    "{laneName} comes preset to start an agent, with the task's title and description as its prompt. Any column can start one; you set that in Board manager.",
                    laneName = &lane.name
                ),
                None => {
                    t!("No column starts an agent yet. Turn that on for a column in Board manager.")
                }
            },
            OnboardingStepKey::TaskDetailOpened => t!(
                "This is where the run lives: the agent's terminal, its changes, and a prompt to steer it. Moves to later columns carry this same conversation along."
            ),
        }
    }

    /// The step's name on the welcome screen, which names the column to drag to: `resolveStepLabel`.
    #[must_use]
    pub fn shown_label(self, auto_spawn_lane: Option<&Swimlane>) -> String {
        match auto_spawn_lane.filter(|_| self.key == OnboardingStepKey::DraggedToAutoSpawnLane) {
            Some(lane) => t!("Drag it to {laneName}", laneName = &lane.name),
            None => self.label.show(),
        }
    }
}

/// The first step after `after` that is not done. It goes on from the top, so a step that was left out comes back.
#[must_use]
pub fn resolve_next_step(
    is_done: impl Fn(OnboardingStepKey) -> bool,
    after: Option<OnboardingStepKey>,
) -> Option<&'static WalkthroughStepDefinition> {
    let start = WALKTHROUGH_STEPS
        .iter()
        .position(|step| Some(step.key) == after)
        .map_or(0, |at| at + 1);
    let (before, rest) = WALKTHROUGH_STEPS.split_at(start);
    rest.iter().chain(before).find(|step| !is_done(step.key))
}
