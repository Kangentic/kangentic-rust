//! The edges of the git dialogs: what a dialog keeps while the state of the checkout changes under it, how a create that failed or
//! went through reads, when an action is off and why, and when the page asks git at all.
use std::time::Duration;

use serde_json::{Value, json};

use crate::app::{WINDOW_FLOOR, page_now, settle_frames};
use crate::board::toast_count_right_now;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::one_agent::{OneAgent, SESSION, TASK};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;
use crate::terminal::open_command_terminal;

pub const FILE: File = File::free(&[
    (
        "a dialog keeps what the user typed when what is read changes > Commit",
        commit_keeps_its_text,
    ),
    (
        "a dialog keeps what the user typed when what is read changes > Create pull request",
        create_keeps_its_text,
    ),
    (
        "with no Automation agent, text typed before the opening draft answers is not replaced",
        typed_before_the_draft,
    ),
    (
        "creating a pull request > a failed create keeps the dialog and what was typed, and a task create shows no toast",
        failed_create,
    ),
    (
        "creating a pull request > a terminal create says so in a toast, and its title starts as the last commit's subject",
        create_from_a_terminal,
    ),
    (
        "creating a pull request > a draft that lands after the base was changed is not written into the description",
        draft_of_another_base,
    ),
    (
        "a closed pull request does not stop Create pull request being offered",
        closed_pull_request,
    ),
    (
        "when an action is off > a sign-in-missing create stays offered, off, with where to fix it",
        sign_in_missing,
    ),
    (
        "when an action is off > a sign-in-read-only create stays offered, off, with where to fix it",
        sign_in_read_only,
    ),
    (
        "when an action is off > mid-turn, a blocked Create pull request gives the turn reason, not the sign-in text",
        turn_before_sign_in,
    ),
    (
        "when an action is off > mid-turn, with conflicts, and for a background shell",
        turn_conflicts_and_shell,
    ),
    (
        "when an action is off > while an action runs the panel button and the menu items are off, and two clicks send one push",
        two_clicks_one_push,
    ),
    (
        "the work-state read > runs once for a burst of diff pushes, and again on a turn end and on window focus",
        when_it_reads,
    ),
    (
        "the work-state read > an action's end reads at once beside a read in flight, and the older answer does not overwrite it",
        older_answer,
    ),
    (
        "the work-state read > a parked window with Changes open reads nothing on a diff push",
        parked_window,
    ),
    (
        "a refresh that finds no pull request names the branch the work was pushed to",
        refresh_names_the_branch,
    ),
    (
        "the window menu stays inside a 964x600 window when its git items arrive after it opened",
        menu_grows_inside_the_window,
    ),
]);

/// The folder of the task's worktree.
pub const WORKTREE: &str = "/mock/sample-app/.kangentic/worktrees/7";
/// The words of an action that waits for the agent.
pub const MID_TURN: &str = "Available when the agent finishes its turn";

/// A task with a worktree and an agent that waits, and what git says of it. The fields of an object are put over the usual ones.
#[derive(Default)]
pub struct GitTask {
    /// What is missing is that of a clean checkout with all of it pushed.
    pub work_state: Value,
    pub task: Value,
    pub session: Value,
    pub config: Value,
    /// `None` is `idle`.
    pub activity: Option<&'static str>,
    /// More variables that the mock reads.
    pub mock: Value,
    /// `None` is a window of 1600 by 1000.
    pub size: Option<(u32, u32)>,
}

/// Puts the fields of the second object over those of the first.
fn with(mut usual: Value, other: &Value) -> Value {
    if let (Some(usual), Some(other)) = (usual.as_object_mut(), other.as_object()) {
        usual.extend(other.clone());
    }
    usual
}

impl GitTask {
    pub fn agent(&self) -> OneAgent {
        let mock = with(json!({ "__mockGitWorkState": self.work_state }), &self.mock);
        let task = json!({
            "title": "Mark git state",
            "description": "Body",
            "worktree_path": WORKTREE,
            "branch_name": "task-branch",
            "use_worktree": 1,
        });
        OneAgent {
            task: with(task, &self.task),
            session: with(json!({ "cwd": WORKTREE }), &self.session),
            config: self.config.clone(),
            lane: Some("Executing"),
            activity: self.activity.or(Some("idle")),
            after: format!("Object.assign(window, {mock});"),
            size: self.size.or(Some((1600, 1000))),
            ..OneAgent::default()
        }
    }

    #[track_caller]
    pub fn launch(&self) -> Page {
        self.agent().launch()
    }
}

/// The board with that task, and git says this.
#[track_caller]
pub fn launch_in_git(work_state: Value) -> Page {
    GitTask {
        work_state,
        ..GitTask::default()
    }
    .launch()
}

/// The setting that lets an agent write drafts.
pub fn with_automation_agent() -> Value {
    json!({ "automation": { "agent": "claude", "model": "haiku", "effort": null } })
}

/// Sets variables of the page that the mock reads.
#[track_caller]
pub fn put(page: &Page, values: &Value) {
    page.evaluate_with("(values) => { Object.assign(window, values); }", values);
}

/// Opens the task, and gives its window.
#[track_caller]
pub fn open_task(page: &Page) -> Locator {
    page.locator("text=Mark git state").first().click();
    let window = page.get_by_test_id("task-detail-dialog");
    window.wait_visible(15_000);
    window
}

/// Opens the menu of a task window.
#[track_caller]
pub fn open_menu(window: &Locator) -> Locator {
    window
        .get_by_role(&Role::named("button", "Actions"))
        .click();
    // In a low window the menu opens under the mouse, and a row there can open a second menu inside it. That one is not meant.
    let page = window.page();
    let menu = page
        .get_by_role(&Role::of("menu"))
        .and(&page.locator("[data-dismissable-layer]"));
    menu.wait_visible(15_000);
    menu
}

/// Says that files of a folder have changed.
#[track_caller]
pub fn fire_diff(page: &Page, folder: &str) {
    page.evaluate_with(
        "(folder) => { window.__mockFireDiffChanged(folder); }",
        folder,
    );
}

/// Answers the draft that `__mockGitDraftDeferred` holds.
#[track_caller]
pub fn release_draft(page: &Page) {
    page.evaluate("() => { window.__mockGitDraftResolve(); }");
}

/// The names of the git actions that the page has asked for.
#[track_caller]
pub fn actions(page: &Page) -> Vec<String> {
    page.read(
        "() => (window.__mockGitActionCalls ?? []).map((call) => call.action)",
        (),
    )
}

/// `reason` is why the agent is in this state, or null.
#[track_caller]
fn set_activity(page: &Page, state: &str, reason: &Value) {
    page.evaluate_with(
        "([session, state, reason]) => {
          window.__zustandStores.session.getState().updateActivity(session, state, reason ?? undefined);
        }",
        json!([SESSION, state, reason]),
    );
}

/// An agent that asks for a permission is in the middle of its turn.
#[track_caller]
fn ask_for_permission(page: &Page) {
    set_activity(
        page,
        "idle",
        &json!({ "kind": "permission", "since": page_now() }),
    );
}

/// A push gives the branch of the task another name.
#[track_caller]
fn rename_pushed_branch(page: &Page) {
    page.evaluate_with(
        "(id) => {
          const board = window.__zustandStores.board;
          board.setState({
            tasks: board.getState().tasks.map((task) => (
              task.id === id ? { ...task, pushed_branch: 'feature/pushed' } : task
            )),
          });
        }",
        TASK,
    );
}

/// How often the page has asked git for the state of the checkout, and what it is told.
struct Reads<'a>(&'a Page);

impl<'a> Reads<'a> {
    #[track_caller]
    fn watch(page: &'a Page) -> Self {
        page.evaluate(
            "() => {
              const git = window.electronAPI.git;
              const real = git.workState.bind(git);
              const reads = { count: 0, answers: 'real', held: [] };
              window.__reads = reads;
              git.workState = (request) => {
                reads.count += 1;
                if (reads.answers === 'held') return new Promise((resolve) => { reads.held.push(resolve); });
                if (reads.answers === 'null') return Promise.resolve(null);
                return real(request);
              };
            }",
        );
        Self(page)
    }

    #[track_caller]
    fn count(&self) -> u64 {
        self.0.read("() => window.__reads.count", ())
    }

    #[track_caller]
    fn held(&self) -> u64 {
        self.0.read("() => window.__reads.held.length", ())
    }

    /// `null` when git cannot say, or `held` until `answer`.
    #[track_caller]
    fn answer_from_now_on(&self, how: &str) {
        self.0
            .evaluate_with("(how) => { window.__reads.answers = how; }", how);
    }

    /// Answers one that is held, with a checkout that is clean but for this.
    #[track_caller]
    fn answer(&self, place: usize, state: Value) {
        let clean = json!({
            "branch": "task-branch",
            "onBaseBranch": false,
            "uncommittedFileCount": 0,
            "stagedFileCount": 0,
            "conflictedFileCount": 0,
            "unpushedCommitCount": 0,
            "aheadOfBaseCount": 0,
            "hasRemote": true,
            "pushTarget": "task-branch",
            "canCreatePullRequest": false,
        });
        self.0.evaluate_with(
            "([place, state]) => { window.__reads.held[place](state); }",
            json!([place, with(clean, &state)]),
        );
    }

    /// Waits until the page has asked again because of this.
    #[track_caller]
    fn expect_more(&self, cause: impl FnOnce()) {
        let before = self.count();
        cause();
        poll(|| self.count())
            .timeout(10_000)
            .until(|count| *count > before);
    }

    /// The same, and it asks only once.
    #[track_caller]
    fn expect_one_more(&self, cause: impl FnOnce()) {
        let before = self.count();
        cause();
        poll(|| self.count()).timeout(10_000).to_be(before + 1);
    }
}

/// Only time can show that nothing happens. Between two reads are at most 3 seconds.
fn let_time_pass(milliseconds: u64) {
    std::thread::sleep(Duration::from_millis(milliseconds));
}

/// There is something to commit, to push and to open a pull request for.
fn all_to_do() -> Value {
    json!({
        "uncommittedFileCount": 1,
        "unpushedCommitCount": 1,
        "aheadOfBaseCount": 1,
        "canCreatePullRequest": true,
    })
}

fn can_create() -> Value {
    json!({ "aheadOfBaseCount": 1, "canCreatePullRequest": true })
}

fn commit_keeps_its_text() {
    let page = launch_in_git(all_to_do());
    let reads = Reads::watch(&page);
    let window = open_task(&page);
    let badge = window.get_by_test_id("changes-toggle-badge");
    expect(&badge).to_have_attribute("data-badge", "uncommitted");
    open_menu(&window)
        .get_by_test_id("kebab-git-commit")
        .click();
    let dialog = page.get_by_test_id("git-commit-dialog");
    let message = page.get_by_test_id("git-commit-message");
    expect(&message).to_be_editable();
    message.fill("feat: typed by hand");

    reads.expect_more(|| rename_pushed_branch(&page));
    expect(&dialog).to_be_visible();
    expect(&message).to_have_value("feat: typed by hand");

    reads.answer_from_now_on("null");
    reads.expect_more(|| fire_diff(&page, WORKTREE));
    // The badge reads the same state. Now that nobody knows it, the badge is gone.
    expect(&badge).to_have_count(0);
    expect(&dialog).to_be_visible();
    expect(&message).to_have_value("feat: typed by hand");
}

/// The dialog for a new pull request.
struct Create {
    dialog: Locator,
    title: Locator,
    body: Locator,
    confirm: Locator,
}

impl Create {
    fn on(page: &Page) -> Self {
        Self {
            dialog: page.get_by_test_id("git-create-pr-dialog"),
            title: page.get_by_test_id("git-create-pr-title"),
            body: page.get_by_test_id("git-create-pr-body"),
            confirm: page.get_by_test_id("git-create-pr-confirm"),
        }
    }

    #[track_caller]
    fn open(window: &Locator) -> Self {
        open_menu(window)
            .get_by_test_id("kebab-git-create-pr")
            .click();
        Self::on(window.page())
    }

    #[track_caller]
    fn type_both(&self) {
        self.title.fill("Typed title");
        self.body.fill("Typed description");
    }

    /// The dialog is still there, with what `type_both` wrote.
    #[track_caller]
    fn expect_kept(&self) {
        expect(&self.dialog).to_be_visible();
        expect(&self.title).to_have_value("Typed title");
        expect(&self.body).to_have_value("Typed description");
    }
}

fn create_keeps_its_text() {
    let page = launch_in_git(all_to_do());
    let reads = Reads::watch(&page);
    let window = open_task(&page);
    let badge = window.get_by_test_id("changes-toggle-badge");
    expect(&badge).to_be_visible();
    let create = Create::open(&window);
    create.type_both();

    reads.expect_more(|| rename_pushed_branch(&page));
    create.expect_kept();

    reads.answer_from_now_on("null");
    reads.expect_more(|| fire_diff(&page, WORKTREE));
    expect(&badge).to_have_count(0);
    create.expect_kept();
}

fn typed_before_the_draft() {
    let page = launch_in_git(json!({ "uncommittedFileCount": 1 }));
    put(
        &page,
        &json!({
            "__mockGitDraftDeferred": true,
            "__mockGitDraft": { "text": "Mark git state", "drafted": false },
        }),
    );
    let window = open_task(&page);
    open_menu(&window)
        .get_by_test_id("kebab-git-commit")
        .click();
    let message = page.get_by_test_id("git-commit-message");
    expect(&message).to_be_editable();
    poll(|| page.evaluate("() => typeof window.__mockGitDraftResolve")).to_be("function");
    message.fill("typed before the draft");
    release_draft(&page);
    // Two frames later the answer would be on the screen.
    settle_frames(&page, 2);
    expect(&message).to_have_value("typed before the draft");
}

fn failed_create() {
    let page = launch_in_git(can_create());
    put(
        &page,
        &json!({ "__mockGitActionResult": {
            "outcome": "failed",
            "step": "create-pull-request",
            "message": "The host refused it",
        } }),
    );
    let window = open_task(&page);
    let create = Create::open(&window);
    create.type_both();
    create.confirm.click();
    expect(&page.get_by_test_id("toast")).to_contain_text("Couldn't create pull request");
    create.expect_kept();
    expect(&create.confirm).to_be_enabled();

    // The task shows the pull request on its card, so a success needs no notice.
    put(
        &page,
        &json!({ "__mockGitActionResult": {
            "outcome": "done",
            "pullRequest": { "number": 12, "url": "https://github.com/example/repo/pull/12" },
        } }),
    );
    create.confirm.click();
    expect(&create.dialog).to_be_hidden();
    assert_eq!(toast_count_right_now(&page, "Pull request created"), 0);
}

fn create_from_a_terminal() {
    let page = launch_in_git(json!({
        "branch": "feature/x",
        "pushTarget": "feature/x",
        "aheadOfBaseCount": 1,
        "canCreatePullRequest": true,
    }));
    put(
        &page,
        &json!({
            "__mockBranchSummary": {
                "currentBranch": "feature/x",
                "ahead": 1,
                "behind": 0,
                "lastCommit": {
                    "subject": "fix: the last commit",
                    "hash": "abc1234",
                    "date": "2026-12-15T09:00:00.000Z",
                },
            },
            "__mockGitActionResult": {
                "outcome": "done",
                "pullRequest": { "number": 31, "url": "https://github.com/example/repo/pull/31" },
            },
        }),
    );
    open_command_terminal(&page);
    let terminal = page.get_by_test_id("command-terminal-window");
    terminal.wait_visible(15_000);
    terminal
        .get_by_test_id("command-bar-changes-toggle")
        .click();
    let next = terminal.get_by_test_id("changes-next-step-button");
    expect(&next).to_have_text("Create pull request");
    next.click();
    let create = Create::on(&page);
    expect(&create.title).to_have_value("fix: the last commit");
    create.confirm.click();
    expect(&create.dialog).to_be_hidden();
    let toast = page
        .get_by_test_id("toast")
        .having_text("Pull request created");
    expect(&toast).to_be_visible();
    expect(&toast).to_contain_text("#31");
}

fn draft_of_another_base() {
    let page = GitTask {
        work_state: can_create(),
        config: with_automation_agent(),
        ..GitTask::default()
    }
    .launch();
    let window = open_task(&page);
    let create = Create::open(&window);
    let picker = create.dialog.get_by_test_id("branch-picker-chip");
    let draft = page.get_by_test_id("git-create-pr-body-draft");
    let drafting = page.get_by_test_id("git-create-pr-body-drafting");
    expect(&picker).to_have_text("main");
    put(
        &page,
        &json!({
            "__mockGitDraftDeferred": true,
            "__mockGitDraft": { "text": "A description of main", "drafted": true },
        }),
    );
    draft.click();
    expect(&drafting).to_be_visible();
    picker.click();
    page.get_by_test_id("branch-picker-dropdown")
        .get_by_text_exactly("develop")
        .click();
    expect(&picker).to_have_text("develop");
    release_draft(&page);
    expect(&drafting).to_be_hidden();
    expect(&create.body).to_have_value("");

    // The same answer is written when the base is still the one it was asked for.
    draft.click();
    expect(&create.body).to_have_value("A description of main");
}

fn closed_pull_request() {
    let page = GitTask {
        work_state: can_create(),
        task: json!({
            "pr_number": 12,
            "pr_url": "https://github.com/example/repo/pull/12",
            "pr_state": "closed",
            "pr_merge_readiness": "ready",
        }),
        ..GitTask::default()
    }
    .launch();
    let window = open_task(&page);
    let menu = open_menu(&window);
    expect(&menu.get_by_test_id("kebab-git-create-pr")).to_be_enabled();
    page.press("Escape");
    expect(&menu).to_be_hidden();

    window.get_by_test_id("changes-toggle").click();
    expect(&window.get_by_test_id("changes-next-step-button")).to_have_text("Create pull request");
}

/// `kind` is why the sign-in to the host cannot create a pull request.
fn blocked_by(kind: &str) -> Value {
    json!({
        "aheadOfBaseCount": 1,
        "canCreatePullRequest": true,
        "createPullRequestBlocked": { "kind": kind, "provider": "GitLab" },
    })
}

fn sign_in_missing() {
    create_is_off(
        "sign-in-missing",
        "Connect GitLab in Backlog > Import Tasks",
    );
}

fn sign_in_read_only() {
    create_is_off(
        "sign-in-read-only",
        "GitLab sign-in is read-only Reconnect it in Backlog > Import Tasks",
    );
}

/// The action stays where it is, so that the user finds out what to do.
#[track_caller]
fn create_is_off(kind: &str, reason: &str) {
    let page = launch_in_git(blocked_by(kind));
    let window = open_task(&page);
    let menu = open_menu(&window);
    let item = menu.get_by_test_id("kebab-git-create-pr");
    expect(&item).to_be_disabled();
    expect(&item).to_have_accessible_description(reason);
    page.press("Escape");
    expect(&menu).to_be_hidden();

    window.get_by_test_id("changes-toggle").click();
    let button = window.get_by_test_id("changes-next-step-button");
    expect(&button).to_have_text("Create pull request");
    expect(&button).to_be_disabled();
    expect(&button).to_have_accessible_description(reason);
    let sent = actions(&page);
    assert!(
        !sent.iter().any(|action| action == "createPullRequest"),
        "it sent {sent:?}"
    );
}

fn turn_before_sign_in() {
    let page = launch_in_git(blocked_by("sign-in-missing"));
    let menu = open_menu(&open_task(&page));
    let item = menu.get_by_test_id("kebab-git-create-pr");
    expect(&item).to_be_disabled();
    expect(&item).to_have_accessible_description("Connect GitLab in Backlog > Import Tasks");
    ask_for_permission(&page);
    expect(&item).to_have_accessible_description(MID_TURN);
}

fn turn_conflicts_and_shell() {
    let page = launch_in_git(json!({
        "uncommittedFileCount": 1,
        "unpushedCommitCount": 1,
        "conflictedFileCount": 1,
    }));
    let menu = open_menu(&open_task(&page));
    let commit = menu.get_by_test_id("kebab-git-commit");
    let push = menu.get_by_test_id("kebab-git-push");
    expect(&commit).to_be_disabled();
    expect(&commit).to_have_accessible_description("Resolve the conflicts first");
    expect(&push).to_be_enabled();

    ask_for_permission(&page);
    expect(&push).to_be_disabled();
    expect(&push).to_have_accessible_description(MID_TURN);
    expect(&commit).to_have_accessible_description(MID_TURN);

    // A command that goes on in the background is no turn.
    set_activity(
        &page,
        "thinking",
        &json!({ "kind": "background-shell", "count": 1, "ids": [] }),
    );
    expect(&push).to_be_enabled();
    expect(&commit).to_have_accessible_description("Resolve the conflicts first");
}

fn two_clicks_one_push() {
    let page = launch_in_git(json!({ "unpushedCommitCount": 1 }));
    put(&page, &json!({ "__mockGitActionDeferred": true }));
    let window = open_task(&page);
    window.get_by_test_id("changes-toggle").click();
    let button = window.get_by_test_id("changes-next-step-button");
    expect(&button).to_be_enabled();
    // The second click comes before the button can be drawn as busy.
    button.evaluate("(button) => { button.click(); button.click(); }");
    expect(&button).to_be_disabled();
    expect(&button).to_have_accessible_description("A git action is running");
    let push = open_menu(&window).get_by_test_id("kebab-git-push");
    expect(&push).to_be_disabled();
    expect(&push).to_have_accessible_description("A git action is running");
    assert_eq!(actions(&page), ["push"]);

    page.evaluate("() => { window.__mockGitActionResolve(); }");
    expect(&push).to_be_enabled();
    expect(&button).to_be_enabled();
    assert_eq!(actions(&page), ["push"]);
}

fn when_it_reads() {
    set_timeout(60_000);
    let page = launch_in_git(json!({ "unpushedCommitCount": 1 }));
    let reads = Reads::watch(&page);
    open_task(&page);
    poll(|| reads.count()).to_be(1);

    let before = reads.count();
    reads.expect_one_more(|| {
        for _ in 0..4 {
            fire_diff(&page, WORKTREE);
        }
    });
    // A second read would have started by now.
    let_time_pass(500);
    assert_eq!(reads.count(), before + 1);

    set_activity(&page, "thinking", &Value::Null);
    reads.expect_one_more(|| set_activity(&page, "idle", &Value::Null));

    reads.expect_one_more(|| {
        page.evaluate("() => { window.dispatchEvent(new Event('focus')); }");
    });
}

fn older_answer() {
    set_timeout(60_000);
    let page = launch_in_git(json!({ "unpushedCommitCount": 1 }));
    let reads = Reads::watch(&page);
    let window = open_task(&page);
    let badge = window.get_by_test_id("changes-toggle-badge");
    expect(&badge).to_have_attribute("data-badge", "unpushed");

    reads.answer_from_now_on("held");
    fire_diff(&page, WORKTREE);
    poll(|| reads.held()).timeout(10_000).to_be(1);
    // The end of a push asks at once, although the first answer is still out.
    open_menu(&window).get_by_test_id("kebab-git-push").click();
    poll(|| reads.held()).timeout(2_000).to_be(2);

    reads.answer(
        1,
        json!({ "unpushedCommitCount": 1, "uncommittedFileCount": 3 }),
    );
    expect(&badge).to_have_attribute("data-badge", "uncommitted");
    // The older one comes last and says that all is clean. Nobody may listen to it.
    reads.answer(0, json!({}));
    let_time_pass(300);
    expect(&badge).to_have_attribute("data-badge", "uncommitted");
}

fn parked_window() {
    set_timeout(60_000);
    let page = launch_in_git(json!({ "uncommittedFileCount": 1 }));
    let reads = Reads::watch(&page);
    let window = open_task(&page);
    window.get_by_test_id("changes-toggle").click();
    expect(&window.get_by_test_id("changes-next-step")).to_be_visible();
    poll(|| reads.count()).until(|count| *count > 0);
    reads.expect_one_more(|| fire_diff(&page, WORKTREE));

    // A closed window is only parked while its Browser pane lives. The store is told that there is such a pane.
    let id = page.evaluate_with(
        "(task) => {
          const stores = window.__zustandStores;
          stores.session.setState({
            browserGuestTasks: new Map([[task, 5151]]),
            browserHeldTasks: new Set([task]),
          });
          const windows = Object.values(stores.window.getState().windows);
          const found = windows.find((one) => one.kind === 'task-detail' && one.anchor === task);
          if (!found) throw new Error('the task has no window');
          stores.window.getState().parkWindow(found.id);
          return found.id;
        }",
        TASK,
    );
    let is_parked = || {
        page.evaluate_with(
            "(id) => window.__zustandStores.window.getState().windows[id]?.parked === true",
            &id,
        )
    };
    poll(is_parked).to_be(true);
    let before = reads.count();
    fire_diff(&page, WORKTREE);
    let_time_pass(3_500);
    assert_eq!(reads.count(), before);
}

fn refresh_names_the_branch() {
    let page = GitTask {
        task: json!({
            "pr_number": 42,
            "worktree_path": null,
            "branch_name": null,
            "pushed_branch": "maint/foo",
        }),
        ..GitTask::default()
    }
    .launch();
    page.evaluate(
        "() => {
          window.__mockResolvePrResult = () => (
            Promise.resolve({ task: null, linked: false, reason: 'not-found' })
          );
        }",
    );
    let menu = open_menu(&open_task(&page));
    menu.get_by_text("Refresh pull request").click();
    let toast = page.get_by_test_id("toast").having_text("No PR found");
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text(r#"Nothing matches branch "maint/foo"."#);
}

fn menu_grows_inside_the_window() {
    let page = GitTask {
        work_state: all_to_do(),
        size: Some(WINDOW_FLOOR),
        ..GitTask::default()
    }
    .launch();
    let reads = Reads::watch(&page);
    reads.answer_from_now_on("held");
    let window = open_task(&page);
    poll(|| reads.held()).to_be(1);
    let menu = open_menu(&window);
    expect(&menu.get_by_test_id("kebab-git-commit")).to_have_count(0);

    reads.answer(0, all_to_do());
    expect(&menu.get_by_test_id("kebab-git-create-pr")).to_be_visible();
    let height = f64::from(WINDOW_FLOOR.1);
    let is_inside = || {
        menu.try_bounding_box()
            .is_some_and(|area| area.y >= 0.0 && area.bottom() <= height)
    };
    poll(is_inside).to_be(true);
}
