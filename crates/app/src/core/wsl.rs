//! What the core asks a WSL distro on this computer, through `wsl.exe`. Outside the test container
//! `programs.rs` refuses that program, in a preview `preview_programs.rs` does, and an agent in a distro counts as not found.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use kangentic_agent_common::agent::cli_target::{WslShellSpec, WslTags};
use kangentic_agent_common::agent::wsl_distro::WslExec;
use kangentic_agent_common::shared::child_env::{Environment, child_process_env};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::ExecOptions;
use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_pty_lifecycle::main_thread::MainThread;
use kangentic_pty_lifecycle::readers::wsl_hook_inbox::{
    WslHookInbox, WslHookInboxOptions, WslHooks,
};
use kangentic_pty_output::process_tag::tag::{list_in_wslenv, parse_wsl_shell_spec};
use kangentic_pty_output::process_tag::wsl::{WSL_ENVIRONMENT, WSL_PROGRAM, parse_default_distro};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

const MOST_OUTPUT: usize = 4 * 1024 * 1024;

/// How a program in WSL is named and given its variables.
pub struct SystemWslTags;

impl WslTags for SystemWslTags {
    fn list_in_wsl_env(
        &self,
        mut environment: Environment,
        names: &[String],
        inherited_wsl_env: Option<&str>,
    ) -> Environment {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        list_in_wslenv(&mut environment, &names, inherited_wsl_env, "u");
        environment
    }

    fn parse_wsl_shell_spec(&self, shell: &str) -> Option<WslShellSpec> {
        parse_wsl_shell_spec(shell).map(|spec| WslShellSpec {
            distro: spec.distro,
        })
    }

    fn parse_default_distro(&self, output: &str) -> Option<String> {
        parse_default_distro(output)
    }
}

/// `defaultWslExec` of `src/main/agent/shared/wsl-distro.ts`
pub fn run_wsl(off_main: Arc<OffMain>) -> WslExec {
    Arc::new(move |arguments, timeout| {
        let off_main = Arc::clone(&off_main);
        Box::pin(async move {
            let (name, value) = WSL_ENVIRONMENT;
            let options = ExecOptions {
                env: Some(child_process_env([(name, Some(value))])),
                timeout: Some(timeout),
                windows_hide: true,
                max_buffer: Some(MOST_OUTPUT),
                ..ExecOptions::default()
            };
            off_main
                .exec_file_async(WSL_PROGRAM, &arguments, options)
                .await
        })
    })
}

/// The variable that names what Windows hands to a program inside WSL, as this program got it.
pub fn inherited_wslenv() -> Option<String> {
    std::env::var("WSLENV").ok()
}

/// A run in a distro whose tool calls have to be answered, or whose answer is no longer needed.
enum Note {
    Start {
        run: u64,
        directory: String,
        events_path: String,
    },
    End(u64),
}

/// The inboxes of the short runs in a distro: a title, a summary, an answer. A run is no session, so no
/// session's reader watches its folder. A copy is the same one.
#[derive(Clone, Default)]
pub struct RunRelays {
    notes: Arc<OnceLock<UnboundedSender<Note>>>,
    runs: Arc<AtomicU64>,
}

/// Ends its inbox when it is dropped, on whichever thread that is.
struct Relaying {
    run: u64,
    notes: UnboundedSender<Note>,
}

impl Drop for Relaying {
    fn drop(&mut self) {
        // A desk that is gone has no inbox left.
        let _ = self.notes.send(Note::End(self.run));
    }
}

impl RunRelays {
    /// Takes the runs in from now on. Has to be called on the desk's thread, inside its `LocalSet`.
    pub fn open(&self, main: &MainThread, hooks: WslHooks, reporter: Arc<ChokepointReporter>) {
        let of_the_inboxes = main.clone();
        let start = move |directory: String, events_path: String| {
            let options = WslHookInboxOptions {
                session_directory: directory,
                events_output_path: events_path,
                on_appended: Box::new(|| {}),
            };
            let inbox = WslHookInbox::new(
                of_the_inboxes.clone(),
                hooks.clone(),
                Arc::clone(&reporter),
                options,
            );
            inbox.start();
            Open(inbox)
        };
        let (notes, heard) = unbounded_channel();
        if self.notes.set(notes).is_ok() {
            main.spawn(keep_inboxes(heard, start));
        }
    }

    /// Starts the inbox of the run in `directory`. Dropping the answer ends it.
    pub fn start(&self, directory: &str, events_path: &str) -> Box<dyn Send> {
        let Some(notes) = self.notes.get() else {
            return Box::new(());
        };
        let run = self.runs.fetch_add(1, Ordering::Relaxed);
        let (directory, events_path) = (directory.to_owned(), events_path.to_owned());
        // A desk that is gone answers nobody.
        let _ = notes.send(Note::Start {
            run,
            directory,
            events_path,
        });
        Box::new(Relaying {
            run,
            notes: notes.clone(),
        })
    }
}

/// An inbox that is watched.
struct Open(Rc<WslHookInbox>);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.close();
    }
}

async fn keep_inboxes<Inbox>(
    mut heard: UnboundedReceiver<Note>,
    start: impl Fn(String, String) -> Inbox,
) {
    let open = RefCell::new(HashMap::new());
    while let Some(note) = heard.recv().await {
        match note {
            Note::Start {
                run,
                directory,
                events_path,
            } => drop(open.borrow_mut().insert(run, start(directory, events_path))),
            Note::End(run) => drop(open.borrow_mut().remove(&run)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    struct Watched(String, Arc<Mutex<Vec<String>>>);

    impl Drop for Watched {
        fn drop(&mut self) {
            self.1.lock().unwrap().push(format!("closed {}", self.0));
        }
    }

    #[tokio::test]
    async fn a_run_is_relayed_until_its_answer_is_dropped() {
        let relays = RunRelays::default();
        drop(relays.start("before", "before/events.jsonl"));

        let (notes, heard) = unbounded_channel();
        relays.notes.set(notes).unwrap();
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let first = relays.start("one", "one/events.jsonl");
        let second = relays.start("two", "two/events.jsonl");
        std::thread::spawn(move || drop(first)).join().unwrap();
        drop(relays);
        drop(second);

        let log = Arc::clone(&seen);
        keep_inboxes(heard, move |directory, events_path| {
            log.lock()
                .unwrap()
                .push(format!("{directory} into {events_path}"));
            Watched(directory, Arc::clone(&log))
        })
        .await;
        let expected = [
            "one into one/events.jsonl",
            "two into two/events.jsonl",
            "closed one",
            "closed two",
        ];
        assert_eq!(*seen.lock().unwrap(), expected);
    }

    #[test]
    fn a_variable_for_a_distro_is_listed_beside_the_inherited_ones() {
        let named = [("TOKEN".to_owned(), "secret".to_owned())].into();
        let listed = SystemWslTags.list_in_wsl_env(named, &["TOKEN".to_owned()], Some("HOME/p"));
        assert_eq!(
            listed.get("WSLENV").map(String::as_str),
            Some("HOME/p:TOKEN/u")
        );
        let spec = SystemWslTags.parse_wsl_shell_spec("wsl.exe -d Ubuntu");
        assert_eq!(spec.and_then(|spec| spec.distro).as_deref(), Some("Ubuntu"));
    }
}
