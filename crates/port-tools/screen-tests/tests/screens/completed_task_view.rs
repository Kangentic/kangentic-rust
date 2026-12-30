//! The window of a completed task: the strip with its figures, the five tabs, the route it took and all that its agents did. Then the
//! Done column with its list, and the same window inside the Agent Monitor.
//!
//! A case that says "it never asks" writes down what the page asks the core. Another case shows the same question being asked.
use serde::Serialize;
use serde_json::{Value, json};

use crate::app::{WINDOW, fill, open_app};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::File;

mod activity;
mod conversation;
mod elsewhere;
mod report;
mod summary;
mod tools;
mod usage;

pub const FILE: File = File::free(&[
    (
        "Completed task view > the header strip reads the task and its status, and the Summary tab is selected",
        summary::reads_the_strip,
    ),
    (
        "Completed task view > at a narrow window the strip, the status and the tabs all fit",
        summary::fits_a_narrow_window,
    ),
    (
        "Completed task view > a non-zero exit reads Exited with its code",
        summary::non_zero_exit,
    ),
    (
        "Completed task view > a null exit reads Completed",
        summary::null_exit,
    ),
    (
        "Completed task view > the arrow keys, Home and End move between tabs and select them",
        summary::keys_of_the_tabs,
    ),
    (
        "Completed task view > with summaries off, the summary card says so, offers Settings, and shows the last message",
        summary::summaries_off,
    ),
    (
        "Completed task view > with summaries on and no agent chosen, the summary card names what is missing",
        summary::no_agent_chosen,
    ),
    (
        "Completed task view > a written summary is shown, and the last message is never read",
        summary::written_summary,
    ),
    (
        "Completed task view > a pending summary reads the last message for this task and project",
        summary::pending_summary,
    ),
    (
        "Completed task view > a summary state with no last message on record shows the state and no Last message block",
        summary::no_last_message,
    ),
    (
        "Completed task view > with Knowledge Graph indexing off, the summary card says so and offers Settings",
        summary::indexing_off,
    ),
    (
        "Completed task view > a summary that is pending with nothing missing reads Summary pending and offers no Settings",
        summary::nothing_missing,
    ),
    (
        "Completed task view > on an Intel Mac a pending summary reads Unavailable, over a config that would otherwise be ready",
        summary::on_an_intel_mac,
    ),
    (
        "Completed task view > a failed report read says the record could not be read and shows no header strip",
        summary::failed_report,
    ),
    (
        "Completed task view > the Conversation tab reads the newest session of this task with the host project, in the view itself",
        conversation::reads_the_newest_session,
    ),
    (
        "Completed task view > the Conversation tab on a task with no session history says so in one line and opens nothing",
        conversation::no_history,
    ),
    (
        "Completed task view > the Route lists each column, with visit cards only under a column with two real stays",
        summary::route,
    ),
    (
        "Completed task view > Commits says how many of the total it lists only when some are left out",
        summary::some_commits_left_out,
    ),
    (
        "Completed task view > a Route whose move log begins after the task started gets no note of its own",
        summary::late_move_log,
    ),
    (
        "Completed task view > a Route pill opens the Conversation tab on its column, and a second pill switches the column",
        conversation::from_a_pill,
    ),
    (
        "Completed task view > a stay row opens its column's tab at that stay's first turn",
        conversation::from_a_stay,
    ),
    (
        "Completed task view > a pill opens the tab beside a conversation window open for the task, and leaves that window as it was",
        conversation::beside_a_window,
    ),
    (
        "Completed task view > Background calls show a total no call reported as a dash, not a zero",
        usage::calls_without_figures,
    ),
    (
        "Completed task view > a task with no column history shows no Route and no Column column",
        usage::no_column_history,
    ),
    (
        "Completed task view > Runs lists every run oldest first, each naming its conversation with a Session pill",
        usage::runs,
    ),
    (
        "Completed task view > a Usage header sorts its table: highest first, then flipped, then back to the table's own order",
        usage::sorts,
    ),
    (
        "Completed task view > a run that returns to a column lists it each time, in order",
        usage::returns_to_a_column,
    ),
    (
        "Completed task view > the Runs Total shows a total no run reported as a dash",
        usage::total_of_nothing,
    ),
    (
        "Completed task view > the Runs Total shows the one reported runtime and cost formatted, never zeroed by an unreported run",
        usage::total_of_one,
    ),
    (
        "Completed task view > a run that crashed is marked in Runs while the task, whose last run ended cleanly, reads Completed",
        usage::crashed_run,
    ),
    (
        "Completed task view > a run's tool pill opens its own per-tool table below it, shows the rows it was given and fetches nothing",
        usage::tools_of_a_run,
    ),
    (
        "Completed task view > the Usage tab reads the Agents card, the strip splits its Cost, and the Background calls card",
        usage::agents_and_calls,
    ),
    (
        "Completed task view > the strip's Cost has no split while only one of several agent rows spent",
        usage::one_agent_spent,
    ),
    (
        "Completed task view > the strip's Cost splits by agent once exactly two agent rows each spent",
        usage::two_agents_spent,
    ),
    (
        "Completed task view > the Usage Total rows show report.totals, not a sum of the rows above them",
        usage::totals_of_the_report,
    ),
    (
        "Completed task view > Background calls shows ten rows, then Show all",
        usage::ten_calls,
    ),
    (
        "Completed task view > Background calls sorts every call before the cut, so the dearest leads while Show all is collapsed and keeps leading",
        usage::sorts_before_the_cut,
    ),
    (
        "Completed task view > Runs lists runs oldest first when the report hands its conversations over in another order",
        usage::conversations_out_of_order,
    ),
    (
        "Completed task view > the Usage tables share one column grid, so Runs and Background calls line up by name",
        usage::one_grid,
    ),
    (
        "Completed task view > with recorded activity, the view splits agent time into active and waiting",
        activity::active_and_waiting,
    ),
    (
        "Completed task view > the route timeline folds a long wait, names each band kind in its tip, and dates both ends of a multi-day lane",
        activity::three_days,
    ),
    (
        "Completed task view > a one-day lane reads its ends as times, the legend clamps No agent to zero, and the lane is not a Tab stop",
        activity::one_hour,
    ),
    (
        "Completed task view > a report with no end time still draws the legend and the lane, with No agent at 0s",
        activity::no_end,
    ),
    (
        "Completed task view > the strip and the stays carry their split, and a narrow strip rounds Elapsed, Active and Waiting to minutes",
        activity::rounds_to_minutes,
    ),
    (
        "Completed task view > without recorded activity a stay and a column pill keep the plain tip, with no split",
        activity::nothing_recorded,
    ),
    (
        "Completed task view > sorting Runs by Active orders a run with no activity by its runtime, and a run with neither shows a dash",
        activity::sorts_by_active,
    ),
    (
        "Completed task view > a task with no runs on record says so on the Usage tab",
        usage::no_runs,
    ),
    (
        "Per-tool table on a completed task > the Total has no pill when no per-tool rows are on record",
        tools::no_rows,
    ),
    (
        "Per-tool table on a completed task > Cost / token / interrupted columns are conditional on row data",
        tools::columns_left_out,
    ),
    (
        "Per-tool table on a completed task > Cost and Failed columns appear when at least one row has them",
        tools::cost_and_failed,
    ),
    (
        "Per-tool table on a completed task > rows default to Calls, most first, and a header click re-sorts and then reverses",
        tools::sorts,
    ),
    (
        "Per-tool table on a completed task > the Tool header sorts A to Z on the first click and Z to A on the second",
        tools::sorts_by_name,
    ),
    (
        "Per-tool table on a completed task > a row with no result tokens sorts last under the Tokens header in both directions",
        tools::sorts_without_tokens,
    ),
    (
        "Per-tool table on a completed task > calls that waited on the user are left out of Time and Avg, and the header says how many",
        tools::waited_calls,
    ),
    (
        "Per-tool table on a completed task > the Time, Avg and Tokens headers explain themselves, and a header with nothing to add has no description",
        tools::explains_headers,
    ),
    (
        "Per-tool table on a completed task > count-only rows hide Time and Avg and still show estimated result tokens",
        tools::only_counts,
    ),
    (
        "Done Column > completed section is always visible with header",
        elsewhere::section_of_done,
    ),
    (
        "Done Column > shows completed tasks and \"View all\" button",
        elsewhere::view_all,
    ),
    (
        "Done Column > completed dialog opens from \"View all\" and reads Agent runtime",
        elsewhere::dialog_of_all,
    ),
    (
        "Done Column > empty state shows when no completed tasks exist",
        elsewhere::nothing_done,
    ),
    (
        "Task detail hosted in the Agent Monitor > a completed task detail in the monitor opens its conversation in its own tab, never a window",
        elsewhere::completed_in_the_monitor,
    ),
    (
        "Task detail hosted in the Agent Monitor > a running task detail in the monitor shows no conversation pill and no View conversation item",
        elsewhere::running_in_the_monitor,
    ),
]);

const PROJECT: &str = "proj-completed-test";
const TASK: &str = "task-completed-1";
/// All figures of the strip.
const METRICS: &str = r#"[data-testid^="completed-metric-"]"#;
const STATUS: &str = r#"[data-testid="completed-status"]"#;

/// A completed task, and what it has other than the usual.
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Completed {
    /// No agent ever ran.
    without_summary: bool,
    /// Put over the usual figures of its session, by the names of the core.
    summary: Value,
    /// Without one the stand-in makes it from the figures of the session.
    report: Option<Value>,
    written_summary: Option<&'static str>,
    last_message: Option<&'static str>,
    knowledge_graph: Option<Value>,
    /// Two sessions, with one turn in each stay of the full report.
    conversation: bool,
    /// A merged pull request and an issue.
    linked: bool,
    /// How many more tasks are completed.
    others: u32,
    /// Nothing is completed, this task neither.
    without_task: bool,
    /// Runs before the seed.
    #[serde(skip)]
    before: &'static str,
    /// For a case that reads a time of the day. `None` is that of the computer.
    #[serde(skip)]
    time_zone: Option<&'static str>,
}

/// The usual task with this report.
fn reported(report: Value) -> Completed {
    Completed {
        report: Some(report),
        ..Completed::default()
    }
}

/// The same on a computer where each time of the day is that of the report.
fn reported_in_utc(report: Value) -> Completed {
    Completed {
        time_zone: Some("UTC"),
        ..reported(report)
    }
}

impl Completed {
    #[track_caller]
    fn launch(&self) -> App {
        let seed = include_str!("seeds/completed_task_view.js");
        let seed = fill(seed, &[("SEED", &json!(self).to_string())]);
        let how = Open {
            size: Some(WINDOW),
            time_zone: self.time_zone,
            ..Open::default()
        };
        let page = open_app(&how, &[self.before, &seed]);
        page.wait_for_selector("text=Kangentic", 15_000);
        App { page }
    }

    /// The app with the task's window open.
    #[track_caller]
    fn open(&self) -> App {
        let app = self.launch();
        app.open_task();
        app
    }

    #[track_caller]
    fn open_usage(&self) -> App {
        let app = self.open();
        app.open_usage();
        app
    }
}

struct App {
    page: Page,
}

impl Find for App {
    fn locator(&self, selector: &str) -> Locator {
        self.page.locator(selector)
    }
}

impl App {
    #[track_caller]
    fn open_task(&self) {
        self.locator(r#"[data-swimlane-name="Done"]"#)
            .wait_visible(10_000);
        self.locator("text=Completed Test Task").click();
        expect(&self.get_by_test_id("completed-task-view")).to_be_visible();
    }

    fn tab(&self, name: &str) -> Locator {
        self.get_by_role(&Role::named("tab", name))
    }

    #[track_caller]
    fn expect_tab(&self, name: &str) {
        expect(&self.tab(name)).to_have_attribute("aria-selected", "true");
    }

    #[track_caller]
    fn open_usage(&self) {
        self.tab("Usage").click();
        expect(&self.get_by_test_id("completed-panel-usage")).to_be_visible();
    }

    fn strip(&self) -> Locator {
        self.get_by_test_id("completed-header-strip")
    }

    /// One figure of the strip.
    fn metric(&self, name: &str) -> Locator {
        self.strip()
            .get_by_test_id(&format!("completed-metric-{name}"))
    }

    /// How the task ended.
    #[track_caller]
    fn expect_status(&self, status: &str) {
        expect(&self.locator(STATUS)).to_have_attribute("aria-label", status);
    }

    fn pill_of(&self, column: &str) -> Locator {
        self.locator(&format!(
            r#"[data-testid="route-column-pill"][data-swimlane-name="{column}"]"#
        ))
    }

    /// The table of the runs, on the Usage tab.
    fn runs(&self) -> Locator {
        self.get_by_test_id("completed-runs")
    }

    #[track_caller]
    fn strip_width(&self) -> f64 {
        let width = self
            .strip()
            .evaluate("(strip) => strip.getBoundingClientRect().width");
        width.as_f64().expect("the strip has a width")
    }

    /// Opens at full width, because a narrow board folds the list of Done away, and only then makes the page as narrow as the app allows.
    /// The task's window gives up what the page lost. So the strip has to become narrower, and not only be narrow enough.
    #[track_caller]
    fn narrow(&self) {
        let before = self.strip_width();
        self.make_page_narrow();
        poll(|| self.strip_width()).until(|width| *width < before.min(900.0));
    }

    #[track_caller]
    fn make_page_narrow(&self) {
        self.page.set_viewport_size(900, 700);
    }

    /// The last of these is not cut off by the end of the strip. The strip never wraps, so only the right ends tell. One pixel is for
    /// the rounding on other computers.
    #[track_caller]
    fn expect_inside_the_strip(&self, selector: &str) {
        poll(|| past_the_end(&self.strip(), selector))
            .until(|past| past.is_some_and(|past| past <= 1.0));
    }

    /// Writes down from now on what the page asks the core by these methods, such as `sessions.getTaskReport`.
    #[track_caller]
    fn record(&self, methods: &[&str]) {
        self.page.evaluate_with(
            "(names) => {
              window.__asked = [];
              for (const name of names) {
                const [group, method] = name.split('.');
                const original = window.electronAPI[group][method];
                window.electronAPI[group][method] = (...values) => {
                  window.__asked.push({ name, values });
                  return original.apply(window.electronAPI[group], values);
                };
              }
            }",
            methods,
        );
    }

    /// The values of each question by this method, the oldest first.
    #[track_caller]
    fn asked(&self, method: &str) -> Vec<Value> {
        self.page.read(
            "(name) => window.__asked.filter((one) => one.name === name).map((one) => one.values)",
            method,
        )
    }

    #[track_caller]
    fn expect_never_asked(&self, method: &str) {
        let asked = self.asked(method);
        assert!(asked.is_empty(), "{method}: {asked:?}");
    }

    #[track_caller]
    fn forget_asked(&self) {
        self.page.evaluate("() => { window.__asked = []; }");
    }
}

/// How far the last of these elements goes past the right end of `around`. `None` is that there is no such element.
#[track_caller]
fn past_the_end(around: &Locator, inside: &str) -> Option<f64> {
    let past = around.evaluate_with(
        "(around, inside) => {
          const last = [...around.querySelectorAll(inside)].at(-1);
          return last ? last.getBoundingClientRect().right - around.getBoundingClientRect().right : null;
        }",
        inside,
    );
    past.as_f64()
}

/// The session that the window for conversations shows. It is no part of the task's window.
#[track_caller]
fn session_of_the_window(page: &Page) -> Value {
    page.evaluate("() => window.__zustandStores.session.getState().conversationSessionId")
}
