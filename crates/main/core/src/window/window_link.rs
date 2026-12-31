//! The core's end of the line to the window's program (`window_messages.rs`).
//!
//! A question goes out in the order of the calls. Without a window it fails at once, and one that gets no answer fails
//! after a while, so nothing in the core waits for a window that is gone.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use kangentic_browser_pane::PaneSystem;
use kangentic_browser_pane_link::{Line, PaneAsked, RemotePanes};
use kangentic_core_link::{LinkError, Services, SharedState, WindowId};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::runtime::{Handle, RuntimeFlavor};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;

use kangentic_app_link::window_messages::{
    Happened, OpenAsks, OpenedWindow, PanesSaid, Place, ProcessGone, Standing, SystemEvent,
    SystemTold, WindowAnswer, WindowAsk, WindowAsks, WindowCall, WindowHappened, WindowStands,
};

/// How long the window's program gets. A dialog and a notice wait for a person, and have no end.
const PATIENCE: Duration = Duration::from_secs(10);
/// The same, where the desk's thread stands still until the answer is there.
const PATIENCE_OF_THE_DESK: Duration = Duration::from_secs(1);

/// How long a window on Linux may take until it has the size it was given.
const TAKES_ITS_SIZE: Duration = Duration::from_millis(500);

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

/// What the core hears of a window.
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    Stands(WindowStands),
    Happened(WindowHappened),
    ProcessGone(ProcessGone),
    System(SystemEvent),
}

#[derive(Default)]
struct Inner {
    last: u64,
    waiting: HashMap<u64, Box<dyn FnOnce(Answered) + Send>>,
    /// The connection that answers for the windows.
    program: Option<WindowId>,
    /// By the number of the page. The main window is under none.
    standing: BTreeMap<Option<u32>, Standing>,
    /// Where each window was when it last was neither maximized, minimized nor on the whole display.
    normal: BTreeMap<Option<u32>, Place>,
    /// The sizes that windows were given and may not have yet.
    given: BTreeMap<u32, GivenSize>,
}

/// On Linux a window moves first and takes its size a little later, so it says once more that it has the old one.
struct GivenSize {
    /// The sizes it may still say that it has, in their order. The next one can be given before it has the last.
    before: Vec<(f64, f64)>,
    now: (f64, f64),
    since: Instant,
}

impl Inner {
    /// How a window stands that has just said so, with the size it was given and does not have yet.
    fn with_given_size(&mut self, page: Option<u32>, mut said: Standing) -> Standing {
        let Some(page) = page else { return said };
        let Some(given) = self.given.get_mut(&page) else {
            return said;
        };
        let has = (said.bounds.width, said.bounds.height);
        let at = given.before.iter().position(|before| *before == has);
        let Some(at) = at.filter(|_| given.since.elapsed() <= TAKES_ITS_SIZE) else {
            self.given.remove(&page);
            return said;
        };
        // Those before it are over.
        given.before.drain(..at);
        said.content.0 += given.now.0 - has.0;
        said.content.1 += given.now.1 - has.1;
        (said.bounds.width, said.bounds.height) = given.now;
        said
    }

    fn note_place(&mut self, page: Option<u32>) {
        if let Some(now) = self.standing.get(&page)
            && !(now.maximized || now.minimized || now.full_screen)
        {
            self.normal.insert(page, now.bounds);
        }
    }
}

/// The questions and their answers.
#[derive(Clone)]
struct Questions {
    asks: Arc<SharedState<WindowAsks>>,
    inner: Arc<Mutex<Inner>>,
}

/// A copy is the same line.
#[derive(Clone)]
pub struct WindowLink {
    questions: Questions,
    news: UnboundedSender<News>,
    /// The Browser panes in the windows.
    pub panes: RemotePanes,
}

impl Line for Questions {
    fn tell(&self, asked: PaneAsked) -> bool {
        self.has_window() && {
            self.tell(WindowCall::Pane(asked));
            true
        }
    }
}

impl WindowLink {
    /// The other half hears how each window stands, in the order of the changes. `here` is what this program can say of
    /// the panes without a window.
    pub fn new(here: Arc<dyn PaneSystem>) -> (Self, UnboundedReceiver<News>) {
        let (news, heard) = unbounded_channel();
        let state = OpenAsks {
            run: uuid::Uuid::new_v4().to_string(),
            waiting: Vec::new(),
        };
        let questions = Questions {
            asks: Arc::new(SharedState::new(state)),
            inner: Arc::default(),
        };
        let link = Self {
            panes: RemotePanes::new(Arc::new(questions.clone()), here),
            questions,
            news,
        };
        (link, heard)
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.questions.inner()
    }

    pub fn has_window(&self) -> bool {
        self.questions.has_window()
    }

    /// Asks for nothing in return. What goes wrong is in the log.
    pub fn tell(&self, call: WindowCall) {
        self.questions.tell(call);
    }

    /// Which run of the core this is, for the pages of the windows it opens.
    pub fn run(&self) -> String {
        self.questions.asks.read(|open| open.run.clone())
    }

    /// What the core has told a window counts at once.
    pub fn placed(&self, page: u32, place: Place) {
        let mut before = None;
        self.changed(Some(page), |standing| {
            before = Some((standing.bounds.width, standing.bounds.height));
            standing.content.0 += place.width - standing.bounds.width;
            standing.content.1 += place.height - standing.bounds.height;
            standing.bounds = place;
        });
        let now = (place.width, place.height);
        if let Some(last) = before.filter(|before| *before != now) {
            let mut inner = self.inner();
            let given = inner.given.remove(&page);
            let given = given.filter(|given| given.since.elapsed() <= TAKES_ITS_SIZE);
            let mut before = given.map(|given| given.before).unwrap_or_default();
            before.push(last);
            let since = Instant::now();
            inner.given.insert(page, GivenSize { before, now, since });
        }
    }

    /// The same for anything else that the core has told a window. What the window says next counts again.
    pub fn changed(&self, page: Option<u32>, change: impl FnOnce(&mut Standing)) {
        let mut inner = self.inner();
        if let Some(standing) = inner.standing.get_mut(&page) {
            change(standing);
            inner.note_place(page);
        }
    }

    /// `getNormalBounds()`
    pub fn normal_place(&self, page: Option<u32>) -> Option<Place> {
        self.inner().normal.get(&page).copied()
    }

    /// A window that the core has destroyed.
    pub fn destroyed(&self, page: u32) {
        let mut inner = self.inner();
        inner.standing.remove(&Some(page));
        inner.normal.remove(&Some(page));
        inner.given.remove(&page);
    }

    pub fn happened(&self, page: Option<u32>, what: Happened) {
        // Fails only while the core ends.
        let _ = self
            .news
            .send(News::Happened(WindowHappened { page, what }));
    }

    /// How a window stood when it last said so. None for one that is not there.
    pub fn standing(&self, page: Option<u32>) -> Option<Standing> {
        self.inner().standing.get(&page).copied()
    }

    pub fn is_any_focused(&self) -> bool {
        self.inner()
            .standing
            .values()
            .any(|standing| standing.focused)
    }

    /// The pages of the windows beside the main one.
    pub fn pages_beside(&self) -> Vec<u32> {
        self.inner()
            .standing
            .keys()
            .filter_map(|page| *page)
            .collect()
    }

    /// A window that could not be made counts as closed.
    pub fn open_window(&self, window: OpenedWindow, place: Place) {
        self.open_window_and(window, place, |_| {});
    }

    /// `then` hears whether the window is there. It runs on any thread.
    pub fn open_window_and(
        &self,
        window: OpenedWindow,
        place: Place,
        then: impl FnOnce(bool) + Send + 'static,
    ) {
        let page = window.page;
        let standing = Standing {
            bounds: place,
            content: (place.width, place.height),
            ..Standing::default()
        };
        self.inner().standing.insert(Some(page), standing);
        let link = self.clone();
        self.questions
            .put(WindowCall::OpenWindow(window), move |answer| {
                then(answer.is_ok());
                if let Err(error) = answer {
                    tracing::error!("[window] a window did not open: {error}");
                    // One that went with the window's program was told of already.
                    let is_told =
                        error == WindowError::NoWindow && link.standing(Some(page)).is_none();
                    link.destroyed(page);
                    if !is_told {
                        link.happened(Some(page), Happened::Closed);
                    }
                }
            });
    }

    /// The question is on the line when this returns.
    pub fn ask<T: DeserializeOwned>(
        &self,
        call: WindowCall,
    ) -> impl Future<Output = Result<T, WindowError>> + Send + use<T> {
        self.questions.ask(call)
    }

    /// For a caller that cannot wait in a future. The answer comes in on another thread of the link.
    pub fn ask_now<T: DeserializeOwned>(&self, call: WindowCall) -> Result<T, WindowError> {
        self.questions.ask_now(call)
    }
}

impl Questions {
    /// Nothing under this lock can leave it half written, so a poisoned one is still good.
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn has_window(&self) -> bool {
        self.asks.is_followed()
    }

    /// Puts the question on the line. `answered` runs on any thread, once.
    fn put(
        &self,
        call: WindowCall,
        answered: impl FnOnce(Answered) + Send + 'static,
    ) -> Option<u64> {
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

    fn tell(&self, call: WindowCall) {
        self.put(call, |answer| match answer {
            Ok(_) | Err(WindowError::NoWindow) => {}
            Err(error) => tracing::warn!("[window] {error}"),
        });
    }

    fn ask<T: DeserializeOwned>(
        &self,
        call: WindowCall,
    ) -> impl Future<Output = Result<T, WindowError>> + Send + use<T> {
        let waits_for_a_person = matches!(
            call,
            WindowCall::PickPath(_) | WindowCall::ShowNotice(_) | WindowCall::ShowMessage(_)
        );
        let (answer, answered) = oneshot::channel();
        // Fails only when nobody waits for it any more.
        let id = self.put(call, move |value| drop(answer.send(value)));
        let questions = self.clone();
        async move {
            let answered = async { answered.await.unwrap_or(Err(WindowError::NoAnswer)) };
            let value = if waits_for_a_person {
                answered.await?
            } else {
                match tokio::time::timeout(PATIENCE, answered).await {
                    Ok(value) => value?,
                    Err(_) => {
                        if let Some(id) = id {
                            questions.answer(id, Err(WindowError::NoAnswer));
                        }
                        return Err(WindowError::NoAnswer);
                    }
                }
            };
            read(value)
        }
    }

    fn ask_now<T: DeserializeOwned>(&self, call: WindowCall) -> Result<T, WindowError> {
        let (answer, answered) = std::sync::mpsc::channel();
        let id = self.put(call, move |value| drop(answer.send(value)));
        let wait = || answered.recv_timeout(PATIENCE_OF_THE_DESK);
        // A tool of an agent asks on a thread of the link, which keeps the tasks that it woke, and the one that sends
        // this question is among them. The desk's runtime has no other thread to give them to, and needs none.
        let is_of_the_link = Handle::try_current()
            .is_ok_and(|runtime| runtime.runtime_flavor() == RuntimeFlavor::MultiThread);
        let answer = if is_of_the_link {
            tokio::task::block_in_place(wait)
        } else {
            wait()
        };
        match answer {
            Ok(value) => read(value?),
            Err(_) => {
                if let Some(id) = id {
                    self.answer(id, Err(WindowError::NoAnswer));
                }
                Err(WindowError::NoAnswer)
            }
        }
    }
}

impl WindowLink {
    /// The window's program is gone, crashed or closed.
    pub fn connection_ended(&self, window: WindowId) {
        let (waiting, windows) = {
            let mut inner = self.inner();
            if inner.program != Some(window) {
                return;
            }
            inner.program = None;
            inner.normal.clear();
            let windows = std::mem::take(&mut inner.standing);
            // Still under the lock, or a question for the next program goes too.
            self.questions.asks.change(|open| {
                open.waiting.clear();
                (Vec::new(), ())
            });
            (std::mem::take(&mut inner.waiting), windows)
        };
        self.panes.window_gone();
        // They went with it, the main one first.
        for page in windows.into_keys() {
            self.happened(page, Happened::Closed);
        }
        for answered in waiting.into_values() {
            answered(Err(WindowError::NoWindow));
        }
    }

    pub fn register(&self, services: &mut Services) -> Result<(), LinkError> {
        services.share(Arc::clone(&self.questions.asks))?;
        let panes = self.panes.clone();
        services.answer(move |_, said: PanesSaid| {
            // Here and not in the future, because what the panes tell has an order.
            let decided = panes.hear(said.0);
            async { Ok(decided) }
        })?;
        let link = self.clone();
        services.answer(move |_, answered: WindowAnswer| {
            link.questions
                .answer(answered.id, answered.answer.map_err(WindowError::Refused));
            async { Ok(()) }
        })?;
        let link = self.clone();
        services.answer(move |window, mut stands: WindowStands| {
            let (is_there, is_new) = {
                let mut inner = link.inner();
                if stands.page.is_none() {
                    let is_new = inner.program.replace(window) != Some(window);
                    inner.standing.insert(None, stands.now);
                    inner.note_place(None);
                    (true, is_new)
                } else {
                    stands.now = inner.with_given_size(stands.page, stands.now);
                    // One that the core has destroyed can still be on its way out.
                    let standing = inner.standing.get_mut(&stands.page);
                    let is_there = standing.map(|standing| *standing = stands.now).is_some();
                    inner.note_place(stands.page);
                    (is_there, false)
                }
            };
            if is_new {
                link.panes.window_came();
            }
            if is_there {
                // Fails only while the core ends.
                let _ = link.news.send(News::Stands(stands));
            }
            async { Ok(()) }
        })?;
        let link = self.clone();
        services.answer(move |_, happened: WindowHappened| {
            if let (Some(page), Happened::Closed) = (happened.page, happened.what) {
                link.destroyed(page);
            }
            // Fails only while the core ends.
            let _ = link.news.send(News::Happened(happened));
            async { Ok(()) }
        })?;
        let link = self.clone();
        services.answer(move |_, gone: ProcessGone| {
            // Fails only while the core ends.
            let _ = link.news.send(News::ProcessGone(gone));
            async { Ok(()) }
        })?;
        let link = self.clone();
        services.answer(move |_, told: SystemTold| {
            // Fails only while the core ends.
            let _ = link.news.send(News::System(told.event));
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

    use kangentic_app_link::window_messages::PickPath;

    fn new_link() -> (WindowLink, UnboundedReceiver<News>) {
        WindowLink::new(Arc::new(kangentic_browser_pane::UnavailablePanes))
    }

    fn serve(guard: &RunGuard, link: &WindowLink) {
        let mut services = Services::new();
        link.register(&mut services).unwrap();
        let claim = claim(guard, Role::Core).unwrap();
        tokio::spawn(claim.serve(services, std::future::pending()));
    }

    fn opened(page: u32) -> OpenedWindow {
        let window = serde_json::json!({ "page": page, "title": "", "position": null,
            "size": [9, 9], "minSize": [1, 1], "background": "", "arguments": [] });
        serde_json::from_value(window).unwrap()
    }

    fn closed(page: Option<u32>) -> News {
        let what = Happened::Closed;
        News::Happened(WindowHappened { page, what })
    }

    async fn window(guard: &RunGuard) -> Window {
        Window::connect(guard, Role::Core).await.unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_question_is_answered_by_the_window_and_fails_without_one() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (link, mut news) = new_link();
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
        program
            .request(&WindowStands { page: None, now })
            .await
            .unwrap();
        let first = News::Stands(WindowStands { page: None, now });
        assert_eq!(news.recv().await.unwrap(), first);
        assert_eq!(link.standing(None), Some(now));
        assert!(link.is_any_focused());

        let asked = link.ask::<String>(WindowCall::OpenPath("a".to_owned()));
        let refused = link.ask::<()>(WindowCall::OpenLink("b".to_owned()));
        // The first is what the panes tell a program that has just come.
        let Update::Change { change, .. } = asks.next().await.unwrap() else {
            panic!("the line starts over");
        };
        assert!(matches!(change.call, WindowCall::Pane(_)));
        for (id, answer) in [
            (2, Ok(Value::from("no"))),
            (3, Err("it is not there".to_owned())),
        ] {
            let Update::Change { change, .. } = asks.next().await.unwrap() else {
                panic!("the line starts over");
            };
            assert_eq!(change.id, id);
            program.request(&WindowAnswer { id, answer }).await.unwrap();
        }
        assert_eq!(asked.await.unwrap(), "no");
        assert_eq!(refused.await.unwrap_err().to_string(), "it is not there");

        let dialog = link.ask::<Vec<String>>(WindowCall::ReadPicture);
        let (tell, told) = oneshot::channel();
        let hears = |is_there| tell.send(is_there).unwrap();
        link.open_window_and(opened(5), Place::default(), hears);
        drop((asks, program));
        assert_eq!(dialog.await, Err(WindowError::NoWindow));
        assert_eq!(told.await, Ok(false));
        assert_eq!(link.standing(None), None);
        assert_eq!(news.recv().await, Some(closed(None)));
        assert_eq!(news.recv().await, Some(closed(Some(5))));
        // It went with the program, and is not told of twice.
        let more = tokio::time::timeout(Duration::from_millis(50), news.recv());
        assert!(more.await.is_err());
    }

    #[test]
    fn a_window_that_could_not_be_made_counts_as_closed() {
        let (link, mut news) = new_link();
        link.inner().standing.insert(Some(3), Standing::default());
        assert!(!link.is_any_focused());
        let (tell, told) = std::sync::mpsc::channel();
        let hears = move |is_there| tell.send(is_there).unwrap();
        link.open_window_and(opened(5), Place::default(), hears);
        assert_eq!(told.try_recv(), Ok(false));
        assert_eq!(link.standing(Some(5)), None);
        assert_eq!(news.try_recv(), Ok(closed(Some(5))));
    }

    // runs-here: the window is a connection of this test, and never answers
    #[tokio::test]
    async fn only_a_question_to_a_person_waits_for_ever() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (link, _news) = new_link();
        serve(&guard, &link);
        let program = window(&guard).await;
        let mut asks = program.follow::<WindowAsks>().await.unwrap();
        assert!(matches!(asks.next().await.unwrap(), Update::Whole { .. }));

        let no_answer = Err(WindowError::NoAnswer);
        assert_eq!(link.ask_now::<String>(WindowCall::Displays), no_answer);
        // From here on the waits take no time.
        tokio::time::pause();
        assert_eq!(link.ask::<String>(WindowCall::Displays).await, no_answer);
        let is_waiting = || link.questions.asks.read(|open| !open.waiting.is_empty());
        assert!(link.inner().waiting.is_empty() && !is_waiting());
        let picks = link.ask::<Vec<String>>(WindowCall::PickPath(PickPath {
            folder: true,
            title: None,
            start: None,
            filter: None,
        }));
        assert!(tokio::time::timeout(PATIENCE * 6, picks).await.is_err());
        assert!(is_waiting());
    }

    /// A thread of the runtime keeps the tasks that it woke. One that stands still for the answer kept the question.
    // runs-here: the window is a connection of this test
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_task_that_stands_still_for_the_answer_does_not_keep_the_question() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (link, _news) = new_link();
        serve(&guard, &link);
        let program = window(&guard).await;
        let mut asks = program.follow::<WindowAsks>().await.unwrap();
        assert!(matches!(asks.next().await.unwrap(), Update::Whole { .. }));

        let asked = tokio::spawn(async move { link.ask_now::<String>(WindowCall::Displays) });
        let Update::Change { change, .. } = asks.next().await.unwrap() else {
            panic!("the line starts over");
        };
        let answer = WindowAnswer {
            id: change.id,
            answer: Ok(Value::from("here")),
        };
        program.request(&answer).await.unwrap();
        assert_eq!(asked.await.unwrap().unwrap(), "here");
    }

    // runs-here: the window is a connection of this test
    #[tokio::test(flavor = "multi_thread")]
    async fn a_window_that_the_core_destroyed_does_not_come_back() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (link, mut news) = new_link();
        serve(&guard, &link);
        let program = window(&guard).await;
        let stands = WindowStands {
            page: Some(3),
            now: Standing::default(),
        };
        // Without a window's program it is refused, and the news of that is not what this is about.
        link.inner().standing.insert(Some(3), Standing::default());
        program.request(&stands).await.unwrap();
        assert_eq!(news.recv().await.unwrap(), News::Stands(stands.clone()));
        link.destroyed(3);
        program.request(&stands).await.unwrap();
        assert_eq!(link.standing(Some(3)), None);
        assert!(news.try_recv().is_err());
    }

    #[test]
    fn a_window_that_moves_before_it_takes_its_size_does_not_take_the_size_back() {
        let (link, _news) = new_link();
        let place = |x, width, height| Place {
            x,
            y: 0.0,
            width,
            height,
        };
        let stands = |bounds: Place| Standing {
            bounds,
            content: (bounds.width, bounds.height - 30.0),
            ..Standing::default()
        };
        let says = |bounds| {
            let mut inner = link.inner();
            let now = inner.with_given_size(Some(3), stands(bounds));
            inner.standing.insert(Some(3), now);
        };
        let has = || link.standing(Some(3)).unwrap();

        says(place(0.0, 1200.0, 800.0));
        link.placed(3, place(10.0, 700.0, 500.0));
        assert_eq!(has(), stands(place(10.0, 700.0, 500.0)));
        // It has moved, and says so with its old size.
        says(place(10.0, 1200.0, 800.0));
        assert_eq!(has(), stands(place(10.0, 700.0, 500.0)));
        // The next size is given before it has the first.
        link.placed(3, place(10.0, 700.0, 620.0));
        says(place(10.0, 1200.0, 800.0));
        assert_eq!(has(), stands(place(10.0, 700.0, 620.0)));
        says(place(10.0, 700.0, 500.0));
        assert_eq!(has(), stands(place(10.0, 700.0, 620.0)));
        // It may only be as large as it likes, and what it says then counts.
        says(place(10.0, 700.0, 600.0));
        assert_eq!(has(), stands(place(10.0, 700.0, 600.0)));
        says(place(10.0, 700.0, 500.0));
        assert_eq!(has(), stands(place(10.0, 700.0, 500.0)));

        // One that never takes the size has its old one again after a while.
        link.placed(3, place(10.0, 900.0, 500.0));
        link.inner().given.get_mut(&3).unwrap().since -= TAKES_ITS_SIZE * 2;
        says(place(10.0, 700.0, 500.0));
        assert_eq!(has(), stands(place(10.0, 700.0, 500.0)));
    }
}
