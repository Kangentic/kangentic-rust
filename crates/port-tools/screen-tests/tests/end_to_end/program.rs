//! The program that a test looks at: the port or 0.74.0, on a data folder of its own.
//!
//! It starts in the test container and nowhere else, because it starts agents and ends processes. Whatever it started ends with the `App`,
//! also when a case fails.
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kangentic_browser_page::Media;
use kangentic_run_guard::TestBox;
use serde_json::{Value, json};

use crate::expect::poll;
use crate::folders::Data;
use crate::page::{Page, ears};
use crate::processes::is_running;
use crate::steps::{OUTSIDE, apart, from_script, left, must};

mod inspector;
mod original;
mod parts;
mod port;
mod started;

use original::Original;
use parts::parts;
use port::Port;
use started::Started;

/// What a start may take until the program shows its name.
const START: Duration = Duration::from_secs(35);
/// What the program may take to end by itself. After that it is ended.
const END: Duration = Duration::from_secs(12);
/// What a page may take to load.
const LOAD: Duration = Duration::from_secs(30);

/// Whether the port is played. Only for what the two programs keep in different places, and never for what a test looks at.
pub fn is_port() -> bool {
    from_script("PORT_SPEC_PROGRAM") == "port"
}

/// How the pages of both programs are told what their user wants.
fn dark() -> Media {
    Media {
        color_scheme: "dark".to_owned(),
        ..Media::default()
    }
}

/// What a program is started with.
#[derive(Default)]
pub struct Start<'a> {
    /// The project it opens by itself.
    pub folder: Option<&'a Path>,
    pub environment: &'a [(&'a str, &'a str)],
}

/// What both ways to start need.
struct Setup {
    executable: PathBuf,
    data: PathBuf,
    folder: Option<PathBuf>,
    environment: Vec<(String, String)>,
}

enum Program {
    Port(Port),
    Original(Box<Original>),
}

/// A program that runs, and its main page.
pub struct App {
    program: Program,
    /// The pages that a test has seen, the main one first.
    pages: RefCell<Vec<Page>>,
    data: PathBuf,
}

impl App {
    #[track_caller]
    pub fn start(data: &Data) -> Self {
        Self::start_with(data, &Start::default())
    }

    #[track_caller]
    pub fn start_with(data: &Data, how: &Start) -> Self {
        let test_box = must("the program", TestBox::here());
        data.fill_settings(&parts().versions[from_script("PORT_SPEC_PROGRAM").as_str()]);
        let setup = Setup {
            executable: from_script("PORT_SPEC_EXECUTABLE").into(),
            data: data.path().to_owned(),
            folder: how.folder.map(ToOwned::to_owned),
            environment: environment(data.path(), how.environment),
        };
        apart(START, || {
            let app = Self {
                program: if is_port() {
                    Program::Port(must("the port", Port::start(test_box, &setup)))
                } else {
                    Program::Original(Box::new(must("0.74.0", Original::start(test_box, &setup))))
                },
                pages: RefCell::default(),
                data: setup.data,
            };
            let main = app.wait_for_page();
            app.pages.borrow_mut().push(main.clone());
            if let Program::Original(original) = &app.program {
                must("a large window", original.make_large());
            }
            main.wait_for_function(
                "() => document.readyState === 'complete'",
                Value::Null,
                12_000,
            );
            main.wait_for_selector("text=Kangentic", 12_000);
            app
        })
    }

    /// The page of the main window.
    pub fn page(&self) -> Page {
        self.pages.borrow()[0].clone()
    }

    /// The page of the window that opens while `open` runs, or some time after it.
    #[track_caller]
    pub fn new_window(&self, open: impl FnOnce()) -> Page {
        open();
        let page = self.wait_for_page();
        self.pages.borrow_mut().push(page.clone());
        let is_there = "() => document.readyState !== 'loading' && location.href !== 'about:blank'";
        page.wait_for_function(is_there, Value::Null, 30_000);
        page
    }

    /// Whether the window of this page is still open.
    #[track_caller]
    pub fn has(&self, page: &Page) -> bool {
        must("the open pages", self.browser().has(page.engine()))
    }

    /// Waits until the program, which was told to quit, has closed its main window.
    #[track_caller]
    pub fn wait_until_closed(&self, limit: u64) {
        let is_open = || match &self.program {
            Program::Port(_) => self.has(&self.page()),
            // Its browser goes with the process, and answers nobody while that ends.
            Program::Original(original) => !original.has_ended(),
        };
        let end = Instant::now() + Duration::from_millis(limit).min(left());
        while is_open() {
            assert!(
                Instant::now() < end,
                "after {limit} ms the window is still open"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn browser(&self) -> &kangentic_browser_page::Browser {
        match &self.program {
            Program::Port(port) => port.browser(),
            Program::Original(original) => original.browser(),
        }
    }

    /// Waits for a page that no test has seen.
    #[track_caller]
    fn wait_for_page(&self) -> Page {
        let end = Instant::now() + LOAD.min(left());
        let mut why = String::new();
        loop {
            let open = match &self.program {
                Program::Port(port) => port.pages(),
                // A busy one can be too slow for one question, so it is asked again.
                Program::Original(original) => original.pages().unwrap_or_else(|error| {
                    why = error;
                    Vec::new()
                }),
            };
            let known: Vec<String> = self
                .pages
                .borrow()
                .iter()
                .map(|page| page.engine().id())
                .collect();
            if let Some(new) = open.into_iter().find(|page| !known.contains(&page.id())) {
                // The launcher of the port hears its pages before it loads anything in them.
                if matches!(self.program, Program::Original(_)) {
                    must("the ears of a page", ears().hear(&new));
                    must("a dark page", new.emulate_media(&dark()));
                }
                return Page::of_program(new, is_port());
            }
            assert!(
                Instant::now() < end,
                "no window opened. {why}\nThe program said:\n{}",
                self.said()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The last of what the program printed.
    fn said(&self) -> String {
        match &self.program {
            Program::Port(port) => port.said(),
            Program::Original(original) => original.said(),
        }
    }

    /// Opens a project by its folder, and gives it to the core as the original's `openByPath` does.
    #[track_caller]
    pub fn open_by_path(&self, folder: &Path) {
        if is_port() {
            crate::folders::put_inside_test_projects(folder, &self.data);
        }
        self.page().evaluate_with(
            "(folder) => window.electronAPI.projects.openByPath(folder)",
            json!(folder),
        );
    }

    /// Ends the program as its user does, and waits until it is gone.
    pub fn close(self) {}

    /// Ends the program, and claims that its process is gone, and the core of the port too, which outlives its window. For a test that then
    /// opens its database, or starts the next on its data.
    #[track_caller]
    pub fn close_until_gone(mut self) {
        let process = self.process();
        must("the end of the program", apart(OUTSIDE, || self.end()));
        poll(|| is_running(process)).timeout(10_000).to_be(false);
    }

    /// The process of the port's window, or the main one of 0.74.0.
    pub fn process(&self) -> u32 {
        match &self.program {
            Program::Port(port) => port.process(),
            Program::Original(original) => original.process(),
        }
    }

    /// Starts the port's program once more on the same data, without a window. It ends with what this gives back.
    #[track_caller]
    pub fn start_second(&self, arguments: &[&str]) -> Started {
        match &self.program {
            Program::Port(port) => must("a second program", port.start_second(arguments)),
            Program::Original(_) => panic!("only the port is started twice"),
        }
    }

    /// Ends it, or says why its core may still run. Only the first call does something.
    fn end(&mut self) -> Result<(), String> {
        // A page of a failed case takes its picture as it goes, so the pages go first.
        self.pages.borrow_mut().clear();
        match &self.program {
            Program::Port(port) => port.close(),
            Program::Original(original) => {
                original.close();
                Ok(())
            }
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        // The case that owned it can have used up its time. Nothing in it panics.
        if let Err(error) = apart(OUTSIDE, || self.end()) {
            eprintln!("{error}");
        }
    }
}

/// What a program finds beside all that this one has. Whatever an agent or the program keeps lies in the data folder, so nothing of it is
/// left on the computer, and nothing is sent.
fn environment(data: &Path, more: &[(&str, &str)]) -> Vec<(String, String)> {
    let inside = |name: &str| data.join(name).display().to_string();
    // First what a test may set itself, and last what it may not.
    let first = [("CLAUDE_CONFIG_DIR", inside("claude-home"))];
    let last = [
        ("NODE_ENV", "test".to_owned()),
        ("ELECTRON_DISABLE_GPU", "1".to_owned()),
        ("KANGENTIC_DATA_DIR", data.display().to_string()),
        ("KIMI_CODE_HOME", inside("kimi-code-home")),
        ("CODEX_HOME", inside("codex-home")),
        ("GROK_HOME", inside("grok-home")),
        ("KANGENTIC_TELEMETRY", "0".to_owned()),
        ("KANGENTIC_ERROR_REPORTING", "0".to_owned()),
        (
            "KANGENTIC_ANNOUNCEMENTS_URL",
            "http://127.0.0.1:9/".to_owned(),
        ),
    ];
    let given = more
        .iter()
        .map(|(name, value)| (*name, (*value).to_owned()));
    first
        .into_iter()
        .chain(given)
        .chain(last)
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}

/// Nothing starts outside of the test container, and what a test sets cannot take the program out of its data folder.
pub fn prove() {
    let given = [
        ("CLAUDE_CONFIG_DIR", "mine"),
        ("KANGENTIC_DATA_DIR", "live"),
    ];
    let all = environment(Path::new("data"), &given);
    let last = |name: &str| {
        let found = all.iter().rev().find(|(known, _)| known == name);
        found.map(|(_, value)| value.as_str())
    };
    assert_eq!(last("CLAUDE_CONFIG_DIR"), Some("mine"));
    assert_eq!(last("KANGENTIC_DATA_DIR"), Some("data"));
    assert_eq!(last("KANGENTIC_TELEMETRY"), Some("0"));

    if TestBox::here().is_err() {
        let data = Data::in_folder(
            &std::env::temp_dir().join(format!("end-to-end-proof-{}", std::process::id())),
        );
        let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| App::start(&data)));
        // Without the look at the container it would fail too, but for another reason.
        let words = refused
            .err()
            .and_then(|panic| panic.downcast::<String>().ok());
        assert!(
            words.is_some_and(|words| words.contains("port-box.mjs")),
            "nothing refused a program outside of the test container"
        );
        assert!(!data.path().join("config.json").exists());
    }
}
