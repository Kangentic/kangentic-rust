//! What keeps macOS from slowing the host down while an agent works.

use std::sync::atomic::AtomicUsize;

use kangentic_config::platform::{
    AppNapActivity, AppNapCalls, AppNapFailureStage, AppNapReporter, AppNapToken, NativeCallError,
    TAIL,
};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::ActivityState;

use super::*;
use crate::spawn::testing::on_local_set;

/// Counts how often the activity began and ended.
#[derive(Clone, Default)]
struct Held {
    begun: Arc<AtomicUsize>,
    ended: Arc<AtomicUsize>,
}

impl Held {
    fn counts(&self) -> (usize, usize) {
        let [begun, ended] = [&self.begun, &self.ended].map(|count| count.load(Ordering::Relaxed));
        (begun, ended)
    }
}

impl AppNapCalls for Held {
    fn begin(&self) -> Result<Box<dyn AppNapToken>, NativeCallError> {
        self.begun.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(self.clone()))
    }
}

impl AppNapToken for Held {
    fn end(self: Box<Self>) -> Result<(), NativeCallError> {
        self.ended.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

struct NapRig {
    rig: Rig,
    held: Held,
    reporter: Rc<RefCell<Option<AppNapReporter>>>,
}

fn nap_rig() -> NapRig {
    let held = Held::default();
    let reporter = Rc::<RefCell<Option<AppNapReporter>>>::default();
    let (calls, given) = (held.clone(), Rc::clone(&reporter));
    let rig = rig_with(Setup {
        platform: Platform::MacOs,
        create_app_nap: Some(Box::new(move |reporter, on_state_change| {
            *given.borrow_mut() = Some(Arc::clone(&reporter));
            AppNapActivity::new(Some(Box::new(calls)), reporter, Some(on_state_change))
        })),
        ..Setup::default()
    });
    NapRig {
        rig,
        held,
        reporter,
    }
}

fn tail_ms() -> u64 {
    u64::try_from(TAIL.as_millis()).unwrap()
}

impl NapRig {
    async fn becomes(&self, session_id: &str, activity: &str) {
        let set = json!({ "type": "setActivity", "sessionId": session_id, "activity": activity });
        self.rig.command(set).await;
    }
}

#[tokio::test(start_paused = true)]
async fn the_activity_is_held_while_a_session_works_and_two_minutes_longer() {
    on_local_set(async {
        let nap = nap_rig();
        nap.rig.spawn(json!({})).await;
        nap.becomes("session-1", "thinking").await;
        assert_eq!(nap.held.counts(), (1, 0));
        nap.becomes("session-1", "idle").await;
        after(tail_ms() - 1).await;
        assert_eq!(nap.held.counts(), (1, 0));
        after(1).await;
        assert_eq!(nap.held.counts(), (1, 1));
        let told = |state| json!({ "type": "appNapState", "state": state });
        assert_eq!(
            nap.rig.of("appNapState"),
            [told("none"), told("held"), told("none")]
        );
        assert_eq!(nap.rig.kinds()[0], "appNapState");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_session_that_is_gone_or_ended_does_not_work() {
    on_local_set(async {
        for is_removed in [true, false] {
            let nap = nap_rig();
            let terminal = nap.rig.spawn(json!({})).await;
            nap.becomes("session-1", "thinking").await;
            if is_removed {
                let remove = json!({ "type": "removeSession", "sessionId": "session-1" });
                nap.rig.command(remove).await;
            } else {
                nap.rig.exit(&terminal, 1).await;
            }
            after(tail_ms() - 10).await;
            // Read out of a dead agent.
            nap.becomes("session-1", "thinking").await;
            after(10).await;
            assert_eq!(nap.held.counts(), (1, 1));
        }
        let nap = nap_rig();
        nap.becomes("never-spawned", "thinking").await;
        assert_eq!(nap.held.counts(), (0, 0));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_late_exit_of_a_replaced_terminal_ends_nothing() {
    on_local_set(async {
        let nap = nap_rig();
        let replaced = nap.rig.spawn(json!({})).await;
        nap.becomes("session-1", "thinking").await;
        nap.rig.spawn(json!({ "ptyId": 2 })).await;
        nap.becomes("session-1", "thinking").await;
        nap.rig.exit(&replaced, 0).await;
        after(tail_ms() * 2).await;
        assert_eq!(nap.held.counts().1, 0);
        nap.becomes("session-1", "idle").await;
        after(tail_ms()).await;
        assert_eq!(nap.held.counts().1, 1);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_agent_on_an_ssh_host_counts_until_its_session_ends() {
    on_local_set(async {
        let nap = nap_rig();
        nap.rig
            .handle
            .note_remote_activity("remote-1", ActivityState::Thinking);
        settle().await;
        assert_eq!(nap.held.counts(), (1, 0));
        nap.rig.handle.note_remote_session_ended("remote-1");
        after(tail_ms()).await;
        assert_eq!(nap.held.counts(), (1, 1));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn each_failure_is_told_once_by_the_code_of_its_stage() {
    on_local_set(async {
        let nap = nap_rig();
        let reporter = nap.reporter.borrow().clone().unwrap();
        for stage in [
            AppNapFailureStage::Begin,
            AppNapFailureStage::Begin,
            AppNapFailureStage::End,
            AppNapFailureStage::Check,
            AppNapFailureStage::Holder,
        ] {
            reporter(&CaughtError::default(), stage);
        }
        let codes: Vec<_> = nap
            .rig
            .of("handledError")
            .iter()
            .map(|event| text(&event["code"]))
            .collect();
        let expected = [
            "app_nap_begin",
            "app_nap_end",
            "app_nap_check",
            "app_nap_holder",
        ];
        assert_eq!(codes, expected);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_quit_leaves_the_activity_as_it_is() {
    on_local_set(async {
        let nap = nap_rig();
        nap.rig.spawn(json!({})).await;
        nap.becomes("session-1", "thinking").await;
        nap.becomes("session-1", "idle").await;
        nap.rig.command(json!({ "type": "shutdown" })).await;
        after(tail_ms() * 2).await;
        nap.becomes("session-1", "thinking").await;
        assert_eq!(nap.held.counts(), (1, 0));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_app_can_ask_whether_it_works() {
    on_local_set(async {
        let checked = nap_rig().rig.answer("appNapSelfCheck", json!({})).await;
        assert_eq!(checked, json!({ "outcome": "passed", "errorName": null }));

        // The core inside the app holds nothing.
        let rig = rig();
        rig.spawn(json!({})).await;
        rig.command(
            json!({ "type": "setActivity", "sessionId": "session-1", "activity": "thinking" }),
        )
        .await;
        let checked = rig.answer("appNapSelfCheck", json!({})).await;
        assert_eq!(
            checked,
            json!({ "outcome": "unsupported", "errorName": null })
        );
    })
    .await;
}
