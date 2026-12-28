//! `CodexAdapter.runtime`.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::ActivitySource;
use kangentic_agent_codex::Machine;
use kangentic_agent_codex::codex::CodexAdapter;
use kangentic_agent_codex::codex::hook_manager::{
    CodexHookLoadQuestion, read_codex_hook_load_evidence,
};
use kangentic_agent_codex::codex::program_status_parser::{
    codex_program_status_parser, codex_records_every_turn,
};
use kangentic_agent_codex::codex::session_history_parser::{
    CaptureOptions, FolderScanCandidate as Rollout, StoreEvidenceOptions, capture_codex_session_id,
    codex_store_evidence, locate_codex_rollout,
};
use kangentic_pty_host::core::agent::TerminalAgent;
use kangentic_pty_lifecycle::lifecycle::session_id_manager::{
    FolderScan, FolderScanCandidate, SESSION_ID_CAPTURE_CEILING_MS,
};
use kangentic_pty_sessions::agent::{HookLoadQuery, LoginQuery, LongPaste, StoreQuery};
use kangentic_shared_types::{SessionIdHookLoadEvidence, SessionIdStoreEvidence};
use regex::Regex;

use super::reading_of_launch;
use crate::folder_scan::{Search, scan_with};
use crate::parts::{History, Runtime, SessionId, StatusFile, look, whole_ms};
use crate::terminal::{Reader, StatusRecords};

/// `machine` is the one the adapter was made with.
pub(crate) fn runtime(adapter: &Arc<CodexAdapter>, machine: &Machine) -> Runtime {
    let (login, parses) = (Arc::clone(adapter), Arc::clone(adapter));
    let (scanned, stored, hooks, located) = (
        machine.clone(),
        machine.clone(),
        machine.clone(),
        machine.clone(),
    );
    Runtime {
        status_file: Some(StatusFile::of_events(CodexAdapter::parse_event)),
        session_id: Some(SessionId {
            from_hook: Some(CodexAdapter::session_id_from_hook),
            from_output: Some(CodexAdapter::session_id_from_output),
            from_filesystem: Some(scan_with(move |search| {
                let (machine, options) = (scanned.clone(), capture_options(search));
                Box::pin(async move { capture_codex_session_id(&machine, &options).await })
            })),
            filesystem_match_within_spawn_window:
                CodexAdapter::FILESYSTEM_MATCH_WITHIN_SPAWN_WINDOW,
            conversation_starts_at_first_prompt: CodexAdapter::CONVERSATION_STARTS_AT_FIRST_PROMPT,
            follows_session_start_moves: false,
            store_evidence: Some(look(
                SessionIdStoreEvidence::Unknown,
                move |query: StoreQuery| {
                    let options = StoreEvidenceOptions {
                        cwd: query.cwd,
                        cli_target: query.cli_target,
                        spawned_at_ms: whole_ms(query.spawned_at),
                        claimed_session_ids: query.claimed_session_ids,
                    };
                    codex_store_evidence(&stored, &options)
                },
            )),
            login_evidence: Some(Rc::new(move |query: LoginQuery| {
                let adapter = Arc::clone(&login);
                Box::pin(async move {
                    let (path, home) = (query.cli_path.as_deref(), query.account_home.as_deref());
                    let accounts = adapter.accounts();
                    accounts
                        .login_evidence(path, query.cli_target.as_ref(), home)
                        .await
                })
            })),
            hook_load_evidence: Some(look(
                SessionIdHookLoadEvidence::Unknown,
                move |query: HookLoadQuery| {
                    let question = CodexHookLoadQuestion {
                        cwd: &query.cwd,
                        events_output_path: query.events_output_path.as_deref(),
                        cli_target: query.cli_target.as_ref(),
                        phase: query.phase,
                    };
                    read_codex_hook_load_evidence(&hooks, &question)
                },
            )),
        }),
        history: Some(History {
            locate: Rc::new(move |lookup| {
                let machine = located.clone();
                Box::pin(async move {
                    let target = lookup.cli_target.as_ref();
                    locate_codex_rollout(&machine, &lookup.agent_session_id, target).await
                })
            }),
            parser: Rc::new(move |_| {
                let adapter = Arc::clone(&parses);
                Box::new(move |content, _| {
                    Ok(reading_of_launch(adapter.parse_session_history(content)))
                })
            }),
            is_full_rewrite: CodexAdapter::HISTORY_IS_FULL_REWRITE,
            suppresses_output_guess: CodexAdapter::HISTORY_SUPPRESSES_PTY_FALLBACK,
        }),
        stream_suppresses_output_guess: CodexAdapter::STREAM_SUPPRESSES_PTY_FALLBACK,
        records_every_turn: Some(codex_records_every_turn),
        // A test reads the pattern, so it is always there.
        long_paste_shown_as: Regex::new(CodexAdapter::LONG_PASTE_PATTERN)
            .ok()
            .map(|pattern| LongPaste {
                over_characters: CodexAdapter::LONG_PASTE_OVER_CHARACTERS as usize,
                pattern,
            }),
        ..Runtime::of(ActivitySource::HooksAndPty)
    }
}

fn capture_options(search: Search) -> CaptureOptions {
    let (typed, others) = (search.asks.clone(), search.asks.clone());
    let ceiling = SESSION_ID_CAPTURE_CEILING_MS as i64;
    let mut options = CaptureOptions::new(search.spawned_at_ms, search.cwd, ceiling);
    options.cli_target = search.cli_target;
    options.should_continue = Some(search.asks.should_continue());
    options.claimed_session_ids = Some(search.asks.claimed_session_ids());
    options.typed_line_ran_at_ms = Some(Arc::new(move || {
        whole_ms(typed.ask(FolderScan::typed_line_ran_at_ms).flatten())
    }));
    options.may_be_another_sessions = Some(Arc::new(move |rollout: &Rollout| {
        let file = FolderScanCandidate {
            agent_session_id: rollout.agent_session_id.clone(),
            #[expect(clippy::cast_precision_loss, reason = "a time of day fits a double")]
            started_at_ms: rollout.started_at_ms as f64,
        };
        let asked = others.ask(move |scan| scan.may_be_another_sessions(&file));
        // With the sessions gone nobody takes the file.
        asked.unwrap_or(true)
    }));
    options
}

pub(crate) fn terminal() -> Rc<dyn TerminalAgent> {
    Rc::new(Reader {
        session_id: Some(CodexAdapter::session_id_from_output),
        stream: Some(Box::new(|| {
            Box::new(StatusRecords(codex_program_status_parser()))
        })),
        ..Reader::of(CodexAdapter::detects_first_output)
    })
}
