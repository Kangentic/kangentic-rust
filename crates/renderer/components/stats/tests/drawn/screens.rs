//! The dashboard as it is drawn first. `drawn(element)` of `scripts/port-record-page.ts` drew the original.

use dioxus::prelude::*;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_stats::lazy_stats_dashboard::StatsDashboardSkeleton;
use kangentic_ui_stats::stats_dashboard_body::StatsDashboardBody;

use super::dashboard::DashboardCase;
use super::drawing::{assert_alike, difference, draw, load};
use super::quiet_window::{Answers, quiet_app};

/// How long ago each project was used, told from today. The original told it from the moment of the numbers, where
/// the recording holds its clock. The table reads the computer's own.
fn told_today(original: &str, shown: &DashboardCase) -> String {
    let mut text = original.to_owned();
    let Some(payload) = &shown.payload else {
        return text;
    };
    let projects = payload.per_project.iter().flatten();
    for moment in projects.filter_map(|project| project.last_active_ms) {
        let clocks = [
            LocalTime::at(payload.generated_at_ms.get()),
            LocalTime::now(),
        ];
        let [then, today] = clocks.map(|clock| clock.format_relative_time(moment.get()));
        text = text.replace(&format!(">{then}<"), &format!(">{today}<"));
    }
    text
}

#[test]
fn the_dashboard_is_drawn_the_same() {
    let mut wrong = Vec::new();
    for (case, original) in load("dashboard-body") {
        let shown: DashboardCase = case.argument(0);
        let name = shown.name.clone();
        let original = told_today(&original, &shown);
        let app = move || {
            let app = quiet_app(Answers::default());
            shown.clone().fill(&app);
            app
        };
        let port = draw(app, || rsx! { StatsDashboardBody {} });
        let difference = difference(&port, &original);
        wrong.extend(difference.map(|difference| format!("{name}, {difference}")));
    }
    let skeleton = draw(
        || quiet_app(Answers::default()),
        || rsx! { StatsDashboardSkeleton {} },
    );
    for (_, original) in load("dashboard-skeleton") {
        wrong.extend(difference(&skeleton, &original));
    }
    assert_alike(&wrong);
}
