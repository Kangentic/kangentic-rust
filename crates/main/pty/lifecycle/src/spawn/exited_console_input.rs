//! `exited-console-input.ts` and `conpty-console-list.ts`: a console on Windows whose shell has ended while
//! the agent the shell started still runs.
//!
//! The rest of both files works around node-pty and has no counterpart. `guardConsoleInput` hears an error
//! node-pty would let end the process, which here is what [`ConsoleInput::write`] returns.
//! `releaseConsoleInput` closes the input node-pty keeps open, which here its owner does by dropping it.

use std::io;

use kangentic_shared_types::ExitSequenceStep;

/// The input of a pseudo console, which stays open when its shell ends.
pub trait ConsoleInput {
    /// Whether it still takes input.
    fn is_open(&self) -> bool;

    /// # Errors
    /// When the console is gone.
    fn write(&mut self, data: &str) -> io::Result<()>;
}

/// `writeToExitedConsole(pty, steps)`: asks an agent without its shell to exit.
///
/// Writes the keys up to the first pause. The steps from that pause on come back, for the caller to write in
/// their time. `None` when the console did not take the first keys, so nobody was asked.
pub fn write_to_exited_console<'a>(
    input: &mut dyn ConsoleInput,
    steps: &'a [ExitSequenceStep],
) -> Option<&'a [ExitSequenceStep]> {
    if !input.is_open() {
        return None;
    }
    for (index, step) in steps.iter().enumerate() {
        match step {
            ExitSequenceStep::Keys(keys) => input.write(keys).ok()?,
            ExitSequenceStep::Pause(_) => return Some(&steps[index..]),
        }
    }
    Some(&[])
}

/// What `skipConsoleListHelper` makes node-pty answer: the process to end when a console is closed. Only its
/// shell, and only while that runs, because the number of one that ended may be another program's by now.
#[must_use]
pub fn console_process_to_end(shell_pid: u32, shell_has_exited: bool) -> Option<u32> {
    (shell_pid > 0 && !shell_has_exited).then_some(shell_pid)
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::json;

    use super::*;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Input {
        writable: Option<bool>,
        destroyed: Option<bool>,
        fails_at: Option<usize>,
        #[serde(skip)]
        written: Vec<String>,
    }

    impl ConsoleInput for Input {
        fn is_open(&self) -> bool {
            self.writable != Some(false) && self.destroyed != Some(true)
        }

        fn write(&mut self, data: &str) -> io::Result<()> {
            if self.fails_at == Some(self.written.len()) {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            self.written.push(data.to_owned());
            Ok(())
        }
    }

    #[test]
    fn asks_an_agent_to_exit_as_the_original() {
        for case in
            kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "exited-console-input")
        {
            // A terminal with no console of its own never gets here: its owner has no input to hand over.
            let Some(mut input) = case.argument::<Option<Input>>(0) else {
                continue;
            };
            let steps: Vec<ExitSequenceStep> = case.argument(1);
            let rest = write_to_exited_console(&mut input, &steps);
            // The original starts no timer for a pause with nothing after it.
            let rest_with_keys = rest.filter(|rest| rest.len() > 1).unwrap_or_default();
            let later: Vec<_> = rest_with_keys
                .iter()
                .map(|step| match step {
                    ExitSequenceStep::Keys(keys) => json!(keys),
                    ExitSequenceStep::Pause(pause) => json!(pause.delay_ms),
                })
                .collect();
            case.assert_returns(&json!({
                "asked": rest.is_some(),
                "atOnce": input.written,
                "later": later,
            }));
        }
    }

    /// The cases of `conpty-console-list.test.ts`.
    #[test]
    fn ends_the_shell_only_while_it_runs() {
        assert_eq!(console_process_to_end(4242, false), Some(4242));
        assert_eq!(console_process_to_end(4242, true), None);
        assert_eq!(console_process_to_end(0, false), None);
    }
}
