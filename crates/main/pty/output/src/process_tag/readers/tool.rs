//! Runs a small program of the system, and gives up on it after a while.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::process_tag::scan::{ToolFailureCause, ToolRunner};

/// How often a program that closed its output is asked whether it ended.
const EXIT_CHECK: Duration = Duration::from_millis(5);

/// Starts the programs on this computer.
#[derive(Debug, Clone, Default)]
pub struct SystemTools {
    environment: Vec<(String, String)>,
}

impl SystemTools {
    /// `environment` is all a program gets. The app's own holds a name that would connect a child to the
    /// app's crash handler, so the caller takes that out first (`childProcessEnv` in the original).
    #[must_use]
    pub const fn new(environment: Vec<(String, String)>) -> Self {
        Self { environment }
    }
}

impl ToolRunner for SystemTools {
    fn run(
        &self,
        program: &str,
        arguments: &[&str],
        timeout_ms: u64,
    ) -> Result<String, ToolFailureCause> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let mut child = Command::new(program)
            .args(arguments)
            .env_clear()
            .envs(self.environment.iter().cloned())
            // Its messages come in English.
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| ToolFailureCause::SpawnError)?;
        let result = output_by(&mut child, deadline);
        if result == Err(ToolFailureCause::Timeout) {
            // It may have ended just now, which is as good.
            child.kill().ok();
            child.wait().ok();
        }
        result
    }
}

/// Everything the program prints, once it has ended.
fn output_by(child: &mut Child, deadline: Instant) -> Result<String, ToolFailureCause> {
    let left = |now: Instant| deadline.saturating_duration_since(now);
    let output = read_to_end(child)
        .recv_timeout(left(Instant::now()))
        .map_err(|_| ToolFailureCause::Timeout)?;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(output),
            Ok(Some(status)) if status.code().is_some() => return Err(ToolFailureCause::ExitCode),
            // Only a program that something else ended has no exit code.
            Ok(Some(_)) => return Err(ToolFailureCause::Signal),
            Ok(None) if left(Instant::now()).is_zero() => return Err(ToolFailureCause::Timeout),
            Ok(None) => thread::sleep(EXIT_CHECK),
            Err(_) => return Err(ToolFailureCause::SpawnError),
        }
    }
}

/// Reads on a thread of its own, because a read has no time limit.
fn read_to_end(child: &mut Child) -> Receiver<String> {
    let (sender, output) = channel();
    let stdout = child.stdout.take();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut stdout) = stdout {
            // What came before a failed read is still an answer, as in the original.
            stdout.read_to_end(&mut bytes).ok();
        }
        // Nobody waits for it any more after the time limit.
        sender
            .send(String::from_utf8_lossy(&bytes).into_owned())
            .ok();
    });
    output
}
