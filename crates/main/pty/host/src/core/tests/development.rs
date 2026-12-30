//! What the app asks of the core that only one of its builds, or only the program on this computer, answers.

use super::*;
use crate::spawn::testing::on_local_set;

#[tokio::test(start_paused = true)]
async fn a_development_build_traces_its_terminals_and_times_their_flushes() {
    on_local_set(async {
        let traced = Rc::<RefCell<Vec<Value>>>::default();
        let kept = Rc::clone(&traced);
        let rig = rig_with(Setup {
            trace: Some(Box::new(move |session_id, event, detail| {
                kept.borrow_mut().push(json!([session_id, event, detail]));
            })),
            ..Setup::default()
        });
        rig.answer("devArmRoundTripProbe", json!({ "durationMs": 60_000 }))
            .await;
        rig.spawn(json!({})).await;
        rig.show(&["session-1"]).await;
        let terminal = rig.newest();
        rig.feed(&terminal, "hello").await;
        flush().await;
        rig.command(
            json!({ "type": "resizeBuffer", "sessionId": "session-1", "cols": 100, "rows": 40 }),
        )
        .await;

        let resized = json!([
            "session-1",
            "pty-resize",
            { "fromCols": 120, "toCols": 100, "fromRows": 30, "toRows": 40 },
        ]);
        assert!(traced.borrow().contains(&resized), "{:?}", traced.borrow());
        let reading = rig.answer("devReadRoundTripProbe", json!({})).await;
        let timer = &reading["flushTimers"][0];
        assert_eq!(timer["sessionId"], "session-1", "{reading}");
        assert_eq!(timer["requestedMs"].as_f64(), Some(16.0), "{reading}");
        assert!(timer["actualMs"].as_f64() >= Some(0.0), "{reading}");
        assert!(rig.answer("devLagReport", json!({})).await.is_object());
    })
    .await;
}

/// In the app that runs the core itself nothing reaches another computer.
#[tokio::test(start_paused = true)]
async fn a_core_alone_refuses_what_is_meant_for_an_ssh_host() {
    on_local_set(async {
        let rig = rig();
        let asked = json!({ "op": "removeHost", "hostId": "h" });
        let refused = rig.ask("remote", asked).await.unwrap_err();
        assert_eq!(refused.message, "SSH hosts are not available here");
    })
    .await;
}

/// Its database is deleted right after the answer, so the answer waits for it to be closed.
#[tokio::test(start_paused = true)]
async fn a_project_is_closed_before_the_app_is_told_so() {
    on_local_set(async {
        let rig = rig();
        let mut closed = rig
            .handle
            .handle_request("closeProject", json!({ "projectId": "project-1" }));
        settle().await;
        assert!((&mut closed).now_or_never().is_none());
        let (project_id, close) = rig.transcripts.closing.borrow_mut().pop().unwrap();
        assert_eq!(project_id, "project-1");
        close.send(()).unwrap();
        assert_eq!(closed.await.unwrap(), Some(json!(true)));
    })
    .await;
}

/// The original stops a second start with it. Nothing here makes one, so the running terminal stays.
#[tokio::test(start_paused = true)]
async fn a_cancel_of_a_start_leaves_the_terminal_that_runs() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.command(json!({ "type": "cancelSpawn", "sessionId": "session-1" }))
            .await;
        assert_eq!(terminal.called(), [""; 0]);
        assert_eq!(rig.core.live_child_count(), 1);
    })
    .await;
}
