//! What the window passes on between its page and the core: a message by its name, with JSON text both ways,
//! and a terminal's bytes. The window never needs to know what is in a message, so a new one changes nothing
//! here.
//!
//! The window has one to the core, and one to the process that holds the terminals.
//!
//! The core can go away and come back. A followed state then starts over with the whole state, and a terminal
//! goes on where it was, when it is the same run of the core.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kangentic_core_link::{Failure, JoinFrom, LinkError, TerminalEvent, TerminalId, Window};
use serde_json::value::RawValue;
use tokio::runtime::Handle;
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::task::AbortHandle;
use tokio::time::Instant;

use crate::error::AppError;
use crate::marks::mark;
use crate::messages::not_yet;

/// A core that is gone sooner than this after it was found counts as one that does not work.
const WORKS: Duration = Duration::from_secs(30);
/// After this many of those in a row, no other core is started.
pub const TRIES: u32 = 3;

/// Hears each update of a state, as the text of `ui-kit`'s `RawUpdate`.
pub type Hear = Box<dyn Fn(String) + Send + Sync>;

/// What a page hears of a terminal. The next output comes once it says that the last is drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    Output(Vec<u8>),
    /// Some output is no longer held.
    Gap,
    /// The terminal has ended.
    Ended,
    /// The terminal went away with its core.
    Lost,
}

pub type HearTerminal = Box<dyn Fn(Heard) + Send + Sync>;

#[derive(Clone)]
enum Link {
    Looking,
    Up(Arc<Window>),
    /// Given up, and why.
    Down(String),
}

struct Asked {
    name: String,
    params: String,
    answer: oneshot::Sender<Result<String, Failure>>,
}

struct Joined {
    task: AbortHandle,
    typed: mpsc::UnboundedSender<String>,
    ahead: Arc<OutputAhead>,
}

/// So much output is read before the page asks for it. More is slower: a key's echo waits behind it.
const MOST_AHEAD: usize = 256 * 1024;

/// What a terminal printed while the page still draws. The page gets it in the answer to its next note, which saves a
/// busy terminal two of three trips.
#[derive(Default)]
struct OutputAhead {
    waiting: Mutex<Waiting>,
    /// The page said something, so there is room or it waits.
    told: Notify,
}

#[derive(Default)]
struct Waiting {
    output: Vec<u8>,
    /// The page has output that it has not drawn. While it has none, nothing waits here.
    is_drawing: bool,
}

impl OutputAhead {
    /// Nothing under this lock can leave it half written, so a poisoned one is still good.
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn has_room(&self) -> bool {
        self.waiting().output.len() < MOST_AHEAD
    }

    /// The page has all there was, and has drawn it.
    fn is_drawn(&self) -> bool {
        !self.waiting().is_drawing
    }

    /// Gives the output back when the page is to have it at once.
    fn add(&self, bytes: Vec<u8>) -> Option<Vec<u8>> {
        let mut waiting = self.waiting();
        if !waiting.is_drawing {
            waiting.is_drawing = true;
            return Some(bytes);
        }
        if waiting.output.is_empty() {
            waiting.output = bytes;
        } else {
            waiting.output.extend(bytes);
        }
        None
    }

    /// The page has drawn what it had. It gets what came meanwhile, and that is then to be drawn.
    fn drawn(&self) -> Vec<u8> {
        let mut waiting = self.waiting();
        let output = std::mem::take(&mut waiting.output);
        waiting.is_drawing = !output.is_empty();
        drop(waiting);
        self.told.notify_one();
        output
    }
}

/// What the page has open. It all goes when the page loads again.
#[derive(Default)]
struct Open {
    last: u32,
    followers: HashMap<u32, AbortHandle>,
    terminals: HashMap<u32, Joined>,
}

/// A question the page has not asked yet, and its answer once it is there.
struct Ahead {
    name: String,
    params: String,
    answered: Option<oneshot::Receiver<Result<String, Failure>>>,
}

pub struct Bridge {
    runtime: Handle,
    /// What keeps the connection.
    looking: AbortHandle,
    /// Told when a core of a newer build has to take over.
    renewed: Arc<Notify>,
    link: watch::Receiver<Link>,
    asked: mpsc::UnboundedSender<Asked>,
    ahead: Mutex<Option<Ahead>>,
    open: Mutex<Open>,
}

impl Bridge {
    /// Starts looking for the core. `find` gets true when a core of another build has to go: the first time, and after
    /// [`Self::renew`].
    ///
    /// After `tries` cores in a row that ended soon it stops. `None` goes on for good, for a `find` that starts
    /// nothing.
    pub fn start<F>(
        runtime: Handle,
        tries: Option<u32>,
        find: impl Fn(bool) -> F + Send + 'static,
    ) -> Self
    where
        F: Future<Output = Result<Window, AppError>> + Send + 'static,
    {
        Self::begin(runtime, tries, false, find)
    }

    /// For a preview, whose cores are built while its window is open. One that does not run is waited for, the first one too:
    /// somebody is about to save the next. The page has no answer until then, and the log says why.
    pub fn start_with_live_updates<F>(
        runtime: Handle,
        tries: Option<u32>,
        find: impl Fn(bool) -> F + Send + 'static,
    ) -> Self
    where
        F: Future<Output = Result<Window, AppError>> + Send + 'static,
    {
        Self::begin(runtime, tries, true, find)
    }

    fn begin<F>(
        runtime: Handle,
        tries: Option<u32>,
        has_live_updates: bool,
        find: impl Fn(bool) -> F + Send + 'static,
    ) -> Self
    where
        F: Future<Output = Result<Window, AppError>> + Send + 'static,
    {
        let (found, link) = watch::channel(Link::Looking);
        let renewed = Arc::new(Notify::new());
        let looking = keep_connected(find, (tries, has_live_updates), found, Arc::clone(&renewed));
        let looking = runtime.spawn(looking).abort_handle();
        let (asked, questions) = mpsc::unbounded_channel();
        runtime.spawn(pass_on(questions, link.clone()));
        Self {
            runtime,
            looking,
            renewed,
            link,
            asked,
            ahead: Mutex::default(),
            open: Mutex::default(),
        }
    }

    /// Puts a core of the newest build in the place of the one that runs. The page notices only that its states start over.
    pub fn renew(&self) {
        self.renewed.notify_one();
    }

    /// The message is in the queue when this returns, so two of them reach the core in their order.
    pub fn request(
        &self,
        name: String,
        params: String,
    ) -> impl Future<Output = Result<String, Failure>> + Send + use<> {
        let answered = match self.take_ahead(&name, &params) {
            Some(ahead) => ahead.answered,
            None => self.queue(name, params),
        };
        async move {
            let gone = || Failure::new("LinkError", "the window is closing");
            answered.ok_or_else(gone)?.await.map_err(|_| gone())?
        }
    }

    /// Asks before there is a page. The first time the page asks the same, it gets this answer.
    pub fn ask_ahead(&self, name: String, params: String) {
        let answered = self.queue(name.clone(), params.clone());
        let ahead = Ahead {
            name,
            params,
            answered,
        };
        *self.ahead.lock().unwrap_or_else(PoisonError::into_inner) = Some(ahead);
    }

    fn take_ahead(&self, name: &str, params: &str) -> Option<Ahead> {
        let mut ahead = self.ahead.lock().unwrap_or_else(PoisonError::into_inner);
        ahead.take_if(|ahead| ahead.name == name && ahead.params == params)
    }

    /// None when nothing is passed on any more.
    fn queue(
        &self,
        name: String,
        params: String,
    ) -> Option<oneshot::Receiver<Result<String, Failure>>> {
        let (answer, answered) = oneshot::channel();
        let queued = self.asked.send(Asked {
            name,
            params,
            answer,
        });
        queued.is_ok().then_some(answered)
    }

    /// The number to give to [`Self::unfollow`].
    pub fn follow(&self, topic: String, hear: Hear) -> u32 {
        let task = self.runtime.spawn(follow(self.link.clone(), topic, hear));
        let mut open = self.open();
        open.last += 1;
        let number = open.last;
        open.followers.insert(number, task.abort_handle());
        number
    }

    /// For this program itself. It goes on when the page is loaded again.
    pub fn follow_always(&self, topic: String, hear: Hear) {
        self.runtime.spawn(follow(self.link.clone(), topic, hear));
    }

    pub fn unfollow(&self, number: u32) {
        if let Some(task) = self.open().followers.remove(&number) {
            task.abort();
        }
    }

    /// The number the other calls about a terminal take.
    pub fn join(&self, terminal: TerminalId, from: JoinFrom, hear: HearTerminal) -> u32 {
        let (typed, keys) = mpsc::unbounded_channel();
        let ahead = Arc::new(OutputAhead::default());
        let reading = join(
            self.link.clone(),
            (terminal, from),
            hear,
            keys,
            Arc::clone(&ahead),
        );
        let task = self.runtime.spawn(reading).abort_handle();
        let mut open = self.open();
        open.last += 1;
        let number = open.last;
        open.terminals.insert(number, Joined { task, typed, ahead });
        number
    }

    /// Answers the output that came meanwhile, which is then to be drawn. When there is none, the next is heard.
    pub fn drawn(&self, number: u32) -> Vec<u8> {
        let open = self.open();
        let joined = open.terminals.get(&number);
        joined
            .map(|joined| joined.ahead.drawn())
            .unwrap_or_default()
    }

    pub fn type_text(&self, number: u32, text: String) {
        if let Some(joined) = self.open().terminals.get(&number) {
            // Fails only when the terminal has ended.
            let _ = joined.typed.send(text);
        }
    }

    pub fn leave(&self, number: u32) {
        // Its task ends by itself, once what was typed is on its way.
        drop(self.open().terminals.remove(&number));
    }

    /// The page is loaded again, and nothing in the old one hears any more.
    pub fn forget_page(&self) {
        let mut open = self.open();
        for (_, task) in open.followers.drain() {
            task.abort();
        }
        for (_, joined) in open.terminals.drain() {
            joined.task.abort();
        }
    }

    /// Ends the connection for good, once what was asked is on its way. For a page whose window is gone.
    pub fn end(&self) {
        self.forget_page();
        self.looking.abort();
    }

    /// Nothing under this lock can leave the maps half written, so a poisoned one is still good.
    fn open(&self) -> MutexGuard<'_, Open> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

async fn keep_connected<F>(
    find: impl Fn(bool) -> F,
    (tries, has_live_updates): (Option<u32>, bool),
    link: watch::Sender<Link>,
    renewed: Arc<Notify>,
) where
    F: Future<Output = Result<Window, AppError>>,
{
    let mut short_lived = 0;
    let mut first = true;
    let mut replace = true;
    loop {
        let found = if tries.is_none_or(|tries| short_lived < tries) {
            find(replace).await.map_err(|error| error.to_string())
        } else {
            let why = "the core ended again and again. Close this window and open it again to try once more";
            Err(why.to_owned())
        };
        let window = match found {
            Ok(window) => Arc::new(window),
            // Whoever wrote the core that does not run is about to write the next one. The page waits for it, because
            // what a page follows ends for good once the core is given up.
            Err(why) if has_live_updates => {
                eprintln!("kangentic-app: no core runs until the next change of it: {why}");
                renewed.notified().await;
                (short_lived, replace) = (0, true);
                continue;
            }
            Err(why) => {
                link.send_replace(Link::Down(why));
                return;
            }
        };
        if first {
            mark("core-found");
        }
        (first, replace) = (false, false);
        let since = Instant::now();
        link.send_replace(Link::Up(Arc::clone(&window)));
        tokio::select! {
            () = window.lost() => {
                short_lived = if since.elapsed() < WORKS { short_lived + 1 } else { 0 };
            }
            // It is asked to go, so that says nothing about how well it works.
            () = renewed.notified() => (short_lived, replace) = (0, true),
        }
        link.send_replace(Link::Looking);
    }
}

/// The core, once there is one that is not `old`.
async fn other_than(
    link: &mut watch::Receiver<Link>,
    old: Option<&Arc<Window>>,
) -> Result<Arc<Window>, Failure> {
    let is_new = |link: &Link| match link {
        Link::Looking => false,
        Link::Up(window) => old.is_none_or(|old| !Arc::ptr_eq(old, window)),
        Link::Down(_) => true,
    };
    let found = link.wait_for(is_new).await.map(|link| link.clone());
    match found {
        Ok(Link::Up(window)) => Ok(window),
        Ok(Link::Down(why)) => Err(Failure::new("LinkError", why)),
        Ok(Link::Looking) | Err(_) => Err(Failure::new("LinkError", "the window is closing")),
    }
}

/// Sends the page's messages in their order. The answers come in any.
async fn pass_on(mut questions: mpsc::UnboundedReceiver<Asked>, mut link: watch::Receiver<Link>) {
    while let Some(Asked {
        name,
        params,
        answer,
    }) = questions.recv().await
    {
        let window = match other_than(&mut link, None).await {
            Ok(window) => window,
            Err(failure) => {
                let _ = answer.send(Err(failure));
                continue;
            }
        };
        // On its way before the next one is looked at. Two tasks could send them in either order.
        let asked = match RawValue::from_string(params) {
            Ok(params) => window.ask_by_name(&name, params).await,
            Err(error) => Err(error.into()),
        };
        tokio::spawn(async move {
            let answered = match asked {
                Ok(asked) => asked.await,
                Err(error) => Err(error),
            };
            let answered = answered.map(|value| value.get().to_owned());
            let _ = answer.send(answered.map_err(failure));
        });
    }
}

fn failure(error: LinkError) -> Failure {
    match error {
        LinkError::Failed(failure) => failure,
        // The page can ask for everything the original answers. What the core cannot do yet has no answer.
        LinkError::UnknownName { .. } => not_yet(),
        error => Failure::new("LinkError", error.to_string()),
    }
}

async fn follow(mut link: watch::Receiver<Link>, topic: String, hear: Hear) {
    let mut old = None;
    loop {
        let Ok(window) = other_than(&mut link, old.as_ref()).await else {
            return;
        };
        match hear_all(&window, &topic, &hear).await {
            LinkError::ConnectionLost => old = Some(window),
            error => {
                eprintln!("kangentic-app: cannot follow {topic}: {error}");
                return;
            }
        }
    }
}

/// Passes on every update, and answers why there are no more.
async fn hear_all(window: &Window, topic: &str, hear: &Hear) -> LinkError {
    let mut follower = match window.follow_by_name(topic).await {
        Ok(follower) => follower,
        Err(error) => return error,
    };
    loop {
        match follower.next().await {
            Ok(update) => match serde_json::to_string(&update) {
                Ok(update) => hear(update),
                Err(error) => return error.into(),
            },
            Err(error) => return error,
        }
    }
}

async fn join(
    mut link: watch::Receiver<Link>,
    (terminal, mut from): (TerminalId, JoinFrom),
    hear: HearTerminal,
    mut typed: mpsc::UnboundedReceiver<String>,
    ahead: Arc<OutputAhead>,
) {
    let mut old: Option<Arc<Window>> = None;
    // What to say once the page has drawn all that came before it.
    let mut word = None;
    loop {
        let Ok(window) = other_than(&mut link, old.as_ref()).await else {
            return say_last(Heard::Lost, &hear, &mut typed, &ahead).await;
        };
        // The number means another terminal in another run.
        if old.as_ref().is_some_and(|old| old.run() != window.run()) {
            return say_last(Heard::Lost, &hear, &mut typed, &ahead).await;
        }
        let (mut view, input) = match window.join_terminal(terminal, from).await {
            Ok(joined) => joined,
            Err(LinkError::ConnectionLost) => {
                old = Some(window);
                continue;
            }
            Err(_) => return say_last(Heard::Lost, &hear, &mut typed, &ahead).await,
        };
        loop {
            if word.is_some() && ahead.is_drawn() {
                word = None;
                hear(Heard::Gap);
            }
            // A branch that loses is dropped. None of the three loses anything by that: `TerminalView::next`
            // keeps what it has read in its reader.
            tokio::select! {
                // What was typed first, so that all of it is sent before a page that left ends this.
                biased;
                text = typed.recv() => {
                    let Some(text) = text else { return };
                    // A lost connection shows in the next read.
                    let _ = input.send(text.as_bytes()).await;
                }
                () = ahead.told.notified() => {}
                event = view.next(), if word.is_none() && ahead.has_room() => match event {
                    Ok(TerminalEvent::Output { bytes, .. }) => {
                        from = JoinFrom::Offset(view.position());
                        if let Some(bytes) = ahead.add(bytes) {
                            hear(Heard::Output(bytes));
                        }
                    }
                    Ok(TerminalEvent::Gap { to, .. }) => {
                        from = JoinFrom::Offset(to);
                        word = Some(Heard::Gap);
                    }
                    Ok(TerminalEvent::Ended) => return say_last(Heard::Ended, &hear, &mut typed, &ahead).await,
                    Err(LinkError::ConnectionLost) => break,
                    Err(_) => return say_last(Heard::Lost, &hear, &mut typed, &ahead).await,
                },
            }
        }
        old = Some(window);
    }
}

/// Says how a terminal ended, once the page has drawn its last output. A page that leaves is told nothing.
async fn say_last(
    word: Heard,
    hear: &HearTerminal,
    typed: &mut mpsc::UnboundedReceiver<String>,
    ahead: &OutputAhead,
) {
    while !ahead.is_drawn() {
        tokio::select! {
            () = ahead.told.notified() => {}
            text = typed.recv() => if text.is_none() { return },
        }
    }
    hear(word);
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_core_link::{OutputLimits, Request, Role, Services, SharedState, Topic, claim};
    use kangentic_program::ProgramError;
    use kangentic_run_guard::RunGuard;
    use serde::{Deserialize, Serialize};
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;

    #[derive(Serialize, Deserialize)]
    struct Add(u32);

    impl Request for Add {
        const NAME: &'static str = "add";
        type Answer = u32;
    }

    struct Numbers;

    impl Topic for Numbers {
        const NAME: &'static str = "numbers";
        type State = Vec<u32>;
        type Change = u32;
    }

    /// One run of a small core. It ends with the sender.
    fn core(
        guard: &RunGuard,
    ) -> (
        TerminalId,
        Arc<kangentic_core_link::TerminalOutput>,
        oneshot::Sender<()>,
    ) {
        let claim = claim(guard, Role::Core).unwrap();
        let terminal = claim.terminals().open(OutputLimits::default());
        let numbers = Arc::new(SharedState::<Numbers>::new(Vec::new()));
        let mut services = Services::new();
        services.share(Arc::clone(&numbers)).unwrap();
        services
            .answer(move |_, Add(number)| {
                let count = numbers.change(|all| {
                    all.push(number);
                    (vec![number], u32::try_from(all.len()).unwrap())
                });
                async move { Ok(count) }
            })
            .unwrap();
        let (stop, stopped) = oneshot::channel();
        tokio::spawn(async move {
            let _input = terminal.input;
            let stopped = async { drop(stopped.await) };
            claim.serve(services, stopped).await;
        });
        (terminal.id, terminal.output, stop)
    }

    fn bridge(guard: &RunGuard) -> Bridge {
        let guard = guard.clone();
        Bridge::start(Handle::current(), Some(TRIES), move |_| {
            let guard = guard.clone();
            async move {
                loop {
                    if let Ok(window) = Window::connect(&guard, Role::Core).await {
                        return Ok(window);
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            }
        })
    }

    /// The next thing heard. The wait is on another thread, so the core goes on.
    async fn next<T: Send + 'static>(heard: &Arc<Mutex<Receiver<T>>>) -> T {
        let heard = Arc::clone(heard);
        let waiting = move || {
            heard
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
        };
        tokio::task::spawn_blocking(waiting).await.unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn messages_arrive_in_their_order_and_a_new_core_starts_over() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (_, _, stop) = core(&guard);
        let bridge = bridge(&guard);
        let (sender, heard) = channel();
        let heard = Arc::new(Mutex::new(heard));
        bridge.follow(
            "numbers".to_owned(),
            Box::new(move |update| drop(sender.send(update))),
        );
        assert_eq!(next(&heard).await, r#"{"whole":{"revision":0,"state":[]}}"#);

        let asking: Vec<_> = (0..200)
            .map(|number| bridge.request("add".to_owned(), number.to_string()))
            .collect();
        for (index, answer) in asking.into_iter().enumerate() {
            assert_eq!(answer.await.unwrap(), (index + 1).to_string());
        }
        for number in 0..200 {
            let update = next(&heard).await;
            assert!(
                update.ends_with(&format!(r#""change":{number}}}}}"#)),
                "{update}"
            );
        }
        let unknown = bridge.request("nothing".to_owned(), "{}".to_owned()).await;
        assert_eq!(unknown.unwrap_err().name, "RefusalError");

        drop(stop);
        // The first one holds its claim until it has ended.
        let _second = loop {
            tokio::time::sleep(Duration::from_millis(20)).await;
            if claim(&guard, Role::Core).is_ok() {
                break core(&guard);
            }
        };
        assert_eq!(next(&heard).await, r#"{"whole":{"revision":0,"state":[]}}"#);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_terminal_sends_more_only_when_the_last_is_drawn() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (terminal, output, stop) = core(&guard);
        let bridge = bridge(&guard);
        let (sender, heard) = channel();
        let heard = Arc::new(Mutex::new(heard));
        output.append(b"-one");
        let hear = Box::new(move |event| drop(sender.send(event)));
        let number = bridge.join(terminal, JoinFrom::Offset(1), hear);
        assert_eq!(next(&heard).await, Heard::Output(b"one".to_vec()));
        output.append(b"two");
        output.append(b"three");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            heard.lock().unwrap().try_recv().is_err(),
            "the page still draws"
        );
        assert_eq!(
            bridge.drawn(number),
            b"twothree",
            "what came meanwhile is the answer"
        );
        output.append(b"four");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            heard.lock().unwrap().try_recv().is_err(),
            "the answer is to be drawn too"
        );
        assert_eq!(bridge.drawn(number), b"four");
        assert_eq!(bridge.drawn(number), b"", "nothing waits");
        output.append(b"five");
        assert_eq!(next(&heard).await, Heard::Output(b"five".to_vec()));
        output.append(b"six");
        tokio::time::sleep(Duration::from_millis(100)).await;
        drop(stop);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            heard.lock().unwrap().try_recv().is_err(),
            "the last output comes before the end"
        );
        assert_eq!(bridge.drawn(number), b"six");
        assert_eq!(bridge.drawn(number), b"");
        let _second = loop {
            tokio::time::sleep(Duration::from_millis(20)).await;
            if claim(&guard, Role::Core).is_ok() {
                break core(&guard);
            }
        };
        assert_eq!(
            next(&heard).await,
            Heard::Lost,
            "another run has other terminals"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_page_draws_all_it_has_before_it_hears_of_a_gap_or_the_end() {
        for ends in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let guard = RunGuard::new(folder.path()).unwrap();
            let (terminal, output, _stop) = core(&guard);
            let bridge = bridge(&guard);
            let (sender, heard) = channel();
            let heard = Arc::new(Mutex::new(heard));
            output.append(b"first");
            let hear = Box::new(move |event| drop(sender.send(event)));
            let number = bridge.join(terminal, JoinFrom::Oldest, hear);
            assert_eq!(next(&heard).await, Heard::Output(b"first".to_vec()));
            let word = if ends {
                output.append(b"last");
                output.end();
                Heard::Ended
            } else {
                // More than is kept for a window that is behind.
                output.append(&vec![b'x'; 2 * OutputLimits::default().retain]);
                Heard::Gap
            };
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(heard.lock().unwrap().try_recv().is_err(), "it still draws");
            if ends {
                assert_eq!(bridge.drawn(number), b"last");
                tokio::time::sleep(Duration::from_millis(100)).await;
                assert!(
                    heard.lock().unwrap().try_recv().is_err(),
                    "and the last too"
                );
            }
            assert_eq!(bridge.drawn(number), b"");
            assert_eq!(next(&heard).await, word);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn only_so_much_output_is_read_ahead_of_the_page() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (terminal, output, _stop) = core(&guard);
        let bridge = bridge(&guard);
        let (sender, heard) = channel();
        let heard = Arc::new(Mutex::new(heard));
        output.append(b"first");
        let hear = Box::new(move |event| drop(sender.send(event)));
        let number = bridge.join(terminal, JoinFrom::Oldest, hear);
        assert_eq!(next(&heard).await, Heard::Output(b"first".to_vec()));
        let printed: Vec<u8> = (0..800_000_u32).map(|at| (at % 251) as u8).collect();
        output.append(&printed);
        let mut drawn = Vec::new();
        while drawn.len() < printed.len() {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let more = bridge.drawn(number);
            assert!(
                !more.is_empty() && more.len() < MOST_AHEAD + 64 * 1024,
                "{}",
                more.len()
            );
            drawn.extend(more);
        }
        assert!(drawn == printed, "in its order, with nothing lost");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_question_asked_ahead_is_answered_once_from_there() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        // Before there is a core.
        let bridge = bridge(&guard);
        bridge.ask_ahead("add".to_owned(), "1".to_owned());
        let (_, _, _stop) = core(&guard);
        let ask = |number: &str| bridge.request("add".to_owned(), number.to_owned());
        assert_eq!(ask("2").await.unwrap(), "2", "the one ahead was the first");
        assert_eq!(ask("1").await.unwrap(), "1", "its answer was there");
        assert_eq!(ask("1").await.unwrap(), "3", "and is used once");
    }

    /// Waits until nothing can be heard any more, and says whether something still was.
    async fn is_quiet<T: Send + 'static>(heard: Receiver<T>) -> bool {
        let waiting = move || heard.recv_timeout(Duration::from_secs(10));
        let last = tokio::task::spawn_blocking(waiting).await.unwrap();
        matches!(last, Err(std::sync::mpsc::RecvTimeoutError::Disconnected))
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_page_that_stops_hears_nothing_more() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (terminal, output, _stop) = core(&guard);
        let bridge = bridge(&guard);
        output.append(b"one");
        for forgets_all in [false, true] {
            let (sender, updates) = channel();
            let updates = Arc::new(Mutex::new(updates));
            let hear = Box::new(move |update| drop(sender.send(update)));
            let followed = bridge.follow("numbers".to_owned(), hear);
            next(&updates).await;
            let (sender, screen) = channel();
            let screen = Arc::new(Mutex::new(screen));
            let hear = Box::new(move |event| drop(sender.send(event)));
            let joined = bridge.join(terminal, JoinFrom::Oldest, hear);
            assert_eq!(next(&screen).await, Heard::Output(b"one".to_vec()));
            if forgets_all {
                bridge.forget_page();
            } else {
                bridge.unfollow(followed);
                bridge.leave(joined);
            }
            assert!(is_quiet(Arc::into_inner(updates).unwrap().into_inner().unwrap()).await);
            assert!(is_quiet(Arc::into_inner(screen).unwrap().into_inner().unwrap()).await);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn what_was_typed_goes_out_before_the_page_leaves() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let claim = claim(&guard, Role::Terminals).unwrap();
        let mut terminal = claim.terminals().open(OutputLimits::default());
        let bridge = {
            let guard = guard.clone();
            Bridge::start(Handle::current(), None, move |_| {
                let guard = guard.clone();
                async move { Ok(Window::connect(&guard, Role::Terminals).await?) }
            })
        };
        let number = bridge.join(terminal.id, JoinFrom::Oldest, Box::new(|_| {}));
        for text in ["one ", "two ", "three"] {
            bridge.type_text(number, text.to_owned());
        }
        // Before the process even answers.
        bridge.leave(number);
        tokio::spawn(claim.serve(Services::new(), std::future::pending()));
        let mut typed = Vec::new();
        while typed.len() < "one two three".len() {
            let next = tokio::time::timeout(Duration::from_secs(10), terminal.input.recv());
            typed.extend(next.await.unwrap().unwrap());
        }
        assert_eq!(typed, b"one two three");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_core_that_ends_again_and_again_is_given_up_on() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let found = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let count = Arc::clone(&found);
        let find = move |_| {
            let (guard, count) = (guard.clone(), Arc::clone(&count));
            async move {
                count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                while claim(&guard, Role::Core).is_err() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                let (_, _, stop) = core(&guard);
                let window = Window::connect(&guard, Role::Core).await?;
                drop(stop);
                Ok(window)
            }
        };
        let bridge = Bridge::start(Handle::current(), Some(TRIES), find);
        let mut last = None;
        let given_up = async {
            loop {
                let answer = bridge.request("add".to_owned(), "1".to_owned()).await;
                if answer
                    .as_ref()
                    .is_err_and(|failure| failure.message.contains("again and again"))
                {
                    break;
                }
                last = Some(answer);
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let waited = tokio::time::timeout(Duration::from_secs(10), given_up).await;
        let cores = found.load(std::sync::atomic::Ordering::Relaxed);
        assert!(
            waited.is_ok(),
            "not given up after {cores} cores, the last answer: {last:?}"
        );
        assert_eq!(cores, TRIES);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_newer_core_takes_over_as_often_as_it_is_asked_for() {
        const DOES_NOT_START: u32 = 3;
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        // How many were looked for, and what ends the one that runs.
        let state = Arc::new(Mutex::new((0, None)));
        let find = {
            let state = Arc::clone(&state);
            move |replace: bool| {
                let (guard, state) = (guard.clone(), Arc::clone(&state));
                async move {
                    assert!(replace, "no core was lost by itself");
                    let number = {
                        let mut state = state.lock().unwrap();
                        state.0 += 1;
                        state.1 = None;
                        state.0
                    };
                    if number == DOES_NOT_START {
                        return Err(ProgramError::Core("it does not start".to_owned()).into());
                    }
                    while claim(&guard, Role::Core).is_err() {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    let (_, _, stop) = core(&guard);
                    state.lock().unwrap().1 = Some(stop);
                    Ok(Window::connect(&guard, Role::Core).await?)
                }
            }
        };
        let bridge = Bridge::start_with_live_updates(Handle::current(), Some(TRIES), find);
        let checks = async {
            // More often than a core may end by itself.
            for number in 1..=TRIES + 2 {
                if number == DOES_NOT_START {
                    while state.lock().unwrap().0 < number {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                } else {
                    let answer = bridge.request("add".to_owned(), "7".to_owned()).await;
                    assert_eq!(answer.unwrap(), "1", "each core starts empty");
                }
                let old = match &*bridge.link.borrow() {
                    Link::Up(window) => Some(Arc::clone(window)),
                    Link::Looking | Link::Down(_) => None,
                };
                bridge.renew();
                // Until the next question no longer goes to the old one. The next one can be up before this looks again.
                let is_old =
                    |window: &Arc<Window>| old.as_ref().is_some_and(|old| Arc::ptr_eq(old, window));
                while matches!(&*bridge.link.borrow(), Link::Up(window) if is_old(window)) {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(20), checks)
            .await
            .unwrap();
    }

    /// The first core of a preview can be one that does not run. The next change of it is what mends that.
    #[tokio::test(flavor = "multi_thread")]
    async fn with_live_updates_a_first_core_that_fails_is_waited_for() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let state = Arc::new(Mutex::new((0, None)));
        let find = {
            let state = Arc::clone(&state);
            move |_| {
                let (guard, state) = (guard.clone(), Arc::clone(&state));
                async move {
                    {
                        let mut state = state.lock().unwrap();
                        state.0 += 1;
                        if state.0 == 1 {
                            return Err(ProgramError::Core("it does not start".to_owned()).into());
                        }
                    }
                    let (_, _, stop) = core(&guard);
                    state.lock().unwrap().1 = Some(stop);
                    Ok(Window::connect(&guard, Role::Core).await?)
                }
            }
        };
        let bridge = Bridge::start_with_live_updates(Handle::current(), Some(TRIES), find);
        let answer = bridge.request("add".to_owned(), "7".to_owned());
        let checks = async {
            while state.lock().unwrap().0 == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            bridge.renew();
            assert_eq!(
                answer.await.unwrap(),
                "1",
                "the question waited for the core"
            );
        };
        tokio::time::timeout(Duration::from_secs(20), checks)
            .await
            .unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn without_a_core_a_message_fails_with_the_reason() {
        let find = |_| async { Err(ProgramError::Core("no database".to_owned()).into()) };
        let bridge = Bridge::start(Handle::current(), Some(TRIES), find);
        let failed = bridge.request("add".to_owned(), "1".to_owned()).await;
        assert_eq!(failed.unwrap_err().message, "no database");
    }
}
