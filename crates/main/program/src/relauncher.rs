//! The start of this program by the Electron app that it has just replaced.
//!
//! On Linux an update runs while the old app is open. That app then starts the file at its own path once more, as a helper
//! that waits for its end and opens the app again. By then this program is that file. The old app waits for one byte of
//! its helper, and without it hangs for ever with nothing on the screen.

use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::process::{CommandExt, parent_id};
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

const HELPER: &str = "--type=relauncher";
/// Between what the helper is told and the line that opens the app.
const SEPARATOR: &str = "---";
/// The pipe on which the old app waits. It is the first one after the three that each program has.
const PIPE: &str = "/proc/self/fd/3";
const LOOKS_EVERY: Duration = Duration::from_millis(50);

/// What the app was started with, when the old app asks to open it again. The name of its program is left out.
fn asked(arguments: impl IntoIterator<Item = OsString>) -> Option<Vec<OsString>> {
    let mut arguments = arguments.into_iter();
    if arguments.next()? != HELPER {
        return None;
    }
    arguments.find(|argument| argument == SEPARATOR)?;
    arguments.next()?;
    Some(arguments.collect())
}

/// Opens the app once the old one has ended, when this start asks for it.
pub fn helped() -> Option<ExitCode> {
    let arguments = asked(std::env::args_os().skip(1))?;
    // Before the byte. After it the old app may end at any moment.
    let old_app = parent_id();
    if let Err(error) = tell_that_it_waits() {
        eprintln!("kangentic-app: the old app does not hear that this one waits: {error}");
        return Some(ExitCode::FAILURE);
    }
    while parent_id() == old_app {
        std::thread::sleep(LOOKS_EVERY);
    }
    let opened = std::env::current_exe().and_then(|program| {
        Command::new(program)
            .args(arguments)
            // Those of the old app are gone, and a line for them would fail.
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
    });
    Some(match opened {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            // The old app read this, and is gone as a rule. Then nobody hears it.
            let _ = writeln!(
                std::io::stderr(),
                "kangentic-app: the app does not open again: {error}"
            );
            ExitCode::FAILURE
        }
    })
}

fn tell_that_it_waits() -> std::io::Result<()> {
    OpenOptions::new().write(true).open(PIPE)?.write_all(&[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked_by(line: &str) -> Option<Vec<OsString>> {
        asked(line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn knows_the_call_of_the_old_app() {
        let words = |line: &str| Some(line.split_whitespace().map(OsString::from).collect());
        let call = "--type=relauncher --no-sandbox --- /opt/App/app";
        assert_eq!(asked_by(call), words(""));
        let call = "--type=relauncher --no-sandbox --- /opt/App/app --cwd=/a --- b";
        assert_eq!(asked_by(call), words("--cwd=/a --- b"));
    }

    #[test]
    fn leaves_every_other_start_alone() {
        for line in [
            "",
            "--unfocused",
            "--type=renderer --- /opt/App/app",
            "--cwd=/a --type=relauncher --- /opt/App/app",
            "--type=relauncher --no-sandbox",
            "--type=relauncher ---",
        ] {
            assert_eq!(asked_by(line), None, "{line}");
        }
    }
}
