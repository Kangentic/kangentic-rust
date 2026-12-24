//! A server that answers what a test told it to.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use kangentic_boards_github_linear::error::NetworkFailure;
use kangentic_boards_github_linear::outside::{Http, HttpRequest, HttpResponse};
use serde_json::Value;

type Answer = (Duration, Result<(u16, String), NetworkFailure>);

/// Its answers, one after another, and what it was asked.
#[derive(Default)]
pub struct FakeServer {
    answers: Mutex<VecDeque<Answer>>,
    asked: Mutex<Vec<HttpRequest>>,
}

impl FakeServer {
    pub fn answers_after(&self, delay: Duration, status: u16, body: impl Into<String>) -> &Self {
        let answer = (delay, Ok((status, body.into())));
        self.answers.lock().unwrap().push_back(answer);
        self
    }

    pub fn answers(&self, status: u16, body: &Value) -> &Self {
        self.answers_after(Duration::ZERO, status, body.to_string())
    }

    pub fn prints(&self, status: u16, body: &str) -> &Self {
        self.answers_after(Duration::ZERO, status, body)
    }

    pub fn is_down(&self) -> &Self {
        let failure = NetworkFailure::Failed {
            code: Some("ECONNREFUSED".to_owned()),
        };
        self.answers
            .lock()
            .unwrap()
            .push_back((Duration::ZERO, Err(failure)));
        self
    }

    /// The requests since the last call. Every answer has to be used up.
    pub fn asked(&self) -> Vec<HttpRequest> {
        assert!(self.answers.lock().unwrap().is_empty(), "an answer is left");
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

#[async_trait]
impl Http for FakeServer {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, NetworkFailure> {
        self.asked.lock().unwrap().push(request);
        let (delay, answer) = self.answers.lock().unwrap().pop_front().unwrap();
        tokio::time::sleep(delay).await;
        let (status, body) = answer?;
        Ok(HttpResponse::whole(status, Vec::new(), body))
    }
}
