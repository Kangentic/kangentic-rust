//! The port's real core and its real page, with `kangentic-box-window` and Chromium where its window stands.
//!
//! `crates/port-tools/box-window` starts the core, and passes on what a page asks. The core opens further windows by itself, so a
//! thread hears it and opens a page for each.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use kangentic_browser_page::{Browser, Context, ContextOptions, Page};
use kangentic_run_guard::TestBox;
use serde_json::{Value, json};

use super::parts::parts;
use super::started::Started;
use super::{END, LOAD, Setup, dark};
use crate::http::encoded;
use crate::page::{Ears, browser, ears};
use crate::steps::{from_script, has_tools, left};

/// A page that nobody looks at goes on drawing.
const KEEP_DRAWING: &[&str] = &[
    "--disable-features=CalculateNativeWinOcclusion",
    "--disable-backgrounding-occluded-windows",
    "--disable-renderer-backgrounding",
];
/// What the core may take to end once it was told to. The program itself waits 15 seconds for that, and then says so.
const STOP: Duration = Duration::from_secs(17);
/// What a page may take for its last words.
const LAST_WORDS: Duration = Duration::from_secs(1);

/// The page of the main window. It takes the others with it.
const MAIN: u64 = 0;

pub struct Port {
    browser: Browser,
    inner: Arc<Inner>,
}

struct Inner {
    test_box: TestBox,
    executable: PathBuf,
    data: PathBuf,
    environment: Vec<(String, String)>,
    context: Context,
    /// Runs before the scripts of each page.
    scripts: Vec<String>,
    ears: Ears,
    window: Mutex<Started>,
    /// The open pages by their numbers, in the order they were opened.
    pages: Mutex<Vec<(u64, Page)>>,
    asks: Mutex<Sender<Asked>>,
    /// How the end of the core went, once all was closed.
    closed: Mutex<Option<Result<(), String>>>,
}

enum Asked {
    /// A line of `kangentic-box-window`.
    Line(String),
    /// A page wants its window closed.
    Close(u64),
    /// All is closed, so nobody asks any more.
    End,
}

/// Nothing under these locks can be left half written.
fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The first line that has the number of its port.
fn port_of(asked: &Receiver<Asked>) -> Option<u64> {
    loop {
        if let Asked::Line(line) = asked.recv_timeout(left()).ok()? {
            let told: Value = serde_json::from_str(&line).unwrap_or_default();
            if let Some(port) = told["port"].as_u64() {
                return Some(port);
            }
        }
    }
}

/// Where Chromium answers the tools for developers. All programs of a run have the same, because they share their browser.
fn tools_port() -> Result<u16, String> {
    static PORT: OnceLock<std::io::Result<u16>> = OnceLock::new();
    let port = PORT.get_or_init(|| {
        let free = std::net::TcpListener::bind("127.0.0.1:0")?;
        Ok(free.local_addr()?.port())
    });
    port.as_ref()
        .copied()
        .map_err(|error| format!("no port for the tools: {error}"))
}

/// Where the page of a window is. `scripts/port-spec/box-page.mjs` reads it.
fn address(page: u64, arguments: &Value) -> Result<String, String> {
    let server = parts().server.as_ref().ok_or("nobody serves the page")?;
    let arguments = encoded(&arguments.to_string());
    Ok(format!("{server}?page={page}&arguments={arguments}"))
}

/// The language of the settings, which the real window reads too before its page loads.
fn language(data: &Path) -> Value {
    let settings = std::fs::read_to_string(data.join("config.json")).unwrap_or_default();
    let settings: Value = serde_json::from_str(&settings).unwrap_or_default();
    match settings["displayLanguage"].as_str() {
        Some(language) => json!([format!("--kangentic-locale={language}")]),
        None => json!([]),
    }
}

impl Port {
    pub fn start(test_box: TestBox, setup: &Setup) -> Result<Self, String> {
        let folder = setup
            .executable
            .parent()
            .ok_or("the program has no folder")?;
        let tools = if has_tools() {
            Some(tools_port()?)
        } else {
            None
        };
        let switch = tools.map(|port| format!("--remote-debugging-port={port}"));
        let switches: Vec<&str> = KEEP_DRAWING
            .iter()
            .copied()
            .chain(switch.as_deref())
            .collect();
        // The case ends here when no browser starts, and then no core may run yet.
        let browser = browser(false, &switches, &[]);
        let mut command = Command::new(folder.join("kangentic-box-window"));
        command
            .arg(&setup.executable)
            .current_dir(folder)
            .envs(setup.environment.iter().cloned());
        let (tell, asked) = channel();
        let lines = tell.clone();
        // Nobody hears it once the program was closed.
        let window = Started::new(test_box, &mut command, move |line| {
            drop(lines.send(Asked::Line(line)))
        })?;
        // From here on the core can run, so what comes next must not leave without ending it.
        let started = (|| {
            let port = port_of(&asked)
                .ok_or_else(|| format!("its window never said its port:\n{}", window.said()))?;
            let context = browser
                .new_context(ContextOptions {
                    viewport: (1920, 1080),
                    locale: Some("en-US".to_owned()),
                    ..ContextOptions::default()
                })
                .map_err(|error| error.to_string())?;
            Ok::<_, String>((port, context))
        })();
        let (port, context) = match started {
            Ok(started) => started,
            Err(error) => {
                drop(window);
                return Err(
                    match stop_core(test_box, &setup.executable, &setup.environment) {
                        Ok(()) => error,
                        Err(too) => format!("{error}\n{too}"),
                    },
                );
            }
        };
        let parts = parts();
        let inner = Arc::new(Inner {
            test_box,
            executable: setup.executable.clone(),
            data: setup.data.clone(),
            environment: setup.environment.clone(),
            context,
            scripts: vec![
                // The browser gives a page only a function that takes a text and answers nothing.
                "window.__portBoxClose = () => { window.__portBoxAsksToClose(''); return new Promise(() => {}); };".to_owned(),
                format!("({})({port});", parts.window),
                parts.bridge.clone(),
            ],
            ears: ears(),
            window: Mutex::new(window),
            pages: Mutex::default(),
            asks: Mutex::new(tell),
            closed: Mutex::default(),
        });
        let port = Self {
            browser,
            inner: Arc::clone(&inner),
        };
        if let Err(error) = inner.open(MAIN, &language(&inner.data)) {
            return Err(match port.close() {
                Ok(()) => error,
                Err(too) => format!("{error}\n{too}"),
            });
        }
        if let (Some(tools), Some(main)) = (tools, port.pages().first()) {
            let address = format!("ws://127.0.0.1:{tools}/devtools/page/{}", main.id());
            held(&inner.window).tell(&json!({ "tools": address }).to_string());
        }
        std::thread::spawn(move || inner.answer(&asked));
        Ok(port)
    }

    pub fn browser(&self) -> &Browser {
        &self.browser
    }

    pub fn process(&self) -> u32 {
        held(&self.inner.window).id()
    }

    /// The last of what its window and its core printed.
    pub fn said(&self) -> String {
        held(&self.inner.window).said()
    }

    pub fn pages(&self) -> Vec<Page> {
        held(&self.inner.pages)
            .iter()
            .map(|(_, page)| page.clone())
            .collect()
    }

    /// Starts the program itself with these arguments, on the same data and with the same variables.
    pub fn start_second(&self, arguments: &[&str]) -> Result<Started, String> {
        let inner = &self.inner;
        let mut command = Command::new(&inner.executable);
        command
            .args(arguments)
            .envs(inner.environment.iter().cloned());
        Started::new(inner.test_box, &mut command, drop)
    }

    /// Ends all of it, or says why the core may still run.
    pub fn close(&self) -> Result<(), String> {
        self.inner.close()
    }
}

impl Inner {
    /// Opens the page of a window, and does not wait until it has loaded.
    fn open(&self, number: u64, arguments: &Value) -> Result<(), String> {
        let address = address(number, arguments)?;
        let page = (|| {
            let page = self.context.new_page()?;
            self.ears.hear(&page)?;
            page.emulate_media(&dark())?;
            let asks = held(&self.asks).clone();
            page.on_event(&["Runtime.bindingCalled"], move |_, event| {
                if event["name"] == "__portBoxAsksToClose" {
                    // Nobody hears it once the program was closed.
                    let _ = asks.send(Asked::Close(number));
                }
            });
            page.send(
                "Runtime.addBinding",
                json!({ "name": "__portBoxAsksToClose" }),
            )?;
            for script in &self.scripts {
                page.add_init_script(script)?;
            }
            Ok::<_, kangentic_browser_page::Error>(page)
        })()
        .map_err(|error| error.to_string())?;
        held(&self.pages).push((number, page.clone()));
        std::thread::spawn(move || {
            // One that fails does so because its window was closed. A test that waits for the page says so.
            let _ = page.goto(&address, LOAD);
        });
        Ok(())
    }

    /// Does what the core and the pages ask, until the program ends.
    fn answer(&self, asked: &Receiver<Asked>) {
        for asked in asked {
            match asked {
                Asked::End => return,
                Asked::Close(page) => self.close_window(page),
                Asked::Line(line) => {
                    // What else the program prints is for whoever reads a failure.
                    let told: Value = serde_json::from_str(&line).unwrap_or_default();
                    if let Some(page) = told["close"].as_u64() {
                        self.close_window(page);
                    } else if let Some(page) = told["open"]["page"].as_u64()
                        && let Err(error) = self.open(page, &told["open"]["arguments"])
                    {
                        eprintln!("the page of window {page} did not open: {error}");
                    }
                }
            }
        }
    }

    fn close_window(&self, number: u64) {
        if number == MAIN {
            // Whoever closes the program afterwards gets the same answer.
            let _ = self.close();
            return;
        }
        let page = {
            let mut pages = held(&self.pages);
            let place = pages.iter().position(|(known, _)| *known == number);
            place.map(|place| pages.remove(place).1)
        };
        if let Some(page) = page {
            // One that is gone already is what this wants.
            let _ = page.close();
            held(&self.window).tell(&number.to_string());
        }
    }

    /// Lets each page save where its windows are, as the real window does before it closes. The core reads messages in their order, so its
    /// answer to a later one says that it has the save. A core that has ended does not answer, and nobody waits long for it.
    fn hear_last_words(&self) {
        let pages: Vec<Page> = held(&self.pages)
            .iter()
            .map(|(_, page)| page.clone())
            .collect();
        for page in pages {
            let _ = page.evaluate(
                "async () => {
                  window.dispatchEvent(new Event('beforeunload'));
                  await new Promise((resolve) => { setTimeout(resolve, 0); });
                  await window.electronAPI.projects.list();
                }",
                &Value::Null,
                LAST_WORDS,
            );
        }
    }

    /// Ends all of it once. Whoever comes second waits until the first is done, and gets its answer.
    fn close(&self) -> Result<(), String> {
        let mut closed = held(&self.closed);
        if let Some(ended) = &*closed {
            return ended.clone();
        }
        self.hear_last_words();
        held(&self.pages).clear();
        // A browser that has ended by itself has no pages any more.
        let _ = self.context.close();
        {
            let mut window = held(&self.window);
            window.close_input();
            window.wait_or_end(END);
        }
        let ended = stop_core(self.test_box, &self.executable, &self.environment);
        keep_logs(&self.data);
        // The thread that answers holds all of this until it hears that. One that never began has nothing to hold.
        let _ = held(&self.asks).send(Asked::End);
        *closed = Some(ended.clone());
        ended
    }
}

/// The core outlives the window, and only this command ends the one of this data folder. It says so when the core still runs.
fn stop_core(
    test_box: TestBox,
    executable: &Path,
    environment: &[(String, String)],
) -> Result<(), String> {
    let mut command = Command::new(executable);
    command.arg("stop").envs(environment.iter().cloned());
    let mut stop = Started::new(test_box, &mut command, drop)
        .map_err(|error| format!("the core was not told to stop: {error}"))?;
    stop.wait_or_end(STOP);
    match stop.code() {
        Some(0) => Ok(()),
        code => Err(format!(
            "the core may still run, because its stop ended with {code:?}:\n{}",
            stop.said()
        )),
    }
}

/// Adds what the core logged to `logs.txt` beside the results. Its folders go with the case. Each line of a log starts with its time.
fn keep_logs(data: &Path) {
    let inside = |folder: &Path| -> Vec<PathBuf> {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        entries.map(|entry| entry.path()).collect()
    };
    let projects = inside(&data.join("test-projects"));
    let mut folders: Vec<PathBuf> = projects
        .iter()
        .map(|project| project.join(".kangentic/logs"))
        .collect();
    folders.push(data.join("logs"));
    let mut lines: Vec<String> = folders
        .iter()
        .flat_map(|folder| inside(folder))
        .filter(|file| file.extension().is_some_and(|ending| ending == "log"))
        .flat_map(|file| {
            let text = std::fs::read(file).unwrap_or_default();
            let text = String::from_utf8_lossy(&text);
            text.lines()
                .filter(|line| !line.is_empty())
                .map(ToOwned::to_owned)
                .collect::<Vec<_>>()
        })
        .collect();
    lines.sort();
    let name = data.file_name().unwrap_or_default().display();
    let text = format!("== {name}\n{}\n", lines.join("\n"));
    let file = Path::new(&from_script("PORT_SPEC_OUTPUT")).join("logs.txt");
    let kept = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .and_then(|mut file| std::io::Write::write_all(&mut file, text.as_bytes()));
    if let Err(error) = kept {
        eprintln!("the logs of {name} are not kept: {error}");
    }
}
