//! The link's errors, and which requests it repeats.

use kangentic_port_fixtures::load;
use kangentic_remote_link::error::{RemoteError, YesNo};
use kangentic_remote_link::link::host_request_unanswered::{
    HostRequestLinkState, HostRequestWait, UnansweredReason, host_request_unanswered_error,
    host_request_wait_of, is_host_link_down_error, is_host_link_stopped_error,
    is_host_no_answer_error, is_host_reply_lost_error, note_host_request_wait,
};
use kangentic_remote_link::link::host_unreachable::HostUnreachableError;
use kangentic_remote_link::link::repeat_safe_request::is_repeat_safe_request;
use serde_json::{Value, json};

fn yes_no(facts: &Value, name: &str) -> Option<YesNo> {
    facts
        .get(name)
        .map(|fact| if fact == "yes" { YesNo::Yes } else { YesNo::No })
}

#[test]
fn tells_unanswered_requests_apart() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "unanswered-errors") {
        let reason = match case.argument::<String>(0).as_str() {
            "link_stopped" => UnansweredReason::LinkStopped,
            "link_down" => UnansweredReason::LinkDown,
            "no_answer" => UnansweredReason::NoAnswer,
            _ => UnansweredReason::ReplyLost,
        };
        let facts: Value = case.argument(2);
        let mut error = host_request_unanswered_error("m", reason);
        error.host_gap = yes_no(&facts, "hostGap");
        error.host_took_request = yes_no(&facts, "hostTookRequest");
        note_host_request_wait(
            &mut error,
            HostRequestWait {
                method: "snapshot".to_owned(),
                waited_ms: 5.0,
                link_state: Some(HostRequestLinkState::Dropped),
                host_gap: Some(YesNo::No),
                host_took_request: None,
            },
        );
        let code = error.code.clone();
        for _ in 0..case.argument(1) {
            error = RemoteError::new("outer").with_cause(error);
        }
        let wait = host_request_wait_of(&error).map(|wait| {
            let mut told = json!({
                "method": wait.method,
                "waitedMs": wait.waited_ms,
                "linkState": wait.link_state.map(HostRequestLinkState::as_str),
                "hostGap": wait.host_gap.map(YesNo::as_str),
            });
            if let Some(took) = wait.host_took_request {
                told["hostTookRequest"] = json!(took.as_str());
            }
            told
        });
        case.assert_returns(&json!({
            "code": code,
            "stopped": is_host_link_stopped_error(&error),
            "down": is_host_link_down_error(&error),
            "noAnswer": is_host_no_answer_error(&error),
            "replyLost": is_host_reply_lost_error(&error),
            "wait": wait,
        }));
    }
}

#[test]
fn notes_no_wait_on_another_error() {
    let mut other = RemoteError::new("other").with_code("HOST_NO_ANSWER");
    let wait = HostRequestWait {
        method: "snapshot".to_owned(),
        waited_ms: 5.0,
        link_state: None,
        host_gap: None,
        host_took_request: None,
    };
    note_host_request_wait(&mut other, wait);
    assert_eq!(host_request_wait_of(&other), None);
    assert!(!is_host_no_answer_error(&other));
}

#[test]
fn repeats_only_what_is_safe_to_repeat() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "repeat-safe-request") {
        let params: Value = case.argument(1);
        case.assert_returns(&is_repeat_safe_request(
            &case.argument::<String>(0),
            &params,
        ));
    }
}

#[test]
fn an_unreachable_host_is_told_by_its_name_elsewhere() {
    let cause = host_request_unanswered_error("no", UnansweredReason::NoAnswer);
    let error = HostUnreachableError::new("host-1", "The host did not answer.", Some(cause));
    assert_eq!(error.to_string(), "The host did not answer.");
    let remote = RemoteError::from(error);
    assert_eq!(remote.name, "HostUnreachableError");
    assert!(is_host_no_answer_error(&remote));
}
