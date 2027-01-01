//! The lane of the Route card.

use jiff::tz::TimeZone;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{TaskReport, TaskReportActivityBand, TaskReportRouteColumn};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_task_detail::completed::route_timeline::tip_for;
use kangentic_ui_task_detail::completed::route_timeline_layout::{
    TimelineSegment, layout_route_timeline, segment_at_percent,
};

#[test]
fn the_lane_is_laid_out_as_in_the_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "route-timeline") {
        let bands: Vec<TaskReportActivityBand> = case.argument(0);
        let route: Vec<TaskReportRouteColumn> = case.argument(1);
        let started_at: Option<String> = case.argument(2);
        let ended_at: Option<String> = case.argument(3);
        case.assert_returns(&layout_route_timeline(
            &bands,
            &route,
            started_at.as_deref(),
            ended_at.as_deref(),
            &TimeZone::UTC,
        ));
    }
}

#[test]
fn a_point_of_the_lane_is_in_the_segment_the_original_finds() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "segment-at-percent") {
        let segments: Vec<TimelineSegment> = case.argument(0);
        case.assert_returns(&segment_at_percent(&segments, case.argument(1)));
    }
}

#[test]
fn each_segment_says_what_the_original_says_of_it() {
    let time = LocalTime {
        // The moment every scene starts at, 2026-10-20 at 18:00.
        now: 1_792_519_200_000.0,
        zone: TimeZone::UTC,
        locale: kangentic_i18n::language(),
    };
    for case in load(env!("CARGO_MANIFEST_DIR"), "timeline-tips") {
        let report: TaskReport = case.argument(0);
        let bands = &report.activity.as_ref().unwrap().bands;
        let (started_at, ended_at) = (report.started_at.as_deref(), report.ended_at.as_deref());
        let layout =
            layout_route_timeline(bands, &report.route, started_at, ended_at, &time.zone).unwrap();
        let tips = layout
            .segments
            .iter()
            .map(|segment| tip_for(segment, &report, &time));
        case.assert_returns(&tips.collect::<Vec<_>>());
    }
}
