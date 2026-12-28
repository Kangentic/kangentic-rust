//! The page's way to the core while it starts. It answers the questions of the first board from one message, and holds
//! every other message until the board can be used (`start_list.rs`).
//!
//! The stores ask as they always do, and know nothing of it. Once the board can be used it only passes on.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use kangentic_core_link::{JoinFrom, Request, TerminalId, Topic};
use kangentic_ui_kit::link::{
    Answer, CoreLink, Following, Given, Joined, RawAnswer, RawUpdate, TerminalUpdate,
};
use kangentic_ui_stores_board::board::ARCHIVED_PREVIEW_LIMIT;
use serde_json::{Value, json};

use crate::messages::{AppPushes, AskFirstBoard, BoardCanBeUsed, FirstBoard, Ready};
use crate::start_list::{FINISHED_ON_FIRST_BOARD, may_ask_early};

/// Work that nobody waits for.
type Work = Pin<Box<dyn Future<Output = ()>>>;

/// Something that happens once, and who waits for it.
#[derive(Default)]
struct Once {
    has_happened: Cell<bool>,
    waiting: RefCell<Vec<Waker>>,
}

impl Once {
    fn happen(&self) {
        self.has_happened.set(true);
        for waker in self.waiting.take() {
            waker.wake();
        }
    }

    async fn wait(&self) {
        poll_fn(|context| {
            if self.has_happened.get() {
                return Poll::Ready(());
            }
            self.waiting.borrow_mut().push(context.waker().clone());
            Poll::Pending
        })
        .await;
    }
}

#[derive(Default)]
struct State {
    /// The answers that nobody has asked for yet.
    ready: RefCell<Vec<Ready>>,
    /// The number of pushes the core had sent, when the answers were made and when the page began to hear them.
    made_after: Cell<Option<u64>>,
    heard_from: Cell<Option<u64>>,
    follows: Cell<bool>,
    /// The first board's message is here, or there is none.
    is_answered: Once,
    /// The page hears the core's pushes.
    hears: Once,
    can_be_used: Cell<bool>,
    /// The messages that wait, in their order, by a number of their own.
    held: RefCell<VecDeque<(u64, &'static str, Option<Waker>)>>,
    last_held: Cell<u64>,
}

impl State {
    /// Nothing that was read before is given out any more.
    fn forget_answers(&self) {
        self.ready.take();
        // Whoever waits for them asks the core instead.
        self.is_answered.happen();
        self.hears.happen();
    }

    /// The answer that is there already. Each is given once: a second question wants to know what is new.
    async fn take(&self, name: &str, params: &Value) -> Option<Given> {
        // Without pushes the page could not know that an answer is out of date.
        if !self.follows.get() {
            return None;
        }
        self.is_answered.wait().await;
        self.hears.wait().await;
        if self.made_after.get() != self.heard_from.get() {
            self.ready.take();
        }
        let mut ready = self.ready.borrow_mut();
        let place = ready
            .iter()
            .position(|one| one.name == name && one.params == *params)?;
        let answer: Box<str> = ready.swap_remove(place).answer.into();
        Some(Given::Json(answer.into_string().into_bytes()))
    }

    fn let_through(&self) {
        self.can_be_used.set(true);
        self.forget_answers();
        self.wake_first();
    }

    fn wake_first(&self) {
        let first = self
            .held
            .borrow_mut()
            .front_mut()
            .and_then(|(.., waker)| waker.take());
        if let Some(waker) = first {
            waker.wake();
        }
    }
}

/// One message that waits. The next one goes when this has gone, or when nobody wants it any more.
struct Held {
    state: Rc<State>,
    number: u64,
    /// Sends it. Empty once it has gone.
    send: Option<Box<dyn FnOnce() -> RawAnswer>>,
    answer: Option<RawAnswer>,
}

impl Held {
    fn leave(&self) {
        self.state
            .held
            .borrow_mut()
            .retain(|(number, ..)| *number != self.number);
        if self.state.can_be_used.get() {
            self.state.wake_first();
        }
    }
}

impl Future for Held {
    type Output = <RawAnswer as Future>::Output;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        if let Some(answer) = &mut self.answer {
            return answer.as_mut().poll(context);
        }
        let is_next = {
            let mut held = self.state.held.borrow_mut();
            let is_first = held
                .front()
                .is_some_and(|(number, ..)| *number == self.number);
            if let Some(own) = held.iter_mut().find(|(number, ..)| *number == self.number) {
                own.2 = Some(context.waker().clone());
            }
            is_first
        };
        if !(is_next && self.state.can_be_used.get()) {
            return Poll::Pending;
        }
        let Some(send) = self.send.take() else {
            return Poll::Pending;
        };
        // A link may send only when its answer is waited for. So this looks at it once, and then the next one goes.
        let first = self.answer.insert(send()).as_mut().poll(context);
        self.leave();
        first
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if self.answer.is_none() {
            self.leave();
        }
    }
}

/// Says that the board can be used.
#[derive(Clone)]
pub struct FirstBoardGate {
    state: Rc<State>,
    tell_core: Rc<dyn Fn()>,
}

impl FirstBoardGate {
    /// The names of the messages that waited until now. After the first call there are none.
    pub fn open(&self) -> Vec<&'static str> {
        let held = self.state.held.borrow();
        let names = held.iter().map(|(_, name, _)| *name).collect();
        drop(held);
        if !self.state.can_be_used.get() {
            (self.tell_core)();
            self.state.let_through();
        }
        names
    }
}

/// A page that shows no board still gets everything else after this. A window that is covered draws nothing.
const PATIENCE_MS: i32 = 3000;

/// Opens the gate when nothing else has in time, and says which messages waited for it. `after` sets the timer, and
/// what it gives back calls it off when it is dropped.
pub fn open_late<Timer>(
    open: impl FnOnce() -> Vec<&'static str> + 'static,
    say: impl FnOnce(String) + 'static,
    after: impl FnOnce(i32, Box<dyn FnOnce()>) -> Timer,
) -> Timer {
    let ring = move || {
        let held = open();
        if !held.is_empty() {
            say(held.join(", "));
        }
    };
    after(PATIENCE_MS, Box::new(ring))
}

/// See the head of this file.
pub struct FirstLink<Link> {
    link: Rc<Link>,
    state: Rc<State>,
    spawn: Rc<dyn Fn(Work)>,
}

impl<Link: CoreLink + 'static> FirstLink<Link> {
    /// Asks for the first board at once. Without an answer nothing is held any more, because there may be no core and
    /// so no board. `say` hears why.
    pub fn new(
        link: Link,
        spawn: impl Fn(Work) + 'static,
        say: impl FnOnce(String) + 'static,
    ) -> Self {
        let first = Self {
            link: Rc::new(link),
            state: Rc::default(),
            spawn: Rc::new(spawn),
        };
        let asked = first.link.request_raw(AskFirstBoard::NAME, json!({}));
        let (waiting, gate) = (Rc::clone(&first.state), first.gate());
        (first.spawn)(Box::pin(async move {
            let answer = match asked.await {
                Ok(answer) => answer.read().map_err(|failure| failure.message),
                Err(failure) => Err(failure.message),
            };
            match answer {
                Ok(FirstBoard { pushes, answers }) => {
                    if !waiting.is_answered.has_happened.get() {
                        waiting.made_after.set(Some(pushes));
                        waiting.ready.replace(answers);
                    }
                    waiting.is_answered.happen();
                }
                Err(why) => {
                    say(why);
                    gate.open();
                }
            }
        }));
        first
    }

    pub fn gate(&self) -> FirstBoardGate {
        let (link, spawn) = (Rc::clone(&self.link), Rc::clone(&self.spawn));
        FirstBoardGate {
            state: Rc::clone(&self.state),
            tell_core: Rc::new(move || {
                let told = link.request(BoardCanBeUsed::NAME, json!({}));
                // Without an answer the services start all the same, a little later.
                spawn(Box::pin(async move { drop(told.await) }));
            }),
        }
    }

    fn hold(&self, name: &'static str, params: Value) -> RawAnswer {
        let number = self.state.last_held.get() + 1;
        self.state.last_held.set(number);
        self.state.held.borrow_mut().push_back((number, name, None));
        let link = Rc::clone(&self.link);
        Box::pin(Held {
            state: Rc::clone(&self.state),
            number,
            send: Some(Box::new(move || link.request_raw(name, params))),
            answer: None,
        })
    }
}

impl<Link: CoreLink + 'static> CoreLink for FirstLink<Link> {
    fn request(&self, name: &'static str, params: Value) -> Answer {
        let answer = self.request_raw(name, params);
        Box::pin(async move { answer.await?.read() })
    }

    fn request_raw(&self, name: &'static str, params: Value) -> RawAnswer {
        let state = &self.state;
        if state.can_be_used.get() && state.held.borrow().is_empty() {
            return self.link.request_raw(name, params);
        }
        if !may_ask_early(name) {
            return self.hold(name, params);
        }
        let (link, state) = (Rc::clone(&self.link), Rc::clone(state));
        Box::pin(async move {
            match state.take(name, &params).await {
                Some(answer) => Ok(answer),
                None => link.request_raw(name, params).await,
            }
        })
    }

    fn follow(&self, topic: &'static str, mut hear: Box<dyn FnMut(RawUpdate)>) -> Following {
        if topic != AppPushes::NAME {
            return self.link.follow(topic, hear);
        }
        self.state.follows.set(true);
        let (state, gate) = (Rc::clone(&self.state), self.gate());
        let hear = move |update: RawUpdate| {
            match &update {
                RawUpdate::Whole { revision, .. } if state.heard_from.get().is_none() => {
                    state.heard_from.set(Some(*revision));
                    state.hears.happen();
                }
                RawUpdate::Whole { .. } => {
                    state.forget_answers();
                    // It can be another core, which has not heard it.
                    if state.can_be_used.get() {
                        (gate.tell_core)();
                    }
                }
                RawUpdate::Change { .. } => state.forget_answers(),
            }
            hear(update);
        };
        self.link.follow(topic, Box::new(hear))
    }

    fn join(
        &self,
        terminal: TerminalId,
        from: JoinFrom,
        hear: Box<dyn FnMut(TerminalUpdate)>,
    ) -> Joined {
        self.link.join(terminal, from, hear)
    }
}

const _: () = assert!(FINISHED_ON_FIRST_BOARD == ARCHIVED_PREVIEW_LIMIT);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::{AppStarted, AskBuild};
    use kangentic_artifact_viewer::bridge::messages::{config, sessions, tasks};
    use kangentic_core_link::Failure;
    use kangentic_ui_kit::link::FakeCore;
    use serde_json::value::to_raw_value;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::task::Wake;

    /// Sends when its answer is waited for, as the window's link does.
    struct Lazy(FakeCore);

    impl CoreLink for Lazy {
        fn request(&self, name: &'static str, params: Value) -> Answer {
            let fake = self.0.clone();
            Box::pin(async move { fake.request(name, params).await })
        }

        fn follow(&self, topic: &'static str, hear: Box<dyn FnMut(RawUpdate)>) -> Following {
            self.0.follow(topic, hear)
        }
    }

    struct Page {
        core: FakeCore,
        link: FirstLink<Lazy>,
        work: Rc<RefCell<Vec<Work>>>,
        /// Why there was no first board.
        said: Rc<RefCell<Vec<String>>>,
        _following: Following,
    }

    fn poll<T>(work: &mut Pin<Box<dyn Future<Output = T>>>) -> Poll<T> {
        work.as_mut().poll(&mut Context::from_waker(Waker::noop()))
    }

    /// Counts how often what waits was woken. The page looks at it again only then.
    #[derive(Default)]
    struct Woken(AtomicU32);

    impl Wake for Woken {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Looks at what still waits, and gives what counts its wakes.
    fn wait(answer: &mut Answer) -> Arc<Woken> {
        let woken = Arc::<Woken>::default();
        let waker = Waker::from(Arc::clone(&woken));
        let polled = answer.as_mut().poll(&mut Context::from_waker(&waker));
        assert!(polled.is_pending());
        woken
    }

    /// `pushes` is how many the core had sent when it made the answers.
    fn page(pushes: u64) -> Page {
        let core = FakeCore::default();
        core.answer::<AskFirstBoard>(move |_| {
            Ok(FirstBoard {
                pushes,
                answers: vec![Ready {
                    name: tasks::List::NAME.to_owned(),
                    params: json!({ "swimlaneId": null }),
                    answer: to_raw_value("from the first board").unwrap(),
                }],
            })
        });
        // Its number is 1.
        core.publish::<AppPushes>(&AppStarted::default()).unwrap();
        let work = Rc::<RefCell<Vec<Work>>>::default();
        let spawned = Rc::clone(&work);
        let said = Rc::<RefCell<Vec<String>>>::default();
        let says = Rc::clone(&said);
        let link = FirstLink::new(
            Lazy(core.clone()),
            move |work| spawned.borrow_mut().push(work),
            move |why| says.borrow_mut().push(why),
        );
        let following = link.follow(AppPushes::NAME, Box::new(|_| {}));
        Page {
            core,
            link,
            work,
            said,
            _following: following,
        }
    }

    impl Page {
        fn first_board_arrives(&mut self) {
            self.spawned_work_runs();
        }

        fn spawned_work_runs(&mut self) {
            for mut work in self.work.take() {
                assert!(poll(&mut work).is_ready());
            }
        }

        fn ask_tasks(&self) -> Answer {
            self.link
                .request(tasks::List::NAME, json!({ "swimlaneId": null }))
        }

        fn asked(&self) -> Vec<&'static str> {
            let asked = self.core.asked().into_iter().map(|(name, _)| name);
            let own = [AskFirstBoard::NAME, BoardCanBeUsed::NAME];
            asked.filter(|name| !own.contains(name)).collect()
        }
    }

    #[test]
    fn a_question_of_the_first_board_waits_for_it_and_never_goes_to_the_core() {
        let mut page = page(1);
        let mut asked = page.ask_tasks();
        assert!(poll(&mut asked).is_pending());
        page.first_board_arrives();
        assert_eq!(
            poll(&mut asked),
            Poll::Ready(Ok(json!("from the first board")))
        );
        assert!(page.asked().is_empty());
        // The second time it wants to know what is new. So does one with other parameters.
        assert!(poll(&mut page.ask_tasks()).is_ready());
        let one_column = json!({ "swimlaneId": "done" });
        assert!(poll(&mut page.link.request(tasks::List::NAME, one_column)).is_ready());
        assert_eq!(page.asked(), [tasks::List::NAME; 2]);
    }

    #[test]
    fn answers_from_before_a_push_are_not_used() {
        // The page began to hear the pushes when one more had been sent.
        let mut late = page(0);
        late.first_board_arrives();
        assert!(poll(&mut late.ask_tasks()).is_ready());
        assert_eq!(late.asked(), [tasks::List::NAME]);

        let mut told = page(1);
        told.first_board_arrives();
        let push = crate::messages::SentPush::of(&config::OnChanged {}).unwrap();
        told.core.change::<AppPushes>(&push).unwrap();
        assert!(poll(&mut told.ask_tasks()).is_ready());
        assert_eq!(told.asked(), [tasks::List::NAME]);

        // The push comes first, and then answers that were made before it.
        let mut overtaken = page(1);
        overtaken.core.change::<AppPushes>(&push).unwrap();
        overtaken.first_board_arrives();
        assert!(poll(&mut overtaken.ask_tasks()).is_ready());
        assert_eq!(overtaken.asked(), [tasks::List::NAME]);
    }

    #[test]
    fn what_waits_is_woken_when_its_turn_comes() {
        let mut page = page(1);
        let mut listed = page.ask_tasks();
        let listed_woken = wait(&mut listed);
        page.first_board_arrives();
        assert!(listed_woken.0.load(Ordering::Relaxed) > 0);

        let mut first = page.link.request(sessions::List::NAME, json!({}));
        let mut last = page.link.request(config::Set::NAME, json!({}));
        let (first_woken, last_woken) = (wait(&mut first), wait(&mut last));
        page.link.gate().open();
        let count = |woken: &Woken| woken.0.load(Ordering::Relaxed);
        assert_eq!((count(&first_woken), count(&last_woken)), (1, 0));
        assert!(poll(&mut first).is_ready());
        assert_eq!(count(&last_woken), 1);
    }

    #[test]
    fn another_core_hears_too_that_the_board_can_be_used() {
        let mut page = page(1);
        page.first_board_arrives();
        let told = |page: &Page| {
            let asked = page.core.asked();
            asked
                .iter()
                .filter(|(name, _)| *name == BoardCanBeUsed::NAME)
                .count()
        };
        page.core
            .publish::<AppPushes>(&AppStarted::default())
            .unwrap();
        page.spawned_work_runs();
        assert_eq!(told(&page), 0, "it cannot be used yet");
        page.link.gate().open();
        page.core
            .publish::<AppPushes>(&AppStarted::default())
            .unwrap();
        page.spawned_work_runs();
        assert_eq!(told(&page), 2);
    }

    #[test]
    fn without_the_first_boards_message_the_core_is_asked_and_nothing_is_held() {
        let mut page = page(1);
        page.core
            .answer::<AskFirstBoard>(|_| Err(Failure::new("Error", "it could not be read")));
        // Its failure is what tells a person that there is no core.
        let mut build = page.link.request(AskBuild::NAME, json!({}));
        let mut asked = page.ask_tasks();
        assert!(poll(&mut build).is_pending());
        page.first_board_arrives();
        assert!(poll(&mut build).is_ready());
        assert!(poll(&mut asked).is_ready());
        assert_eq!(page.asked(), [AskBuild::NAME, tasks::List::NAME]);
        assert_eq!(*page.said.borrow(), ["it could not be read"]);
    }

    /// The limit itself: a message nobody put on the list does not reach the core before the board can be used.
    #[test]
    fn what_is_not_on_the_list_waits_for_the_board_and_then_goes_in_its_order() {
        let mut page = page(1);
        page.first_board_arrives();
        let ask = |name| page.link.request(name, json!({}));
        let mut first = ask(sessions::List::NAME);
        let given_up = ask(sessions::GetUsage::NAME);
        let mut last = ask(config::Set::NAME);
        assert!(poll(&mut first).is_pending());
        assert!(poll(&mut last).is_pending());
        assert!(page.asked().is_empty(), "{:?}", page.asked());

        let names = page.link.gate().open();
        assert_eq!(
            names,
            [
                sessions::List::NAME,
                sessions::GetUsage::NAME,
                config::Set::NAME
            ]
        );
        assert!(
            poll(&mut last).is_pending(),
            "one before it has not gone yet"
        );
        // Asked after them, so it goes after them.
        let mut newest = ask(sessions::GetActivity::NAME);
        assert!(poll(&mut newest).is_pending());
        assert!(poll(&mut first).is_ready());
        drop(given_up);
        assert!(poll(&mut last).is_ready());
        assert!(poll(&mut newest).is_ready());
        let order = [
            sessions::List::NAME,
            config::Set::NAME,
            sessions::GetActivity::NAME,
        ];
        assert_eq!(page.asked(), order);

        // From here on it only passes on, and gives out nothing from before.
        assert!(poll(&mut page.ask_tasks()).is_ready());
        assert_eq!(page.asked().last(), Some(&tasks::List::NAME));
        assert!(page.link.gate().open().is_empty());
        // The core hears it once.
        page.spawned_work_runs();
        let asked = page.core.asked();
        let told = asked
            .iter()
            .filter(|(name, _)| *name == BoardCanBeUsed::NAME);
        assert_eq!(told.count(), 1);
    }

    // runs-here: The `open` that `open_late` calls is this test's own closure, in front of a `FakeCore`.
    #[test]
    fn a_board_that_never_shows_does_not_hold_the_messages_for_ever() {
        let mut page = page(1);
        page.first_board_arrives();
        let late = |page: &Page| {
            let (gate, said) = (page.link.gate(), Rc::<RefCell<Vec<String>>>::default());
            let says = Rc::clone(&said);
            let timer = open_late(
                move || gate.open(),
                move |held| says.borrow_mut().push(held),
                |milliseconds, ring| {
                    assert_eq!(milliseconds, 3000);
                    ring
                },
            );
            (timer, said)
        };
        let mut held = page.link.request(sessions::List::NAME, json!({}));
        let ((ring, said), (ring_again, said_again)) = (late(&page), late(&page));
        assert!(poll(&mut held).is_pending());
        assert!(page.asked().is_empty());
        ring();
        assert_eq!(*said.borrow(), [sessions::List::NAME]);
        assert!(poll(&mut held).is_ready());
        assert_eq!(page.asked(), [sessions::List::NAME]);

        // With the gate open and nothing waiting there is nothing to say.
        ring_again();
        assert!(said_again.borrow().is_empty());
    }
}
