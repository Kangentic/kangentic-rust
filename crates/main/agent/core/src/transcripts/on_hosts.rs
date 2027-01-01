//! Where each agent keeps its conversations on a host, as the relay asks for it. The agents' own adapters know it, and
//! this only brings their answers into one shape.

use std::collections::HashMap;
use std::sync::Arc;

use crate::adapter::AgentAdapter;
use crate::adapter::aider::AiderAgent;
use crate::adapter::antigravity::AntigravityAgent;
use crate::adapter::claude::ClaudeAgent;
use crate::adapter::codex::CodexAgent;
use crate::adapter::copilot::CopilotAgent;
use crate::adapter::cursor::CursorAgent;
use crate::adapter::droid::DroidAgent;
use crate::adapter::gemini::GeminiAgent;
use crate::adapter::goose::GooseAgent;
use crate::adapter::grok::GrokAgent;
use crate::adapter::kimi::KimiAgent;
use crate::adapter::opencode::OpenCodeAgent;
use crate::adapter::qwen::QwenAgent;
use kangentic_agent_opencode::spawn::RemoteProgramRun;
use kangentic_remote_hosts::error::Result;
use kangentic_remote_hosts::sessions::remote_session_relay::{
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
