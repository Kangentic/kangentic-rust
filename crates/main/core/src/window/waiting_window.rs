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
use kangentic_program::words::{UNFOCUSED, WAITING_WINDOW};
use kangentic_run_guard::RunGuard;
use tokio::io::{
    AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, BufReader,
};
use tokio::process::Command;
use tokio::runtime::Handle;
use tokio::time::{Instant, timeout};

use crate::place::DATA_DIR;
use crate::startup::from_app::from_app;
use crate::window_arguments::locale_argument;
use crate::window_messages::{KeepOneReady, OpenKind, OpenWaiting};

/// The word that lets it show itself, and its answer once it does.
pub const OPEN: &str = "open";
pub const SHOWN: &str = "shown";

/// After the window has gone. Its browser ends first, and a start at once is served by a new window.
const AFTER_THE_WINDOW: Duration = Duration::from_secs(3);

/// It takes some hundredths of a second. One that needs longer than this is stuck, and does not begin to show any more.
pub const SHOWS_WITHIN: Duration = Duration::from_millis(1500);

/// How long one that began in time may take to show, and one that is not wanted to end. The next window needs the
/// browser's folder, and may have other options for the browser.
pub const ENDS_WITHIN: Duration = Duration::from_millis(500);

/// The start that asked holds the lock until it hears that the window shows, and the window takes it then.
pub const LOCK_IS_FREE_WITHIN: Duration = Duration::from_secs(3);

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
        if !may_show {
            drop(to);
            // Its output closes when it ends. What is left in it says nothing.
            let _ = timeout(ENDS_WITHIN, from.read_to_end(&mut Vec::new())).await;
            return false;
        }
        let shows = async {
            to.write_all(format!("{OPEN}\n").as_bytes()).await?;
            to.flush().await?;
            let mut word = String::new();
            from.read_line(&mut word).await?;
            Ok::<_, io::Error>(word.trim_end() == SHOWN)
        };
        // One that began to show just in time is still heard. After this its answer finds no reader, and it ends.
        matches!(
            timeout(SHOWS_WITHIN + ENDS_WITHIN, shows).await,
            Ok(Ok(true))
        )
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
    waits: Option<Waits>,
    /// Counts the windows that opened or are about to. One that was started for an earlier number is not kept.
    turn: u64,
    /// When the last one showed, until its page says that it is there.
    shown: Option<Instant>,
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
        Self::with(
            Box::new(ThisProgram {
                guard: guard.clone(),
            }),
            build,
            runtime,
        )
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
        inner.turn += 1;
        inner.shown = None;
        // It would only hold memory beside the window that is open.
        inner.waits = None;
    }

    /// A connection has ended.
    pub fn window_gone(&self, window: WindowId) {
        let mut inner = self.shared.inner();
        let Some((_, kind)) = inner.wanted.take_if(|(wanted, _)| *wanted == window) else {
            return;
        };
        let turn = inner.turn;
        let shared = Arc::clone(&self.shared);
        self.runtime.spawn(async move {
            tokio::time::sleep(AFTER_THE_WINDOW).await;
            // Windows can take long to start a program.
            tokio::task::spawn_blocking(move || shared.start(kind, turn));
        });
    }

    /// Lets the one that waits show itself, and says whether it does. One of another build ends, and so does one that was
    /// opened in another way or looks as the settings no longer say.
    async fn open(&self, asked: &OpenWaiting) -> bool {
        let (waits, turn) = {
            let mut inner = self.shared.inner();
            // A start that came just after another one can get the lock before the window that shows already.
            if inner
                .shown
                .is_some_and(|shown| shown.elapsed() < LOCK_IS_FREE_WITHIN)
            {
                return true;
            }
            // Whoever asks has a window soon, so none is started beside it.
            inner.turn += 1;
            (inner.waits.take(), inner.turn)
        };
        let Some(Waits { line, kind, look }) = waits else {
            return false;
        };
        let shared = Arc::clone(&self.shared);
        let now = tokio::task::spawn_blocking(move || shared.outside.look()).await;
        let is_as_set = now.is_ok_and(|now| now == look);
        let is_same_build = asked.build.as_ref() == Some(&self.shared.build);
        let fits = is_same_build && asked.kind == kind && is_as_set;
        let shows = line.open(fits).await;
        let mut inner = self.shared.inner();
        // Its page can have been there first.
        if shows && inner.turn == turn {
            inner.shown = Some(Instant::now());
        }
        shows
    }
}

impl Shared {
    /// Nothing under this lock can leave it half written, so a poisoned one is still good.
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Not under the lock, because it reads files and starts a program.
    fn start(&self, kind: OpenKind, turn: u64) {
        if self.inner().turn != turn {
            return;
        }
        // Read first: a change after this is seen when it is opened.
        let look = self.outside.look();
        match self.outside.start(kind) {
            Ok(line) => {
                let mut inner = self.inner();
                // Else a window has come meanwhile, and this one ends as its line goes.
                if inner.turn == turn {
                    inner.waits = Some(Waits { line, kind, look });
                }
            }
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
            browser: from_app()
                .browser_arguments
                .map_or_else(String::new, |now| now(&self.guard)),
            locale: locale_argument(&self.guard),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::startup::from_app::{FromApp, hand_in};
    use kangentic_core_link::{Role, Window, claim};
    use tokio::io::{DuplexStream, duplex, split};
    use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

    // runs-here: It only asks how a window would look now, and starts none.
    #[test]
    fn a_window_that_waits_is_out_of_date_once_the_language_is_another() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let settings = guard.data_dir().join("config.json");
        let program = ThisProgram { guard };
        std::fs::write(&settings, r#"{"displayLanguage":"en"}"#).unwrap();
        let before = program.look();
        assert_eq!(program.look(), before);
        std::fs::write(&settings, r#"{"displayLanguage":"ja"}"#).unwrap();
        let after = program.look();
        assert_ne!(after, before);
        assert!(after.locale.ends_with("ja"), "{after:?}");
        // No app has said what its browser takes.
        assert_eq!(after.browser, "");
    }

    /// Set in the program that plays the test below.
    const PLAYED: &str = "KANGENTIC_TEST_LOOK_PLAYED";

    /// As an app would hand it in: here a file of the data folder says what the browser takes.
    fn as_the_file_says(guard: &RunGuard) -> String {
        std::fs::read_to_string(guard.data_dir().join("browser-words")).unwrap_or_default()
    }

    // runs-here: It starts only this test program again, which ends by itself, and no window.
    #[test]
    fn a_window_that_waits_is_out_of_date_once_its_browser_would_take_other_arguments() {
        if std::env::var_os(PLAYED).is_none() {
            // What an app hands in stays for the whole program, so another one plays this.
            let (_, module) = module_path!().split_once("::").unwrap();
            let name =
                "a_window_that_waits_is_out_of_date_once_its_browser_would_take_other_arguments";
            let ended = std::process::Command::new(std::env::current_exe().unwrap())
                .args([&format!("{module}::{name}"), "--exact", "--nocapture"])
                .env(PLAYED, "1")
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&ended.stdout);
            let errors = String::from_utf8_lossy(&ended.stderr);
            assert!(ended.status.success(), "{said}{errors}");
            assert!(said.contains("1 passed"), "{said}");
            return;
        }
        hand_in(FromApp {
            browser_arguments: Some(as_the_file_says),
            ..FromApp::default()
        });
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let words = guard.data_dir().join("browser-words");
        let program = ThisProgram { guard };
        std::fs::write(&words, "--one").unwrap();
        assert_eq!(program.look().browser, "--one");
        std::fs::write(&words, "--one --disable-gpu").unwrap();
        assert_eq!(program.look().browser, "--one --disable-gpu");
    }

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
            window
                .request(&KeepOneReady { kind: PERSON })
                .await
                .unwrap();
            drop(window);
            let (kind, next) = self.started.recv().await.unwrap();
            assert_eq!(kind, PERSON);
            next
        }

        async fn open(&self, build: &str, kind: OpenKind) -> bool {
            self.open_like(Some(build.to_owned()), kind).await
        }

        async fn open_like(&self, build: Option<String>, kind: OpenKind) -> bool {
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
        assert!(
            core.open("1", PERSON).await,
            "another start opens none while this one takes the lock"
        );
        // It says that it is there, as each window does. From then on the lock keeps others out.
        let window = core.window().await;
        window
            .request(&KeepOneReady { kind: PERSON })
            .await
            .unwrap();
        assert!(!core.open("1", PERSON).await, "it is open now");
    }

    #[tokio::test]
    async fn a_start_before_the_next_window_is_there_leaves_none_beside_it() {
        let mut core = core();
        let window = core.window().await;
        window
            .request(&KeepOneReady { kind: PERSON })
            .await
            .unwrap();
        drop(window);
        // The core hears of it a moment later.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!core.open("1", PERSON).await);
        let waited = timeout(
            AFTER_THE_WINDOW + Duration::from_millis(500),
            core.started.recv(),
        );
        assert!(waited.await.is_err());
    }

    #[tokio::test]
    async fn one_that_would_be_wrong_ends_and_is_not_shown() {
        let mut core = core();
        for (build, kind, locale) in [
            ("2", PERSON, "en"),
            ("1", SCRIPT, "en"),
            ("1", PERSON, "de"),
        ] {
            *core.look.lock().unwrap() = look("en");
            let mut next = BufReader::new(core.window_comes_and_goes().await);
            *core.look.lock().unwrap() = look(locale);
            let ends = async {
                assert_eq!(
                    word(&mut next).await,
                    "",
                    "its input closes, and no word comes"
                );
                drop(next);
            };
            let (opened, ()) = tokio::join!(core.open(build, kind), ends);
            assert!(!opened, "{build} {kind:?} {locale}");
        }
    }

    #[tokio::test]
    async fn a_start_that_no_window_fits_ends_the_one_that_waits() {
        let mut core = core();
        let mut next = BufReader::new(core.window_comes_and_goes().await);
        let ends = async {
            assert_eq!(word(&mut next).await, "", "its input closes");
            drop(next);
        };
        let (opened, ()) = tokio::join!(core.open_like(None, PERSON), ends);
        assert!(!opened);
    }

    #[tokio::test(start_paused = true)]
    async fn a_start_does_not_wait_for_one_that_is_stuck_or_gone() {
        let begins = Instant::now();
        let (to_stuck, _stuck) = line();
        assert!(!to_stuck.open(true).await);
        assert_eq!(begins.elapsed(), SHOWS_WITHIN + ENDS_WITHIN);

        // It stays when it says so late, so no other one may open beside it.
        let (to_late, mut late) = line();
        let says = async {
            tokio::time::sleep(SHOWS_WITHIN + ENDS_WITHIN / 2).await;
            late.write_all(b"shown\n").await.unwrap();
        };
        assert!(tokio::join!(to_late.open(true), says).0);

        // Later than that it hears that nobody listens, and ends.
        let (to_later, mut later) = line();
        assert!(!to_later.open(true).await);
        later.write_all(b"shown\n").await.unwrap_err();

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
        person
            .request(&KeepOneReady { kind: PERSON })
            .await
            .unwrap();
        drop(script);
        let waited = timeout(
            AFTER_THE_WINDOW + Duration::from_millis(500),
            core.started.recv(),
        );
        assert!(waited.await.is_err());
        drop(person);
        assert_eq!(core.started.recv().await.unwrap().0, PERSON);
    }
}
