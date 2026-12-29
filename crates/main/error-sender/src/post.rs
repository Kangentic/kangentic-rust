//! Brings an envelope to the server, and reads what it answers.

use std::time::Duration;

use reqwest::header::{CONTENT_TYPE, HeaderMap, RETRY_AFTER};
use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode};
use sentry::types::Dsn;

const CONNECT_WITHIN: Duration = Duration::from_secs(10);
const ANSWER_WITHIN: Duration = Duration::from_secs(30);
/// How long the server is left alone when it asks for that and names no time.
const PAUSE: Duration = Duration::from_secs(60);
/// No server is left alone for longer, whatever it asks.
const LONGEST_PAUSE: Duration = Duration::from_secs(24 * 60 * 60);
const LIMITS: &str = "x-sentry-rate-limits";

/// What became of an envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Taken(u16),
    /// It would say so again to the same one.
    Refused(u16),
    /// Another time, and not before this.
    Later(Duration),
    /// The server was not reached, or could not take it.
    Nothing,
}

pub struct Post {
    client: Client,
    address: String,
    authorization: String,
}

impl Post {
    pub fn new(address: &Dsn, agent: &str) -> Result<Self, reqwest::Error> {
        let client = Client::builder()
            .user_agent(agent)
            .redirect(Policy::none())
            .referer(false)
            .connect_timeout(CONNECT_WITHIN)
            .timeout(ANSWER_WITHIN)
            .build()?;
        Ok(Self {
            client,
            address: address.envelope_api_url().to_string(),
            authorization: address.to_auth(Some(agent)).to_string(),
        })
    }

    pub async fn send(&self, envelope: Vec<u8>) -> Answer {
        let request = self
            .client
            .post(&self.address)
            .header("X-Sentry-Auth", &self.authorization)
            .header(CONTENT_TYPE, "application/x-sentry-envelope")
            .body(envelope);
        match request.send().await {
            Ok(response) => answer_of(response.status(), response.headers()),
            // report-ok: a report of it would go the same way. The one it was about waits on the disk.
            Err(_) => Answer::Nothing,
        }
    }
}

fn answer_of(status: StatusCode, headers: &HeaderMap) -> Answer {
    if status.is_success() {
        Answer::Taken(status.as_u16())
    } else if status == StatusCode::TOO_MANY_REQUESTS {
        Answer::Later(pause(headers))
    } else if [
        StatusCode::PROXY_AUTHENTICATION_REQUIRED,
        StatusCode::REQUEST_TIMEOUT,
    ]
    .contains(&status)
    {
        // This says nothing about the report.
        Answer::Nothing
    } else if status.is_client_error() {
        Answer::Refused(status.as_u16())
    } else {
        Answer::Nothing
    }
}

/// `Retry-After: 60`, or `X-Sentry-Rate-Limits: 60:error;default:organization, 2700:transaction:key`
fn pause(headers: &HeaderMap) -> Duration {
    let text = |name: &str| headers.get(name)?.to_str().ok();
    let limits = text(LIMITS)
        .into_iter()
        .flat_map(|limits| limits.split(','));
    let ours = limits.filter_map(|limit| {
        let mut parts = limit.trim().split(':');
        let seconds: u64 = parts.next()?.parse().ok()?;
        let kinds = parts.next().unwrap_or_default();
        let is_ours = kinds.is_empty()
            || kinds
                .split(';')
                .any(|kind| kind == "error" || kind == "default");
        is_ours.then_some(seconds)
    });
    let after = || text(RETRY_AFTER.as_str())?.trim().parse().ok();
    let asked = ours.max().or_else(after);
    asked.map_or(PAUSE, |seconds| {
        Duration::from_secs(seconds).min(LONGEST_PAUSE)
    })
}

#[cfg(test)]
mod tests {
    use reqwest::header::{HeaderName, HeaderValue};

    use super::*;

    fn headers(name: &'static str, value: &'static str) -> HeaderMap {
        let value = HeaderValue::from_static(value);
        HeaderMap::from_iter([(HeaderName::from_static(name), value)])
    }

    #[test]
    fn waits_as_long_as_the_server_asks() {
        for (name, value, seconds) in [
            ("retry-after", "7", 7),
            ("retry-after", "18446744073709551615", 24 * 60 * 60),
            ("retry-after", "Wed, 21 Oct 2026 07:28:00 GMT", 60),
            (
                LIMITS,
                "2700:transaction:key, 90:error;default:organization",
                90,
            ),
            (LIMITS, "30::organization", 30),
            (LIMITS, "2700:transaction:key", 60),
        ] {
            let found = pause(&headers(name, value));
            assert_eq!(found, Duration::from_secs(seconds), "{value}");
        }
    }

    #[test]
    fn only_a_refusal_is_final() {
        for (status, expected) in [
            (200, Answer::Taken(200)),
            (302, Answer::Nothing),
            (400, Answer::Refused(400)),
            (407, Answer::Nothing),
            (408, Answer::Nothing),
            (429, Answer::Later(PAUSE)),
            (500, Answer::Nothing),
            (503, Answer::Nothing),
        ] {
            let status = StatusCode::from_u16(status).unwrap();
            assert_eq!(answer_of(status, &HeaderMap::new()), expected, "{status}");
        }
    }
}
