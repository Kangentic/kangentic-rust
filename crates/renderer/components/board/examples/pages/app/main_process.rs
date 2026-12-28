//! What stands in for the main process while a walk plays: it writes down what it is asked, by the names of
//! `window.electronAPI`, and says what the walk makes it say.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::pending;

use js_sys::Promise;
use kangentic_core_link::Failure;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_common::page;
use kangentic_ui_stores_board::window::Answer;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use wasm_bindgen_futures::JsFuture;

use super::read;

#[derive(Debug, Clone, Deserialize)]
pub struct Given {
    /// Comes this many milliseconds after it was asked for.
    after: Option<i32>,
    #[serde(flatten)]
    says: Says,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Says {
    Ok { ok: Value },
    Error { error: String },
}

pub type Answers = HashMap<String, Given>;

#[derive(Default)]
pub struct MainProcess {
    pub asked: RefCell<Vec<(&'static str, Value)>>,
    /// `None` when no walk plays. The page then answers itself as well as it can.
    pub answers: RefCell<Option<Answers>>,
}

impl MainProcess {
    pub fn tell(&self, name: &'static str, what: Value) {
        if self.answers.borrow().is_some() {
            self.asked.borrow_mut().push((name, what));
        }
    }

    fn given(&self, name: &str) -> Option<Given> {
        self.answers.borrow().as_ref()?.get(name).cloned()
    }

    /// `None` when no walk plays. A question the walk has no answer for waits for good.
    pub fn answer<T: DeserializeOwned + 'static>(
        &self,
        name: &'static str,
        asked: Value,
    ) -> Option<Answer<T>> {
        self.tell(name, asked);
        self.answers.borrow().as_ref()?;
        let given = self.given(name);
        Some(Box::pin(async move {
            let Some(given) = given else {
                return pending().await;
            };
            // Never at once: the page shows what it changed before it hears an answer, as with a real one.
            wait(given.after.unwrap_or_default()).await;
            match given.says {
                Says::Ok { ok } => Ok(read(&ok)),
                Says::Error { error } => Err(CaughtError {
                    name: Some("Error".to_owned()),
                    message: error,
                    ..CaughtError::default()
                }),
            }
        }))
    }

    /// The same for what goes to the core, whose stand-in answers at once.
    pub fn answer_now<T: DeserializeOwned>(
        &self,
        name: &'static str,
        asked: Value,
    ) -> Option<Result<T, Failure>> {
        self.tell(name, asked);
        Some(match self.given(name)?.says {
            Says::Ok { ok } => Ok(read(&ok)),
            Says::Error { error } => Err(Failure::new("Error", error)),
        })
    }
}

/// By the page's own timer, which `scripts/port-walk.ts` runs.
async fn wait(milliseconds: i32) {
    let waited = Promise::new(&mut |resolve, _| {
        if let Some(window) = page::window() {
            // Fails only for a handler that is no function.
            let _ = window
                .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, milliseconds);
        }
    });
    let _ = JsFuture::from(waited).await;
}
