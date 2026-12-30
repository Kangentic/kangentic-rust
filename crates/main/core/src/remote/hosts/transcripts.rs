//! Where each agent keeps its conversations on a host, as the relay asks for it. The agents' own adapters know it, and
//! this only brings their answers into one shape.

use std::collections::HashMap;
use std::sync::Arc;

use kangentic_agent_core::adapter::AgentAdapter;
use kangentic_agent_core::adapter::aider::AiderAgent;
use kangentic_agent_core::adapter::antigravity::AntigravityAgent;
use kangentic_agent_core::adapter::claude::ClaudeAgent;
use kangentic_agent_core::adapter::codex::CodexAgent;
use kangentic_agent_core::adapter::copilot::CopilotAgent;
use kangentic_agent_core::adapter::cursor::CursorAgent;
use kangentic_agent_core::adapter::droid::DroidAgent;
use kangentic_agent_core::adapter::gemini::GeminiAgent;
use kangentic_agent_core::adapter::goose::GooseAgent;
use kangentic_agent_core::adapter::grok::GrokAgent;
use kangentic_agent_core::adapter::kimi::KimiAgent;
use kangentic_agent_core::adapter::opencode::OpenCodeAgent;
use kangentic_agent_core::adapter::qwen::QwenAgent;
use kangentic_agent_opencode::spawn::RemoteProgramRun;
use kangentic_remote_hosts::error::Result;
use kangentic_remote_hosts::remote_session_relay::{
    RemoteProgramRunner, RemoteTranscriptIndex, TranscriptParser, TranscriptRequest,
};
use kangentic_remote_link::Later;
use kangentic_shared_types::{
    RemoteTranscriptFile, RemoteTranscriptSearch, RemoteTranscriptSnapshot,
};

/// What each agent says of its conversations on a host, by the name of the agent.
pub type HostTranscripts = HashMap<String, Arc<dyn TranscriptParser>>;

/// The agents whose conversations are copied from a host. The other three, Kilo, Warp and Ollama, name none.
pub struct AgentsWithTranscripts<'a> {
    pub claude: &'a ClaudeAgent,
    pub codex: &'a CodexAgent,
    pub gemini: &'a GeminiAgent,
    pub aider: &'a AiderAgent,
    pub cursor: &'a CursorAgent,
    pub copilot: &'a CopilotAgent,
    pub qwen: &'a QwenAgent,
    pub droid: &'a DroidAgent,
    pub grok: &'a GrokAgent,
    pub antigravity: &'a AntigravityAgent,
    pub kimi: &'a KimiAgent,
    pub opencode: &'a OpenCodeAgent,
    pub goose: &'a GooseAgent,
}

type FilesOf = Box<dyn Fn(&str, &TranscriptRequest) -> Vec<RemoteTranscriptFile> + Send + Sync>;
type IndexOf = Box<dyn Fn(&TranscriptRequest) -> Option<RemoteTranscriptIndex> + Send + Sync>;
type ExportOf = Box<
    dyn Fn(
            String,
            &TranscriptRequest,
            RemoteProgramRunner,
        ) -> Later<Result<Option<RemoteTranscriptSnapshot>>>
        + Send
        + Sync,
>;

#[derive(Default)]
struct OfAgent {
    files: Option<FilesOf>,
    index: Option<IndexOf>,
    export: Option<ExportOf>,
}

impl TranscriptParser for OfAgent {
    fn remote_transcript_files(
        &self,
        id: &str,
        request: &TranscriptRequest,
    ) -> Vec<RemoteTranscriptFile> {
        self.files
            .as_ref()
            .map(|files| files(id, request))
            .unwrap_or_default()
    }

    fn remote_transcript_index(
        &self,
        request: &TranscriptRequest,
    ) -> Option<RemoteTranscriptIndex> {
        self.index.as_ref()?(request)
    }

    fn exports_transcripts(&self) -> bool {
        self.export.is_some()
    }

    fn remote_transcript_snapshot(
        &self,
        id: String,
        request: &TranscriptRequest,
        run_program: RemoteProgramRunner,
    ) -> Later<Result<Option<RemoteTranscriptSnapshot>>> {
        match &self.export {
            Some(export) => export(id, request, run_program),
            None => Box::pin(std::future::ready(Ok(None))),
        }
    }
}

fn paths(found: Vec<String>) -> Vec<RemoteTranscriptFile> {
    found.into_iter().map(RemoteTranscriptFile::Path).collect()
}

fn files(
    of: impl Fn(&str, &TranscriptRequest) -> Vec<RemoteTranscriptFile> + Send + Sync + 'static,
) -> OfAgent {
    OfAgent {
        files: Some(Box::new(of)),
        ..OfAgent::default()
    }
}

/// `$agent.adapter()` answers `remote_transcript_files` with the paths or the searches `$shape` takes.
macro_rules! files_of {
    ($agent:expr, $shape:expr, |$adapter:ident, $id:ident, $request:ident| $ask:expr) => {{
        let $adapter = Arc::clone($agent.adapter());
        files(move |$id, $request| $shape($ask))
    }};
}

fn searches(found: Vec<RemoteTranscriptSearch>) -> Vec<RemoteTranscriptFile> {
    let found = found.into_iter();
    found
        .map(RemoteTranscriptFile::RemoteTranscriptSearch)
        .collect()
}

/// Every agent that says where its conversations are on a host.
pub fn host_transcripts(of: &AgentsWithTranscripts<'_>) -> HostTranscripts {
    let mut known = HostTranscripts::new();
    let mut add = |agent: &dyn AgentAdapter, reads: OfAgent| {
        known.insert(agent.name().to_owned(), Arc::new(reads));
    };
    add(
        of.claude,
        files_of!(of.claude, paths, |adapter, id, request| {
            adapter.remote_transcript_files(id, &request.cwd, &request.cli_target)
        }),
    );
    add(
        of.codex,
        files_of!(of.codex, searches, |adapter, id, request| {
            adapter.remote_transcript_files(id, &request.cli_target)
        }),
    );
    add(
        of.gemini,
        files_of!(of.gemini, searches, |adapter, id, request| {
            adapter.remote_transcript_files(id, &request.cwd, &request.cli_target)
        }),
    );
    add(
        of.aider,
        files_of!(of.aider, paths, |adapter, id, request| {
            adapter.remote_transcript_files(id, &request.cwd, &request.cli_target)
        }),
    );
    add(
        of.cursor,
        files_of!(of.cursor, paths, |adapter, id, request| {
            adapter.remote_transcript_files(id, &request.cwd, &request.cli_target)
        }),
    );
    add(
        of.copilot,
        files_of!(of.copilot, paths, |adapter, id, request| {
            adapter.remote_transcript_files(id, &request.cli_target, &request.session_directory)
        }),
    );
    add(
        of.qwen,
        files_of!(of.qwen, paths, |adapter, id, request| {
            adapter.remote_transcript_files(id, &request.cwd, &request.cli_target)
        }),
    );
    add(
        of.droid,
        files_of!(of.droid, paths, |adapter, id, request| {
            adapter.remote_transcript_files(id, &request.cwd, &request.cli_target)
        }),
    );
    add(
        of.grok,
        files_of!(of.grok, paths, |adapter, id, request| {
            adapter.remote_transcript_files(id, &request.cwd, &request.cli_target)
        }),
    );
    add(
        of.antigravity,
        files_of!(of.antigravity, paths, |adapter, id, request| {
            adapter.remote_transcript_files(id, &request.cli_target)
        }),
    );
    let listed = Arc::clone(of.kimi.adapter());
    let kimi = OfAgent {
        index: Some(Box::new(move |request| {
            let index = listed.remote_transcript_index(&request.cwd, &request.cli_target)?;
            let (folder, read) = (index.folder.clone(), index.session_ids_in);
            Some(RemoteTranscriptIndex {
                path: index.path,
                folder: index.folder,
                session_ids_in: Arc::new(move |text| read(text, &folder)),
            })
        })),
        ..files_of!(of.kimi, paths, |adapter, id, request| {
            adapter.remote_transcript_files(id, &request.cli_target)
        })
    };
    add(of.kimi, kimi);
    let exporter = Arc::clone(of.opencode.adapter());
    let opencode = OfAgent {
        export: Some(Box::new(move |id, request, run_program| {
            let (exporter, request) = (Arc::clone(&exporter), request.clone());
            Box::pin(async move {
                let run = |file: String, args: Vec<String>| {
                    let running = run_program(file, args);
                    async move {
                        let answer = running.await.ok()?;
                        Some(RemoteProgramRun {
                            code: answer.code,
                            stdout: answer.stdout,
                        })
                    }
                };
                let asked = exporter.remote_transcript_snapshot(
                    &id,
                    &request.cwd,
                    &request.cli_target,
                    run,
                );
                Ok(asked.await)
            })
        })),
        ..OfAgent::default()
    };
    add(of.opencode, opencode);
    let exporter = Arc::clone(of.goose.adapter());
    let goose = OfAgent {
        export: Some(Box::new(move |id, request, _| {
            let spec = exporter.remote_transcript_snapshot(&id, &request.cwd, &request.cli_target);
            Box::pin(std::future::ready(Ok(spec)))
        })),
        ..OfAgent::default()
    };
    add(of.goose, goose);
    known
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kangentic_remote_hosts::remote_session_relay::ProgramAnswer;
    use kangentic_run_guard::RunGuard;
    use serde_json::json;

    use super::*;
    use crate::agent::agents::{AgentSide, NothingStarts};
    use crate::agent::starting::Starting;

    const CONVERSATION: &str = "11111111-2222-4333-8444-555555555555";
    /// An id as OpenCode makes them. It answers for no other.
    const OF_OPENCODE: &str = "ses_2349b5c91ffeKd6qajuUTR4clq";

    /// The agents as the core has them, asked for a session in `/srv/work` of a host. The host's home is copied to
    /// `/mirror`.
    fn asked() -> (Arc<HostTranscripts>, TranscriptRequest) {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let starting = Starting::new(&guard, folder.path()).unwrap();
        let known = AgentSide::new(&starting, folder.path(), Arc::new(NothingStarts)).unwrap();
        let cli_target = json!({
            "kind": "ssh", "hostId": "host-a", "home": "/home/dev", "shellName": "bash", "localHome": "/mirror",
            "roots": [{ "local": "/shell", "host": "/srv/work" }],
        });
        let request = TranscriptRequest {
            cwd: "/shell".to_owned(),
            cli_target: serde_json::from_value(cli_target).unwrap(),
            session_directory: "/shell/.kangentic/sessions/s".to_owned(),
        };
        (known.on_hosts, request)
    }

    /// A program runner for the agents that ask the host nothing.
    fn runs_nothing() -> RemoteProgramRunner {
        Arc::new(|file, _| panic!("{file} was asked for"))
    }

    fn slashes(path: &str) -> String {
        path.replace('\\', "/")
    }

    /// Each name has to lead to that agent's own files. Another one's are read as an empty conversation.
    #[tokio::test]
    async fn each_agent_names_its_own_conversations_on_a_host() {
        let (known, request) = asked();
        assert_eq!(known.len(), 13);
        assert!(!known.contains_key("ollama"), "it keeps none");

        let of_claude = known["claude"].remote_transcript_files(CONVERSATION, &request);
        let [RemoteTranscriptFile::Path(path)] = &of_claude[..] else {
            panic!("one path, not {of_claude:?}");
        };
        let expected = format!("/mirror/.claude/projects/-srv-work/{CONVERSATION}.jsonl");
        assert_eq!(slashes(path), expected);
        for (name, folder) in [
            ("aider", "/shell/.aider.chat.history."),
            ("antigravity", "/mirror/.gemini/antigravity"),
            (
                "copilot",
                "/shell/.kangentic/sessions/s/copilot-config/session-state/",
            ),
            ("cursor", "/mirror/.cursor/"),
            ("droid", "/mirror/.factory/"),
            ("grok", "/mirror/.grok/"),
            ("qwen", "/mirror/.qwen/"),
        ] {
            let found = known[name].remote_transcript_files(CONVERSATION, &request);
            assert!(!found.is_empty(), "{name}");
            for file in &found {
                let RemoteTranscriptFile::Path(path) = file else {
                    panic!("{name} knows its path: {file:?}");
                };
                let path = slashes(path);
                assert!(path.starts_with(folder), "{name}: {path}");
                assert!(path.contains(CONVERSATION), "{name}: {path}");
            }
        }
        // Only the host knows the time in these names.
        for (name, folder) in [("codex", "/mirror/.codex/"), ("gemini", "/mirror/.gemini/")] {
            let found = known[name].remote_transcript_files(CONVERSATION, &request);
            assert!(!found.is_empty(), "{name}");
            for file in &found {
                let RemoteTranscriptFile::RemoteTranscriptSearch(search) = file else {
                    panic!("{name} searches: {file:?}");
                };
                let directory = slashes(&search.directory);
                assert!(directory.starts_with(folder), "{name}: {directory}");
            }
        }

        let with_index: Vec<&String> = known
            .iter()
            .filter(|(_, reads)| reads.remote_transcript_index(&request).is_some())
            .map(|(name, _)| name)
            .collect();
        assert_eq!(with_index, ["kimi"]);
        let index = known["kimi"].remote_transcript_index(&request).unwrap();
        assert_eq!(
            slashes(&index.path),
            "/mirror/.kimi-code/session_index.jsonl"
        );
        assert_eq!(index.folder, "/srv/work");
    }

    /// Two agents keep their conversations in a database, so the host has to write them out first.
    #[tokio::test]
    async fn an_agent_with_a_database_has_its_conversation_exported_on_the_host() {
        let (known, request) = asked();
        let mut exports: Vec<&String> = known
            .iter()
            .filter(|(_, reads)| reads.exports_transcripts())
            .map(|(name, _)| name)
            .collect();
        exports.sort();
        assert_eq!(exports, ["goose", "opencode"]);

        let export = |name: &str, id: &str, run| {
            known[name].remote_transcript_snapshot(id.to_owned(), &request, run)
        };
        let of_claude = export("claude", CONVERSATION, runs_nothing()).await;
        assert_eq!(of_claude.unwrap(), None);

        let goose = export("goose", CONVERSATION, runs_nothing()).await;
        let goose = goose.unwrap().unwrap();
        let args = [
            "session",
            "export",
            "--name",
            CONVERSATION,
            "--format",
            "json",
        ];
        assert_eq!(
            (goose.file.as_str(), &goose.args[..]),
            ("goose", &args.map(str::to_owned)[..])
        );
        assert_eq!(goose.cwd, "/srv/work");
        let copy = format!("/mirror/.kangentic/transcripts/goose/{CONVERSATION}.json");
        assert_eq!(slashes(&goose.local_path), copy);

        // Its two versions export in two ways, so the host is asked which one it has.
        let programs = Arc::new(Mutex::new(Vec::new()));
        let run: RemoteProgramRunner = Arc::new({
            let programs = Arc::clone(&programs);
            move |file: String, args: Vec<String>| -> Later<Result<ProgramAnswer>> {
                programs.lock().unwrap().push((file, args));
                let answer = ProgramAnswer {
                    code: Some(0),
                    stdout: "1.19.5".to_owned(),
                };
                Box::pin(std::future::ready(Ok(answer)))
            }
        });
        let opencode = export("opencode", OF_OPENCODE, run).await.unwrap().unwrap();
        let version = ("opencode".to_owned(), vec!["--version".to_owned()]);
        assert_eq!(*programs.lock().unwrap(), [version]);
        assert_eq!(opencode.args, ["export", OF_OPENCODE, "--pure"]);
        let copy = format!("/mirror/.kangentic/transcripts/opencode/{OF_OPENCODE}.json");
        assert_eq!(slashes(&opencode.local_path), copy);
    }
}
