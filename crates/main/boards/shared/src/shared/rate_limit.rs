//! Tries a request again when a service is busy.

use std::time::Duration;

use jiff::tz::TimeZone;

use crate::error::BoardError;
use crate::js::to_number;
use crate::js_date::parse_date;

/// How often to try, and how long to wait in between.
pub struct BackoffOptions<'call> {
    /// How many times in all.
    pub max_attempts: u32,
    /// The first wait in milliseconds. Each one after it is twice as long.
    pub initial_delay_ms: f64,
    /// The longest wait in milliseconds, also when the service asks for more.
    pub max_delay_ms: f64,
    /// Whether to go on after this failure, the first being number 1.
    pub should_retry: &'call (dyn Fn(&BoardError, u32) -> bool + Sync),
    /// How long the service asked to wait, in milliseconds.
    pub retry_after_ms: &'call (dyn Fn(&BoardError) -> Option<f64> + Sync),
}

impl Default for BackoffOptions<'_> {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            initial_delay_ms: 500.0,
            max_delay_ms: 8_000.0,
            should_retry: &|_, _| true,
            retry_after_ms: &|_| None,
        }
    }
}

/// `retryAfterMsFrom`: the milliseconds a `Retry-After` header asks for, given as seconds or as a date. A date
/// with no zone is in `zone`.
#[must_use]
pub fn retry_after_ms_from(header: Option<&str>, now: i64, zone: &TimeZone) -> Option<f64> {
    let header = header.filter(|header| !header.is_empty())?;
    if let Some(seconds) =
        to_number(header).filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
    {
        return Some(seconds * 1000.0);
    }
    let date = parse_date(header, zone)?;
    Some((date - now).max(0) as f64)
}

/// `withBackoff`
///
/// # Errors
///
/// The last failure, once it is no use to try again.
pub async fn with_backoff<T, Work: Future<Output = Result<T, BoardError>>>(
    mut work: impl FnMut() -> Work,
    options: &BackoffOptions<'_>,
) -> Result<T, BoardError> {
    let mut attempt = 0;
    let mut doubled = options.initial_delay_ms;
    loop {
        let error = match work().await {
            Ok(value) => return Ok(value),
            Err(error) => error,
        };
        attempt += 1;
        if attempt >= options.max_attempts || !(options.should_retry)(&error, attempt) {
            return Err(error);
        }
        let delay = (options.retry_after_ms)(&error)
            .unwrap_or(doubled)
            .min(options.max_delay_ms);
        doubled *= 2.0;
        // A timer in Node counts whole milliseconds.
        tokio::time::sleep(Duration::from_millis(delay as u64)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use tokio::time::Instant;

    fn failure(text: &str) -> BoardError {
        BoardError::Other(text.to_owned())
    }

    /// Runs work that fails `failures` times. Returns its outcome, how often it ran, and the waits.
    async fn run(
        failures: usize,
        options: BackoffOptions<'_>,
    ) -> (Result<&'static str, BoardError>, usize, Vec<u128>) {
        let starts = RefCell::new(Vec::new());
        let result = with_backoff(
            || {
                starts.borrow_mut().push(Instant::now());
                let count = starts.borrow().len();
                async move {
                    if count <= failures {
                        Err(failure(&format!("failure {count}")))
                    } else {
                        Ok("ok")
                    }
                }
            },
            &options,
        )
        .await;
        let starts = starts.into_inner();
        let waits = starts
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).as_millis())
            .collect();
        (result, starts.len(), waits)
    }

    /// The cases of `boards-rate-limit.test.ts`.
    #[tokio::test(start_paused = true)]
    async fn tries_again_as_often_as_it_may() {
        let quick = |max_attempts| BackoffOptions {
            max_attempts,
            initial_delay_ms: 100.0,
            ..Default::default()
        };
        assert_eq!(
            run(0, BackoffOptions::default()).await,
            (Ok("ok"), 1, vec![])
        );
        assert_eq!(run(1, quick(3)).await, (Ok("ok"), 2, vec![100]));
        assert_eq!(
            run(9, quick(3)).await,
            (Err(failure("failure 3")), 3, vec![100, 200])
        );
        assert_eq!(run(9, BackoffOptions::default()).await.1, 3);
        let capped = BackoffOptions {
            max_attempts: 5,
            max_delay_ms: 600.0,
            ..Default::default()
        };
        assert_eq!(run(9, capped).await.2, [500, 600, 600, 600]);
    }

    #[tokio::test(start_paused = true)]
    async fn asks_whether_to_go_on_with_the_number_of_the_failure() {
        let asked = std::sync::Mutex::new(Vec::new());
        let should_retry = |error: &BoardError, attempt: u32| {
            asked.lock().unwrap().push((error.to_string(), attempt));
            attempt < 2
        };
        let options = BackoffOptions {
            max_attempts: 5,
            should_retry: &should_retry,
            ..Default::default()
        };
        let (result, runs, _) = run(9, options).await;
        assert_eq!((result, runs), (Err(failure("failure 2")), 2));
        assert_eq!(
            *asked.lock().unwrap(),
            [("failure 1".to_owned(), 1), ("failure 2".to_owned(), 2)]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn waits_as_long_as_the_service_asks_up_to_the_most() {
        for (asked, max_delay_ms, waited) in [
            (Some(60_000.0), 500.0, 500),
            (Some(1_234.0), 5_000.0, 1_234),
            (None, 5_000.0, 100),
        ] {
            let options = BackoffOptions {
                initial_delay_ms: 100.0,
                max_delay_ms,
                retry_after_ms: &|error| {
                    assert_eq!(error, &failure("failure 1"));
                    asked
                },
                ..Default::default()
            };
            assert_eq!(run(1, options).await.2, [waited]);
        }
    }

    #[test]
    fn reads_the_header_as_the_original_does() {
        for (recording, zone) in [
            ("retry-after", "UTC"),
            ("retry-after-new-york", "America/New_York"),
        ] {
            let zone = TimeZone::get(zone).unwrap();
            for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), recording) {
                let header: Option<String> = case.argument(0);
                case.assert_returns(&retry_after_ms_from(
                    header.as_deref(),
                    case.argument(1),
                    &zone,
                ));
            }
        }
    }
}
