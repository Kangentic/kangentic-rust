//! What a test of a relay hears from the network: the status, then the whole body, all within one limit.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kangentic_boards_shared::error::NetworkFailure;
use kangentic_boards_shared::outside::{Http, HttpBody, HttpRequest, HttpResponse};

use crate::mobile_bridge::{Relays, WebRelays};

/// How a relay's answer ends.
#[derive(Clone, Copy)]
enum Ends {
    Whole,
    Never,
    Broken,
}

struct Body {
    pieces: Vec<&'static [u8]>,
    ends: Ends,
}

#[async_trait]
impl HttpBody for Body {
    async fn chunk(&mut self) -> Result<Option<Vec<u8>>, NetworkFailure> {
        if !self.pieces.is_empty() {
            return Ok(Some(self.pieces.remove(0).to_vec()));
        }
        match self.ends {
            Ends::Whole => Ok(None),
            Ends::Never => std::future::pending().await,
            Ends::Broken => Err(NetworkFailure::Failed { code: None }),
        }
    }
}

/// A relay that answers 503 with two pieces, or nothing at all.
struct Relay {
    answers: Option<Ends>,
    asked: Mutex<Vec<String>>,
}

#[async_trait]
impl Http for Relay {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, NetworkFailure> {
        self.asked.lock().unwrap().push(request.url);
        let Some(ends) = self.answers else {
            return std::future::pending().await;
        };
        Ok(HttpResponse {
            status: 503,
            headers: Vec::new(),
            body: Box::new(Body {
                pieces: vec![b"o", b"k"],
                ends,
            }),
        })
    }
}

fn relay(answers: Option<Ends>) -> (Arc<Relay>, WebRelays) {
    let relay = Arc::new(Relay {
        answers,
        asked: Mutex::new(Vec::new()),
    });
    (Arc::clone(&relay), WebRelays(relay))
}

const LIMIT: Duration = Duration::from_secs(5);

#[tokio::test(start_paused = true)]
async fn a_relays_answer_has_its_status_and_its_body_only_when_all_of_it_came() {
    for (ends, read) in [
        (Ends::Whole, Some(b"ok".to_vec())),
        (Ends::Never, None),
        (Ends::Broken, None),
    ] {
        let (server, relays) = relay(Some(ends));
        let answer = relays.get("https://relay.example/health", LIMIT).await;
        let answer = answer.unwrap();
        assert_eq!(answer.status, 503);
        let body = tokio::time::timeout(LIMIT * 2, answer.body).await;
        assert_eq!(body.expect("the limit covers the body"), read);
        assert_eq!(
            *server.asked.lock().unwrap(),
            ["https://relay.example/health"]
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_relay_that_never_answers_fails_the_test_of_it_after_the_limit() {
    let (_, relays) = relay(None);
    let answer = tokio::time::timeout(LIMIT * 2, relays.get("https://relay.example", LIMIT)).await;
    assert!(answer.expect("the limit ends the wait").is_err());
}
