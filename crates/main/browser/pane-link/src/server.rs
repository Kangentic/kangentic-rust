//! The window's end.

use std::collections::HashMap;
use std::fmt;
use std::future::{Future, poll_fn};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::task::{Context, Poll};
use std::time::Duration;

use futures_util::StreamExt as _;
use futures_util::stream::FuturesUnordered;
use kangentic_browser_pane::{
    CdpEvents, DialogAnswer, DialogRequest, DownloadRequest, KeyPress, NavigationRequest, Pane,
    PaneClient, PaneError, PaneEvent, PaneSetup, PaneSystem, PermissionRequest, Place,
    PopupRequest, Reply, WindowHandle,
};
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::AbortHandle;

use crate::lock;
use crate::wire::{
    Answered, Decision, Opening, PaneAct, PaneAsk, PaneAsked, PaneNews, Question, Said,
};

/// How long the window's thread waits for a decision of the core. It answers in about a millisecond. One that hangs
/// must not hold up the screen for good.
const DECISION_LIMIT: Duration = Duration::from_secs(2);
/// News goes out in pieces of about this size. The line takes 64 MB at once, and one large picture stays whole.
const NEWS_BYTES: usize = 8 * 1024 * 1024;

/// The answer of the core to news: the decisions that were asked for. `None` when it did not arrive.
pub type Saying = Pin<Box<dyn Future<Output = Option<Vec<(u64, Decision)>>> + Send>>;

/// The way to the core.
pub trait Back: Send + Sync {
    fn say(&self, news: PaneNews) -> Saying;
}

/// The system's handle of a window that goes by its number over the line. `None` when it is not there.
pub type Windows = Arc<dyn Fn(WindowHandle) -> Option<WindowHandle> + Send + Sync>;

/// The page of one of the app's own windows, as a pane. The window goes by its number over the line.
pub type OwnPages =
    Arc<dyn Fn(WindowHandle, Arc<dyn PaneClient>) -> Reply<Arc<dyn Pane>> + Send + Sync>;

type Answering = Pin<Box<dyn Future<Output = Said> + Send>>;

/// What the task that collects the answers has to look after.
enum Work {
    Answer(Answering),
    Events {
        call: u64,
        stream: u64,
        events: Reply<CdpEvents>,
    },
    StopEvents(u64),
}

type Panes = Arc<Mutex<HashMap<u64, Arc<dyn Pane>>>>;

/// What the clients of the panes share.
struct Out {
    said: UnboundedSender<Said>,
    last_question: AtomicU64,
    questions: Mutex<HashMap<u64, mpsc::Sender<Decision>>>,
    last_popup: AtomicU64,
    popups: Mutex<HashMap<u64, PopupRequest>>,
}

impl Out {
    fn say(&self, said: Said) {
        // Fails only once the line has ended.
        let _ = self.said.send(said);
    }

    fn decide(&self, pane: u64, what: Question) -> Decision {
        let least = what.least();
        let question = self.last_question.fetch_add(1, Ordering::Relaxed) + 1;
        let (answer, answered) = mpsc::channel();
        lock(&self.questions).insert(question, answer);
        self.say(Said::Asks {
            pane,
            question,
            what,
        });
        let decision = answered.recv_timeout(DECISION_LIMIT);
        lock(&self.questions).remove(&question);
        decision.unwrap_or(least)
    }

    /// The core did not hear the questions, or the line has ended. Who waits then gets the least.
    fn forget_questions(&self) {
        lock(&self.questions).clear();
    }
}

struct Client {
    pane: u64,
    out: Arc<Out>,
}

impl Client {
    fn may(&self, what: Question) -> bool {
        self.out.decide(self.pane, what) == Decision::May(true)
    }
}

impl PaneClient for Client {
    fn event(&self, event: PaneEvent) {
        let pane = self.pane;
        self.out.say(Said::Event { pane, event });
    }

    fn navigation(&self, request: &NavigationRequest) -> bool {
        self.may(Question::Navigation(request.clone()))
    }

    fn popup(&self, request: PopupRequest) {
        let popup = self.out.last_popup.fetch_add(1, Ordering::Relaxed) + 1;
        let said = Said::Popup {
            pane: self.pane,
            popup,
            url: request.url.clone(),
            is_user_initiated: request.is_user_initiated,
            size: request.size,
        };
        // Kept first: the core can answer before this returns.
        lock(&self.out.popups).insert(popup, request);
        self.out.say(said);
    }

    fn permission(&self, request: &PermissionRequest) -> bool {
        self.may(Question::Permission(request.clone()))
    }

    fn dialog(&self, request: &DialogRequest) -> DialogAnswer {
        match self
            .out
            .decide(self.pane, Question::Dialog(request.clone()))
        {
            Decision::Dialog(answer) => answer,
            Decision::May(_) | Decision::Download(_) => DialogAnswer::Dismiss,
        }
    }

    fn download(&self, request: &DownloadRequest) -> Option<PathBuf> {
        match self
            .out
            .decide(self.pane, Question::Download(request.clone()))
        {
            Decision::Download(path) => path,
            Decision::May(_) | Decision::Dialog(_) => None,
        }
    }

    fn key(&self, key: &KeyPress) -> bool {
        self.may(Question::Key(*key))
    }
}

/// One line of the core. Every pane of it closes when this is dropped.
struct Served {
    name: String,
    panes: Panes,
    out: Arc<Out>,
    work: UnboundedSender<Work>,
    tasks: [AbortHandle; 2],
}

impl Drop for Served {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
        self.out.forget_questions();
        // Refused, and closed, with nothing locked: a pane's own code runs in there.
        let popups = std::mem::take(&mut *lock(&self.out.popups));
        let panes = std::mem::take(&mut *lock(&self.panes));
        drop((popups, panes));
    }
}

/// Gives the core's calls to the panes of this program, and sends back what they say.
pub struct PaneServer {
    system: Arc<dyn PaneSystem>,
    windows: Windows,
    /// None in a build that refuses them.
    own_pages: Option<OwnPages>,
    back: Arc<dyn Back>,
    runtime: Handle,
    served: Mutex<Option<Served>>,
}

impl PaneServer {
    /// Nothing starts until the core asks for something.
    #[must_use]
    pub fn new(
        system: Arc<dyn PaneSystem>,
        windows: Windows,
        back: Arc<dyn Back>,
        runtime: Handle,
    ) -> Self {
        Self {
            system,
            windows,
            own_pages: None,
            back,
            runtime,
            served: Mutex::default(),
        }
    }

    /// Lets the core drive the app's own pages too. Closing such a pane must leave the page as it is.
    #[must_use]
    pub fn with_own_pages(self, own_pages: OwnPages) -> Self {
        Self {
            own_pages: Some(own_pages),
            ..self
        }
    }

    /// Does one call. Give the calls in their order, and never on the windows' thread.
    pub fn take(&self, asked: PaneAsked) {
        let PaneAsked { line, ask } = asked;
        let ended = lock(&self.served).take_if(|served| served.name != line);
        // Closes what the last line had, before this one opens anything.
        drop(ended);
        let mut served = lock(&self.served);
        let served = served.get_or_insert_with(|| self.serve(line));
        self.take_up(served, ask);
    }

    /// The core is gone: closes every pane it had.
    pub fn core_gone(&self) {
        let ended = lock(&self.served).take();
        drop(ended);
    }

    /// A pane by its number, for the page that shows it.
    #[must_use]
    pub fn pane(&self, pane: u64) -> Option<Arc<dyn Pane>> {
        let served = lock(&self.served);
        let panes = lock(&served.as_ref()?.panes);
        panes.get(&pane).cloned()
    }

    fn serve(&self, name: String) -> Served {
        let (said, saying) = unbounded_channel();
        let out = Arc::new(Out {
            said: said.clone(),
            last_question: AtomicU64::new(0),
            questions: Mutex::default(),
            last_popup: AtomicU64::new(0),
            popups: Mutex::default(),
        });
        let (work, waiting) = unbounded_channel();
        let back = Arc::clone(&self.back);
        let tasks = [
            self.runtime
                .spawn(send_news(name.clone(), back, saying, Arc::clone(&out)))
                .abort_handle(),
            self.runtime.spawn(collect(waiting, said)).abort_handle(),
        ];
        Served {
            name,
            panes: Panes::default(),
            out,
            work,
            tasks,
        }
    }

    /// The place with the system's own handle.
    fn place_here(&self, place: Place) -> Result<Place, PaneError> {
        let window = (self.windows)(place.window).ok_or(PaneError::BadWindow)?;
        Ok(Place { window, ..place })
    }

    fn setup(&self, served: &Served, pane: u64, opening: Opening) -> Result<PaneSetup, PaneError> {
        Ok(PaneSetup {
            place: self.place_here(opening.place)?,
            client: served.client(pane),
            user_agent: opening.user_agent,
            start_scripts: opening.start_scripts,
            shows_dialogs: opening.shows_dialogs,
        })
    }

    fn take_up(&self, served: &Served, ask: PaneAsk) {
        match ask {
            PaneAsk::Begin => {}
            PaneAsk::Create {
                call,
                pane,
                profile,
                opening,
            } => {
                let made = self.setup(served, pane, opening);
                let made = made.map(|setup| self.system.create(&profile, setup));
                served.keep(call, pane, made);
            }
            PaneAsk::Adopt { call, pane, window } => {
                let adopt = self.own_pages.as_ref().ok_or(PaneError::Unavailable);
                let made = adopt.map(|adopt| adopt(window, served.client(pane)));
                served.keep(call, pane, made);
            }
            PaneAsk::ClearProfile { call, profile } => {
                served.when_done(call, self.system.clear_profile(&profile));
            }
            PaneAsk::DeleteProfile { call, profile } => {
                served.when_done(call, self.system.delete_profile(&profile));
            }
            PaneAsk::Processes { call } => {
                let processes = self.system.processes();
                served.answer(
                    call,
                    async move { Ok(Answered::Processes(processes.await?)) },
                );
            }
            PaneAsk::ShutDown { call } => served.when_done(call, self.system.shut_down()),
            PaneAsk::OpenPopup {
                call,
                popup,
                pane,
                opening,
            } => {
                let request = lock(&served.out.popups).remove(&popup);
                let made = self.setup(served, pane, opening).and_then(|setup| {
                    let request = request.ok_or(PaneError::Closed)?;
                    Ok(request.open(setup))
                });
                served.keep(call, pane, made);
            }
            PaneAsk::RefusePopup { popup } => {
                let refused = lock(&served.out.popups).remove(&popup);
                drop(refused);
            }
            PaneAsk::Act { call, pane, act } => {
                let there = lock(&served.panes).get(&pane).cloned();
                match there {
                    Some(pane) => self.act(served, call, &*pane, act),
                    None => served.when_done(call, Reply::ready(Err(PaneError::Closed))),
                }
            }
            PaneAsk::StopEvents { stream } => served.look_after(Work::StopEvents(stream)),
            PaneAsk::Forget { pane } => {
                let forgotten = lock(&served.panes).remove(&pane);
                drop(forgotten);
            }
        }
    }

    fn act(&self, served: &Served, call: u64, pane: &dyn Pane, act: PaneAct) {
        let done = match act {
            PaneAct::Place(bounds) => pane.place(bounds),
            PaneAct::Cut(holes) => pane.cut(holes),
            PaneAct::Show => pane.show(),
            PaneAct::TakeInput(takes) => pane.take_input(takes),
            PaneAct::Hide => pane.hide(),
            PaneAct::Raise => pane.raise(),
            PaneAct::Focus => pane.focus(),
            PaneAct::TabInto { backward } => pane.tab_into(backward),
            PaneAct::MoveTo(place) => match self.place_here(place) {
                Ok(place) => pane.move_to(place),
                Err(error) => Reply::ready(Err(error)),
            },
            PaneAct::WindowMoved => pane.window_moved(),
            PaneAct::Close => pane.close(),
            PaneAct::Navigate(url) => pane.navigate(&url),
            PaneAct::Reload => pane.reload(),
            PaneAct::Stop => pane.stop(),
            PaneAct::GoBack => pane.go_back(),
            PaneAct::GoForward => pane.go_forward(),
            PaneAct::SetZoom(factor) => pane.set_zoom(factor),
            PaneAct::SetMuted(is_muted) => pane.set_muted(is_muted),
            PaneAct::SetUserAgent(user_agent) => pane.set_user_agent(&user_agent),
            PaneAct::Send {
                session,
                method,
                params,
            } => {
                let text = pane.send(session.as_deref(), &method, params).into_text();
                return served.answer(call, async move { Ok(Answered::Text(text.await?)) });
            }
            PaneAct::Events { stream, methods } => {
                let methods: Vec<&str> = methods.iter().map(String::as_str).collect();
                let events = pane.events(&methods);
                return served.look_after(Work::Events {
                    call,
                    stream,
                    events,
                });
            }
        };
        served.when_done(call, done);
    }
}

impl Served {
    fn client(&self, pane: u64) -> Arc<dyn PaneClient> {
        let out = Arc::clone(&self.out);
        Arc::new(Client { pane, out })
    }

    fn look_after(&self, work: Work) {
        // Fails only once the line has ended.
        let _ = self.work.send(work);
    }

    fn answer(
        &self,
        call: u64,
        answer: impl Future<Output = Result<Answered, PaneError>> + Send + 'static,
    ) {
        self.look_after(Work::Answer(Box::pin(async move {
            let answer = answer.await;
            Said::Answered { call, answer }
        })));
    }

    fn when_done(&self, call: u64, done: Reply<()>) {
        self.answer(call, async move { done.await.map(|()| Answered::Done) });
    }

    /// Keeps the pane once it is made. The core speaks to it only after it has heard so.
    fn keep(&self, call: u64, number: u64, made: Result<Reply<Arc<dyn Pane>>, PaneError>) {
        let panes = Arc::clone(&self.panes);
        self.answer(call, async move {
            let pane = made?.await?;
            lock(&panes).insert(number, pane);
            Ok(Answered::Done)
        });
    }
}

impl fmt::Debug for PaneServer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("PaneServer").finish_non_exhaustive()
    }
}

/// The streams that somebody reads.
struct Streams(Vec<(u64, CdpEvents)>);

impl Streams {
    /// Passes on everything that is there now.
    fn pass_on(&mut self, context: &mut Context<'_>, said: &UnboundedSender<Said>) {
        self.0.retain_mut(|(stream, events)| {
            let stream = *stream;
            while let Poll::Ready(event) = events.poll_raw(context) {
                let Some(event) = event else {
                    let _ = said.send(Said::StreamEnded { stream });
                    return false;
                };
                let _ = said.send(Said::DevTools { stream, event });
            }
            true
        });
    }
}

/// Collects the answers and the DevTools events. An answer goes out after each event that the browser sent before it,
/// because whoever reads both counts on that.
async fn collect(mut waiting: UnboundedReceiver<Work>, said: UnboundedSender<Said>) {
    let mut streams = Streams(Vec::new());
    let mut answers = FuturesUnordered::<Answering>::new();
    let mut opening = FuturesUnordered::new();
    poll_fn(|context| {
        loop {
            while let Poll::Ready(work) = waiting.poll_recv(context) {
                match work {
                    Some(Work::Answer(answer)) => answers.push(answer),
                    Some(Work::Events {
                        call,
                        stream,
                        events,
                    }) => {
                        opening.push(async move { (call, stream, events.await) });
                    }
                    Some(Work::StopEvents(stopped)) => {
                        streams.0.retain(|(stream, _)| *stream != stopped)
                    }
                    None => return Poll::Ready(()),
                }
            }
            while let Poll::Ready(Some((call, stream, events))) = opening.poll_next_unpin(context) {
                let answer = events.map(|events| {
                    streams.0.push((stream, events));
                    Answered::Done
                });
                let _ = said.send(Said::Answered { call, answer });
            }
            let answer = answers.poll_next_unpin(context);
            // What the browser sent before that answer is there now.
            streams.pass_on(context, &said);
            match answer {
                Poll::Ready(Some(answer)) => {
                    let _ = said.send(answer);
                }
                Poll::Ready(None) | Poll::Pending => return Poll::Pending,
            }
        }
    })
    .await;
}

fn size_of(said: &Said) -> usize {
    match said {
        Said::Answered {
            answer: Ok(Answered::Text(text)),
            ..
        } => text.len(),
        Said::DevTools { event, .. } => event.params.len(),
        _ => 0,
    }
}

/// The same news with an error for each answer. `None` when there is no answer in it.
fn without_answers(said: &[Said]) -> Option<Vec<Said>> {
    let has_answer = said
        .iter()
        .any(|said| matches!(said, Said::Answered { .. }));
    has_answer.then(|| {
        let said = said.iter().map(|said| match said {
            Said::Answered { call, .. } => Said::Answered {
                call: *call,
                answer: Err(PaneError::Unreadable {
                    message: "it did not come through to the core".to_owned(),
                }),
            },
            other => other.clone(),
        });
        said.collect()
    })
}

/// Sends one piece of news after another.
async fn send_news(
    name: String,
    back: Arc<dyn Back>,
    mut saying: UnboundedReceiver<Said>,
    out: Arc<Out>,
) {
    while let Some(first) = saying.recv().await {
        let mut bytes = size_of(&first);
        let mut said = vec![first];
        while bytes < NEWS_BYTES
            && let Ok(next) = saying.try_recv()
        {
            bytes += size_of(&next);
            said.push(next);
        }
        let unheard = without_answers(&said);
        let news = |said| PaneNews {
            line: name.clone(),
            said,
        };
        let mut heard = back.say(news(said)).await;
        if heard.is_none()
            && let Some(unheard) = unheard
        {
            // An answer can be too large for the line. Whoever asked would wait for it for ever.
            heard = back.say(news(unheard)).await;
        }
        match heard {
            Some(decisions) => {
                for (question, decision) in decisions {
                    let asking = lock(&out.questions).remove(&question);
                    if let Some(asking) = asking {
                        // Fails only when the window waits no longer.
                        let _ = asking.send(decision);
                    }
                }
            }
            None => {
                tracing::warn!("[browser-pane] the core did not hear what the panes said");
                out.forget_questions();
            }
        }
    }
}
