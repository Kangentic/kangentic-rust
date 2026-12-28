use kangentic_port_fixtures::Case;

use super::*;

fn load(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}

#[test]
fn reads_a_drive_as_the_original_does() {
    for case in load("parse-drive") {
        case.assert_returns(&Drive::parse(Some(&case.argument::<Value>(0))));
    }
    assert_eq!(Drive::parse(None), None);
}

#[test]
fn turns_the_wheel_up_and_then_down() {
    let signs = |direction: &str| -> Vec<f64> {
        let drive = Drive::parse(Some(&json!({ "direction": direction, "ticks": 2 }))).unwrap();
        let dispatches = [0.0, 1.0, 2.0, 3.0].into_iter();
        let sent = dispatches.filter(|dispatch| *dispatch < drive.dispatches());
        sent.map(|dispatch| drive.wheel_sign(dispatch)).collect()
    };
    assert_eq!(signs("up"), [-1.0, -1.0]);
    assert_eq!(signs("down"), [1.0, 1.0]);
    assert_eq!(signs("both"), [-1.0, -1.0, 1.0, 1.0]);
}

#[test]
fn compares_what_was_read_before_and_after() {
    for case in load("sync-work-delta") {
        let after: Value = case.argument(1);
        case.assert_returns(&sync_work_delta(
            case.argument::<Option<Value>>(0).as_ref(),
            &after,
        ));
    }
    for case in load("cpu-in-window") {
        let times = |index| -> IndexMap<String, f64> {
            let entries: Vec<(String, f64)> = case.argument(index);
            entries.into_iter().collect()
        };
        case.assert_returns(&cpu_in_window(&times(0), times(1), case.argument(2)));
    }
    for case in load("within-window") {
        let records: Value = case.argument(0);
        case.assert_returns(&within_window(
            Some(&records),
            case.argument(1),
            case.argument(2),
        ));
    }
}
