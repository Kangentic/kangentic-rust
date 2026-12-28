//! `src/main/pty/shutdown/exit-sequence.ts`, for terminals that are written to from any thread.

use std::time::Duration;

use kangentic_shared_types::ExitSequenceStep;
use tokio::runtime::Handle;
use tokio::time::sleep;

/// Types one text.
pub type Write = Box<dyn Fn(&str) + Send + Sync>;

/// `writeExitSteps(write, steps)`: the keys up to the first pause now, and the others on timers. Keys for a terminal
/// that is gone reach nothing.
pub fn write_exit_steps(runtime: &Handle, write: Write, steps: Vec<ExitSequenceStep>) {
    let mut steps = steps.into_iter();
    while let Some(step) = steps.next() {
        let pause = match step {
            ExitSequenceStep::Keys(keys) => {
                write(&keys);
                continue;
            }
            ExitSequenceStep::Pause(pause) => pause,
        };
        if steps.len() > 0 {
            let pause =
                Duration::try_from_secs_f64(pause.delay_ms.get() / 1000.0).unwrap_or_default();
            let later = runtime.clone();
            runtime.spawn(async move {
                sleep(pause).await;
                write_exit_steps(&later, write, steps.collect());
            });
        }
        return;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use kangentic_shared_types::{ExitSequencePause, Number};
    use tokio::time::Instant;

    use super::*;

    fn keys(text: &str) -> ExitSequenceStep {
        ExitSequenceStep::Keys(text.to_owned())
    }

    fn pause(milliseconds: f64) -> ExitSequenceStep {
        ExitSequenceStep::Pause(ExitSequencePause {
            delay_ms: Number::new(milliseconds),
        })
    }

    /// The case of the original's `exit-sequence.test.ts`.
    #[tokio::test(start_paused = true)]
    async fn the_keys_after_a_pause_wait_for_it() {
        let started = Instant::now();
        let typed = Arc::<Mutex<Vec<(String, u128)>>>::default();
        let kept = Arc::clone(&typed);
        let write = move |text: &str| {
            let at = started.elapsed().as_millis();
            kept.lock().unwrap().push((text.to_owned(), at));
        };
        let steps = vec![
            keys("\u{1b}"),
            keys("\u{3}"),
            pause(300.0),
            keys("/exit"),
            pause(50.0),
            keys("\r"),
            pause(9.0),
        ];
        write_exit_steps(&Handle::current(), Box::new(write), steps);
        assert_eq!(
            typed.lock().unwrap().len(),
            2,
            "the first ones are typed in the call"
        );
        sleep(Duration::from_secs(1)).await;
        let typed = typed.lock().unwrap();
        let told: Vec<_> = typed
            .iter()
            .map(|(text, at)| (text.as_str(), *at))
            .collect();
        assert_eq!(
            told,
            [("\u{1b}", 0), ("\u{3}", 0), ("/exit", 300), ("\r", 350)]
        );
    }
}
