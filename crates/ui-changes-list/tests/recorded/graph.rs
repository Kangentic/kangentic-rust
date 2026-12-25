//! The commit graph: its first drawing beside `fixtures/record/graph.tsx`, and what it asks and when.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::git::CommitGraph;
use kangentic_core_link::Failure;
use kangentic_shared_types::{GitCommitGraphCommit, GitCommitGraphResult, PRChecks, Task};
use kangentic_ui_changes_list::commit_graph_panel::{Commits, LoadedCommits, StaticCommitHistory};
use kangentic_ui_changes_list::commit_graph_svg::lane_color;
use kangentic_ui_changes_list::outside::{Outside, use_outside_provider};
use kangentic_ui_changes_list::{CommitGraphPanel, CommitGraphSvg};
use kangentic_ui_common::outside as common;
use kangentic_ui_hooks::commit_graph_layout::{CommitGraphInputCommit, layout_commit_graph};
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_stores::{Shared, Subscription};
use serde_json::{Value, json};

use crate::{Around, cases, drawn};

/// `DEFAULT_TASK` of the recordings, which no case of the graph has among its inputs.
fn task(change: &Value) -> Shared<Task> {
    let case = cases("pull-request-section").remove(0);
    let mut task: Value = case.argument(0);
    for (name, value) in change.as_object().unwrap() {
        task[name] = value.clone();
    }
    Shared::new(serde_json::from_value(task).unwrap())
}

fn history(given: &Value) -> Option<StaticCommitHistory> {
    let commits: Vec<GitCommitGraphCommit> = serde_json::from_value(given.get("commits")?.clone()).unwrap();
    Some(StaticCommitHistory {
        commits: Commits::new(commits),
        truncated: given["truncated"].as_bool().unwrap(),
        web_provider_name: given["webProviderName"].as_str().map(str::to_owned),
    })
}

#[test]
fn draws_the_lanes_and_the_rows() {
    for case in cases("lane-color") {
        case.assert_returns(&lane_color(case.argument(0)));
    }
    for case in cases("commit-graph-svg") {
        let commits: Vec<CommitGraphInputCommit> = case.argument(0);
        let layout = Shared::new(layout_commit_graph(&commits));
        let tip_hash: Option<String> = case.argument(1);
        let max_lanes: Option<usize> = case.argument(2);
        case.assert_returns(&drawn(move || {
            rsx! {
                CommitGraphSvg { layout: layout.clone(), tip_hash: tip_hash.clone(), max_lanes }
            }
        }));
    }
    for case in cases("commit-graph-panel") {
        let static_history = history(&case.argument(0));
        let selected_commit: Option<String> = case.argument(1);
        let compact: bool = case.argument(2);
        let task = task(&json!({ "pr_number": 12, "head_sha": "aaaaaaaaaa" }));
        case.assert_returns(&drawn(move || {
            rsx! {
                CommitGraphPanel {
                    project_path: "/mock/project",
                    base_branch: "main",
                    task: task.clone(),
                    on_select_commit: |_| {},
                    selected_commit: selected_commit.clone(),
                    compact,
                    static_history: static_history.clone(),
                }
            }
        }));
    }
}

type Hears = Rc<RefCell<Vec<Rc<dyn Fn()>>>>;

/// A window whose folder changes when a test says so.
#[derive(Clone, Default)]
struct Watched(Hears);

impl Watched {
    fn change(&self) {
        let hears = self.0.borrow().clone();
        hears.iter().for_each(|run| run());
    }
}

impl Outside for Watched {
    fn pr_fix_count(&self, _: &Task, _: Option<&PRChecks>) -> usize {
        0
    }

    fn on_diff_changed(&self, run: Box<dyn Fn()>) -> Subscription {
        let run: Rc<dyn Fn()> = Rc::from(run);
        self.0.borrow_mut().push(Rc::clone(&run));
        let hears = Rc::clone(&self.0);
        Subscription::new(move || hears.borrow_mut().retain(|other| !Rc::ptr_eq(other, &run)))
    }
}

type Answers = Rc<RefCell<Result<GitCommitGraphResult, Failure>>>;

/// How many commits were heard, and whether there are more.
type Heard = Rc<RefCell<Vec<(usize, bool)>>>;

#[derive(Clone, Props)]
struct StandProps {
    core: Core,
    watched: Watched,
    heard: Heard,
    base_branch: Rc<RefCell<String>>,
    static_history: Rc<RefCell<Option<StaticCommitHistory>>>,
    is_there: Rc<Cell<bool>>,
}

impl PartialEq for StandProps {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

#[expect(non_snake_case, reason = "a component")]
fn Stand(props: StandProps) -> Element {
    let (core, watched, heard) = (props.core.clone(), props.watched.clone(), props.heard.clone());
    use_core_provider(move || core);
    common::use_outside_provider(|| Rc::new(Around::default()));
    use_outside_provider(move || Rc::new(watched));
    let task = use_hook(|| task(&json!({ "pr_number": 12, "head_sha": "b" })));
    if !props.is_there.get() {
        return rsx! {};
    }
    rsx! {
        CommitGraphPanel {
            project_path: "/mock/project",
            worktree_path: "/mock/worktree",
            base_branch: props.base_branch.borrow().clone(),
            task,
            on_select_commit: |_| {},
            compact: true,
            static_history: props.static_history.borrow().clone(),
            on_loaded: move |loaded: LoadedCommits| {
                heard.borrow_mut().push((loaded.commits.len(), loaded.truncated));
            },
        }
    }
}

struct Page {
    dom: VirtualDom,
    fake: FakeCore,
    answers: Answers,
    props: StandProps,
}

impl Page {
    fn new(
        answer: Result<GitCommitGraphResult, Failure>,
        static_history: Option<StaticCommitHistory>,
    ) -> Self {
        let fake = FakeCore::default();
        let answers = Rc::new(RefCell::new(answer));
        fake.answer({
            let answers = Rc::clone(&answers);
            move |_: CommitGraph| answers.borrow().clone()
        });
        let props = StandProps {
            core: Core::new(fake.clone()),
            watched: Watched::default(),
            heard: Heard::default(),
            base_branch: Rc::new(RefCell::new("main".to_owned())),
            static_history: Rc::new(RefCell::new(static_history)),
            is_there: Rc::new(Cell::new(true)),
        };
        let mut dom = VirtualDom::new_with_props(Stand, props.clone());
        dom.rebuild_in_place();
        Self {
            dom,
            fake,
            answers,
            props,
        }
    }

    fn settle(&mut self) {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        while std::pin::pin!(self.dom.wait_for_work())
            .poll(&mut context)
            .is_ready()
        {
            self.dom.render_immediate(&mut dioxus::core::NoOpMutations);
        }
    }

    fn draw_again(&mut self) {
        self.dom.mark_dirty(ScopeId::APP);
        self.settle();
    }

    /// Something in the folder changed, and the answer is this one from now on.
    fn change(&mut self, answer: Result<GitCommitGraphResult, Failure>) {
        drop(self.answers.replace(answer));
        self.props.watched.change();
        self.settle();
    }

    fn html(&self) -> String {
        dioxus_ssr::render(&self.dom)
    }

    fn rows(&self) -> usize {
        self.html().matches("data-testid=\"commit-graph-row\"").count()
    }

    fn heard(&self) -> Vec<(usize, bool)> {
        self.props.heard.take()
    }
}

fn graph(hashes: &[&str], truncated: bool) -> GitCommitGraphResult {
    let commit = |hash: &&str| json!({ "hash": hash, "shortHash": hash, "parents": [], "authorName": "Ada", "authorTimestamp": "", "subject": "s" });
    let commits: Vec<Value> = hashes.iter().map(commit).collect();
    serde_json::from_value(json!({
        "commits": commits, "tipHash": hashes.first(), "baseHash": hashes.last(), "mergeBaseHash": null,
        "currentBranch": null, "truncated": truncated,
    }))
    .unwrap()
}

fn failure() -> Failure {
    Failure::new("Error", "git is not there")
}

#[test]
fn reads_the_commits_and_marks_the_refs() {
    let mut page = Page::new(Ok(graph(&["a", "b", "c"], true)), None);
    assert!(page.html().contains("commit-graph-skeleton"));
    page.settle();
    let input =
        json!({ "worktreePath": "/mock/worktree", "projectPath": "/mock/project", "baseBranch": "main" });
    let asked = page.fake.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].1, json!({ "input": input }));
    assert_eq!((page.rows(), page.heard()), (3, vec![(3, true)]));
    let html = page.html();
    for mark in ["commit-ref-badge", "commit-ref-dot-base", "commit-ref-dot-pr"] {
        assert_eq!(html.matches(mark).count(), 1, "{mark}");
    }
    assert!(html.contains("Showing latest 3 commits."));

    // Another base is read again, and the same one is not.
    page.draw_again();
    assert_eq!(page.fake.asked().len(), 1);
    page.props.base_branch.replace("develop".to_owned());
    page.draw_again();
    let asked = page.fake.asked();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[1].1["input"]["baseBranch"], "develop");
}

#[test]
fn a_change_reads_again_and_a_failure_keeps_what_shows() {
    let mut page = Page::new(Ok(graph(&["a"], false)), None);
    page.settle();
    page.change(Ok(graph(&["b", "a"], false)));
    assert_eq!((page.rows(), page.heard()), (2, vec![(1, false), (2, false)]));
    page.change(Err(failure()));
    assert_eq!((page.rows(), page.heard()), (2, vec![]));

    // Nothing is heard once it is gone.
    page.props.is_there.set(false);
    page.draw_again();
    assert!(page.props.watched.0.borrow().is_empty());
}

#[test]
fn a_first_read_that_failed_shows_an_empty_list() {
    let mut page = Page::new(Err(failure()), None);
    page.settle();
    assert_eq!(page.heard(), [(0, false)]);
    assert!(page.html().contains("No git history available."));

    let on_a_branch = GitCommitGraphResult {
        current_branch: Some("feature".to_owned()),
        ..graph(&[], false)
    };
    page.change(Ok(on_a_branch));
    assert!(page.html().contains("No commits on this branch yet."));
}

#[test]
fn a_finished_tasks_commits_are_never_read() {
    let given = |hashes: &[&str]| StaticCommitHistory {
        commits: Commits::new(graph(hashes, false).commits),
        truncated: false,
        web_provider_name: None,
    };
    let mut page = Page::new(Ok(graph(&["x"], false)), Some(given(&["a", "b"])));
    page.settle();
    assert!(page.props.watched.0.borrow().is_empty());
    page.draw_again();
    assert_eq!((page.rows(), page.heard()), (2, vec![(2, false)]));
    assert!(!page.html().contains("commit-ref-"), "no commit is marked");
    page.props.static_history.replace(Some(given(&["a"])));
    page.draw_again();
    assert_eq!((page.rows(), page.heard()), (1, vec![(1, false)]));
    assert!(page.fake.asked().is_empty());
}
