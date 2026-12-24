//! The Branch row of a new task and of a task's form, with everything that follows from it.
//!
//! It reads no store. A task's form can show a task of a project that is not open, so the caller names the project.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::core::{queue_effect, use_hook};
use dioxus::prelude::use_context;
use kangentic_i18n::{Message, msg};
use kangentic_shared_domain::git::{is_valid_git_branch_name, task_uses_worktree};
use kangentic_shared_domain::js;
use kangentic_shared_domain::utils::{compute_auto_branch_name, slugify};
use kangentic_shared_types::{GitResolveRefResultOkKind, ProjectPathProbe};
use kangentic_ui_helpers_board::git_branches::GitBranches;
use kangentic_ui_helpers_text::project_probe::ProjectProbes;
use kangentic_ui_helpers_text::worktree_placement::{
    BranchHintInput, HintPart, WorktreeBlocker, WorktreeProbe, compute_branch_hint, resolve_worktree_blocker,
};
use kangentic_ui_stores::Subscription;

use crate::reactive::{Effect, Live, use_live};
use crate::use_base_ref_kind::{BaseRefKind, BaseRefRow, BaseRefs, short_ref_label};
use crate::window::HooksWindow;

/// How long a slug in a branch name can be: the default of `slugify`.
const SLUG_LENGTH: usize = 20;

/// What the person sets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BranchChoice {
    pub base_branch: String,
    pub custom_branch_name: String,
    /// `None` is a worktree while the project has them on.
    pub use_worktree: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BranchSettingsOptions {
    /// The branch name that shows until one is typed comes from it.
    pub title: String,
    pub worktrees_enabled: bool,
    pub default_base_branch: String,
    /// Whether the settings can still be changed. Only then the branches are asked for.
    pub active: bool,
    /// Whether to look at the project's folder. `None` is the same as `active`. The form also looks for a task that
    /// left To Do without a worktree, because it still offers one.
    pub probes_folder: Option<bool>,
    /// The folder of the project the task is in.
    pub project_path: Option<String>,
    /// The project whose branches count. `None` is the open one.
    pub project_id: Option<String>,
    /// Whether the agent runs on a server, in a folder there.
    pub remote_agent: bool,
}

/// What the Branch row works with. The root makes one and gives it as a context.
#[derive(Clone)]
pub struct BranchSettingsPage {
    pub window: Rc<dyn HooksWindow>,
    pub branches: Rc<GitBranches>,
    pub probes: Rc<ProjectProbes>,
    pub base_refs: BaseRefs,
}

#[derive(Clone, Default, PartialEq)]
struct Form {
    choice: BranchChoice,
    known_branches: Rc<HashSet<String>>,
    probe: Option<Rc<ProjectPathProbe>>,
}

struct Inner {
    page: BranchSettingsPage,
    form: Live<Form>,
    base_ref: BaseRefRow,
    drawn: RefCell<BranchSettingsOptions>,
    /// Runs while the branches are wanted, with the project they are of.
    lists_branches: Effect<Option<Option<String>>>,
    /// Runs while the folder counts, with its path.
    probes_folder: Effect<Option<String>>,
}

/// What the person has set in one Branch row. A clone is the same one.
#[derive(Clone)]
pub struct BranchSettings(Rc<Inner>);

/// The Branch row as it is drawn.
pub struct BranchSettingsState {
    /// Changes what is set.
    pub settings: BranchSettings,
    pub base_branch: String,
    pub custom_branch_name: String,
    pub use_worktree: Option<bool>,
    /// Whether the task gets a worktree, by the same rule as its start.
    pub effective_worktree: bool,
    /// Whether the project has worktrees on. Without them there is no choice to show.
    pub worktrees_enabled: bool,
    pub effective_base_branch: String,
    pub default_base_branch: String,
    pub branch_placeholder: String,
    pub branch_hint: Vec<HintPart>,
    /// Whether a branch with the typed name is there already.
    pub branch_exists: bool,
    pub branch_name_error: Option<Message>,
    pub blocker: Option<WorktreeBlocker>,
}

/// A branch has to be named to start from a tag or a commit in the project's folder: checking either out there
/// would leave the folder on no branch, and the main process refuses to.
fn branch_name_error(
    branch_name: &str,
    runs_in_project_folder: bool,
    base_ref: Option<&BaseRefKind>,
) -> Option<Message> {
    if !branch_name.is_empty() {
        return (!is_valid_git_branch_name(branch_name)).then(|| msg!("Invalid git branch name"));
    }
    match base_ref.filter(|_| runs_in_project_folder)?.kind {
        GitResolveRefResultOkKind::Branch => None,
        GitResolveRefResultOkKind::Tag => {
            Some(msg!("Name a branch to start from a tag in the project folder"))
        }
        GitResolveRefResultOkKind::Commit => {
            Some(msg!("Name a branch to start from a commit in the project folder"))
        }
    }
}

fn first_non_empty<'a>(texts: &[&'a str]) -> &'a str {
    let mut texts = texts.iter().copied();
    texts.find(|text| !text.is_empty()).unwrap_or_default()
}

/// Ends the wait for an answer when it is dropped.
fn until_dropped() -> (Rc<Cell<bool>>, Subscription) {
    let is_over = Rc::new(Cell::new(false));
    let ends = Rc::clone(&is_over);
    (is_over, Subscription::new(move || ends.set(true)))
}

impl BranchSettings {
    #[must_use]
    pub fn new(page: BranchSettingsPage, initial: BranchChoice) -> Self {
        let form = Live::default();
        form.set(|form: &mut crate::reactive::Whole<Form>| form.0.choice = initial);
        Self(Rc::new(Inner {
            base_ref: BaseRefRow::new(page.base_refs.clone()),
            form,
            page,
            drawn: RefCell::default(),
            lists_branches: Effect::default(),
            probes_folder: Effect::default(),
        }))
    }

    fn change(&self, change: impl FnOnce(&mut BranchChoice)) {
        self.0.form.set(|form| change(&mut form.0.choice));
    }

    pub fn set_base_branch(&self, base_branch: &str) {
        self.change(|choice| base_branch.clone_into(&mut choice.base_branch));
    }

    pub fn set_custom_branch_name(&self, name: &str) {
        self.change(|choice| name.clone_into(&mut choice.custom_branch_name));
    }

    pub fn set_use_worktree(&self, use_worktree: Option<bool>) {
        self.change(|choice| choice.use_worktree = use_worktree);
    }

    pub fn reset(&self, next: BranchChoice) {
        self.change(|choice| *choice = next);
    }

    /// Calls `run` when it has to be drawn again, until what comes back is dropped.
    pub fn on_change(&self, run: impl Fn() + 'static) -> [Subscription; 2] {
        let run = Rc::new(run);
        let of_form = Rc::clone(&run);
        [
            self.0.form.subscribe(move |_, _| of_form()),
            self.0.base_ref.on_change(move || run()),
        ]
    }

    /// The row as it is now, without asking anything.
    pub fn draw(&self, options: &BranchSettingsOptions) -> BranchSettingsState {
        self.0.drawn.replace(options.clone());
        let form = &self.0.form.get().0;
        let choice = &form.choice;
        let base_branch = js::trim(&choice.base_branch);
        let branch_name = js::trim(&choice.custom_branch_name);
        let effective_worktree = task_uses_worktree(options.worktrees_enabled, choice.use_worktree);
        let effective_base_branch = first_non_empty(&[base_branch, &options.default_base_branch, "main"]);
        let probe = form.probe.as_deref();
        let blocker = resolve_worktree_blocker(probe.map(WorktreeProbe::from), options.remote_agent);
        let branch_exists = !branch_name.is_empty() && form.known_branches.contains(branch_name);
        let base_ref =
            self.0
                .base_ref
                .draw(&choice.base_branch, options.project_id.as_deref(), options.active);
        let in_worktree = effective_worktree && blocker.is_none();
        let branch_placeholder = if in_worktree {
            let slug = slugify(js::trim(&options.title), SLUG_LENGTH);
            compute_auto_branch_name(first_non_empty(&[&slug, "task-title"]), "ab12cd34")
        } else {
            effective_base_branch.to_owned()
        };
        let base_kind = base_ref.as_ref().map(|base_ref| base_ref.kind);
        BranchSettingsState {
            settings: self.clone(),
            base_branch: choice.base_branch.clone(),
            custom_branch_name: choice.custom_branch_name.clone(),
            use_worktree: choice.use_worktree,
            effective_worktree,
            worktrees_enabled: options.worktrees_enabled,
            effective_base_branch: effective_base_branch.to_owned(),
            default_base_branch: options.default_base_branch.clone(),
            branch_placeholder,
            branch_hint: compute_branch_hint(&BranchHintInput {
                custom_branch_name: choice.custom_branch_name.clone(),
                branch_exists,
                effective_worktree,
                effective_base_branch: short_ref_label(effective_base_branch, base_kind).to_owned(),
                base_branch_pinned: !base_branch.is_empty(),
                current_branch: probe.and_then(|probe| probe.current_branch.clone()),
                blocker,
            }),
            branch_exists,
            branch_name_error: branch_name_error(branch_name, !in_worktree, base_ref.as_ref()),
            blocker,
        }
    }

    /// Asks for what the drawn row needs.
    pub fn after_draw(&self) {
        let inner = &self.0;
        let options = inner.drawn.borrow().clone();
        let window = &inner.page.window;
        let project = options.active.then_some(options.project_id);
        inner.lists_branches.update(project, |project| {
            let answer = inner.page.branches.fetch(project.as_ref()?.as_deref());
            let ((is_over, listing), form) = (until_dropped(), inner.form.clone());
            window.spawn(Box::pin(async move {
                // A branch that is only on this computer counts too: a task with its name gets that branch.
                let branches = answer.await.unwrap_or_default();
                if !is_over.get() {
                    let names = branches.into_iter().map(|branch| branch.name).collect();
                    form.set(|form| form.0.known_branches = Rc::new(names));
                }
            }));
            Some(listing)
        });
        let probes_folder = options.probes_folder.unwrap_or(options.active);
        let folder = options
            .project_path
            .filter(|path| probes_folder && !path.is_empty());
        inner.probes_folder.update(folder, |folder| {
            let answer = inner.page.probes.fetch(folder.as_ref()?);
            let ((is_over, probing), form) = (until_dropped(), inner.form.clone());
            window.spawn(Box::pin(async move {
                let probe = answer.await.ok();
                if !is_over.get() {
                    form.set(|form| form.0.probe = probe);
                }
            }));
            Some(probing)
        });
        inner.base_ref.after_draw();
    }
}

/// The state of a Branch row: `useBranchSettings`. `initial` counts when it is drawn the first time.
#[must_use]
pub fn use_branch_settings(initial: BranchChoice, options: &BranchSettingsOptions) -> BranchSettingsState {
    let settings = use_hook(|| BranchSettings::new(use_context(), initial));
    let _ = use_live(&settings.0.form);
    let _ = use_live(&settings.0.base_ref.resolved);
    let state = settings.draw(options);
    queue_effect(move || settings.after_draw());
    state
}
