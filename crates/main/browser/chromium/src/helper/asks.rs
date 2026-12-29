//! Questions to the app. Chromium wants some answers inside its callback, and takes others later.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use super::{on_ui, say, system};
use crate::link::{Answer, AskId, PaneId, Question, ToApp};

/// How long a page may wait for the app inside a callback. The app's window thread answers, and it is only this
/// slow when the app itself hangs.
const LIMIT: Duration = Duration::from_secs(10);

static NEXT: AtomicU64 = AtomicU64::new(1);
/// Who waits inside a callback.
static WAITING: LazyLock<Mutex<HashMap<AskId, Sender<Answer>>>> = LazyLock::new(Mutex::default);

type Later = Box<dyn FnOnce(Answer)>;

thread_local! {
    /// What goes on when an answer comes. On Chromium's main thread, because it holds Chromium's callbacks.
    static LATER: RefCell<HashMap<AskId, Later>> = RefCell::default();
}

/// Ask, and hold up Chromium until the app has answered.
pub(super) fn now(pane: PaneId, question: Question) -> Answer {
    let ask = NEXT.fetch_add(1, Ordering::Relaxed);
    let (sender, answer) = channel();
    let waiting = || WAITING.lock().unwrap_or_else(PoisonError::into_inner);
    waiting().insert(ask, sender);
    say(ToApp::Ask {
        ask,
        pane,
        question,
    });
    let answer = system::wait_for(&answer, LIMIT);
    waiting().remove(&ask);
    answer.unwrap_or(Answer::No)
}

/// Ask, and run `then` on Chromium's main thread when the app has answered.
pub(super) fn later(pane: PaneId, question: Question, then: impl FnOnce(Answer) + 'static) {
    let ask = NEXT.fetch_add(1, Ordering::Relaxed);
    LATER.with(|later| later.borrow_mut().insert(ask, Box::new(then)));
    say(ToApp::Ask {
        ask,
        pane,
        question,
    });
}

/// Ask one thing after another, and answer whether the app said yes to all of them.
pub(super) fn all(pane: PaneId, mut questions: Vec<Question>, then: impl FnOnce(bool) + 'static) {
    let Some(question) = questions.pop() else {
        return then(true);
    };
    later(pane, question, move |answer| match answer {
        Answer::Yes => all(pane, questions, then),
        _ => then(false),
    });
}

/// The app answered. This runs on the thread that reads.
pub(super) fn answered(ask: AskId, answer: Answer) {
    let waiting = WAITING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&ask);
    if let Some(waiting) = waiting {
        // Whoever asked has stopped waiting, and took it for a no.
        let _ = waiting.send(answer);
        return system::wake();
    }
    on_ui(move || {
        let then = LATER.with(|later| later.borrow_mut().remove(&ask));
        match (then, answer) {
            (Some(then), answer) => then(answer),
            // Too late: the page went on without its popup.
            (None, Answer::Popup { pane, .. }) => say(ToApp::Gone { pane }),
            (None, _) => {}
        }
    });
}

pub(super) fn let_go() {
    LATER.with(|later| later.borrow_mut().clear());
}
