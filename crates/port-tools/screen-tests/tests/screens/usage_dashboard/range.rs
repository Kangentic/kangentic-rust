//! What the figures are of: a time, a day in it, and one project or all.
use serde_json::{Value, json};

use super::{App, PROJECT_A, PROJECT_B};
use crate::expect::{expect, poll};
use crate::locator::{Find, pattern};

pub fn is_kept() {
    let app = App::on_usage(&[]);
    app.choose_week();
    app.expect_question_for_week_of(PROJECT_A);
    let saved = || {
        app.page
            .evaluate("async () => (await window.electronAPI.config.get()).usageStatsPeriod ?? ''")
    };
    poll(saved).to_be("week");
}

pub fn of_a_project_or_all() {
    let app = App::on_usage(&[]);
    app.expect_words("stats-scope-trigger", "Usage Alpha");
    app.choose_all_projects();
    app.expect_question_for_all();
    app.expect_words("stats-scope-trigger", "All Projects");
    let table = app.get("per-project-table");
    expect(&table).timeout(10_000).to_be_visible();
    expect(&app.get("per-project-row").first()).to_be_visible();

    // The other project's figures, while the app stays in its own project.
    app.get("stats-scope-trigger").click();
    app.get("stats-scope-option-project")
        .having_text("Usage Beta")
        .click();
    app.expect_last_question(&json!({ "scope": { "kind": "project", "projectId": PROJECT_B } }));
    app.expect_words("stats-scope-trigger", "Usage Beta");
    expect(&table).not().to_be_visible();
}

pub fn of_months() {
    let app = App::on_usage(&[]);
    // The month before the last one, and the last one. Only the page knows its date and its time zone.
    let (from, to, since, until): (String, String, f64, f64) = app.page.read(
        "() => {
          const now = new Date();
          const month = (back) => new Date(now.getFullYear(), now.getMonth() - back, 1);
          const option = (date) => `${date.getFullYear()}-${date.getMonth()}`;
          return [option(month(2)), option(month(1)), month(2).getTime(), month(0).getTime()];
        }",
        (),
    );
    app.get("stats-custom-trigger").click();
    app.page
        .locator(r#"select[data-testid="stats-custom-from"]"#)
        .select_option(&from);
    app.page
        .locator(r#"select[data-testid="stats-custom-to"]"#)
        .select_option(&to);
    app.get("stats-custom-apply").click();
    app.expect_last_question(&json!({ "customWindow": { "sinceMs": since, "untilMs": until } }));
    let clear = app.get("stats-custom-clear");
    expect(&clear).to_be_visible();

    // Another project keeps the months, so that the same time can be compared.
    app.choose_all_projects();
    app.expect_last_question(&json!({
        "scope": { "kind": "all" }, "customWindow": { "sinceMs": since },
    }));

    app.range("Today").click();
    expect(&clear).not().to_be_visible();
    app.expect_last_question(&json!({ "customWindow": null }));
}

pub fn of_a_clicked_day() {
    let app = App::on_usage(&[]);
    // A bar of Live is five minutes and no day.
    app.choose_week();
    app.expect_last_question(&json!({ "period": "week" }));
    app.page
        .locator(r#"[data-testid="chart-daily"] .recharts-rectangle"#)
        .first()
        .click();
    let chip = app.get("stats-drill-chip");
    expect(&chip).to_be_visible();
    let has_day = |question: &Value| question["drill"]["dayStartMs"].is_number();
    poll(|| app.last_question()).until(has_day);

    // Another project keeps the day.
    app.choose_all_projects();
    expect(&chip).to_be_visible();
    poll(|| app.last_question()).until(|seen| seen["scope"]["kind"] == "all" && has_day(seen));

    // The page still has the answer for the whole range and asks for nothing, so only its store shows that it is back.
    chip.click();
    expect(&chip).not().to_be_visible();
    let is_back = || {
        app.page
            .evaluate("() => window.__zustandStores?.usageDashboard.getState().drill === null")
    };
    poll(is_back).to_be(true);
}

/// The range once went back to Live with another project, or the figures stayed those of the project before.
pub fn survives_another_project() {
    let app = App::on_usage(&[]);
    let week = app.range("This Week");
    week.click();
    expect(&week).to_have_class(pattern("bg-surface-raised", ""));

    // The page covers the list of projects.
    app.close_usage();
    app.page
        .locator(r#"[role="button"]:has-text("Usage Beta")"#)
        .click();
    app.open_usage();
    expect(&week).to_have_class(pattern("bg-surface-raised", ""));
    app.expect_question_for_week_of(PROJECT_B);
}
