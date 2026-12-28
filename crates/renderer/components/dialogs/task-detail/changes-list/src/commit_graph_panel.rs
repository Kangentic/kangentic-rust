//! The commits of a branch, each on a row that selects it: `CommitGraphPanel.tsx`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::git::CommitGraph;
use kangentic_i18n::t;
use kangentic_shared_types::{
    GitCommitGraphCommit, GitCommitGraphInput, GitCommitGraphResult, GitTaskChangesEmptyReason,
    Number, Task,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::messages::open_external;
use kangentic_ui_common::page;
use kangentic_ui_hooks::commit_graph_layout::{
    CommitGraphInputCommit, CommitGraphLayout, layout_commit_graph,
};
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_kit::icon::GIT_BRANCH;
use kangentic_ui_kit::link::Core;
use kangentic_ui_kit::{Icon, use_core};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::screen::{Life, Screens, ask, use_effect_on};
use kangentic_ui_task_detail::completed::completed_changes_empty::empty_reason_copy;

use crate::commit_graph_svg::{CommitGraphSvg, ROW_HEIGHT_PX, lane_color};
use crate::outside::use_outside;

/// In the narrow list the lanes after these are cut off.
const COMPACT_MAX_LANES: usize = 3;

pub type Commits = Shared<Vec<GitCommitGraphCommit>>;

/// The commits of a finished task, all of them. There is no checkout then, so nothing is read or watched, and no
/// commit is marked as the tip, the base or the pull request's.
#[derive(Debug, Clone, PartialEq)]
pub struct StaticCommitHistory {
    pub commits: Commits,
    pub truncated: bool,
    /// Whose page a commit's address opens, such as GitHub.
    pub web_provider_name: Option<String>,
}

/// Commits that were read, for whoever counts them.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedCommits {
    pub commits: Commits,
    /// Whether there are more than those.
    pub truncated: bool,
}

/// What was read of a checkout, with its commits apart so that they are compared by where they are.
#[derive(Clone, PartialEq)]
struct Graph {
    commits: Commits,
    rest: Shared<GitCommitGraphResult>,
}

/// Reads the commits. The one that answers last shows, as in the original.
struct Reader {
    core: Core,
    screens: Screens,
    life: Life,
    of: RefCell<GitCommitGraphInput>,
    on_loaded: Cell<Option<EventHandler<LoadedCommits>>>,
    has_read: Cell<bool>,
    result: Signal<Option<Graph>>,
    is_loaded: Signal<bool>,
}

impl Reader {
    fn tell(&self, commits: Commits, truncated: bool) {
        if let Some(on_loaded) = self.on_loaded.get() {
            on_loaded.call(LoadedCommits { commits, truncated });
        }
    }

    fn read(self: &Rc<Self>) {
        let message = CommitGraph {
            input: self.of.borrow().clone(),
        };
        let screens = self.screens.clone();
        let answer = ask(&self.core, move |work| screens.spawn(work), message);
        let this = Rc::clone(self);
        self.screens.spawn(async move {
            let answer = answer.await;
            if !this.life.is_over() {
                this.take(answer.ok());
            }
        });
    }

    /// A read that failed leaves what shows. Only when nothing was ever read does the list become empty.
    fn take(&self, answer: Option<GitCommitGraphResult>) {
        let (mut result, mut is_loaded) = (self.result, self.is_loaded);
        match answer {
            Some(mut next) => {
                let commits = Commits::new(std::mem::take(&mut next.commits));
                let truncated = next.truncated;
                result.set(Some(Graph {
                    commits: commits.clone(),
                    rest: Shared::new(next),
                }));
                self.has_read.set(true);
                is_loaded.set(true);
                self.tell(commits, truncated);
            }
            None if !self.has_read.get() => {
                is_loaded.set(true);
                self.tell(Commits::default(), false);
            }
            None => {}
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Tip,
    Base,
    Pr,
}

fn ref_badge(label: String, tone: Tone) -> Element {
    let class = match tone {
        Tone::Tip => {
            "shrink-0 rounded border px-1 py-px text-[11px] font-medium leading-none border-active text-active"
        }
        Tone::Pr => {
            "shrink-0 rounded border px-1 py-px text-[11px] font-medium leading-none border-edge text-fg-secondary"
        }
        Tone::Base => {
            "shrink-0 rounded border px-1 py-px text-[11px] font-medium leading-none border-edge-subtle text-fg-faint"
        }
    };
    rsx! {
        span { "data-testid": "commit-ref-badge", class, {label} }
    }
}

/// The short hash. It is a button of its own when the commit has a page somewhere.
fn commit_hash(
    core: &Core,
    commit: &GitCommitGraphCommit,
    color: Option<&'static str>,
    provider_name: Option<&str>,
) -> Element {
    let short_hash = commit.short_hash.clone();
    let web_url = commit
        .web_url
        .clone()
        .flatten()
        .filter(|url| !url.is_empty());
    let provider_name = provider_name.filter(|name| !name.is_empty());
    let (Some(web_url), Some(provider_name)) = (web_url, provider_name) else {
        return rsx! {
            span { class: "shrink-0 font-mono text-[11px]", color, {short_hash} }
        };
    };
    let name = t!(
        "Open {shortHash} on {providerName}",
        shortHash = short_hash.as_str(),
        providerName = provider_name
    );
    let core = core.clone();
    rsx! {
        Tooltip {
            label: t!("Open on {providerName}", providerName = provider_name),
            draw: move |tip: Vec<Attribute>| {
                let (core, web_url) = (core.clone(), web_url.clone());
                rsx! {
                    button {
                        r#type: "button",
                        onclick: move |event| {
                            page::stop(&event);
                            open_external(&core, web_url.clone());
                        },
                        "aria-label": name.clone(),
                        class: "pointer-events-auto relative shrink-0 rounded font-mono text-[11px] underline-offset-2 hover:underline focus:outline-none focus-visible:ring-1 focus-visible:ring-accent",
                        color,
                        "data-testid": "commit-hash-link",
                        ..tip,
                        {short_hash.clone()}
                    }
                }
            },
        }
    }
}

fn skeleton(row_padding: &'static str) -> Element {
    rsx! {
        div { class: "flex h-full min-h-0 flex-col", "data-testid": "commit-graph-panel",
            div { class: "flex-1 overflow-hidden", "data-testid": "commit-graph-skeleton",
                for index in 0..4 {
                    div {
                        key: "{index}",
                        class: "flex items-center gap-2 border-b border-edge-subtle {row_padding}",
                        style: "height:{ROW_HEIGHT_PX}px;opacity:{1.0 - f64::from(index) * 0.2}",
                        span { class: "h-2.5 w-2.5 flex-shrink-0 rounded-full bg-surface-hover animate-pulse" }
                        span { class: "flex-1 space-y-1.5",
                            span { class: "block h-3 w-3/4 rounded bg-surface-hover animate-pulse" }
                            span { class: "block h-2.5 w-1/2 rounded bg-surface-hover animate-pulse" }
                        }
                    }
                }
            }
        }
    }
}

/// What the rows say besides their commit.
struct Marks {
    tip_hash: Option<String>,
    base_hash: Option<String>,
    pr_hash: Option<String>,
    pr_number: Option<Number>,
    base_branch: String,
    provider_name: Option<String>,
    compact: bool,
    time: LocalTime,
}

impl Marks {
    fn pr_label(&self) -> String {
        t!(
            "PR #{prNumber}",
            prNumber = self.pr_number.map_or(0.0, Number::get)
        )
    }
}

/// The whole row is a button that lies under its text, because the hash is a button too and one cannot be inside
/// another.
fn commit_row(
    core: &Core,
    commit: &GitCommitGraphCommit,
    color: Option<&'static str>,
    is_selected: bool,
    marks: &Marks,
    on_select: impl Fn() + Clone + 'static,
) -> Element {
    let is_tip = marks.tip_hash.as_ref() == Some(&commit.hash);
    let is_base = marks.base_hash.as_ref() == Some(&commit.hash);
    let is_pr = marks.pr_hash.as_ref() == Some(&commit.hash);
    let name = format!("{} {}", commit.short_hash, commit.subject);
    let detail = marks.compact.then(|| {
        let base = is_base.then(|| {
            t!(
                "Base: {baseBranch}",
                baseBranch = marks.base_branch.as_str()
            )
        });
        let pr = is_pr.then(|| marks.pr_label());
        let lines: Vec<String> = [Some(commit.author_name.clone()), base, pr]
            .into_iter()
            .flatten()
            .collect();
        lines.join("\n")
    });
    let class = if is_selected {
        "relative border-b border-edge-subtle transition-colors bg-accent/10"
    } else {
        "relative border-b border-edge-subtle transition-colors hover:bg-surface-hover"
    };
    let content_class = if marks.compact {
        "pointer-events-none relative flex h-full flex-col justify-center gap-0.5 px-2"
    } else {
        "pointer-events-none relative flex h-full flex-col justify-center gap-0.5 px-3"
    };
    rsx! {
        div {
            key: "{commit.hash}",
            class,
            style: "height:{ROW_HEIGHT_PX}px",
            "data-testid": "commit-graph-row",
            "data-selected": is_selected.then_some("true"),
            Tooltip {
                label: if marks.compact { name.clone() } else { String::new() },
                detail,
                draw: move |tip: Vec<Attribute>| {
                    let on_select = on_select.clone();
                    rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| on_select(),
                            "aria-pressed": if is_selected { "true" } else { "false" },
                            "aria-label": name.clone(),
                            class: "absolute inset-0 h-full w-full outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-accent",
                            "data-testid": "commit-graph-row-select",
                            ..tip,
                        }
                    }
                },
            }
            div { class: content_class,
                div { class: "flex min-w-0 items-center gap-2",
                    {commit_hash(core, commit, color, marks.provider_name.as_deref())}
                    span { class: "truncate text-xs text-fg", {commit.subject.clone()} }
                    if is_tip {
                        // Git's own word, which stays English.
                        {ref_badge("HEAD".to_owned(), Tone::Tip)}
                    }
                    if is_base {
                        if marks.compact {
                            span {
                                "aria-hidden": "true",
                                "data-testid": "commit-ref-dot-base",
                                class: "inline-block h-1.5 w-1.5 shrink-0 rounded-full bg-fg-faint",
                            }
                        } else {
                            {ref_badge(marks.base_branch.clone(), Tone::Base)}
                        }
                    }
                    if is_pr {
                        if marks.compact {
                            span {
                                "aria-hidden": "true",
                                "data-testid": "commit-ref-dot-pr",
                                class: "inline-block h-1.5 w-1.5 shrink-0 rounded-full bg-accent",
                            }
                        } else {
                            {ref_badge(marks.pr_label(), Tone::Pr)}
                        }
                    }
                }
                div { class: "flex items-center gap-1.5 text-[11px] text-fg-faint",
                    span { class: "truncate", {commit.author_name.clone()} }
                    if !commit.author_timestamp.is_empty() {
                        span { "aria-hidden": "true", "\u{b7}" }
                        span { class: "shrink-0", {marks.time.format_relative_time(commit.author_timestamp.as_str())} }
                    }
                }
            }
        }
    }
}

fn layout_of(commits: &Commits) -> Shared<CommitGraphLayout> {
    let commits: Vec<CommitGraphInputCommit> = commits
        .iter()
        .map(|commit| CommitGraphInputCommit {
            hash: commit.hash.clone(),
            parents: commit.parents.clone(),
        })
        .collect();
    Shared::new(layout_commit_graph(&commits))
}

/// The original has an `isFocused` too, which it never reads. It is not here.
///
/// It hears of changes in the checkout, and leaves it to the panel around it to have the folder watched: there is one
/// watcher for a folder, so ending it here would end it for that panel as well.
#[component]
pub fn CommitGraphPanel(
    #[props(into)] project_path: String,
    worktree_path: Option<String>,
    #[props(into)] base_branch: String,
    task: Shared<Task>,
    on_select_commit: EventHandler<GitCommitGraphCommit>,
    selected_commit: Option<String>,
    /// For the narrow list beside a diff: less room, fewer lanes, and dots for the base and the pull request.
    #[props(default)]
    compact: bool,
    static_history: Option<StaticCommitHistory>,
    /// Hears the commits after each read, also while nobody sees the list.
    on_loaded: Option<EventHandler<LoadedCommits>>,
) -> Element {
    let core = use_core();
    let outside = use_outside();
    let time = outside.local_time();
    let result = use_signal(|| None::<Graph>);
    let is_loaded = use_signal(|| false);
    let is_static = static_history.is_some();
    let input = GitCommitGraphInput {
        worktree_path: worktree_path.clone(),
        project_path: project_path.clone(),
        base_branch: base_branch.clone(),
        max_commits: None,
        base_context_count: None,
    };
    let reader = use_hook(|| {
        Rc::new(Reader {
            core: core.clone(),
            screens: Screens::here(),
            life: Life::default(),
            of: RefCell::new(input.clone()),
            on_loaded: Cell::default(),
            has_read: Cell::default(),
            result,
            is_loaded,
        })
    });
    reader.of.replace(input);
    reader.on_loaded.set(on_loaded);
    use_effect_on((), {
        let reader = Rc::clone(&reader);
        move |()| reader.life.clone().end_on_drop()
    });
    use_effect_on(
        (worktree_path, project_path, base_branch.clone(), is_static),
        {
            let reader = Rc::clone(&reader);
            move |_| {
                if !is_static {
                    reader.read();
                }
            }
        },
    );
    use_effect_on(static_history.clone(), {
        let reader = Rc::clone(&reader);
        move |history| {
            if let Some(history) = history {
                reader.tell(history.commits.clone(), history.truncated);
            }
        }
    });
    use_effect_on(is_static, {
        let reader = Rc::clone(&reader);
        move |is_static| {
            (!is_static).then(|| {
                let screens = Screens::here();
                outside.on_diff_changed(Box::new(move || {
                    let _screens = screens.enter();
                    reader.read();
                }))
            })
        }
    });

    let graph = result();
    let rest = graph.as_ref().map(|graph| graph.rest.clone());
    let current_branch = rest.as_ref().and_then(|rest| rest.current_branch.clone());
    let (commits, truncated, marks) = match static_history {
        Some(history) => {
            let marks = Marks {
                tip_hash: None,
                base_hash: None,
                pr_hash: None,
                pr_number: None,
                base_branch,
                provider_name: history.web_provider_name,
                compact,
                time,
            };
            (history.commits, history.truncated, marks)
        }
        None => {
            let marks = Marks {
                tip_hash: rest.as_ref().and_then(|rest| rest.tip_hash.clone()),
                base_hash: rest.as_ref().and_then(|rest| rest.base_hash.clone()),
                pr_hash: task.pr_number.and_then(|_| task.head_sha.clone()),
                pr_number: task.pr_number,
                base_branch,
                provider_name: rest
                    .as_ref()
                    .and_then(|rest| rest.web_provider_name.clone().flatten()),
                compact,
                time,
            };
            let commits = graph.map(|graph| graph.commits).unwrap_or_default();
            (commits, rest.is_some_and(|rest| rest.truncated), marks)
        }
    };
    let layout = use_memo_with(commits.clone(), layout_of);

    if !is_static && !is_loaded() {
        return skeleton(if compact { "px-2" } else { "px-3" });
    }
    if commits.is_empty() {
        let is_named = |name: &Option<String>| name.as_ref().is_some_and(|name| !name.is_empty());
        let message = if is_static {
            empty_reason_copy(GitTaskChangesEmptyReason::NoCommits).show()
        } else if is_named(&marks.tip_hash) || is_named(&current_branch) {
            t!("No commits on this branch yet.")
        } else {
            t!("No git history available.")
        };
        return rsx! {
            div { class: "flex h-full min-h-0 flex-col", "data-testid": "commit-graph-panel",
                div { class: "flex flex-1 flex-col items-center justify-center gap-2 p-4 text-center",
                    Icon { icon: GIT_BRANCH, size: 22.0, class: "text-fg-disabled" }
                    span { class: "text-sm text-fg-muted", {message} }
                }
            }
        };
    }
    let rows = commits.iter().enumerate().map(|(index, commit)| {
        let color = layout.nodes.get(index).map(|node| lane_color(node.lane));
        let is_selected = selected_commit.as_ref() == Some(&commit.hash);
        let commits = commits.clone();
        let on_select = move || on_select_commit.call(commits[index].clone());
        commit_row(&core, commit, color, is_selected, &marks, on_select)
    });
    rsx! {
        div { class: "flex h-full min-h-0 flex-col", "data-testid": "commit-graph-panel",
            div { class: "min-h-0 flex-1 overflow-auto",
                div { class: "flex",
                    div {
                        class: "shrink-0 overflow-hidden pl-2",
                        style: "min-height:{commits.len() as f64 * ROW_HEIGHT_PX}px",
                        CommitGraphSvg {
                            layout: layout.clone(),
                            tip_hash: marks.tip_hash.clone(),
                            max_lanes: compact.then_some(COMPACT_MAX_LANES),
                        }
                    }
                    div { class: "min-w-0 flex-1", {rows} }
                }
            }
            if truncated {
                div { class: "shrink-0 border-t border-edge-subtle px-3 py-1.5 text-[11px] text-fg-faint",
                    {t!(
                        "Showing latest {commitCount, plural, one {# commit} other {# commits}}.",
                        commitCount = commits.len()
                    )}
                }
            }
        }
    }
}
