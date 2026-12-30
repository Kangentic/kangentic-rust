//! What a task leaves running when it ends: a toast says how many, and its list shows each program with a button that stops it.
//! A toast about something that still runs stays until somebody closes it, and says how old the report is. Any other one goes by
//! itself. A program that ends on its own is noticed, by asking again now and then.
use serde_json::{Value, json};

use crate::app::{WINDOW, launch_page, launch_with, load_app, mock_page};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Leftover processes > a report becomes a counts-only toast with its age, and Review lists still running first, then stopped",
        toast_and_list,
    ),
    (
        "Leftover processes > Stop stops one row in place, by its report id",
        stop_in_place,
    ),
    (
        "Leftover processes > a row reads Stopping, with its button disabled, until main answers, then Stopped",
        stopping,
    ),
    (
        "Leftover processes > a stop that fails reads red and can be tried again; one already gone reads ended",
        failed_and_ended,
    ),
    (
        "Leftover processes > a stop that read failed because main stopped waiting corrects itself when the host finishes it",
        late_answer,
    ),
    (
        "Leftover processes > a report that spans tasks is one toast, with the list grouped by task",
        several_tasks,
    ),
    (
        "Leftover processes > with stopping turned off, the timed toast's card opens the list, which says so and links to the setting",
        stopping_is_off,
    ),
    (
        "Leftover processes age label > the toast and the open list both keep their age current as time passes",
        ages,
    ),
    (
        "Leftover processes toast lifetime > a toast that leaves a process running outlives the auto-dismiss time, so Review stays reachable",
        waiting_toast_stays,
    ),
    (
        "Leftover processes toast lifetime > a waiting toast closes once its report is no longer kept for Review",
        waiting_toast_of_old_report,
    ),
    (
        "Leftover processes toast lifetime > a toast for a report where every process was stopped closes on its own",
        timed_toast_goes,
    ),
    (
        "Leftover processes: a kept process that exits on its own > opening the list rechecks at once: the row reads Ended, and its toast closes",
        list_asks_at_once,
    ),
    (
        "Leftover processes: a kept process that exits on its own > a row whose process still runs keeps reading Still running, and its toast stays",
        still_running,
    ),
    (
        "Leftover processes: a kept process that exits on its own > a new report rechecks on its own, and its toast closes once the kept process ends",
        toast_asks_by_itself,
    ),
    (
        "Leftover processes: a kept process that exits on its own > a recheck in flight starts no second one, whatever changes meanwhile; the next comes a tick after it answers",
        one_question_at_a_time,
    ),
    (
        "Leftover processes: a kept process that exits on its own > changes elsewhere never push an armed recheck back: it lands on its tick, and on the next",
        changes_push_nothing_back,
    ),
    (
        "Leftover processes: a kept process that exits on its own > the user's own Stop settles a report: the row reads Stopped, its toast closes, and the list stays open",
        own_stop_settles,
    ),
]);

/// How soon the app asks again about a report that has just come.
const LEFTOVER_RECHECK_FAST_MS: i64 = 5_000;

/// Ten seconds past 37 minutes, so the age reads "37 minutes ago" for the next 49 seconds of the test.
const REPORT_AGE_MS: i64 = 37 * 60_000 + 10_000;

const STILL_RUNNING: &str = "are still running.";
const SHELL_STILL_RUNS: &str = r#"1 process from "Fix login" is still running."#;

/// A program that a task left, with these fields other than usual.
fn leftover(id: &str, changes: &Value) -> Value {
    let mut leftover = json!({
        "id": id,
        "taskId": "task-a",
        "taskTitle": "Fix login",
        "pid": 48211,
        "label": "node (vite)",
        "outcome": "stopped",
        "reason": null,
        "place": "worktree",
    });
    for (name, value) in changes.as_object().expect("an object of fields") {
        leftover[name] = value.clone();
    }
    leftover
}

fn report(id: &str, processes: &[Value]) -> Value {
    json!({ "id": id, "stoppingEnabled": true, "processes": processes })
}

/// One program was stopped, and two were kept.
fn one_task() -> Value {
    let chrome = json!({ "pid": 51220, "label": "chrome", "outcome": "kept", "reason": "window" });
    let tmux = json!({ "pid": 3304, "label": "tmux", "outcome": "kept", "reason": "multiplexer" });
    report(
        "report-one-task",
        &[
            leftover("stopped-vite", &json!({})),
            leftover("kept-chrome", &chrome),
            leftover("kept-tmux", &tmux),
        ],
    )
}

/// One program was stopped, and one was kept.
fn kept_shell() -> Value {
    let shell = json!({ "pid": 63776, "label": "cmd", "outcome": "kept", "reason": "shared" });
    report(
        "report-kept-shell",
        &[
            leftover("stopped-vite", &json!({})),
            leftover("kept-cmd", &shell),
        ],
    )
}

/// The page listens a moment after it is drawn. What comes before that is lost.
#[track_caller]
fn wait_for_hook(page: &Page, name: &str) {
    poll(|| page.evaluate_with("(name) => typeof window[name] === 'function'", name)).to_be(true);
}

/// The time of the report is taken from the clock of the page, which is not that of the test.
#[track_caller]
fn push_reports(page: &Page, reports: &[Value], age: i64) {
    page.evaluate_with(
        "([reports, age]) => {
          const reportedAt = new Date(Date.now() - age).toISOString();
          for (const report of reports) window.__mockFireLeftoverReport?.({ ...report, reportedAt });
        }",
        json!([reports, age]),
    );
}

#[track_caller]
fn fire_report(page: &Page, report: Value) {
    wait_for_hook(page, "__mockFireLeftoverReport");
    push_reports(page, &[report], REPORT_AGE_MS);
}

/// The youngest report there can be, so the app asks again soon.
#[track_caller]
fn fire_fresh_report(page: &Page, report: Value) {
    wait_for_hook(page, "__mockFireLeftoverReport");
    push_reports(page, &[report], 0);
}

fn toast_saying(page: &Page, words: &str) -> Locator {
    page.get_by_test_id("toast").having_text(words)
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("leftover-processes-dialog")
}

fn row(page: &Page, text: &str) -> Locator {
    page.get_by_test_id("leftover-process-row")
        .having_text(text)
}

/// What stands at the end of a row: its button, or what became of the program.
fn action(row: &Locator) -> Locator {
    row.get_by_test_id("leftover-process-stop")
}

fn button(place: &impl Find, name: &str) -> Locator {
    place.get_by_role(&Role::named("button", name))
}

/// Opens the list with the button of a toast that stays.
#[track_caller]
fn open_review(page: &Page, words: &str) {
    let toast = toast_saying(page, words);
    expect(&toast).to_be_visible();
    expect(&toast).to_have_attribute("data-persistent", "true");
    button(&toast, "Review").click();
    expect(&dialog(page)).to_be_visible();
}

/// Opens the list from a toast that goes by itself. It has no button, and a click on its card does it.
#[track_caller]
fn open_list_from_card(page: &Page, words: &str) {
    let toast = toast_saying(page, words);
    expect(&toast).to_be_visible();
    expect(&toast).to_have_attribute("data-persistent", "false");
    assert_eq!(toast.get_by_test_id("toast-action").count(), 0);
    toast.get_by_test_id("toast-body").click();
    expect(&dialog(page)).to_be_visible();
}

/// The programs that the page has asked to stop.
#[track_caller]
fn stop_calls(page: &Page) -> Value {
    page.evaluate("() => window.__mockLeftoverStopCalls")
}

/// The programs that each question of the page named.
#[track_caller]
fn check_calls(page: &Page) -> Vec<Vec<String>> {
    page.read("() => window.__mockLeftoverCheckCalls ?? []", Value::Null)
}

/// What the core answers from now on.
#[track_caller]
fn set_mock(page: &Page, name: &str, value: Value) {
    page.evaluate_with(
        "([name, value]) => { window[name] = value; }",
        json!([name, value]),
    );
}

fn toast_and_list() {
    let page = launch_page();
    fire_report(&page, one_task());
    let words = r#"2 processes from "Fix login" are still running."#;
    let toast = toast_saying(&page, words);
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Processes still running");
    expect(&toast.get_by_test_id("toast-body")).to_have_text(words);
    // What was stopped is in the list and not in the toast.
    expect(&toast).not().to_contain_text("Stopped");
    expect(&toast.get_by_test_id("toast-age")).to_have_text("37 minutes ago");
    open_review(&page, STILL_RUNNING);

    let dialog = dialog(&page);
    let title = r#"Processes from "Fix login""#;
    expect(&dialog).to_contain_text(title);
    let age = dialog.get_by_test_id("leftover-processes-age");
    expect(&age).to_have_text("37 minutes ago");
    // The exact time shows on hover. It is outside of the heading, so the name of the dialog stays its title.
    expect(&age).to_have_accessible_description(pattern(r"\d", ""));
    expect(&dialog.get_by_role(&Role::of("heading"))).to_have_text(title);
    let rows_of = |section: &str| {
        page.get_by_test_id(section)
            .get_by_test_id("leftover-process-row")
    };
    expect(&rows_of("leftover-processes-running")).to_have_count(2);
    expect(&rows_of("leftover-processes-stopped")).to_have_count(1);
    expect(&row(&page, "chrome")).to_contain_text("Has an open window.");
    expect(&row(&page, "tmux"))
        .to_contain_text("A tmux server. Stopping it ends all your tmux sessions.");
    let node = row(&page, "node");
    expect(&node).to_contain_text("Ran in the worktree.");
    expect(&node).to_contain_text("PID 48211");
    expect(&action(&node)).to_be_disabled();
    expect(&action(&node)).to_have_text("Stopped");
}

fn stop_in_place() {
    let page = launch_page();
    fire_report(&page, one_task());
    open_review(&page, STILL_RUNNING);

    let chrome = row(&page, "chrome");
    expect(&chrome).to_contain_text("Has an open window.");
    button(&chrome, "Stop chrome").click();
    expect(&chrome).to_have_attribute("data-state", "stopped");
    expect(&action(&chrome)).to_have_text("Stopped");
    // It reads as any stopped row now, because the window it was kept for is gone.
    expect(&chrome).to_contain_text("Ran in the worktree.");
    expect(&chrome).not().to_contain_text("Has an open window.");
    // The row stayed where it was.
    let running = page
        .get_by_test_id("leftover-processes-running")
        .get_by_test_id("leftover-process-row");
    expect(&running.nth(0)).to_contain_text("chrome");
    expect(&running.nth(1)).to_contain_text("tmux");
    assert_eq!(stop_calls(&page), json!(["kept-chrome"]));
}

fn stopping() {
    let page = launch_page();
    // The core does not answer until the test lets it, so that what stands between can be seen.
    page.evaluate(
        "() => {
          window.__mockLeftoverStopGate = new Promise((resolve) => { window.__mockReleaseLeftoverStopGate = resolve; });
        }",
    );
    fire_report(&page, one_task());
    open_review(&page, STILL_RUNNING);

    let chrome = row(&page, "chrome");
    let action = action(&chrome);
    let spinner = action.locator("svg.animate-spin");
    expect(&chrome).to_have_attribute("data-state", "running");
    button(&chrome, "Stop chrome").click();

    // A spinner in a disabled button, and no button left to press twice.
    expect(&chrome).to_have_attribute("data-state", "stopping");
    expect(&action).to_be_disabled();
    expect(&action).to_have_text("Stopping");
    expect(&spinner).to_have_count(1);
    expect(&button(&chrome, "Stop chrome")).to_have_count(0);
    assert_eq!(stop_calls(&page), json!(["kept-chrome"]));

    page.evaluate("() => { window.__mockReleaseLeftoverStopGate(); }");
    expect(&chrome).to_have_attribute("data-state", "stopped");
    expect(&action).to_have_text("Stopped");
    expect(&action).to_be_disabled();
    expect(&spinner).to_have_count(0);
}

fn failed_and_ended() {
    let page = launch_page();
    set_mock(
        &page,
        "__mockLeftoverStopOutcomes",
        json!({ "kept-chrome": "failed", "kept-tmux": "ended" }),
    );
    fire_report(&page, one_task());
    open_review(&page, STILL_RUNNING);

    let chrome = row(&page, "chrome");
    button(&chrome, "Stop chrome").click();
    expect(&chrome).to_have_attribute("data-state", "failed");
    expect(&chrome).to_contain_text("Couldn't stop it. Try again, or close it yourself.");
    expect(&button(&chrome, "Stop chrome")).to_be_enabled();

    let tmux = row(&page, "tmux");
    button(&tmux, "Stop tmux").click();
    expect(&tmux).to_have_attribute("data-state", "ended");
    expect(&tmux).to_contain_text("No longer running.");
    expect(&action(&tmux)).to_have_text("Ended");
}

/// The core says `failed` when a stop takes too long. It is still finished, and then the core tells what became of it.
fn late_answer() {
    let page = launch_page();
    set_mock(
        &page,
        "__mockLeftoverStopOutcomes",
        json!({ "kept-chrome": "failed" }),
    );
    fire_report(&page, one_task());
    open_review(&page, STILL_RUNNING);

    let chrome = row(&page, "chrome");
    button(&chrome, "Stop chrome").click();
    expect(&chrome).to_have_attribute("data-state", "failed");

    wait_for_hook(&page, "__mockFireLeftoverStopSettled");
    page.evaluate(
        "() => { window.__mockFireLeftoverStopSettled({ processId: 'kept-chrome', outcome: 'stopped' }); }",
    );
    expect(&chrome).to_have_attribute("data-state", "stopped");
    expect(&action(&chrome)).to_have_text("Stopped");
    // It named one row, so the other one is as it was.
    expect(&row(&page, "tmux")).to_have_attribute("data-state", "running");
}

fn several_tasks() {
    let page = launch_page();
    let jest = json!({
        "taskId": "task-b", "taskTitle": "Update deps", "label": "node (jest)", "place": "project",
    });
    let server = json!({
        "taskId": "task-c", "taskTitle": "Add search", "label": "python3 (http.server)",
    });
    let editor = json!({
        "taskId": "task-c", "taskTitle": "Add search", "label": "Code", "outcome": "kept", "reason": "window",
    });
    fire_report(
        &page,
        report(
            "report-several",
            &[
                leftover("a-vite", &json!({})),
                leftover("b-jest", &jest),
                leftover("c-http", &server),
                leftover("c-code", &editor),
            ],
        ),
    );
    open_review(&page, "1 process from 3 tasks is still running.");
    expect(&dialog(&page)).to_contain_text("Processes from 3 tasks");
    let stopped = page.get_by_test_id("leftover-processes-stopped");
    expect(&stopped).to_contain_text("Fix login");
    expect(&stopped).to_contain_text("Update deps");
    expect(&row(&page, "jest")).to_contain_text("Ran in the project folder.");
}

fn stopping_is_off() {
    let page = launch_page();
    let chrome = json!({ "label": "chrome", "outcome": "kept", "reason": "window" });
    let mut report = report(
        "report-off",
        &[
            leftover("off-vite", &json!({ "outcome": "kept" })),
            leftover("off-chrome", &chrome),
        ],
    );
    report["stoppingEnabled"] = json!(false);
    fire_report(&page, report);
    let words = r#""Fix login" left 2 processes running."#;
    expect(&toast_saying(&page, words).get_by_test_id("toast-title"))
        .to_have_text("Leftover processes");
    open_list_from_card(&page, words);
    expect(&page.get_by_test_id("leftover-processes-stopping-off"))
        .to_contain_text("Stopping leftover processes is off");
    let node = row(&page, "node");
    expect(&node).to_contain_text("Runs in the worktree.");
    expect(&button(&node, "Stop node (vite)")).to_be_enabled();

    button(&page, "Change in Settings").click();
    expect(&dialog(&page)).to_have_count(0);
    let setting = page.get_by_test_id("setting-row-stopLeftoverProcesses");
    expect(&setting).to_be_visible();
    expect(&setting).to_have_attribute("aria-checked", "true");
}

/// The app with toasts that go after so many seconds. The mock has the setting before it loads, so nothing puts the usual one back.
#[track_caller]
fn launch_with_toast_seconds(seconds: u32) -> Page {
    let config = json!({
        "notifications": {
            "muted": false,
            "appBadge": true,
            "sounds": {
                "onAgentIdle": "off", "onAgentCrash": "off", "onPlanComplete": "off",
                "onWorkflowComplete": "off", "onWorkflowStalled": "off", "onSpawnStalled": "off",
            },
            "customSounds": {},
            "desktop": {
                "onAgentIdle": true, "onAgentCrash": true, "onPlanComplete": true, "onSpawnStalled": true,
            },
            "toasts": {
                "onAgentIdle": true, "onAgentCrash": true, "onPlanComplete": true, "onSpawnStalled": true,
                "durationSeconds": seconds, "maxCount": 5,
            },
            "cooldownSeconds": 10,
        },
    });
    let page = launch_with("__mockConfigOverrides", &config);
    // A toast takes its time from the store as it comes.
    poll(|| {
        page.evaluate(
            "() => window.__zustandStores?.config.getState().config.notifications.toasts.durationSeconds ?? null",
        )
    })
    .to_be(seconds);
    page
}

/// The app with a clock that the test can move. It flows as usual until then.
#[track_caller]
fn launch_with_clock() -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = mock_page(&how, &[], &[]);
    page.install_clock(None);
    load_app(&page);
    page.wait_for_selector("text=Kangentic", 15_000);
    page
}

/// Stops the time of the page, so that only `run_for` moves it. A toast on its way out stands still too.
#[track_caller]
fn freeze(page: &Page) {
    let now: i64 = page.read("() => Date.now()", Value::Null);
    page.pause_clock_at(now + 1_000);
}

fn ages() {
    let page = launch_with_clock();
    fire_report(&page, one_task());
    let toast_age = toast_saying(&page, STILL_RUNNING).get_by_test_id("toast-age");
    expect(&toast_age).to_have_text("37 minutes ago");

    // The list has to be open before the time moves. One that opens later reads the new time as it comes.
    open_review(&page, STILL_RUNNING);
    let list_age = dialog(&page).get_by_test_id("leftover-processes-age");
    expect(&list_age).to_have_text("37 minutes ago");

    // Past the next minute, and short of the one after it.
    page.run_for(60_000);
    expect(&list_age).to_have_text("38 minutes ago");
    expect(&toast_age).to_have_text("38 minutes ago");
}

fn waiting_toast_stays() {
    let page = launch_with_toast_seconds(1);
    fire_report(&page, one_task());
    let toast = toast_saying(&page, STILL_RUNNING);
    expect(&toast).to_be_visible();

    // One that goes by itself would be gone after its second and at most one more for its way out. It counts as visible until
    // it is out of the page, so this waits for that.
    let has_left = toast.comes_to_be("detached", 3_000);
    assert!(!has_left, "the toast went although two programs run");

    button(&toast, "Review").click();
    expect(&dialog(&page)).to_be_visible();
}

/// The app keeps 20 reports. The button of a toast whose report is gone would open nothing.
fn waiting_toast_of_old_report() {
    let page = launch_page();
    fire_report(&page, one_task());
    let toast = toast_saying(&page, STILL_RUNNING);
    expect(&toast).to_be_visible();

    let stopped_only = |index: usize| {
        report(
            &format!("report-stopped-{index}"),
            &[leftover(&format!("stopped-{index}"), &json!({}))],
        )
    };
    let newer: Vec<Value> = (0..19).map(stopped_only).collect();
    push_reports(&page, &newer, 0);
    // With these there are 20, so the first one is still kept.
    expect(&toast).to_be_visible();
    button(&toast, "Review").click();
    expect(&dialog(&page)).to_contain_text(r#"Processes from "Fix login""#);
    page.get_by_test_id("leftover-processes-close").click();

    fire_fresh_report(&page, stopped_only(19));
    toast.wait_detached(5_000);
}

/// Two seconds and not one, because the test has to see the toast before it goes.
fn timed_toast_goes() {
    let page = launch_with_toast_seconds(2);
    fire_report(
        &page,
        report("report-all-stopped", &[leftover("only-vite", &json!({}))]),
    );
    let toast = toast_saying(&page, r#"Stopped 1 leftover process from "Fix login"."#);
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Leftover processes stopped");
    expect(&toast).to_have_attribute("data-persistent", "false");
    assert_eq!(toast.get_by_test_id("toast-age").count(), 0);
    toast.wait_detached(6_000);
}

/// From now on the core says that the kept shell has ended.
#[track_caller]
fn end_shell(page: &Page) {
    set_mock(page, "__mockLeftoverEndedIds", json!(["kept-cmd"]));
}

/// A toast that comes and is closed at once. The part that asks again hears of it, and has nothing to do with it.
#[track_caller]
fn churn_toasts(page: &Page) {
    page.evaluate(
        "() => {
          const toasts = window.__zustandStores.toast.getState();
          const id = toasts.addToast({ title: 'Unrelated', message: 'An unrelated toast.', durationMs: 60_000 });
          toasts.dismissToast(id);
        }",
    );
}

fn list_asks_at_once() {
    let page = launch_page();
    fire_report(&page, kept_shell());
    let toast = toast_saying(&page, SHELL_STILL_RUNS);
    expect(&toast).to_be_visible();
    end_shell(&page);
    open_review(&page, SHELL_STILL_RUNS);

    let shell = row(&page, "cmd");
    expect(&shell).to_have_attribute("data-state", "ended");
    expect(&shell).to_contain_text("No longer running.");
    expect(&action(&shell)).to_have_text("Ended");
    expect(&action(&shell)).to_be_disabled();
    // The row stays in its part of the list while that is open.
    expect(&page.get_by_test_id("leftover-processes-running")).to_contain_text("cmd");
    toast.wait_detached(5_000);
    // Only the row that says that it runs was asked about.
    let asked = check_calls(&page).concat();
    assert!(asked.iter().any(|id| id == "kept-cmd"), "{asked:?}");
    assert!(!asked.iter().any(|id| id == "stopped-vite"), "{asked:?}");
}

fn still_running() {
    let page = launch_page();
    fire_report(&page, kept_shell());
    open_review(&page, SHELL_STILL_RUNS);

    poll(|| check_calls(&page).len()).until(|count| *count > 0);
    let shell = row(&page, "cmd");
    expect(&shell).to_have_attribute("data-state", "running");
    expect(&shell).to_contain_text("Other work uses it too.");
    page.get_by_test_id("leftover-processes-close").click();
    expect(&toast_saying(&page, SHELL_STILL_RUNS)).to_be_visible();
}

fn toast_asks_by_itself() {
    let page = launch_with_clock();
    fire_fresh_report(&page, kept_shell());
    let toast = toast_saying(&page, SHELL_STILL_RUNS);
    expect(&toast).to_be_visible();
    end_shell(&page);

    page.run_for(LEFTOVER_RECHECK_FAST_MS);
    toast.wait_detached(10_000);
    let asked = check_calls(&page).concat();
    assert!(asked.iter().any(|id| id == "kept-cmd"), "{asked:?}");
}

fn one_question_at_a_time() {
    let page = launch_with_clock();
    // The core does not answer until the test lets it.
    page.evaluate(
        "() => {
          window.__mockLeftoverCheckGate = new Promise((resolve) => { window.__mockReleaseLeftoverCheckGate = resolve; });
        }",
    );
    freeze(&page);
    fire_fresh_report(&page, kept_shell());
    expect(&toast_saying(&page, SHELL_STILL_RUNS)).to_be_visible();
    assert_eq!(check_calls(&page).len(), 0);

    page.run_for(LEFTOVER_RECHECK_FAST_MS);
    poll(|| check_calls(&page)).to_be([["kept-cmd"]]);

    // Each of these would start a new wait, if nothing held the next question back until this one has its answer.
    churn_toasts(&page);
    fire_fresh_report(
        &page,
        report(
            "report-unrelated-stopped",
            &[leftover("unrelated-vite", &json!({}))],
        ),
    );
    churn_toasts(&page);
    page.run_for(3 * LEFTOVER_RECHECK_FAST_MS);
    assert_eq!(check_calls(&page), [["kept-cmd"]]);

    // The next question comes a whole wait after the answer, and not at once.
    page.evaluate("() => { window.__mockReleaseLeftoverCheckGate(); }");
    page.run_for(LEFTOVER_RECHECK_FAST_MS - 1_000);
    assert_eq!(check_calls(&page), [["kept-cmd"]]);
    page.run_for(1_000);
    poll(|| check_calls(&page)).to_be([["kept-cmd"], ["kept-cmd"]]);
}

fn changes_push_nothing_back() {
    let page = launch_with_clock();
    freeze(&page);
    fire_fresh_report(&page, kept_shell());
    expect(&toast_saying(&page, SHELL_STILL_RUNS)).to_be_visible();

    // In steps of a quarter, so that it stands on each moment exactly. A wait that began again with each change would never
    // end, because the changes come sooner than that.
    for calls_after_tick in [1_usize, 2] {
        for quarter in 1..=4 {
            page.run_for(LEFTOVER_RECHECK_FAST_MS / 4);
            if quarter < 4 {
                assert_eq!(check_calls(&page).len(), calls_after_tick - 1);
                churn_toasts(&page);
            }
        }
        poll(|| check_calls(&page).len()).to_be(calls_after_tick);
        churn_toasts(&page);
    }
}

fn own_stop_settles() {
    let page = launch_page();
    fire_report(&page, kept_shell());
    let toast = toast_saying(&page, SHELL_STILL_RUNS);
    expect(&toast).to_be_visible();
    open_review(&page, SHELL_STILL_RUNS);

    // The list has asked, and the program runs. So only the button can end this.
    let shell = row(&page, "cmd");
    poll(|| check_calls(&page).len()).until(|count| *count > 0);
    expect(&shell).to_have_attribute("data-state", "running");
    expect(&toast).to_be_visible();

    button(&shell, "Stop cmd").click();
    expect(&shell).to_have_attribute("data-state", "stopped");
    expect(&action(&shell)).to_have_text("Stopped");
    toast.wait_detached(10_000);
    // The list stays, because the user works in it.
    expect(&dialog(&page)).to_be_visible();
    expect(&shell).to_be_visible();
    assert_eq!(stop_calls(&page), json!(["kept-cmd"]));
}
