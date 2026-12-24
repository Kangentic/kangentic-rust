//! Running an expression inside the page.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::driver::PageDriver;
use crate::started::Started;

/// How long JavaScript an agent wrote may hold the page before it is given up on.
const EVALUATE_TIMEOUT: Duration = Duration::from_secs(20);

/// Why an expression gave no value: what the page threw, or why it could not be asked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct EvaluationError(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EvaluateOptions {
    /// Wait for a promise the expression answers with.
    pub await_promise: bool,
    pub return_by_value: bool,
}

impl Default for EvaluateOptions {
    fn default() -> Self {
        Self {
            await_promise: true,
            return_by_value: true,
        }
    }
}

/// Whether the page threw instead of answering.
pub(crate) fn threw(reply: &Value) -> bool {
    !reply["exceptionDetails"].is_null()
}

impl PageDriver {
    /// Runs an expression, with no limit on how long the page takes. No value at all reads as `null`.
    pub fn evaluate(
        &self,
        expression: &str,
        options: EvaluateOptions,
    ) -> Started<Result<Value, EvaluationError>> {
        let params = json!({
            "expression": expression,
            "awaitPromise": options.await_promise,
            "returnByValue": options.return_by_value,
        });
        self.run(|driver| async move {
            let mut reply = driver
                .send("Runtime.evaluate", Some(params))
                .await
                .map_err(|refused| EvaluationError(refused.message))?;
            if threw(&reply) {
                let details = &reply["exceptionDetails"];
                // For a thrown error `text` is only the word "Uncaught". The error itself is the description.
                let reason = details["exception"]["description"]
                    .as_str()
                    .or_else(|| details["text"].as_str())
                    .unwrap_or("evaluation error");
                return Err(EvaluationError(reason.to_owned()));
            }
            // Chromium always sends a result. Without one the original's own code threw, and this is what the
            // agent read.
            let Some(result) = reply.get_mut("result") else {
                return Err(EvaluationError(
                    "Cannot read properties of undefined (reading 'value')".to_owned(),
                ));
            };
            Ok(result.get_mut("value").map_or(Value::Null, Value::take))
        })
    }

    /// Runs an expression an agent wrote, and stops waiting for it after 20 seconds. It is given up on and
    /// not ended, because the protocol has no way to end it. What counts is that the page is free again.
    pub fn bounded_evaluate(&self, expression: &str) -> Started<Result<Value, EvaluationError>> {
        let evaluation = self.evaluate(expression, EvaluateOptions::default());
        self.run(|_| async {
            timeout(EVALUATE_TIMEOUT, evaluation).await.unwrap_or_else(|_| {
                Err(EvaluationError(format!(
                    "The expression did not settle within {}s and was abandoned. It probably awaits a promise that never resolves.",
                    EVALUATE_TIMEOUT.as_secs()
                )))
            })
        })
    }
}
