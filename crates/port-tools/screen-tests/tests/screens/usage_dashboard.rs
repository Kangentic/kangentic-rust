//! The usage page: what the agents cost, in tokens and in money, for one project or for all. Without these a user can read figures of
//! another range or project than the one that is chosen, take a figure that nobody reported for a zero, or find no way out of the page.
use serde_json::{Value, json};

use crate::app::{WINDOW, fill, open_app};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;
use crate::values::matches;

mod background;
mod charts;
mod opening;
mod projects;
mod range;
mod tiles;
mod without_figures;

pub const FILE: File = File::free(&[
    (
        "usage dashboard > opens from the rail's Usage item, closes via that item again, Escape, and the keybinding toggles",
        opening::by_rail_and_keys,
    ),
    (
        "usage dashboard > range selection refetches with the new period and persists to config",
        range::is_kept,
    ),
    (
        "usage dashboard > scope select switches between named projects and the app-wide rollup",
        range::of_a_project_or_all,
    ),
    (
        "usage dashboard > per-project table sorts both directions, clears on the third click, and shift-click adds a tie-break level",
        projects::sorts,
    ),
    (
        "usage dashboard > a sortable per-project header describes its column and the Shift+Click sort, and a click on it still sorts",
        projects::header_says_what_it_is,
    ),
    (
        "usage dashboard > per-project table Files column renders each project's summed filesChanged value",
        projects::files_and_waiting,
    ),
    (
        "usage dashboard > the Sessions tile shows \"N active now\" for live running/queued sessions scoped to the current project",
        tiles::active_now,
    ),
    (
        "usage dashboard > the Tokens tile flags a range that reaches back before per-turn capture started",
        tiles::tokens_began_later,
    ),
    (
        "usage dashboard > the Avg Active tile and the Subagents tile with its By-subagent card report the default fixture",
        tiles::active_time_and_subagents,
    ),
    (
        "usage dashboard > the Avg Active sub-line goes away with no coverage, and reads the wait when present",
        tiles::waiting_line,
    ),
    (
        "usage dashboard > hides the By-subagent card entirely for a range with no fan-out",
        tiles::no_subagents,
    ),
    (
        "usage dashboard > says which agents cannot report subagent usage, instead of a dash that reads as \"nothing fanned out\"",
        tiles::blind_agent,
    ),
    (
        "usage dashboard > the custom month-window picker applies a bounded range, survives scope cycling, and clears via the period pills",
        range::of_months,
    ),
    (
        "usage dashboard > the Cost/Tokens metric re-keys the breakdown donuts (center total follows the toggle)",
        charts::rings_follow_the_metric,
    ),
    (
        "usage dashboard > the Background card and its history table report background calls apart from the session tiles",
        background::card_and_history,
    ),
    (
        "usage dashboard > the Background legend keeps long translated job names in its card at the smallest window",
        background::long_names,
    ),
    (
        "usage dashboard > the Design agents card and the Cost subline say how much of the totals the Design agents spent, and Live shows neither (#1453)",
        background::design_agents,
    ),
    (
        "usage dashboard > a job that reported exactly zero has no band and a hollow swatch, apart from reported and unreported jobs",
        background::zero_has_no_band,
    ),
    (
        "usage dashboard > with every called job unreported or zero the lane is one empty track",
        background::empty_lane,
    ),
    (
        "usage dashboard > the legend re-measures when the Cost/Tokens toggle changes its text, with no resize",
        background::legend_measures_again,
    ),
    (
        "usage dashboard > flipping Cost/Tokens changes the Burn Rate tile, the second chart, the list order, and the project table",
        charts::all_follow_the_metric,
    ),
    (
        "usage dashboard > clicking a daily bar drills into that day and the chip returns to the base range",
        range::of_a_clicked_day,
    ),
    (
        "usage dashboard > bug #316 regression: the selected range survives a project switch and the refetch carries the new project id",
        range::survives_another_project,
    ),
    (
        "usage dashboard > the usage charts animate with motion on and hold still once Animations is off",
        charts::animations_setting,
    ),
    (
        "usage dashboard > the usage charts hold still under the system reduced-motion preference",
        charts::reduced_motion,
    ),
    (
        "usage dashboard > renders friendly empty states when nothing is recorded",
        without_figures::nothing_recorded,
    ),
    (
        "usage dashboard > a restarting index shows one quiet line, never caches its figures, and clears on the next good read",
        without_figures::restarting_index,
    ),
    (
        "usage dashboard > degrades gracefully for agents that report no cost and no model id",
        without_figures::no_cost_and_no_model,
    ),
    (
        "usage dashboard > Live default period fills the token-type and cumulative cards from tokenSeries, disables per-bucket drilling, and uses token-count empty messages",
        charts::live,
    ),
    (
        "usage dashboard > with no project open, the dashboard opens app-wide (picker reads All Projects)",
        opening::without_a_project,
    ),
    (
        "usage dashboard > the rail's Usage item focuses the detached stats window instead of opening the in-app overlay",
        opening::rail_focuses_its_window,
    ),
    (
        "usage dashboard > the pop-out engine reporting the stats surface as detached closes an already-open in-app overlay",
        opening::closes_for_its_window,
    ),
    (
        "usage dashboard > the surface header pop-out button opens the detached stats window",
        opening::button_opens_its_window,
    ),
]);

const PROJECT_A: &str = "proj-usage-a";
const PROJECT_B: &str = "proj-usage-b";

/// What the first figures after the page opened, or after another range, may take.
const FIGURES: u64 = 10_000;

/// The app. The mock has figures for each range.
struct App {
    page: Page,
}

impl App {
    #[track_caller]
    fn open(seeds: &[&str]) -> Self {
        set_timeout(30_000);
        let how = Open {
            size: Some(WINDOW),
            ..Open::default()
        };
        let page = open_app(&how, seeds);
        page.wait_for_selector("text=Kangentic", 15_000);
        Self { page }
    }

    /// With two projects, of which the first is open.
    #[track_caller]
    fn on_board(more: &[&str]) -> Self {
        let mut seeds = vec![include_str!("seeds/usage_dashboard.js")];
        seeds.extend(more);
        let app = Self::open(&seeds);
        app.page
            .locator(r#"[data-swimlane-name="To Do"]"#)
            .wait_visible(15_000);
        app
    }

    /// With the usage page over the board. It begins with Live, the range of the last hours.
    #[track_caller]
    fn on_usage(more: &[&str]) -> Self {
        let app = Self::on_board(more);
        app.open_usage();
        app
    }

    /// The same, with other figures than those of the mock. `payload` is a name in `usage_dashboard_payloads.js`.
    #[track_caller]
    fn on_usage_with(payload: &str) -> Self {
        let seed = fill(
            include_str!("seeds/usage_dashboard_payloads.js"),
            &[("PAYLOAD", payload)],
        );
        Self::on_usage(&[&seed])
    }

    #[track_caller]
    fn open_usage(&self) {
        self.get("usage-stats-button").click();
        self.get("stats-page").wait_visible(10_000);
    }

    #[track_caller]
    fn close_usage(&self) {
        self.get("app-rail-projects").click();
        self.get("stats-page").wait_hidden(5_000);
    }

    fn get(&self, id: &str) -> Locator {
        self.page.get_by_test_id(id)
    }

    /// A button for a range, such as `This Week`.
    fn range(&self, name: &str) -> Locator {
        self.page.locator(&format!(
            r#"[data-testid="stats-period-group"] button:has-text("{name}")"#
        ))
    }

    #[track_caller]
    fn choose_week(&self) {
        self.range("This Week").click();
    }

    /// `Cost` or `Tokens`.
    #[track_caller]
    fn choose_metric(&self, name: &str) {
        self.page
            .locator(&format!(
                r#"[data-testid="stats-metric-group"] button:has-text("{name}")"#
            ))
            .click();
    }

    #[track_caller]
    fn choose_all_projects(&self) {
        self.get("stats-scope-trigger").click();
        self.get("stats-scope-option-all").click();
    }

    /// What the page asked the core for last: a scope, a range, and a day or months if there are any.
    #[track_caller]
    fn last_question(&self) -> Value {
        self.page
            .evaluate("() => window.electronAPI.usage.__getDashboardStatsCalls.at(-1) ?? null")
    }

    /// Waits until the last question has all of this in it.
    #[track_caller]
    fn expect_last_question(&self, wanted: &Value) {
        poll(|| self.last_question()).until(|seen| matches(seen, wanted));
    }

    /// Waits until the last question was for all projects.
    #[track_caller]
    fn expect_question_for_all(&self) {
        self.expect_last_question(&json!({ "scope": { "kind": "all" } }));
    }

    #[track_caller]
    fn expect_question_for_week_of(&self, project: &str) {
        self.expect_last_question(&json!({
            "scope": { "kind": "project", "projectId": project }, "period": "week",
        }));
    }

    #[track_caller]
    fn expect_words(&self, id: &str, words: &str) {
        expect(&self.get(id)).to_contain_text(words);
    }

    #[track_caller]
    fn expect_no_words(&self, id: &str, words: &str) {
        expect(&self.get(id)).not().to_contain_text(words);
    }

    /// Its whole text.
    #[track_caller]
    fn expect_text(&self, id: &str, text: &str) {
        expect(&self.get(id)).to_have_text(text);
    }

    #[track_caller]
    fn expect_none(&self, id: &str) {
        expect(&self.get(id)).to_have_count(0);
    }

    #[track_caller]
    fn expect_description(&self, id: &str, text: &str) {
        expect(&self.get(id)).to_have_accessible_description(text);
    }
}
