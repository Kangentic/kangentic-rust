//! Reports a screen's listener that fails on a push, by the method it was registered through, and keeps the
//! failure away from every other listener.
//!
//! The original wraps every `on*` method when it exposes them. A failure here is an `Err`. A panic is not
//! caught, because it ends a page built for WebAssembly. The original also catches a report that fails
//! itself, and a report here cannot.

use std::future::Future;

/// Calls `listener` and gives back what it returned. A failure goes to `report`.
pub fn guard<R, E>(
    method: &str,
    listener: impl FnOnce() -> Result<R, E>,
    report: impl FnOnce(&str, E),
) -> Option<R> {
    listener().map_err(|error| report(method, error)).ok()
}

/// [`guard`] for a listener that finishes later.
pub async fn guard_async<R, E>(
    method: &str,
    listener: impl Future<Output = Result<R, E>>,
    report: impl FnOnce(&str, E),
) -> Option<R> {
    let outcome = listener.await;
    guard(method, || outcome, report)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use futures_util::FutureExt;
    use kangentic_port_fixtures::load;
    use serde_json::json;

    use super::*;

    #[test]
    fn reports_a_failure_once_and_passes_a_value_through() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "push-guard") {
            let outcome: String = case.argument(0);
            let failures = RefCell::new(Vec::new());
            let report = |method: &str, error: &str| {
                failures.borrow_mut().push(format!("{method}: {error}"));
            };
            let result = match outcome.as_str() {
                "returns" | "resolves" => Ok(42),
                _ => Err("boom"),
            };
            let returned = if matches!(outcome.as_str(), "returns" | "throws") {
                guard("config.onChanged", || result, report)
            } else {
                guard_async("config.onChanged", async { result }, report)
                    .now_or_never()
                    .unwrap()
            };
            case.assert_returns(&json!({ "returned": returned, "failures": *failures.borrow() }));
        }
    }
}
