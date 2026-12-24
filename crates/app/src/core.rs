//! The core as the window passes it on: a message by its name, and JSON text both ways. The window never
//! needs to know what is in a message, so a new one changes nothing here.

use std::collections::HashMap;
use std::future::{Future, ready};
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_core_link::{Failure, Request, Topic};
use serde::Serialize;
use serde_json::json;

use crate::messages::{About, AskAbout, InFront};

pub type Answer = Pin<Box<dyn Future<Output = Result<String, Failure>> + Send>>;

/// Hears each update of a state, as the text of `ui-kit`'s `RawUpdate`.
pub type Hear = Box<dyn Fn(String) + Send>;

/// Whoever answers the screens.
pub trait CoreByName: Send + Sync {
    fn request(&self, name: &str, params: &str) -> Answer;

    /// The number to give to [`Self::unfollow`].
    ///
    /// # Errors
    /// When there is no such state.
    fn follow(&self, topic: &str, hear: Hear) -> Result<u32, Failure>;

    fn unfollow(&self, follower: u32);

    /// The page is loaded again, and nothing in the old one hears any more.
    fn unfollow_all(&self);
}

/// Answers for the window itself. `first-app` puts the real core behind it.
pub struct WindowCore {
    about: About,
    in_front: Mutex<Followed>,
}

#[derive(Default)]
struct Followed {
    revision: u64,
    now: bool,
    last_follower: u32,
    followers: HashMap<u32, Hear>,
}

impl WindowCore {
    pub fn new(name: &str, data_folder: &Path) -> Arc<Self> {
        Arc::new(Self {
            about: About {
                name: name.to_owned(),
                version: env!("CARGO_PKG_VERSION").to_owned(),
                data_folder: data_folder.display().to_string(),
            },
            in_front: Mutex::default(),
        })
    }

    pub fn set_in_front(&self, now: bool) {
        let mut state = self.in_front();
        if state.now == now {
            return;
        }
        state.now = now;
        state.revision += 1;
        let update = json!({ "change": { "revision": state.revision, "change": now } }).to_string();
        for hear in state.followers.values() {
            hear(update.clone());
        }
    }

    /// A panic in a follower leaves the state whole, so a poisoned lock is still good.
    fn in_front(&self) -> MutexGuard<'_, Followed> {
        self.in_front.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn written(answer: &impl Serialize) -> Result<String, Failure> {
    serde_json::to_string(answer).map_err(|error| Failure::new("LinkError", error.to_string()))
}

impl CoreByName for WindowCore {
    fn request(&self, name: &str, _params: &str) -> Answer {
        Box::pin(ready(match name {
            AskAbout::NAME => written(&self.about),
            _ => Err(Failure::new(
                "UnknownRequest",
                format!("Nothing answers {name} yet"),
            )),
        }))
    }

    fn follow(&self, topic: &str, hear: Hear) -> Result<u32, Failure> {
        if topic != InFront::NAME {
            return Err(Failure::new(
                "UnknownTopic",
                format!("There is no state {topic} yet"),
            ));
        }
        let mut state = self.in_front();
        // Under the lock, so no change comes before the whole state.
        hear(json!({ "whole": { "revision": state.revision, "state": state.now } }).to_string());
        state.last_follower += 1;
        let number = state.last_follower;
        state.followers.insert(number, hear);
        Ok(number)
    }

    fn unfollow(&self, follower: u32) {
        self.in_front().followers.remove(&follower);
    }

    fn unfollow_all(&self) {
        self.in_front().followers.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    fn core() -> Arc<WindowCore> {
        WindowCore::new("The app", Path::new("data"))
    }

    fn follow(core: &WindowCore) -> (u32, Receiver<String>) {
        let (sender, receiver) = channel();
        let hear = Box::new(move |update| {
            let _ = sender.send(update);
        });
        (core.follow(InFront::NAME, hear).unwrap(), receiver)
    }

    #[test]
    fn a_follower_hears_the_whole_state_and_then_each_change_until_it_stops() {
        let core = core();
        core.set_in_front(true);
        let (number, heard) = follow(&core);
        core.set_in_front(true);
        core.set_in_front(false);
        core.unfollow(number);
        core.set_in_front(true);
        let heard: Vec<String> = heard.try_iter().collect();
        assert_eq!(
            heard,
            [
                r#"{"whole":{"revision":1,"state":true}}"#,
                r#"{"change":{"revision":2,"change":false}}"#
            ]
        );
    }

    #[test]
    fn a_page_that_loads_again_leaves_no_follower_behind() {
        let core = core();
        let (_, heard) = follow(&core);
        core.unfollow_all();
        core.set_in_front(true);
        assert_eq!(heard.try_iter().count(), 1, "the state itself, and no change");
    }

    #[test]
    fn what_nobody_answers_yet_is_a_failure() {
        let refused = core().follow("sessions", Box::new(|_| {}));
        assert_eq!(refused.unwrap_err().name, "UnknownTopic");
    }
}
