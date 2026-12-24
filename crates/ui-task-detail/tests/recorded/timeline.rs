//! The lane of the Route card.

use jiff::tz::TimeZone;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{TaskReportActivityBand, TaskReportRouteColumn};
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
