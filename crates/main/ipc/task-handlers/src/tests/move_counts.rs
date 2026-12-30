//! What the app counts of a task's move reaches the app's analytics.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::{
    FlagWriter, OnboardingMilestone, UsageAnalytics, UsageEvents,
};
use kangentic_analytics::outside::{Clock, SystemFiles};

use crate::task_move::outside::MoveAnalytics as _;
use crate::task_move::parts_in_app::AppMoveAnalytics;

#[derive(Default)]
struct Sent(Mutex<Vec<(String, UmamiProps)>>);

impl UsageEvents for Sent {
    fn track_event(&self, name: &str, props: Option<UmamiProps>) {
        let props = props.unwrap_or_default();
        self.0.lock().unwrap().push((name.to_owned(), props));
    }

    fn client_id(&self) -> Option<String> {
        None
    }
}

fn one(name: &str, value: &str) -> UmamiProps {
    UmamiProps::from_iter([(name.to_owned(), value.into())])
}

struct Forgets;

impl FlagWriter for Forgets {
    fn write(&self, _: PathBuf, _: String) {}
}

impl Clock for Forgets {
    fn now(&self) -> i64 {
        0
    }
}

#[test]
fn a_moves_event_is_sent_as_it_is_and_a_first_step_is_counted_once() {
    let folder = tempfile::tempdir().unwrap();
    let sent = Arc::new(Sent::default());
    let usage = UsageAnalytics::new(
        sent.clone(),
        Arc::new(Forgets),
        Arc::new(SystemFiles),
        Box::new(Forgets),
    );
    usage.init(&folder.path().join("usage.json"));
    let analytics = AppMoveAnalytics {
        events: sent.clone(),
        usage: Arc::new(usage),
    };

    analytics.track_event("task_moved", one("how", "drag"));
    analytics.track_milestone(OnboardingMilestone::FirstTaskComplete);
    analytics.track_milestone(OnboardingMilestone::FirstTaskComplete);

    let step = OnboardingMilestone::FirstTaskComplete.as_str();
    assert_eq!(
        *sent.0.lock().unwrap(),
        [
            ("task_moved".to_owned(), one("how", "drag")),
            ("onboarding_milestone".to_owned(), one("step", step)),
        ]
    );
}
