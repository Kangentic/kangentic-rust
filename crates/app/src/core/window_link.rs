//! The core's end of the line to the window's program (`window_messages.rs`).
//!
//! A question goes out in the order of the calls. Without a window it fails at once, and one that gets no answer fails
//! after a while, so nothing in the core waits for a window that is gone.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kangentic_core_link::{LinkError, Services, SharedState, WindowId};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;

use crate::window_messages::{
    OpenAsks, Standing, WindowAnswer, WindowAsk, WindowAsks, WindowCall, WindowStands,
};

/// How long the window's program gets. A dialog and a notice wait for a person, and have no end.
const PATIENCE: Duration = Duration::from_secs(10);
/// The same, where the desk's thread stands still until the answer is there.
const PATIENCE_OF_THE_DESK: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WindowError {
    #[error("no window is open")]
    NoWindow,
    #[error("the window did not answer")]
    NoAnswer,
    #[error("{0}")]
    Refused(String),
}

type Answered = Result<Value, WindowError>;

#[derive(Default)]
struct Inner {
    last: u64,
    waiting: HashMap<u64, Box<dyn FnOnce(Answered) + Send>>,
    /// The connection that answers for the windows.
    program: Option<WindowId>,
    /// By the number of the page. The main window is under none.
    standing: BTreeMap<Option<u32>, Standing>,
}

/// A copy is the same line.
#[derive(Clone)]
pub struct WindowLink {
    asks: Arc<SharedState<WindowAsks>>,
    inner: Arc<Mutex<Inner>>,
    news: UnboundedSender<WindowStands>,
}

impl WindowLink {
    /// The other half hears how each window stands, in the order of the changes.
    pub fn new() -> (Self, UnboundedReceiver<WindowStands>) {
        let (news, heard) = unbounded_channel();
        let state = OpenAsks {
            run: uuid::Uuid::new_v4().to_string(),
            waiting: Vec::new(),
        };
        let link = Self {
            asks: Arc::new(SharedState::new(state)),
            inner: Arc::default(),
            news,
        };
        (link, heard)
    }

    /// Nothing under this lock can leave it half written, so a poisoned one is still good.
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn has_window(&self) -> bool {
        self.asks.is_followed()
    }

    /// How a window stood when it last said so. None for one that is not there.
    pub fn standing(&self, page: Option<u32>) -> Option<Standing> {
        self.inner().standing.get(&page).copied()
    }

    /// Puts the question on the line. `answered` runs on any thread, once.
    fn put(&self, call: WindowCall, answered: impl FnOnce(Answered) + Send + 'static) -> Option<u64> {
        if !self.has_window() {
            answered(Err(WindowError::NoWindow));
            return None;
        }
        // Held until the question is on the line, so that the numbers go up there too.
        let mut inner = self.inner();
        inner.last += 1;
        let id = inner.last;
        inner.waiting.insert(id, Box::new(answered));
        let ask = WindowAsk { id, call };
        self.asks.change(|open| {
            open.waiting.push(ask.clone());
            (vec![ask], ())
        });
        Some(id)
    }

    fn answer(&self, id: u64, answer: Answered) {
        let waiting = self.inner().waiting.remove(&id);
        self.asks.change(|open| {
            open.waiting.retain(|ask| ask.id != id);
            (Vec::new(), ())
        });
        if let Some(answered) = waiting {
            answered(answer);
        }
    }

    /// Asks for nothing in return. What goes wrong is in the log.
    pub fn tell(&self, call: WindowCall) {
        self.put(call, |answer| match answer {
            Ok(_) | Err(WindowError::NoWindow) => {}
            Err(error) => tracing::warn!("[window] {error}"),
        });
    }

    /// The question is on the line when this returns.
    pub fn ask<T: DeserializeOwned>(
        &self,
        call: WindowCall,
    ) -> impl Future<Output = Result<T, WindowError>> + Send + use<T> {
        let waits_for_a_person = matches!(call, WindowCall::PickPath(_) | WindowCall::ShowNotice(_));
        let (answer, answered) = oneshot::channel();
        // Fails only when nobody waits for it any more.
        let id = self.put(call, move |value| drop(answer.send(value)));
        let link = self.clone();
        async move {
            let answered = async { answered.await.unwrap_or(Err(WindowError::NoAnswer)) };
            let value = if waits_for_a_person {
                answered.await?
            } else {
                match tokio::time::timeout(PATIENCE, answered).await {
                    Ok(value) => value?,
                    Err(_) => {
                        if let Some(id) = id {
                            link.answer(id, Err(WindowError::NoAnswer));
                        }
                        return Err(WindowError::NoAnswer);
                    }
                }
            };
            read(value)
        }
    }

    /// For a caller that cannot wait in a future. The answer comes in on the link's threads, never on this one.
    pub fn ask_now<T: DeserializeOwned>(&self, call: WindowCall) -> Result<T, WindowError> {
        let (answer, answered) = std::sync::mpsc::channel();
        let id = self.put(call, move |value| drop(answer.send(value)));
        match answered.recv_timeout(PATIENCE_OF_THE_DESK) {
            Ok(value) => read(value?),
            Err(_) => {
                if let Some(id) = id {
                    self.answer(id, Err(WindowError::NoAnswer));
                }
                Err(WindowError::NoAnswer)
            }
        }
    }

    /// The window's program is gone, crashed or closed.
    pub fn connection_ended(&self, window: WindowId) {
        let waiting = {
            let mut inner = self.inner();
            if inner.program != Some(window) {
                return;
            }
            inner.program = None;
            inner.standing.clear();
            std::mem::take(&mut inner.waiting)
        };
        self.asks.change(|open| {
            open.waiting.clear();
            (Vec::new(), ())
        });
        for answered in waiting.into_values() {
            answered(Err(WindowError::NoWindow));
        }
    }

    pub fn register(&self, services: &mut Services) -> Result<(), LinkError> {
        services.share(Arc::clone(&self.asks))?;
        let link = self.clone();
        services.answer(move |_, answered: WindowAnswer| {
            link.answer(answered.id, answered.answer.map_err(WindowError::Refused));
            async { Ok(()) }
        })?;
        let link = self.clone();
        services.answer(move |window, stands: WindowStands| {
            {
                let mut inner = link.inner();
                if stands.page.is_none() {
                    inner.program = Some(window);
                }
                inner.standing.insert(stands.page, stands.now);
            }
            // Fails only while the core ends.
            let _ = link.news.send(stands);
            async { Ok(()) }
        })
    }
}

fn read<T: DeserializeOwned>(value: Value) -> Result<T, WindowError> {
    serde_json::from_value(value).map_err(|error| WindowError::Refused(error.to_string()))
}

impl fmt::Debug for WindowLink {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("WindowLink").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_core_link::{Role, Update, Window, claim};
    use kangentic_run_guard::RunGuard;

    async fn window(guard: &RunGuard) -> Window {
        Window::connect(guard, Role::Core).await.unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_question_is_answered_by_the_window_and_fails_without_one() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (link, mut news) = WindowLink::new();
        let mut services = Services::new();
        link.register(&mut services).unwrap();
        let gone = link.clone();
        services.on_window_gone(move |window| gone.connection_ended(window));
        let claim = claim(&guard, Role::Core).unwrap();
        tokio::spawn(claim.serve(services, std::future::pending()));

        let nobody = link.ask::<Vec<String>>(WindowCall::ReadPicture).await;
        assert_eq!(nobody, Err(WindowError::NoWindow));

        let program = window(&guard).await;
        let mut asks = program.follow::<WindowAsks>().await.unwrap();
        assert!(matches!(asks.next().await.unwrap(), Update::Whole { .. }));
        let now = Standing {
            focused: true,
            ..Standing::default()
        };
        program.request(&WindowStands { page: None, now }).await.unwrap();
        assert_eq!(news.recv().await.unwrap().now, now);
        assert_eq!(link.standing(None), Some(now));

        let asked = link.ask::<String>(WindowCall::OpenPath("a".to_owned()));
        let refused = link.ask::<()>(WindowCall::OpenLink("b".to_owned()));
        for (id, answer) in [(1, Ok(Value::from("no"))), (2, Err("it is not there".to_owned()))] {
            let Update::Change { change, .. } = asks.next().await.unwrap() else {
                panic!("the line starts over");
            };
            assert_eq!(change.id, id);
            program.request(&WindowAnswer { id, answer }).await.unwrap();
        }
        assert_eq!(asked.await.unwrap(), "no");
        assert_eq!(refused.await.unwrap_err().to_string(), "it is not there");

        let dialog = link.ask::<Vec<String>>(WindowCall::ReadPicture);
        drop((asks, program));
        assert_eq!(dialog.await, Err(WindowError::NoWindow));
        assert_eq!(link.standing(None), None);
    }
}
