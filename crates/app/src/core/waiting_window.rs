//! The next window, ready before anybody asks for it.
//!
//! Most of a start is the browser. So once the window is closed and the core goes on, the core starts the window's
//! program again, hidden and with its page loaded but not begun. The next start of the app asks the core for it, and the
//! core lets it show itself.
//!
//! - **For the core no window is open meanwhile.** One that waits has no connection.
//! - **It never outlives its core.** It ends when its input closes, however the core ended.
//! - **It never keeps a start from opening.** The start holds `window.lock` itself, and opens its own window when it does
//!   not hear in time that this one shows.
//!
//! Only a window that a person opened asks for it, and only on Windows.

use std::io;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kangentic_core_link::{Failure, LinkError, Services, WindowId};
use kangentic_run_guard::RunGuard;
use tokio::io::{
    AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, BufReader,
};
use tokio::process::Command;
use tokio::runtime::Handle;
use tokio::task::AbortHandle;
use tokio::time::timeout;

use crate::command::{UNFOCUSED, WAITING_WINDOW};
use crate::place::DATA_DIR;
use crate::window_arguments::locale_argument;
use crate::window_messages::{KeepOneReady, OpenKind, OpenWaiting};

/// The word that lets it show itself, and its answer once it does.
pub const OPEN: &str = "open";
pub const SHOWN: &str = "shown";

/// After the window has gone. Its browser ends first, and a start at once is served by a new window.
const AFTER_THE_WINDOW: Duration = Duration::from_secs(3);

/// It takes some hundredths of a second. One that needs longer than this is stuck.
pub const SHOWS_WITHIN: Duration = Duration::from_millis(1500);

/// The next window needs the browser's folder, and may have other options for the browser.
const ENDS_WITHIN: Duration = Duration::from_millis(500);

/// What a window cannot change once its browser runs and its page is loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Look {
    browser: String,
    locale: String,
}

/// The way to one that waits. It ends when `to` goes.
struct Line {
    to: Box<dyn AsyncWrite + Send + Unpin>,
    from: Box<dyn AsyncRead + Send + Unpin>,
}

impl Line {
    /// Whether it shows now. When it does not, it has ended, or had its time to.
    async fn open(self, may_show: bool) -> bool {
        let Self { mut to, from } = self;
        let mut from = BufReader::new(from);
        if may_show {
            let shows = async {
                to.write_all(format!("{OPEN}\n").as_bytes()).await?;
                to.flush().await?;
                let mut word = String::new();
                from.read_line(&mut word).await?;
                Ok::<_, io::Error>(word.trim_end() == SHOWN)
            };
            if matches!(timeout(SHOWS_WITHIN, shows).await, Ok(Ok(true))) {
                return true;
            }
        }
        drop(to);
        // Its output closes when it ends. What is left in it says nothing.
        let _ = timeout(ENDS_WITHIN, from.read_to_end(&mut Vec::new())).await;
        false
    }
}

struct Waits {
    line: Line,
    kind: OpenKind,
    look: Look,
}

#[derive(Default)]
struct Inner {
    /// Whose window asked for it, and how that one was opened.
    wanted: Option<(WindowId, OpenKind)>,
    starting: Option<AbortHandle>,
    waits: Option<Waits>,
}

/// Starts one, and reads how it would look now.
trait Outside: Send + Sync {
    fn start(&self, kind: OpenKind) -> io::Result<Line>;
    fn look(&self) -> Look;
}

struct Shared {
    outside: Box<dyn Outside>,
    build: String,
    inner: Mutex<Inner>,
}

/// A copy is the same one.
#[derive(Clone)]
pub struct WaitingWindow {
    shared: Arc<Shared>,
    runtime: Handle,
}

impl WaitingWindow {
    pub fn new(guard: &RunGuard, build: String, runtime: Handle) -> Self {
        Self::with(Box::new(ThisProgram { guard: guard.clone() }), build, runtime)
    }

    fn with(outside: Box<dyn Outside>, build: String, runtime: Handle) -> Self {
        let shared = Arc::new(Shared {
            outside,
            build,
            inner: Mutex::default(),
        });
        Self { shared, runtime }
    }

    pub fn register(&self, services: &mut Services) -> Result<(), LinkError> {
        let this = self.clone();
        services.answer(move |window, asked: KeepOneReady| {
            this.wanted_by(window, asked.kind);
            async { Ok::<_, Failure>(()) }
        })?;
        let this = self.clone();
        services.answer(move |_, asked: OpenWaiting| {
            let this = this.clone();
            async move { Ok::<_, Failure>(this.open(&asked).await) }
        })
    }

    fn wanted_by(&self, window: WindowId, kind: OpenKind) {
        let mut inner = self.shared.inner();
        inner.wanted = Some((window, kind));
        if let Some(starting) = inner.starting.take() {
            starting.abort();
        }
        // It would only hold memory beside the window that is open.
        inner.waits = None;
    }

    /// A connection has ended.
    pub fn window_gone(&self, window: WindowId) {
        let mut inner = self.shared.inner();
        let Some((_, kind)) = inner.wanted.take_if(|(wanted, _)| *wanted == window) else {
            return;
        };
        let shared = Arc::clone(&self.shared);
        let starting = self.runtime.spawn(async move {
            tokio::time::sleep(AFTER_THE_WINDOW).await;
            shared.start(kind);
        });
        inner.starting = Some(starting.abort_handle());
    }

    /// Lets the one that waits show itself, and says whether it does. One of another build ends, and so does one that was
    /// opened in another way or looks as the settings no longer say.
    async fn open(&self, asked: &OpenWaiting) -> bool {
        let waits = self.shared.inner().waits.take();
        let Some(Waits { line, kind, look }) = waits else {
            return false;
        };
        let fits =
            asked.build == self.shared.build && asked.kind == kind && look == self.shared.outside.look();
        line.open(fits).await
    }
}

impl Shared {
    /// Nothing under this lock can leave it half written, so a poisoned one is still good.
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn start(&self, kind: OpenKind) {
        // Read first: a change after this is seen when it is opened.
        let look = self.outside.look();
        let mut inner = self.inner();
        inner.starting = None;
        match self.outside.start(kind) {
            Ok(line) => inner.waits = Some(Waits { line, kind, look }),
            // The next start opens a window as the first one did.
            Err(error) => tracing::warn!("[window] none waits for the next start: {error}"),
        }
    }
}

/// The real one.
struct ThisProgram {
    guard: RunGuard,
}

impl Outside for ThisProgram {
    fn start(&self, kind: OpenKind) -> io::Result<Line> {
        let mut command = Command::new(std::env::current_exe()?);
        command
            .arg(WAITING_WINDOW)
            .args(kind.unfocused.then_some(UNFOCUSED));
        command.current_dir(self.guard.data_dir());
        if !kind.names_folder {
            // The core always has it, and hands it to all that the window opens.
            command.env_remove(DATA_DIR);
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // Dropping the child ends nothing. What ends it is its input.
        let mut child = command.spawn()?;
        let ends = child.stdin.take().zip(child.stdout.take());
        let (to, from) = ends.ok_or(io::ErrorKind::BrokenPipe)?;
        Ok(Line {
            to: Box::new(to),
            from: Box::new(from),
        })
    }

    fn look(&self) -> Look {
        Look {
            browser: crate::window::browser_arguments_now(&self.guard),
            locale: locale_argument(&self.guard),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_core_link::{Role, Window, claim};
    use tokio::io::{DuplexStream, duplex, split};
    use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
    use tokio::time::Instant;

    /// And its other end.
    fn line() -> (Line, DuplexStream) {
        let (own, other) = duplex(64);
        let (from, to) = split(own);
        let line = Line {
            to: Box::new(to),
            from: Box::new(from),
        };
        (line, other)
    }

    /// Hands over the other end of each one it starts.
    struct Fake {
        look: Arc<Mutex<Look>>,
        started: UnboundedSender<(OpenKind, DuplexStream)>,
    }

    impl Outside for Fake {
        fn start(&self, kind: OpenKind) -> io::Result<Line> {
            let (line, other) = line();
            self.started.send((kind, other)).unwrap();
            Ok(line)
        }

        fn look(&self) -> Look {
            self.look.lock().unwrap().clone()
        }
    }

    fn look(locale: &str) -> Look {
        Look {
            browser: "--one".to_owned(),
            locale: locale.to_owned(),
        }
    }

    const PERSON: OpenKind = OpenKind {
        unfocused: false,
        names_folder: false,
    };
    const SCRIPT: OpenKind = OpenKind {
        unfocused: true,
        names_folder: true,
    };

    struct Core {
        guard: RunGuard,
        look: Arc<Mutex<Look>>,
        started: UnboundedReceiver<(OpenKind, DuplexStream)>,
        _folder: tempfile::TempDir,
    }

    fn core() -> Core {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (says, started) = unbounded_channel();
        let now = Arc::new(Mutex::new(look("en")));
        let fake = Fake {
            look: Arc::clone(&now),
            started: says,
        };
        let waiting = WaitingWindow::with(Box::new(fake), "1".to_owned(), Handle::current());
        let mut services = Services::new();
        waiting.register(&mut services).unwrap();
        services.on_window_gone(move |window| waiting.window_gone(window));
        let claimed = claim(&guard, Role::Core).unwrap();
        tokio::spawn(claimed.serve(services, std::future::pending()));
        Core {
            guard,
            look: now,
            started,
            _folder: folder,
        }
    }

    impl Core {
        async fn window(&self) -> Window {
            Window::connect(&self.guard, Role::Core).await.unwrap()
        }

        /// A window that asks for the next one, and closes.
        async fn window_comes_and_goes(&mut self) -> DuplexStream {
            let window = self.window().await;
            window.request(&KeepOneReady { kind: PERSON }).await.unwrap();
            drop(window);
            let (kind, next) = self.started.recv().await.unwrap();
            assert_eq!(kind, PERSON);
            next
        }

        async fn open(&self, build: &str, kind: OpenKind) -> bool {
            let build = build.to_owned();
            self.window()
                .await
                .request(&OpenWaiting { build, kind })
                .await
                .unwrap()
        }
    }

    async fn word(next: &mut BufReader<DuplexStream>) -> String {
        let mut word = String::new();
        next.read_line(&mut word).await.unwrap();
        word
    }

    #[tokio::test]
    async fn the_next_start_gets_the_window_that_waits_and_only_once() {
        let mut core = core();
        assert!(
            !core.open("1", PERSON).await,
            "none waits before the first window has gone"
        );
        let mut next = BufReader::new(core.window_comes_and_goes().await);
        let shows = async {
            assert_eq!(word(&mut next).await, "open\n");
            next.write_all(b"shown\n").await.unwrap();
        };
        let (opened, ()) = tokio::join!(core.open("1", PERSON), shows);
        assert!(opened);
        assert!(!core.open("1", PERSON).await, "it is open now");
    }

    #[tokio::test]
    async fn one_that_would_be_wrong_ends_and_is_not_shown() {
        let mut core = core();
        for (build, kind, locale) in [("2", PERSON, "en"), ("1", SCRIPT, "en"), ("1", PERSON, "de")] {
            *core.look.lock().unwrap() = look("en");
            let mut next = BufReader::new(core.window_comes_and_goes().await);
            *core.look.lock().unwrap() = look(locale);
            let ends = async {
                assert_eq!(word(&mut next).await, "", "its input closes, and no word comes");
                drop(next);
            };
            let (opened, ()) = tokio::join!(core.open(build, kind), ends);
            assert!(!opened, "{build} {kind:?} {locale}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_start_does_not_wait_for_one_that_is_stuck_or_gone() {
        let begins = Instant::now();
        let (to_stuck, _stuck) = line();
        assert!(!to_stuck.open(true).await);
        assert_eq!(begins.elapsed(), SHOWS_WITHIN + ENDS_WITHIN);

        let begins = Instant::now();
        let (to_gone, gone) = line();
        drop(gone);
        assert!(!to_gone.open(true).await);
        assert_eq!(begins.elapsed(), Duration::ZERO);
    }

    #[tokio::test]
    async fn a_window_that_did_not_ask_leaves_none_behind() {
        let mut core = core();
        let (script, person) = (core.window().await, core.window().await);
        person.request(&KeepOneReady { kind: PERSON }).await.unwrap();
        drop(script);
        let waited = timeout(AFTER_THE_WINDOW + Duration::from_millis(500), core.started.recv());
        assert!(waited.await.is_err());
        drop(person);
        assert_eq!(core.started.recv().await.unwrap().0, PERSON);
    }
}
