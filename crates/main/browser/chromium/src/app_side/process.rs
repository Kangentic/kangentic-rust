//! Starts the helper program and carries the messages to it and from it.

use std::ffi::OsStr;
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;

use kangentic_browser_pane::PaneError;

use super::desk::{Helper, Launcher, Said, lock};
use crate::WITHOUT_GRAPHICS_CARD;
use crate::link::{self, ToApp, ToHelper};

/// The helper program.
pub(super) struct Program {
    pub(super) path: PathBuf,
    pub(super) without_graphics_card: bool,
}

/// Names the program that shuts the pages in on Linux, in place of the one beside Chromium.
const SANDBOX_HELPER: &str = "CHROME_DEVEL_SANDBOX";

/// The Electron app sets it for a version in the home folder, and that one hands it down when it opens this app in its place.
/// The program it names went with the Electron app's package, and without it Chromium starts nothing.
fn names_what_is_gone(helper: Option<&OsStr>) -> bool {
    helper.is_some_and(|helper| !Path::new(helper).is_file())
}

type Messages = Sender<(ToHelper, Vec<u8>)>;

struct Running {
    process: u32,
    /// Gone with this, or when the helper is not understood any more. That ends the thread that writes and closes
    /// the helper's input, and the helper ends when its input does.
    to_helper: Arc<Mutex<Option<Messages>>>,
}

impl Helper for Running {
    fn send(&mut self, message: &ToHelper, body: &[u8]) {
        if let Some(to_helper) = &*lock(&self.to_helper) {
            // A helper that ended says so itself, on the thread that reads.
            let _ = to_helper.send((message.clone(), body.to_owned()));
        }
    }

    fn process(&self) -> Option<u32> {
        Some(self.process)
    }
}

impl Launcher for Program {
    fn start(&self, said: Box<dyn Fn(Said) + Send>) -> Result<Box<dyn Helper>, PaneError> {
        let failed = |error: std::io::Error| PaneError::System {
            code: error.raw_os_error().unwrap_or_default(),
            message: format!("cannot start the browser's program: {error}"),
        };
        let mut command = Command::new(&self.path);
        if self.without_graphics_card {
            // Chromium reads the command line of its program.
            command.args(WITHOUT_GRAPHICS_CARD.map(|switch| format!("--{switch}")));
        }
        if names_what_is_gone(std::env::var_os(SANDBOX_HELPER).as_deref()) {
            command.env_remove(SANDBOX_HELPER);
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        // Nobody waits for it or hears of a failure. Without it the browser starts as it always can,
        // and says itself when its library is missing.
        #[cfg(windows)]
        drop(super::ahead::read_library(&self.path));
        let mut child = command.spawn().map_err(failed)?;
        let process = child.id();
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(failed(std::io::ErrorKind::BrokenPipe.into()));
        };
        let (sender, messages) = channel();
        let to_helper = Arc::new(Mutex::new(Some(sender)));
        // A helper that is slow to read never holds up the desk.
        thread::spawn(move || link::write_all(&mut BufWriter::new(input), messages));
        let writes = Arc::clone(&to_helper);
        thread::spawn(move || {
            let mut output = BufReader::new(output);
            while let Ok(Some((message, body))) = link::read::<ToApp>(&mut output) {
                said(Said::Message(message, body));
            }
            // It ended, or said something that is no message. Then it still runs, and has to hear that nobody listens.
            drop(output);
            lock(&writes).take();
            said(Said::Ended {
                exit_code: exit_code(&mut child),
            });
        });
        Ok(Box::new(Running { process, to_helper }))
    }
}

/// Wait until the process has ended, which it is doing: its output or its input is closed.
fn exit_code(child: &mut Child) -> Option<i32> {
    let status = child.wait().ok()?;
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        // As a shell says it, so that a crash is told from an end.
        return Some(128 + signal);
    }
    status.code()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_helper_that_went_with_the_old_app_is_not_asked_for() {
        let folder = tempfile::tempdir().unwrap();
        let helper = folder.path().join("chrome-sandbox");
        assert!(names_what_is_gone(Some(helper.as_os_str())));
        std::fs::write(&helper, "").unwrap();
        assert!(!names_what_is_gone(Some(helper.as_os_str())));
        assert!(!names_what_is_gone(None));
    }
}
