//! What the session manager asks of hosts: the files of a session on one, and what to do when a host refuses a start.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_ipc_session_handlers::app_thread::app_thread;
use kangentic_pty_host::protocol;
use kangentic_pty_lifecycle::remote_sessions::{
    LetGoTerminal, LiveRefusalInput, LiveRefusals, RemoteRegistration, RemoteSessions,
    SiblingHostRemoval,
};
use kangentic_pty_lifecycle::spawn::start_error::{LiveRefusal, StartError};
use kangentic_pty_session_access::sessions::SessionsAfar;
use kangentic_pty_sessions::events::{RemoteFileChunk, RemoteHookFile};
use kangentic_pty_sessions::manager::{HearSessionId, RemoteRelay};
use kangentic_remote_hosts::sessions::live_spawn_refusal::{
    LIVE_REFUSAL_POLL, LIVE_REFUSAL_WAIT, LetGoTerminals, LiveRefusalHost, settle_live_refusal,
    sibling_host_removal,
};
use kangentic_remote_hosts::sessions::remote_session_relay::{
    FileChunkEvent, HookFileEvent, HookFolder, RemoteSessionRegistration, RemoteSessionRelay,
    TranscriptRequest, remote_transcript_source,
};
use tokio::runtime::Handle;

use kangentic_agent_core::transcripts::on_hosts::HostTranscripts;

pub struct SessionRelay {
    pub relay: RemoteSessionRelay,
    pub transcripts: Arc<HostTranscripts>,
    /// The relay goes on by itself, on threads other than the sessions'.
    pub runtime: Handle,
    /// Who hears of a conversation. The relay tells it from its own threads.
    pub heard: RefCell<Vec<Rc<HearSessionId>>>,
}

impl SessionRelay {
    fn registration(&self, given: RemoteRegistration) -> RemoteSessionRegistration {
        let request = TranscriptRequest {
            cwd: given.transcripts.cwd,
            cli_target: given.transcripts.cli_target,
            session_directory: given.local_session_directory.clone(),
        };
        let agent = given.transcripts.agent_name;
        let parser = agent.and_then(|name| self.transcripts.get(&name).cloned());
        let source = remote_transcript_source(parser, request);
        let known = given.agent_session_id.as_deref();
        RemoteSessionRegistration {
            transcript_files: known.map(|id| (source.files)(id)).unwrap_or_default(),
            host_id: given.host_id,
            session_id: given.session_id,
            place: given.place,
            local_session_directory: given.local_session_directory,
            status_output_path: given.status_output_path,
            extra_files: given.extra_files,
            launcher: given.launcher,
            agent_session_id: given.agent_session_id,
            transcripts: Some(source),
            resume_seed: given.resume_seed,
            reattach: given.reattach,
        }
    }
}

impl RemoteSessions for SessionRelay {
    fn register(
        &self,
        registration: RemoteRegistration,
    ) -> LocalBoxFuture<'static, Result<(), StartError>> {
        let _inside = self.runtime.enter();
        let registering = self.relay.register(self.registration(registration));
        Box::pin(async move {
            registering
                .await
                .map_err(|error| StartError::from(*error.error))
        })
    }

    fn release(&self, session_id: &str) {
        let _inside = self.runtime.enter();
        // It goes on when nobody waits for it.
        drop(self.relay.release(session_id));
    }
}

impl RemoteRelay for SessionRelay {
    fn on_session_id_found(&self, listener: HearSessionId) {
        let (app, jobs) = app_thread::<HearSessionId>();
        let listener = Rc::new(listener);
        tokio::task::spawn_local(jobs.serve(&listener));
        self.heard.borrow_mut().push(listener);
        self.relay
            .on_session_id_found(Arc::new(move |session, conversation| {
                let (session, conversation) = (session.to_owned(), conversation.to_owned());
                app.tell(move |listener| listener(&session, &conversation));
            }));
    }

    fn set_agent_session_id(&self, session_id: &str, agent_session_id: &str) {
        let _inside = self.runtime.enter();
        self.relay
            .set_agent_session_id(session_id, agent_session_id);
    }

    fn transcript_settled(&self, session_id: &str) -> Option<LocalBoxFuture<'static, ()>> {
        let _inside = self.runtime.enter();
        Some(self.relay.transcript_settled(session_id)?.boxed_local())
    }

    // Both write on this thread, as the original does. The answer to a release comes through here too, so what the host
    // sent before it is written by then.
    fn deliver(&self, file: &RemoteHookFile) {
        let _inside = self.runtime.enter();
        self.relay.deliver(HookFileEvent {
            session_id: file.session_id.clone(),
            folder: match file.folder {
                protocol::HookFolder::Inbox => HookFolder::Inbox,
                protocol::HookFolder::Requests => HookFolder::Requests,
                protocol::HookFolder::Status => HookFolder::Status,
            },
            name: file.name.clone(),
            content: file.content.clone(),
            claim: file.claim.unwrap_or_default(),
        });
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "the size of a file, far below 2^53"
    )]
    fn deliver_chunk(&self, chunk: &RemoteFileChunk) {
        let _inside = self.runtime.enter();
        self.relay.deliver_chunk(&FileChunkEvent {
            session_id: chunk.session_id.clone(),
            key: chunk.key.clone(),
            offset: chunk.offset as f64,
            reset: chunk.reset,
            size: Some(chunk.size as f64),
            data: chunk.data.clone(),
        });
    }
}

/// Asks the session manager, from the threads of the hosts. Once the app is gone it has let go of nothing.
pub struct LetGoAfar(pub SessionsAfar);

impl LetGoTerminals for LetGoAfar {
    fn let_go(&self, host_id: &str) -> IndexMap<String, LetGoTerminal> {
        let host_id = host_id.to_owned();
        let terminals = self
            .0
            .ask(move |manager| manager.let_go_remote_terminals(&host_id));
        terminals.unwrap_or_default()
    }

    fn kill(&self, host_id: &str, session_id: &str) {
        let (host_id, session_id) = (host_id.to_owned(), session_id.to_owned());
        self.0
            .ask(move |manager| manager.kill_let_go_remote_terminal(&host_id, &session_id));
    }

    fn settle_gone(&self, host_id: &str, session_id: &str, exit_code: Option<i64>) {
        let (host_id, session_id) = (host_id.to_owned(), session_id.to_owned());
        self.0.ask(move |manager| {
            manager.settle_gone_remote_terminal(&host_id, &session_id, exit_code);
        });
    }
}

/// `setLiveSpawnRefusalSettler`
pub struct SettleRefusals(pub Arc<dyn LiveRefusalHost>);

impl LiveRefusals for SettleRefusals {
    fn settle(&self, input: LiveRefusalInput) -> LocalBoxFuture<'static, LiveRefusal> {
        let host = Arc::clone(&self.0);
        Box::pin(async move {
            settle_live_refusal(&*host, &input, LIVE_REFUSAL_WAIT, LIVE_REFUSAL_POLL).await
        })
    }

    fn sibling_host_removal(
        &self,
        sibling_id: &str,
        held_here: &[String],
        live_session_ids: Option<&[String]>,
    ) -> SiblingHostRemoval {
        sibling_host_removal(sibling_id, held_here, live_session_ids)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Mutex;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::agent::cli::cli_target::{SshCliPlace, SshRoot};
    use kangentic_agent_common::files::SystemFiles;
    use kangentic_pty_lifecycle::remote_sessions::TranscriptRequest as GivenTranscripts;
    use kangentic_remote_hosts::error::Result;
    use kangentic_remote_hosts::hosting::remote_host_service::WatchFilesAnswer;
    use kangentic_remote_hosts::report::{ReportSource, Reporter};
    use kangentic_remote_hosts::sessions::remote_session_relay::{
        RemoteSessionFiles, RemoteSessionRelayDeps, TranscriptParser,
    };
    use kangentic_remote_link::Later;
    use kangentic_remote_link::protocol::messages::{
        HostCommandRequest, HostCommandResult, HostFileSearch, HostFileWrite, HostWriteResult,
        RemoveFilesResult, WatchedFile,
    };
    use kangentic_shared_types::RemoteTranscriptFile;
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::*;

    /// A host that writes down what is sent and followed, and does it.
    #[derive(Clone, Default)]
    struct FakeHost(Arc<Mutex<Vec<Value>>>);

    impl FakeHost {
        fn note<T: Send + 'static>(&self, asked: Value, answer: T) -> Later<Result<T>> {
            self.0.lock().unwrap().push(asked);
            Box::pin(std::future::ready(Ok(answer)))
        }
    }

    impl RemoteSessionFiles for FakeHost {
        fn write_files(
            &self,
            host_id: &str,
            files: Vec<HostFileWrite>,
            _: Option<Vec<String>>,
        ) -> Later<Result<HostWriteResult>> {
            let paths: Vec<_> = files.iter().map(|file| file.path.clone()).collect();
            let answer = HostWriteResult {
                written: files.len() as u64,
                conflicts: None,
            };
            self.note(json!(["write", host_id, paths]), answer)
        }

        fn write_file_raw(&self, _: &str, _: &str, _: String, _: u32) -> Later<Result<()>> {
            unreachable!("this start has no launcher")
        }

        fn watch_hooks(
            &self,
            host_id: &str,
            session_id: &str,
            directory: &str,
            status_file: &str,
        ) -> Later<Result<()>> {
            let asked = json!(["hooks", host_id, session_id, directory, status_file]);
            self.note(asked, ())
        }

        fn unwatch_hooks(&self, _: &str, _: &str) -> Later<Result<()>> {
            unreachable!("nothing ends here")
        }

        fn watch_files(
            &self,
            _: &str,
            session_id: &str,
            files: Vec<WatchedFile>,
            _: Vec<HostFileSearch>,
        ) -> Later<Result<WatchFilesAnswer>> {
            let answer = WatchFilesAnswer {
                watching: true,
                sizes: None,
                searching: None,
                restarts: None,
            };
            self.note(json!(["files", session_id, files]), answer)
        }

        fn unwatch_files(&self, _: &str, _: &str) -> Later<Result<()>> {
            unreachable!("nothing ends here")
        }

        fn remove_files(
            &self,
            _: &str,
            _: Vec<String>,
            _: Option<IndexMap<String, String>>,
        ) -> Later<Result<RemoveFilesResult>> {
            unreachable!("nothing is claimed here")
        }

        fn remove_empty_directories(&self, _: &str, _: Vec<String>) -> Later<Result<()>> {
            unreachable!("nothing ends here")
        }

        fn run_command(&self, _: &str, _: HostCommandRequest) -> Later<Result<HostCommandResult>> {
            unreachable!("nothing is copied here")
        }
    }

    struct NoFailure;

    impl Reporter for NoFailure {
        fn report(
            &self,
            _: ReportSource,
            error: &kangentic_remote_hosts::error::HostError,
            stage: &str,
            _: Option<kangentic_analytics::analytics::handled_report::RanForBucket>,
        ) -> bool {
            unreachable!("{stage}: {}", error.message())
        }
    }

    /// An agent with one file for each conversation, in the copy of the host's home.
    struct OneFile(String);

    impl TranscriptParser for OneFile {
        fn remote_transcript_files(
            &self,
            agent_session_id: &str,
            request: &TranscriptRequest,
        ) -> Vec<RemoteTranscriptFile> {
            assert_eq!(request.cwd, "the project");
            let file = Path::new(&self.0).join(format!("{agent_session_id}.jsonl"));
            vec![RemoteTranscriptFile::Path(file.display().to_string())]
        }
    }

    struct Bench {
        relay: SessionRelay,
        host: FakeHost,
        folder: TempDir,
    }

    impl Bench {
        fn new() -> Self {
            let (host, folder) = (FakeHost::default(), tempfile::tempdir().unwrap());
            let copy = folder.path().join("copy").display().to_string();
            let agent: Arc<dyn TranscriptParser> = Arc::new(OneFile(copy));
            let relay = RemoteSessionRelay::new(RemoteSessionRelayDeps {
                files: Arc::new(host.clone()),
                disk: Arc::new(SystemFiles),
                platform: Platform::current(),
                clock: Arc::new(|| 0),
                reporter: Arc::new(NoFailure),
                log: Arc::new(|line| unreachable!("{line}")),
                is_rename_onto_held_file: |_| false,
            });
            let transcripts = HostTranscripts::from_iter([("one".to_owned(), agent)]);
            Self {
                relay: SessionRelay {
                    relay,
                    transcripts: Arc::new(transcripts),
                    runtime: Handle::current(),
                    heard: RefCell::default(),
                },
                host,
                folder,
            }
        }

        fn path(&self, parts: &[&str]) -> String {
            let folder = self.folder.path().to_path_buf();
            let path = parts.iter().fold(folder, |path, part| path.join(part));
            path.display().to_string()
        }

        async fn starts(&self) {
            let session = self.path(&["project", "s"]);
            std::fs::create_dir_all(&session).unwrap();
            std::fs::write(self.path(&["project", "s", "settings.json"]), "{}").unwrap();
            let roots = [("project", "/home/dev/app"), ("copy", "/home/dev")];
            let roots = roots.map(|(local, host)| SshRoot {
                local: self.path(&[local]),
                host: host.to_owned(),
            });
            let target = json!({
                "kind": "ssh", "hostId": "h", "home": "/home/dev", "shellName": "sh",
                "localHome": self.path(&["copy"]), "roots": [],
            });
            let registration = RemoteRegistration {
                host_id: "h".to_owned(),
                session_id: "s".to_owned(),
                place: SshCliPlace {
                    host_id: "h".to_owned(),
                    home: "/home/dev".to_owned(),
                    shell_name: "sh".to_owned(),
                    local_home: self.path(&["copy"]),
                    roots: roots.to_vec(),
                    linux_cli_path: None,
                    files: None,
                },
                status_output_path: self.path(&["project", "s", "status.json"]),
                local_session_directory: session,
                extra_files: Vec::new(),
                launcher: None,
                transcripts: GivenTranscripts {
                    agent_name: Some("one".to_owned()),
                    cwd: "the project".to_owned(),
                    cli_target: serde_json::from_value(target).unwrap(),
                },
                agent_session_id: Some("talk".to_owned()),
                reattach: false,
                resume_seed: None,
            };
            self.relay.register(registration).await.unwrap();
        }

        fn hook(&self, folder: protocol::HookFolder, name: &str, content: &str) {
            self.relay.deliver(&RemoteHookFile {
                session_id: "s".to_owned(),
                folder,
                name: name.to_owned(),
                content: content.to_owned(),
                claim: None,
            });
        }

        fn text(&self, parts: &[&str]) -> String {
            std::fs::read_to_string(self.path(parts)).unwrap()
        }
    }

    /// Each part of a start has to reach the host in its own place. A lost one shows a card that never works or waits.
    #[tokio::test]
    async fn a_start_on_a_host_sends_its_files_and_follows_its_hooks_and_its_conversation() {
        let bench = Bench::new();
        bench.starts().await;
        let asked = bench.host.0.lock().unwrap().clone();
        let folder = "/home/dev/app/s";
        assert_eq!(
            asked[0],
            json!(["write", "h", [format!("{folder}/settings.json")]])
        );
        assert_eq!(asked[1][0], "hooks");
        assert_eq!((&asked[1][1], &asked[1][2]), (&json!("h"), &json!("s")));
        assert!(asked[1][3].as_str().unwrap().starts_with(folder));
        assert_eq!(asked[1][4], format!("{folder}/status.json"));
        let file = json!({ "key": "0", "path": "/home/dev/talk.jsonl" });
        assert_eq!(asked[2..], [json!(["files", "s", [file]])]);
    }

    /// What an agent on a host tells is read here from files, so a piece in the wrong place is never seen.
    #[tokio::test]
    async fn what_a_host_sends_lands_where_the_readers_look() {
        let bench = Bench::new();
        bench.starts().await;
        let name = |ending: &str| format!("1234567890123456789-1.{ending}");
        bench.hook(protocol::HookFolder::Status, "status.json", "a status");
        bench.hook(protocol::HookFolder::Inbox, &name("rec"), "an event");
        bench.hook(protocol::HookFolder::Requests, &name("req"), "a question");
        assert_eq!(bench.text(&["project", "s", "status.json"]), "a status");
        let session = bench.path(&["project", "s"]);
        let hooks = kangentic_agent_common::agent::hooks::wsl_hook_transport::wsl_hook_paths(
            &session,
            Platform::current(),
        );
        for (folder, name, content) in [
            (&hooks.inbox, name("rec"), "an event"),
            (&hooks.requests, name("req"), "a question"),
        ] {
            let text = std::fs::read_to_string(Path::new(folder).join(name)).unwrap();
            assert_eq!(text, content);
        }

        let piece = |offset: u64, reset: bool, text: &str| {
            bench.relay.deliver_chunk(&RemoteFileChunk {
                session_id: "s".to_owned(),
                key: "0".to_owned(),
                offset,
                reset,
                size: offset + text.len() as u64,
                data: STANDARD.encode(text),
            });
            bench.text(&["copy", "talk.jsonl"])
        };
        assert_eq!(piece(0, false, "one\n"), "one\n");
        assert_eq!(piece(4, false, "two\n"), "one\ntwo\n");
        assert_eq!(piece(0, true, "new\n"), "new\n");
    }

    /// A start that is settled while the app closes asks sessions that are gone. It has to go on, and end nothing.
    #[test]
    fn sessions_that_are_gone_have_let_go_of_nothing() {
        let gone = LetGoAfar(SessionsAfar(app_thread().0));
        assert!(gone.let_go("host-a").is_empty());
        gone.kill("host-a", "session-1");
        gone.settle_gone("host-a", "session-1", None);
    }
}
