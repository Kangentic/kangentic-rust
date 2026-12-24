//! A push the app may send before the page has a listener for it. What arrives with nobody listening waits
//! for the first one.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use super::Subscription;

type Listener<T> = Rc<dyn Fn(&T)>;

struct State<T> {
    waiting: Vec<T>,
    listeners: BTreeMap<u64, Listener<T>>,
    next_id: u64,
}

/// Clones share one push.
pub struct BufferedPush<T> {
    state: Rc<RefCell<State<T>>>,
}

impl<T> Clone for BufferedPush<T> {
    fn clone(&self) -> Self {
        Self {
            state: Rc::clone(&self.state),
        }
    }
}

impl<T> Default for BufferedPush<T> {
    fn default() -> Self {
        Self {
            state: Rc::new(RefCell::new(State {
                waiting: Vec::new(),
                listeners: BTreeMap::new(),
                next_id: 0,
            })),
        }
    }
}

impl<T: 'static> BufferedPush<T> {
    /// Hands a message to everyone who listens now, or keeps it until someone does. A listener that leaves
    /// while the message is on its way still hears it.
    pub fn deliver(&self, message: T) {
        let listeners: Vec<_> = self.state.borrow().listeners.values().cloned().collect();
        if listeners.is_empty() {
            self.state.borrow_mut().waiting.push(message);
            return;
        }
        for listener in listeners {
            listener(&message);
        }
    }

    /// Hands over what waited, then every later message.
    pub fn subscribe(&self, listener: impl Fn(&T) + 'static) -> Subscription {
        let listener: Listener<T> = Rc::new(listener);
        let (id, waiting) = {
            let mut state = self.state.borrow_mut();
            let id = state.next_id;
            state.next_id += 1;
            state.listeners.insert(id, Rc::clone(&listener));
            (id, std::mem::take(&mut state.waiting))
        };
        for message in &waiting {
            listener(message);
        }
        let state = Rc::downgrade(&self.state);
        Subscription::new(move || {
            if let Some(state) = state.upgrade() {
                // Dropped after the borrow, because a listener can own a subscription of its own.
                let left = state.borrow_mut().listeners.remove(&id);
                drop(left);
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use kangentic_port_fixtures::load;

    use super::*;

    type Step = (String, String);

    struct Script {
        push: BufferedPush<String>,
        stops: RefCell<HashMap<String, Subscription>>,
        reactions: HashMap<String, Vec<Step>>,
        log: RefCell<Vec<String>>,
    }

    fn take(script: &Rc<Script>, (action, name): &Step) {
        match action.as_str() {
            "deliver" => script.push.deliver(name.clone()),
            "stop" => {
                let stopped = script.stops.borrow_mut().remove(name);
                drop(stopped);
            }
            _ => {
                let (inner, listener) = (Rc::clone(script), name.clone());
                let subscription = script.push.subscribe(move |message| {
                    let heard = format!("{listener}:{message}");
                    inner.log.borrow_mut().push(heard.clone());
                    for step in inner.reactions.get(&heard).into_iter().flatten() {
                        take(&inner, step);
                    }
                });
                script.stops.borrow_mut().insert(name.clone(), subscription);
            }
        }
    }

    #[test]
    fn hands_over_in_the_originals_order() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "buffered-push") {
            let script = Rc::new(Script {
                push: BufferedPush::default(),
                stops: RefCell::default(),
                reactions: case.argument(1),
                log: RefCell::default(),
            });
            for step in case.argument::<Vec<Step>>(0) {
                take(&script, &step);
            }
            case.assert_returns(&*script.log.borrow());
        }
    }
}
