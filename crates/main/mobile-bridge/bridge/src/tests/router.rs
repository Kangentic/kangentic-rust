//! The cases of `capability-router.test.ts`.

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use serde_json::{Value, json};

use crate::capability_router::{Answer, CapabilityRequest, CapabilityRouter};
use crate::testing::{PlainFacts, StillTransport, session_over};

#[derive(Default)]
struct Sent(Mutex<Vec<Value>>);

impl ErrorReports for Sent {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        self.0
            .lock()
            .unwrap()
            .push(json!({ "name": error.error().name, "tags": details.tags }));
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

fn request(verb: CapabilityVerb) -> CapabilityRequest {
    CapabilityRequest {
        request_id: "request-1".to_owned(),
        verb,
        payload: Value::Null,
    }
}

async fn dispatch(
    router: &CapabilityRouter,
    transport: Arc<StillTransport>,
    granted: &[&str],
) -> Value {
    let session = session_over(transport, granted);
    let response = router
        .dispatch(request(CapabilityVerb::ReadBoard), &session)
        .await;
    serde_json::to_value(response).unwrap()
}

#[tokio::test]
async fn refuses_what_the_phone_may_not_do_before_it_looks_for_a_handler() {
    let router = CapabilityRouter::new(Arc::new(Sent::default()), Rc::new(PlainFacts));
    router.register(
        CapabilityVerb::ReadBoard,
        Rc::new(|_, _| panic!("the phone may not do this")),
    );
    let response = dispatch(&router, Arc::default(), &["move-task"]).await;
    let expected = json!({
        "type": "capability-response",
        "requestId": "request-1",
        "ok": false,
        "error": "Device is not authorized for verb: read-board",
        "code": "not-granted",
    });
    assert_eq!(response, expected);
}

#[tokio::test]
async fn a_verb_without_a_handler_is_refused() {
    let router = CapabilityRouter::new(Arc::new(Sent::default()), Rc::new(PlainFacts));
    let missing = "No handler registered for verb: read-board";
    let response = dispatch(&router, Arc::default(), &["read-board"]).await;
    assert_eq!(response["error"], missing);
    assert_eq!(response.get("code"), None);

    router.register(
        CapabilityVerb::ReadBoard,
        Rc::new(|request, session| {
            let answer = json!({ "of": session.device_id(), "id": request.request_id });
            async move { Answer::done(&answer) }.boxed_local()
        }),
    );
    let response = dispatch(&router, Arc::default(), &["read-board"]).await;
    let expected = json!({
        "type": "capability-response",
        "requestId": "request-1",
        "ok": true,
        "payload": { "of": "phone-1", "id": "request-1" },
    });
    assert_eq!(response, expected);

    router.unregister(CapabilityVerb::ReadBoard);
    let response = dispatch(&router, Arc::default(), &["read-board"]).await;
    assert_eq!(response["error"], missing);
}

/// The report names the connection the request came on, though the handler outlasts it.
#[tokio::test]
async fn a_handler_that_fails_is_reported_and_answered() {
    for (dial, tag) in [
        (Some("first"), Some("first")),
        (Some(""), None),
        (None, None),
    ] {
        let sent = Arc::new(Sent::default());
        let router = CapabilityRouter::new(sent.clone(), Rc::new(PlainFacts));
        let transport = Arc::new(StillTransport::default());
        transport.dial(dial);
        let later = Arc::clone(&transport);
        router.register(
            CapabilityVerb::ReadBoard,
            Rc::new(move |_, _| {
                let later = Arc::clone(&later);
                async move {
                    later.dial(Some("second"));
                    Err(Caught::named("TypeError", "the database is gone").into())
                }
                .boxed_local()
            }),
        );
        let response = dispatch(&router, transport, &["read-board"]).await;
        assert_eq!(response["ok"], false);
        assert_eq!(response["error"], "the database is gone");
        let sent = sent.0.lock().unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["name"], "TypeError");
        assert_eq!(sent[0]["tags"]["source"], "mobile_verb");
        assert_eq!(sent[0]["tags"]["verb"], "read-board");
        assert_eq!(sent[0]["tags"]["relay_dial_id"].as_str(), tag);
    }
}
