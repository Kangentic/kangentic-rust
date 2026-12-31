//! 0.74.0 as its own tests start it: Electron on the build in `.vite/build`, with its browser and its main process open to a driver.
use std::cell::RefCell;
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use kangentic_browser_page::{Browser, Page};
use kangentic_run_guard::TestBox;
use serde_json::{Value, json};

use super::inspector::Inspector;
use super::started::Started;
use super::{END, LOAD, Setup};
use crate::steps::{left, root};

/// What the main process may take for one answer.
const ANSWER: Duration = Duration::from_secs(5);

pub struct Original {
    started: RefCell<Started>,
    browser: Browser,
    /// The process does not end while somebody holds this.
    inspector: RefCell<Option<Inspector>>,
}

/// The address in the line that begins so.
fn address(lines: &Receiver<String>, start: &str) -> Option<String> {
    let end = Instant::now() + left();
    loop {
        let line = lines
            .recv_timeout(end.saturating_duration_since(Instant::now()))
            .ok()?;
        if let Some(address) = line.strip_prefix(start) {
            return Some(address.to_owned());
        }
    }
}

impl Original {
    pub fn start(test_box: TestBox, setup: &Setup) -> Result<Self, String> {
        let mut command = Command::new(&setup.executable);
        command
            .args(["--inspect=0", "--remote-debugging-port=0"])
            .arg(root().join(".vite/build/index.js"));
        if let Some(folder) = &setup.folder {
            command.arg(format!("--cwd={}", folder.display()));
        }
        command
            // The container has no sandbox for Chromium.
            .arg("--no-sandbox")
            .current_dir(root())
            .envs(setup.environment.iter().cloned())
            .env_remove("NODE_OPTIONS")
            .env_remove("ELECTRON_RUN_AS_NODE");
        let (tell, lines) = channel();
        // Nobody listens any more once both addresses are there.
        let started = Started::new(test_box, &mut command, move |line| drop(tell.send(line)))?;
        let silent = |what: &str| format!("it never said where {what} is:\n{}", started.said());
        let inspector =
            address(&lines, "Debugger listening on ").ok_or_else(|| silent("its main process"))?;
        let inspector = Inspector::connect(&inspector, ANSWER)?;
        let browser =
            address(&lines, "DevTools listening on ").ok_or_else(|| silent("its browser"))?;
        let browser = Browser::connect(&browser, left()).map_err(|error| error.to_string())?;
        Ok(Self {
            started: RefCell::new(started),
            browser,
            inspector: RefCell::new(Some(inspector)),
        })
    }

    pub fn browser(&self) -> &Browser {
        &self.browser
    }

    pub fn process(&self) -> u32 {
        self.started.borrow().id()
    }

    /// The last of what it printed.
    pub fn said(&self) -> String {
        self.started.borrow().said()
    }

    /// Its open pages, in the order its windows were made.
    pub fn pages(&self) -> Result<Vec<Page>, String> {
        let mut pages = self
            .browser
            .pages(LOAD)
            .map_err(|error| error.to_string())?;
        if pages.len() > 1 {
            let ids: Vec<String> = pages.iter().map(Page::id).collect();
            let order = self.evaluate(
                "({ BrowserWindow, webContents }, ids) => ids.map((id) => {
                  const contents = webContents.fromDevToolsTargetId(id);
                  return (contents && BrowserWindow.fromWebContents(contents)?.id) ?? null;
                })",
                &json!(ids),
            )?;
            let place = |page: &Page| {
                let at = ids
                    .iter()
                    .position(|id| *id == page.id())
                    .unwrap_or_default();
                order[at].as_u64().unwrap_or(u64::MAX)
            };
            pages.sort_by_key(place);
        }
        Ok(pages)
    }

    /// Runs a function in the main process. It gets the module of Electron and this value.
    pub fn evaluate(&self, function: &str, argument: &Value) -> Result<Value, String> {
        self.inspector
            .borrow_mut()
            .as_mut()
            .ok_or("the program has ended")?
            .evaluate(function, argument, ANSWER)
    }

    /// As large as the page of the port.
    pub fn make_large(&self) -> Result<Value, String> {
        self.evaluate(
            "({ BrowserWindow }) => {
              const [window] = BrowserWindow.getAllWindows();
              window.setSize(1920, 1080);
              window.setPosition(-2000, -2000);
            }",
            &Value::Null,
        )
    }

    /// Whether it has ended by itself. From the first question on its main process answers no more.
    pub fn has_ended(&self) -> bool {
        self.inspector.take();
        self.started.borrow_mut().has_ended()
    }

    pub fn close(&self) {
        // One that has ended already does not answer, and neither does one that ends at once.
        let _ = self.evaluate("({ app }) => app.quit()", &Value::Null);
        self.inspector.take();
        self.started.borrow_mut().wait_or_end(END);
        // The browser went with the program. This only ends the threads that listened to it.
        let _ = self.browser.close();
    }
}
