//! What a base names, and the Branch row.

use std::cell::{OnceCell, RefCell};
use std::rc::{Rc, Weak};

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::Message;
use kangentic_shared_types::{GitResolveRefResult, ProjectPathProbe};
use kangentic_ui_hooks::git::use_base_ref_kind::{
    BaseRefKind, BaseRefRow, BaseRefWindow, BaseRefs, short_ref_label, use_base_ref_kind,
};
use kangentic_ui_hooks::git::use_branch_settings::{
    BranchChoice, BranchSettings, BranchSettingsOptions, BranchSettingsPage, BranchSettingsState,
    use_branch_settings,
};
use kangentic_ui_hooks::window::Answer;
use kangentic_ui_stores::Subscription;
use kangentic_ui_utils_board::git_branches::{BranchSource, BranchesAnswer, GitBranches};
use kangentic_ui_utils_board::page::Spawn as _;
use kangentic_ui_utils_text::projects::project_probe::{ProjectPaths, ProjectProbes};
use serde_json::{Value, json};

use super::check;
use super::drawing::draw_twice;
use super::play::{FakeWindow, maybe_text, play, read};

impl BaseRefWindow for FakeWindow {
    fn resolve_ref(
        &self,
        reference: &str,
        project_id: Option<&str>,
        fetch_tag: bool,
    ) -> Answer<GitResolveRefResult> {
        let options = if fetch_tag {
            json!({ "fetchTag": true })
        } else {
            Value::Null
        };
        self.call(
            "git.resolveRef",
            &[json!(reference), json!(project_id), options],
        )
    }
}

impl BranchSource for FakeWindow {
    fn current_project_id(&self) -> Option<String> {
        self.project.borrow().clone()
    }

    fn list_branches(&self, project_id: Option<&str>) -> LocalBoxFuture<'static, BranchesAnswer> {
        let arguments: Vec<Value> = project_id.map(|id| json!(id)).into_iter().collect();
        self.call("git.listBranches", &arguments)
    }
}

impl ProjectPaths for FakeWindow {
    fn probe_path(
        &self,
        project_path: &str,
    ) -> LocalBoxFuture<'static, Result<ProjectPathProbe, CaughtError>> {
        self.call("projects.probePath", &[json!(project_path)])
    }
}

#[test]
fn a_commit_is_short() {
    check("short-ref-label", |case| {
        let reference: String = case.argument(0);
        let kind = case
            .raw_argument(1)
            .filter(|kind| kind.is_string())
            .map(read);
        short_ref_label(&reference, kind).to_owned()
    });
}

/// The base, the project and whether it shows.
type RowProps = (String, Option<String>, bool);

/// A row that shows what its base names.
struct Row {
    row: BaseRefRow,
    props: RefCell<RowProps>,
    shown: RefCell<Option<BaseRefKind>>,
    following: OnceCell<Subscription>,
}

impl Row {
    fn mount(window: &Rc<FakeWindow>, refs: &BaseRefs, props: RowProps) -> Rc<Self> {
        let row = Rc::new(Self {
            row: BaseRefRow::new(refs.clone()),
            props: RefCell::new(props),
            shown: RefCell::default(),
            following: OnceCell::new(),
        });
        let draws = Rc::downgrade(&row);
        let redraw = window.redraws(move || draws.upgrade().iter().for_each(|row| row.draw()));
        let _ = row.following.set(row.row.on_change(move || redraw()));
        row.draw();
        row
    }

    fn draw(&self) {
        let (reference, project_id, enabled) = self.props.borrow().clone();
        self.shown
            .replace(self.row.draw(&reference, project_id.as_deref(), enabled));
        self.row.after_draw();
    }
}

#[test]
fn a_base_names_what_it_did() {
    check("base-refs", |case| {
        let steps: Vec<Vec<Value>> = case.argument(0);
        let window = Rc::new(FakeWindow::default());
        window.project.replace(Some("a".to_owned()));
        let refs = BaseRefs::new(Rc::<FakeWindow>::clone(&window));
        let rows: RefCell<IndexMap<String, Rc<Row>>> = RefCell::default();
        play(&window, &steps, |name, values| {
            let text = |index: usize| values.get(index).and_then(maybe_text);
            match name {
                "ask" => {
                    let fetch_tag = values.get(3) == Some(&json!(true));
                    let answer = refs.resolve(&text(1).unwrap(), text(2).as_deref(), fetch_tag);
                    let (notes, asker) = (Rc::clone(&window), values[0].clone());
                    window.spawn(Box::pin(async move {
                        notes.note(match answer.await {
                            Ok(result) => json!(["answered", asker, result]),
                            Err(error) => json!(["failed", asker, error.message]),
                        });
                    }));
                }
                "show" => {
                    let enabled = values.get(3) != Some(&json!(false));
                    let props = (text(1).unwrap(), text(2), enabled);
                    let known = rows.borrow().get(&text(0).unwrap()).cloned();
                    if let Some(row) = known {
                        row.props.replace(props);
                        row.draw();
                    } else {
                        let row = Row::mount(&window, &refs, props);
                        rows.borrow_mut().insert(text(0).unwrap(), row);
                    }
                }
                "hide" => drop(rows.borrow_mut().shift_remove(&text(0).unwrap())),
                "project" => drop(window.project.replace(text(0))),
                "look" => {
                    let rows = rows.borrow();
                    let shown = rows
                        .iter()
                        .map(|(name, row)| json!([name, *row.shown.borrow()]));
                    window.note(json!(["shown", shown.collect::<Vec<_>>()]));
                }
                other => unreachable!("{other}"),
            }
        })
    });
}

/// The state of a Branch row, with the options it was drawn with last.
struct DrawnRow {
    settings: BranchSettings,
    options: RefCell<BranchSettingsOptions>,
    shown: Rc<RefCell<Option<BranchSettingsState>>>,
    following: OnceCell<[Subscription; 2]>,
}

fn branch_settings_page(window: &Rc<FakeWindow>) -> BranchSettingsPage {
    BranchSettingsPage {
        window: Rc::<FakeWindow>::clone(window),
        branches: Rc::new(GitBranches::new(
            Rc::<FakeWindow>::clone(window),
            Rc::<FakeWindow>::clone(window),
            Rc::<FakeWindow>::clone(window),
        )),
        probes: ProjectProbes::new(
            Rc::<FakeWindow>::clone(window),
            Rc::<FakeWindow>::clone(window),
            Rc::<FakeWindow>::clone(window),
        ),
        base_refs: BaseRefs::new(Rc::<FakeWindow>::clone(window)),
    }
}

impl DrawnRow {
    fn mount(
        window: &Rc<FakeWindow>,
        choice: BranchChoice,
        options: BranchSettingsOptions,
    ) -> Rc<Self> {
        let row = Rc::new(Self {
            settings: BranchSettings::new(branch_settings_page(window), choice),
            options: RefCell::new(options),
            shown: Rc::default(),
            following: OnceCell::new(),
        });
        let draws: Weak<Self> = Rc::downgrade(&row);
        let redraw = window.redraws(move || draws.upgrade().iter().for_each(|row| row.draw()));
        let _ = row.following.set(row.settings.on_change(move || redraw()));
        row.draw();
        row
    }

    fn draw(&self) {
        self.shown
            .replace(Some(self.settings.draw(&self.options.borrow())));
        self.settings.after_draw();
    }
}

fn choice(value: &Value) -> BranchChoice {
    BranchChoice {
        base_branch: read(&value["baseBranch"]),
        custom_branch_name: read(&value["customBranchName"]),
        use_worktree: read(&value["useWorktree"]),
    }
}

/// Puts the changed options over the known ones.
fn change_options(options: &mut BranchSettingsOptions, change: &Value) {
    for (name, value) in change.as_object().unwrap() {
        match name.as_str() {
            "title" => options.title = read(value),
            "worktreesEnabled" => options.worktrees_enabled = read(value),
            "defaultBaseBranch" => options.default_base_branch = read(value),
            "active" => options.active = read(value),
            "probesFolder" => options.probes_folder = read(value),
            "projectPath" => options.project_path = read(value),
            "projectId" => options.project_id = read(value),
            "remoteAgent" => options.remote_agent = read(value),
            // It counts only in the first drawing.
            "initial" => {}
            other => unreachable!("{other}"),
        }
    }
}

#[test]
fn a_branch_row_shows_what_it_did() {
    check("components/branch-settings", |case| {
        let steps: Vec<Vec<Value>> = case.argument(0);
        let window = Rc::new(FakeWindow::default());
        window.project.replace(Some("a".to_owned()));
        let row: RefCell<Option<Rc<DrawnRow>>> = RefCell::default();
        // What was drawn last stays when the row goes.
        let last_shown = RefCell::default();
        play(&window, &steps, |name, values| {
            if name == "mount" {
                let mut options = BranchSettingsOptions {
                    title: "Fix login".to_owned(),
                    worktrees_enabled: true,
                    default_base_branch: "main".to_owned(),
                    active: true,
                    project_path: Some("/repo".to_owned()),
                    ..BranchSettingsOptions::default()
                };
                let change = values.first().cloned().unwrap_or_else(|| json!({}));
                change_options(&mut options, &change);
                let initial = change.get("initial").map(choice).unwrap_or_default();
                let mounted = DrawnRow::mount(&window, initial, options);
                last_shown.replace(Rc::clone(&mounted.shown));
                row.replace(Some(mounted));
                return;
            }
            let own_row = || row.borrow().clone().unwrap();
            match name {
                "unmount" => drop(row.take()),
                "options" => {
                    let row = own_row();
                    change_options(&mut row.options.borrow_mut(), &values[0]);
                    row.draw();
                }
                "base" => own_row()
                    .settings
                    .set_base_branch(values[0].as_str().unwrap()),
                "name" => own_row()
                    .settings
                    .set_custom_branch_name(values[0].as_str().unwrap()),
                "worktree" => own_row().settings.set_use_worktree(values[0].as_bool()),
                "reset" => own_row().settings.reset(choice(&values[0])),
                "look" => {
                    let shown = Rc::clone(&last_shown.borrow());
                    let shown = shown.borrow();
                    let shown = shown.as_ref().unwrap();
                    let error = shown.branch_name_error.map(Message::show);
                    window.note(json!(["shown", {
                        "baseBranch": shown.base_branch,
                        "customBranchName": shown.custom_branch_name,
                        "useWorktree": shown.use_worktree,
                        "effectiveWorktree": shown.effective_worktree,
                        "worktreesEnabled": shown.worktrees_enabled,
                        "effectiveBaseBranch": shown.effective_base_branch,
                        "defaultBaseBranch": shown.default_base_branch,
                        "branchPlaceholder": shown.branch_placeholder,
                        "branchHint": shown.branch_hint,
                        "branchExists": shown.branch_exists,
                        "branchNameError": error.unwrap_or_default(),
                        "blocker": shown.blocker,
                    }]));
                }
                other => unreachable!("{other}"),
            }
        })
    });
}

#[test]
fn the_hooks_of_a_branch_are_drawn() {
    let window = Rc::new(FakeWindow::default());
    let page = branch_settings_page(&window);
    let refs = page.base_refs.clone();
    draw_twice(
        |dom| dom.with_root_context(refs),
        || assert_eq!(use_base_ref_kind("v1", None, true), None),
    );
    draw_twice(
        |dom| dom.with_root_context(page),
        || {
            let options = BranchSettingsOptions {
                default_base_branch: "main".to_owned(),
                ..BranchSettingsOptions::default()
            };
            let shown = use_branch_settings(BranchChoice::default(), &options);
            assert_eq!(shown.default_base_branch, "main");
        },
    );
}
