//! Starts programs away from the thread that asks for them.
//!
//! On Windows a start holds its thread, for 17 to 71 ms and for far longer beside other starts. The core answers every
//! message on one thread. The original starts nothing on that one either: its terminal host does it
//! (`.claude/rules/main-starts-no-process.md`). Where agents start, there is that host. Elsewhere this stands in for it.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_agent_common::process::{
    Child, ChildHandle, ExitStatus, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use tokio::sync::mpsc;

/// Hands each start to a thread for work that blocks, what is checked before it included.
pub struct Elsewhere(pub Arc<dyn Processes>);

impl Processes for Elsewhere {
    /// Has to be called inside a tokio runtime.
    fn spawn(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child {
        let (events, receiver) = mpsc::unbounded_channel();
        let handle = Arc::new(StartsSoon::default());
        let (processes, command) = (Arc::clone(&self.0), command.to_owned());
        let (args, options) = (args.to_vec(), options.clone());
        // Asked for now, and not by the task below, which waits until this thread is free.
        let start = tokio::task::spawn_blocking(move || processes.spawn(&command, &args, &options));
        let started = Arc::clone(&handle);
        tokio::spawn(async move {
            // Fails only when the start panicked or the core ends. Its caller sees the events end then.
            let Ok(mut child) = start.await else {
                return;
            };
            started.has_started(child.handle);
            while let Some(event) = child.events.recv().await {
                if events.send(event).is_err() {
                    // Nobody listens any more. Its output is read all the same.
                    return;
                }
            }
        });
        Child {
            handle,
            events: receiver,
        }
    }

    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        self.0.signal(target, signal)
    }

    fn end_tree(&self, pid: u32) -> Child {
        self.0.end_tree(pid)
    }
}

/// What a child was asked before it was there.
#[derive(Default)]
struct Asked {
    input: Vec<Vec<u8>>,
    is_input_over: bool,
    ended_by: Option<Signal>,
}

enum State {
    Waits(Asked),
    Started(Arc<dyn ChildHandle>),
}

/// A child that may not have started yet. It has no number until then.
struct StartsSoon(Mutex<State>);

impl Default for StartsSoon {
    fn default() -> Self {
        Self(Mutex::new(State::Waits(Asked::default())))
    }
}

impl StartsSoon {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Hands on what was asked meanwhile, before anything that is asked from now on.
    fn has_started(&self, child: Arc<dyn ChildHandle>) {
        let mut state = self.state();
        if let State::Waits(asked) = &*state {
            for chunk in &asked.input {
                child.write_stdin(chunk);
            }
            if asked.is_input_over {
                child.end_stdin();
            }
            if let Some(signal) = asked.ended_by {
                child.kill(signal);
            }
        }
        *state = State::Started(child);
    }
}

impl ChildHandle for StartsSoon {
    fn pid(&self) -> Option<u32> {
        match &*self.state() {
            State::Waits(_) => None,
            State::Started(child) => child.pid(),
        }
    }

    fn exit_status(&self) -> ExitStatus {
        match &*self.state() {
            State::Waits(_) => ExitStatus::default(),
            State::Started(child) => child.exit_status(),
        }
    }

    fn write_stdin(&self, chunk: &[u8]) {
        match &mut *self.state() {
            State::Waits(asked) if asked.is_input_over => {}
            State::Waits(asked) => asked.input.push(chunk.to_vec()),
            State::Started(child) => child.write_stdin(chunk),
        }
    }

    fn end_stdin(&self) {
        match &mut *self.state() {
            State::Waits(asked) => asked.is_input_over = true,
            State::Started(child) => child.end_stdin(),
        }
    }

    fn kill(&self, signal: Signal) -> bool {
        match &mut *self.state() {
            State::Waits(asked) => asked.ended_by.replace(signal).is_none(),
            State::Started(child) => child.kill(signal),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_agent_common::process::ChildEvent;
    use std::sync::mpsc as wait;
    use std::thread::{self, ThreadId};
    use std::time::Duration;

    /// Notes what reaches it.
    #[derive(Default)]
    struct Noted(Mutex<Vec<String>>);

    impl Noted {
        fn note(&self, what: String) {
            self.0.lock().unwrap().push(what);
        }
    }

    impl ChildHandle for Noted {
        fn pid(&self) -> Option<u32> {
            Some(4)
        }

        fn exit_status(&self) -> ExitStatus {
            ExitStatus::default()
        }

        fn write_stdin(&self, chunk: &[u8]) {
            self.note(String::from_utf8(chunk.to_vec()).unwrap());
        }

        fn end_stdin(&self) {
            self.note("end".to_owned());
        }

        fn kill(&self, signal: Signal) -> bool {
            self.note(signal.to_string());
            true
        }
    }

    /// A start that takes until it is let go.
    struct Slow {
        child: Arc<Noted>,
        go: Mutex<wait::Receiver<()>>,
        started_on: Mutex<Option<ThreadId>>,
    }

    impl Processes for Slow {
        fn spawn(&self, command: &str, args: &[String], _options: &SpawnOptions) -> Child {
            self.go
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(20))
                .expect("the caller was held until the program had started");
            *self.started_on.lock().unwrap() = Some(thread::current().id());
            self.child.note(format!("{command} {}", args.join(" ")));
            let (events, receiver) = mpsc::unbounded_channel();
            for event in [
                ChildEvent::Spawned,
                ChildEvent::Close(ExitStatus::default()),
            ] {
                events.send(event).unwrap();
            }
            Child {
                handle: self.child.clone(),
                events: receiver,
            }
        }

        fn signal(
            &self,
            _target: SignalTarget,
            _signal: Option<Signal>,
        ) -> Result<(), SignalError> {
            Err(SignalError::NoSuchProcess)
        }
    }

    // runs-here: what would start or stop a program is a fake that only notes it.
    #[tokio::test]
    async fn a_slow_start_holds_nobody_and_hears_what_was_asked_meanwhile() {
        let (go, waits) = wait::channel();
        let slow = Arc::new(Slow {
            child: Arc::default(),
            go: Mutex::new(waits),
            started_on: Mutex::default(),
        });
        let mut child =
            Elsewhere(slow.clone()).spawn("git", &["status".to_owned()], &SpawnOptions::default());
        assert_eq!(child.handle.pid(), None);
        assert_eq!(child.handle.exit_status(), ExitStatus::default());
        child.handle.write_stdin(b"one");
        child.handle.write_stdin(b"two");
        child.handle.end_stdin();
        child.handle.write_stdin(b"too late");
        assert!(child.handle.kill(Signal::Terminate));
        assert!(!child.handle.kill(Signal::Terminate));

        go.send(()).unwrap();
        assert_eq!(child.events.recv().await, Some(ChildEvent::Spawned));
        assert_eq!(child.handle.pid(), Some(4));
        assert_eq!(
            child.events.recv().await,
            Some(ChildEvent::Close(ExitStatus::default()))
        );
        assert_eq!(child.events.recv().await, None);
        let noted = slow.child.0.lock().unwrap().clone();
        assert_eq!(noted, ["git status", "one", "two", "end", "SIGTERM"]);
        let started_on = *slow.started_on.lock().unwrap();
        assert_ne!(started_on, Some(thread::current().id()));
    }
}
