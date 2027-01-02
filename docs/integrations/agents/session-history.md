---
type: Reference
title: Adapter session history
description: "The native session history files Kangentic tails for telemetry: reader attach and parse flow, the SessionHistoryParseResult contract, Codex, Gemini and Claude file formats, where a Claude transcript is found when its cwd changed, the Claude status-file pipeline, the per-agent resume map, the /clear fork reconcile, known gaps, and how to add a parser."
tags: [session-history, telemetry, resume, parsers]
sources:
  - resource: crates/main/pty/lifecycle/src/readers/session_history_reader.rs
  - resource: crates/main/pty/lifecycle/src/readers/status_file_reader.rs
  - resource: crates/main/activity-engine/tracking/src/session_telemetry.rs
  - resource: crates/main/activity-engine/tracking/src/conversation_switch_gate.rs
  - resource: crates/main/agent/launch/src/conversation/session_start.rs
  - resource: crates/main/agent/common/src/agent/agent_session_id.rs
  - resource: crates/main/agent/adapters/claude/adapter/src/claude/background/background_sessions.rs
    title: claude_background_session_of, resolve_claude_resumable_session_id, stopping a background session
  - resource: crates/main/ipc/task-lifecycle/src/command_terminals/command_terminal_background_session.rs
  - resource: crates/main/agent/adapters/codex/src/codex/session_history_parser.rs
  - resource: crates/main/agent/adapters/gemini/src/gemini/session_history.rs
  - resource: crates/main/agent/adapters/claude/sessions/src/claude/session_history_parser.rs
  - resource: crates/main/agent/adapters/claude/adapter/src/claude/transcript/transcript_locator.rs
  - resource: crates/main/agent/adapters/claude/adapter/src/claude/physical_path.rs
  - resource: crates/main/agent/launch/src/conversation/run_transcript.rs
  - resource: crates/main/agent/adapters/claude/adapter/src/claude/transcript/transcript_parser.rs
    title: claude_project_slug, locate_claude_transcript_file
  - resource: crates/main/agent/adapters/codex/src/codex/transcript_parser.rs
    title: locate_codex_transcript_file, FoundCodexRollouts
  - resource: crates/main/agent/adapters/qwen-code/src/transcript.rs
  - resource: crates/main/agent/adapters/kimi/src/session_history.rs
  - resource: crates/main/agent/adapters/grok/src/session_history.rs
  - resource: crates/main/agent/adapters/opencode/src/opencode/history.rs
  - resource: crates/main/agent/adapters/aider/src/session_history_parser.rs
  - resource: crates/main/transition-engine/engine/src/resume/resume_id_reconcile.rs
  - resource: crates/main/transition-engine/engine/src/resume/resume_cwd_migration.rs
  - resource: crates/main/transition-engine/engine/src/resume/resume_conversation_guard.rs
  - resource: crates/main/agent/bridge/src/runtime.rs
    title: AgentRuntime
---
# Adapter session history

This document describes the native session history files that Kangentic reads to surface real-time telemetry (model, context window, token counts, activity) for agents that don't provide a status.json/hooks integration like Claude Code does.

This is the authoritative reference for an agent's `session_history` hook (`SessionHistoryHook`). If a CLI release breaks one of the file formats described here, this doc tells you what we depend on and where.

## How the pipeline works

The session-history subsystem is split into four layers with strict separation of concerns, and sits alongside a parallel `StatusFileReader` subsystem that handles the older hook/status-file telemetry pipeline:

| Layer | File | Responsibility |
|---|---|---|
| Adapter parser | a module of the agent's own crate, below `crates/main/agent/adapters/` | Agent-specific file format knowledge. Implements `locate()` and `parser()` of `SessionHistoryHook`. |
| Reader (dispatcher) | `crates/main/pty/lifecycle/src/readers/session_history_reader.rs` | Generic file watching, cursor tracking, parse dispatch. Owns all session-history-specific runtime logic. |
| Consumer primitives | `crates/main/activity-engine/tracking/src/session_telemetry.rs` | Generic primitives (`set_session_usage`, `ingest_events`, `force_activity`, `notify_pty_data`, `process_status_update`, `capture_hook_session_ids`) - no telemetry-source-specific vocabulary. |
| Session lifecycle | `crates/main/pty/sessions/src/manager.rs` | Calls `attach()` on agent-session-id capture, `detach()` on removal. Composes both telemetry readers symmetrically. Knows nothing else about session history. |

**Symmetric pipeline**: `StatusFileReader` (`crates/main/pty/lifecycle/src/readers/status_file_reader.rs`) handles Claude's hook-based telemetry (status.json + events.jsonl) using the exact same pattern. Both readers own their own `FileWatcher` instances and dispatch through generic `SessionTelemetry` primitives. Neither reader mentions a specific agent name. See the "Claude status-file pipeline" section below for details.

Runtime flow:

1. An agent's runtime (`AgentRuntime` in `crates/main/agent/bridge/src/runtime.rs`) answers `session_history()` with a `SessionHistoryHook` (`session_history_reader.rs`).
2. On PTY spawn, the session keeps its agent's runtime. The session manager does nothing session-history-specific.
3. The agent's session ID is captured via one of four paths (whichever fires first):
   - **Spawn-time short-circuit** (caller-owned IDs): when the adapter has the `SupportsCallerSessionId` feature, the spawn pipeline pre-generates a UUID and passes it via `SpawnSessionInput::agent_session_id`. `session_spawn_flow.rs` attaches the history reader directly during spawn. Used by Claude (which has a `session_history` hook), Qwen, Grok, and Gemini (whose spawn-time `locate` waits up to 30 s, since its chat file appears only once the CLI has booted).
   - The agent's hook (`SessionIdStrategy::reads_hook`: Gemini hook stdin)
   - The agent's output (`find_in_output`, the PTY scraper)
   - The agent's files (`scan_folder`: Codex rollout directory scan, Kimi Code's `session_index.jsonl` scan)

   See [Adapter types and capability discovery](adapter-types.md#adapterruntimestrategy) for the full table.

   A session on an SSH host has one more source. A CLI's session index (Kimi's `session_index.jsonl`) gives a provisional id (an `inferred` report). It starts the readers but closes no capture channel, so the agent's own report still lands and replaces it when the two differ. See [SSH remote hosts](../../platforms/ssh-remote.md#transcripts).
4. When `notify_agent_session_id` fires (one of the latter three paths), the session manager asks the session's runtime for its `session_history` hook and, if there is one, attaches the reader. The spawn-time short-circuit calls `attach()` directly, bypassing the notify chain to avoid a DB ordering hazard with `recover_stale_session_id`. `attach()` is idempotent, so a later capture pathway firing the full chain is harmless. A `detach()` cancels an attach still in flight (each attach holds a token, and the detach drops it), so an `attach()` right after it starts clean: that is how a conversation a SessionStart moved to (`follows_session_start_moves`) gets its tail.
5. `SessionHistoryReader::attach()` calls the hook's `locate()` with the agent session id and the cwd, instantiates a `FileWatcher` on the resolved path, and triggers an initial read. A null locate falls back to the PTY tracker, except for an attach with `wait_for_file` (a moved conversation, whose file appears with its first prompt), which repeats the hook's locate, with a 1 s pause between rounds, for as long as the session runs.
6. Each file-change event reads new content (append-mode cursor for JSONL, whole-file re-read for JSON) and hands it to the hook's parser.
7. The resulting `HistoryReading` flows through `dispatch_session_history_result()` into the generic callbacks of `SessionHistoryHost` (`on_usage_update`, `on_events`, `on_activity`), which the session manager wires to `SessionTelemetry`.
8. On the first successful read, `on_first_telemetry` fires, which calls into `SessionTelemetry`'s PTY-tracker suppression - PtyActivityTracker stops contributing activity signals for the rest of the session. An adapter whose history file carries only part of the activity picture answers false to `history_suppresses_output_guess` (Codex, whose rollout reports background commands, interrupts and failed turns beside its hooks), and neither the first read nor a turn-initiating event it reports turns the tracker off.

The PtyActivityTracker keeps running in parallel until suppressed, so the boot window (before the history file materializes) is still covered by the existing spinner + silence-timer mechanism.

**SessionTelemetry has zero session-history awareness.** Its generic primitives (`ingest_events`, `force_activity`, plus `set_session_usage`) are useful for any telemetry source - session history is just one caller. A future hypothetical telemetry source (WebSocket stream, API poll, etc.) would use the same primitives without any SessionTelemetry changes.

### `SessionHistoryParseResult`

Every parser returns a `HistoryReading` (`crates/main/pty/lifecycle/src/readers/session_history_reader.rs`, 0.74.0's `SessionHistoryParseResult`):

| Field | Type | Semantics |
|-------|------|-----------|
| `usage` | `Option<SessionUsagePatch>` | Updated usage snapshot. Null when this parse pass didn't touch model or tokens. The reader's callback merges it into the session's cached usage via `set_session_usage`. |
| `events` | `Vec<SessionEvent>` | New events to append to the session event log. Empty array when there are none. The reader pushes them through `ingest_events`, which runs each event through the activity engine plus the per-event detectors (PTY suppression, ExitPlanMode, PR command). |
| `activity` | `Option<Activity>` | Explicit activity transition hint (thinking, idle or none). Set when a log entry maps directly to a state change (e.g. Gemini's whole-file rewrite) rather than relying on the event stream alone. Codex and Kimi return none: their turn starts and ends are events (a Stop hook, a wire `turn.ended` Idle event), because a forced idle ends no turn for `on_turn_ended` and clears background shells. None when events alone imply the transition. |

All three fields are optional in the sense that any combination is valid - parsers can return partial results (e.g. a token-only update yields `usage` populated and `events: []`).

## Key design principles

- **KISS**: no directory snapshotting, claim registries, timestamp windows, or provisional candidates. The PTY scraper gives us the session UUID; the filename contains that UUID; we look up the file directly. Two sessions cannot collide because the UUID in the filename is tied to our own PTY by construction.
- **Cross-platform**: every path is built from the home folder with the join of its platform. No shell-outs. Dates are `YYYY-MM-DD`; Codex names its folders by the local date, so its readers look a day either side of the UTC one. CRLF-tolerant line splitting.
- **Graceful degradation**: if the history file never appears, disappears mid-session, or contains malformed content, the parser logs a WARN and the PtyActivityTracker fallback keeps the session alive.
- **Defensive parsing**: every field is read from loose JSON and may be missing or of another type. No assumptions about field presence.

## Codex

**File path**: `~/.codex/sessions/<YYYY>/<MM>/<DD>/rollout-<iso-timestamp>-<sessionUUID>.jsonl`, dated by the computer's local clock

**Format**: append-only JSONL. One JSON object per line. CRLF or LF line endings tolerated. `isFullRewrite: false` - parser receives newly-appended bytes on each file-change event.

**Parser**: `crates/main/agent/adapters/codex/src/codex/session_history_parser.rs`

**Locate**: the live attach (the `locate` of Codex's `session_history` hook) polls the UTC yesterday, today and tomorrow folders (`codex_recent_sessions_dirs`, which hold every time zone's local date) for up to 5 s, for a rollout the CLI is about to write. Every on-demand read (`locate_session_history_file`: the index, the archive, the handoff, a Command Terminal's Earlier conversations row) walks the whole date tree newest day first with no wait (`locate_codex_transcript_file`). Before that split the on-demand reads used the live locate too, so a conversation older than yesterday read as missing after 5 s.

### Line entries we depend on

Each line has top-level `timestamp`, `type`, and `payload` fields.

| `type` | Field(s) extracted | Effect |
|---|---|---|
| `session_meta` | `payload.id`, `payload.cwd`, `payload.cli_version` | First line of the file. UUID matches filename suffix. Not actively parsed today (we already have the UUID from the PTY scraper). |
| `task_started` | `payload.model_context_window` | Sets `SessionUsage.context_window.context_window_size`. No activity effect: the turn's start is the UserPromptSubmit hook's. |
| `turn_context` | `payload.model`, `payload.effort` | Sets `SessionUsage.model.id`, `.display_name` and `.effort`, marked `reported_by_agent` (the rollout is Codex's own record, not the spawn's `--model` seed). Emitted on every turn, so respects mid-session `/model` changes. |
| `token_count` | `payload.info.last_token_usage.{input_tokens,cached_input_tokens,output_tokens}`, `payload.info.model_context_window` | Sets `SessionUsage.context_window.{used_tokens,total_input_tokens,cache_tokens,total_output_tokens}` from the last response, not the running `total_token_usage`, which grows past the window. Its `payload.rate_limits` becomes `SessionUsage.rate_limits` (`codex/rate_limits.rs`); a null snapshot keeps the last windows. |
| `token_usage_record` | `payload.usage.{input_tokens,cached_input_tokens,output_tokens}`, `payload.thread_id`, `payload.session_id` | Codex 0.163 writes one per model response (`codex-rs/history/src/rollout_payload.rs`), and may write `token_count` far less often. Same fields as `last_token_usage`. A record whose `thread_id` is not its `session_id` is another thread's and is skipped. |
| `task_complete` | `payload.error` | No activity effect: turn ends come from the Stop hook. A `task_complete` that carries an `error` (a failed model request, which fires no Stop) emits `TurnFailed`. |
| `turn_aborted` | (none) | Emits `Interrupted`. An Esc interrupt fires no hook. |
| `response_item` with `payload.type: "function_call"` | `payload.call_id`, `payload.name`, `payload.arguments` | Emits nothing: the PreToolUse hook reports the tool, with its id. The parser remembers the call (bounded, by `call_id`) so its output, which arrives in a later read, can be paired with it. |
| `response_item` with `payload.type: "function_call_output"` | `payload.call_id`, `payload.output` | "Process running with session ID N" (a command still running at its yield; no PostToolUse fires) emits a named `BackgroundShellStart` keyed by the call id, flagged `noActivityHold` when the command carried `--kangentic-no-activity-hold`. A `write_stdin` poll that finds the process exited ("Process exited with code") emits `BackgroundShellEnd` for its exec session. |

All other entry types are ignored.

### Assumptions that could break on CLI upgrades

- The directory structure `sessions/YYYY/MM/DD/` is stable.
- Filenames embed the session UUID as the suffix before `.jsonl`.
- JSONL format (one complete JSON object per line, ending in `\n`).
- The field names inside `payload` (`id`, `cwd`, `model`, `model_context_window`, `total_token_usage`, etc.) are stable across minor Codex releases.
- Context window size is reported in raw token count (not K, M).

If a Codex release breaks any of these, the parser will silently return an empty `HistoryReading` and the card will fall back to the minimal pill. Fix: update the field extraction in `codex/session_history_parser.rs` and the patterns of its locate.

## Gemini

**File path**: `~/.gemini/tmp/<projectDirName>/chats/session-<timestamp><shortId>.jsonl` on current
builds, `.json` on older ones. **Both generations are live and both must be matched.**

`<shortId>` is only the FIRST 8 CHARACTERS of the session UUID, so
`session-2026-04-09T19-18-08889b8d.jsonl` belongs to session `08889b8d-c485-...`. A pattern built
from the full UUID matches nothing; `locate()` keeps a full-UUID branch only as a defensive
fallback that has never fired.

Gemini cut over to append-only `.jsonl` on 2026-04-28; on a real machine every chat file written
since is `.jsonl`. Kangentic's patterns anchored on `\.json$`, whose `$` cannot match `.jsonl`, so
for every Gemini session after the cutover `locate()` found nothing and
`capture_session_id_from_filesystem` never captured a session id - which silently took out session-id
capture and all Gemini live telemetry. Both now test `/^session-.*\.jsonl?$/`. The
recording `crates/main/agent/adapters/gemini/fixtures/gemini-chat-name.json` holds names of both kinds; do not
re-anchor either pattern.

The `<projectDirName>` is the **lowercased basename** of the cwd, NOT a hash - despite the misleading `projectHash` field inside the JSON body (which appears to be a SHA-256 of something else, possibly the absolute path, but is not what Gemini uses to name the directory). Verified empirically against live Gemini directory listings:

| cwd | Directory name |
|---|---|
| `C:/Users/dev/project-a` | `project-a` |
| `C:/Users/dev/Parent/MyProject` | `myproject` |
| `<parent>/worktree-mixed-case-123` | `worktree-mixed-case-123` |

**Collision risk**: two projects sharing the same basename (e.g. two `app/` directories in different parent paths) will share this Gemini directory. That's Gemini's design choice, not ours. Worktrees created by tools like Kangentic typically have unique hash-suffixed names, so collisions are rare in practice.

**Format**: two generations. `isFullRewrite: true` either way - the parser receives the whole file
content on each change, and Gemini's message collector normalizes both into one `messages[]` array.

**Parser**: `crates/main/agent/adapters/gemini/src/gemini/session_history.rs`

### Current generation: append-only JSONL

A header line, then some mixture of `$set` patch lines carrying a whole `messages[]` array and
standalone message lines. Gemini **re-emits the same message `id` while a reply streams**, so
the collector deduplicates by `id`, last write wins. Without that dedupe a streaming reply
appears many times over.

Gemini 0.66.0 also writes `{"$rewindTo":"<id>"}` on `/rewind` and `{"$patch":{...}}` records
(chatRecordingTypes.ts at that tag). The collector applies the rewind as the CLI's loader
does, dropping that message and everything after it (everything, when the id is unknown), and
drops the messages a patch names in `removeIds`, so the live model and tokens never come from a
turn the user rewound. Built from the CLI's source. A real 0.66.0 rewind is replayed through the
transcript readers, not yet through this one.

```jsonl
{"sessionId":"<uuid>","projectHash":"<sha256>","startTime":"<iso>","kind":"main"}
{"$set":{"messages":[{"id":"m1","type":"user","content":[{"text":"..."}]}]}}
{"id":"m2","type":"gemini","content":"partial...","model":"gemini-3-flash-preview","tokens":{}}
{"id":"m2","type":"gemini","content":"partial reply, complete","model":"gemini-3-flash-preview","tokens":{"input":11199,"output":47,"cached":0,"thoughts":0,"tool":0,"total":11246}}
```

### Legacy generation: one JSON object

Written before the 2026-04-28 cutover, still readable. The collector tries a whole-file
JSON parse first and falls back to the JSONL walk, so ordering the attempts this way keeps old
sessions working.

```json
{
  "sessionId": "<uuid>",
  "projectHash": "<sha256>",
  "startTime": "<iso>",
  "lastUpdated": "<iso>",
  "messages": [
    { "type": "user", "content": [{ "text": "..." }] },
    {
      "type": "gemini",
      "content": "...",
      "model": "gemini-3-flash-preview",
      "tokens": {
        "input": 11199,
        "output": 47,
        "cached": 0,
        "thoughts": 0,
        "tool": 0,
        "total": 11246
      }
    }
  ],
  "kind": "main"
}
```

### Parsing strategy

Once normalized, the parser walks `messages[]` backwards to find the most recent `"type": "gemini"` entry and extracts its `model` and `tokens`. This naturally respects mid-session `/model` changes since each assistant message carries its own model identifier.

Note that the reader of Gemini's session metadata falls back to the FIRST line when the file is JSONL: the session
metadata lives in the header line, not in a whole-file object.

### Context window size

**Not present in the file, and not available anywhere else.** The parser emits the `0` "unknown
size" sentinel for every Gemini model, so the card shows token counts with no progress bar.

There used to be a hardcoded model-prefix to window-size lookup here, transcribed from Google's
model cards and kept current by hand. It is gone, per
`.claude/rules/cli-features-over-custom-layers.md`: we do not track model releases, and a guessed
limit renders a percentage that looks precise and is not. Gemini's session JSON carries no window
size and the Gemini CLI has no command that reports one, so there is nothing to discover and the
honest answer is to show nothing.

The bar comes back on its own if Gemini ever starts reporting a window, through the live-telemetry
path that fills `discoveredContextWindowsByAgent`. Do not reintroduce the table.

### Assumptions that could break on CLI upgrades

- The directory structure `~/.gemini/tmp/<dir>/chats/` is stable.
- The directory naming scheme is lowercased basename of cwd.
- Filenames start with `session-` and contain the session UUID, ending in `.json` OR `.jsonl`. A
  third extension, or an anchored `\.json$` pattern reintroduced anywhere, breaks capture silently.
- The message shape (`messages[]`, `type: "gemini"`, `model`, `tokens`) is stable in both
  generations, and a streamed message keeps a stable `id` across its re-emissions so dedupe works.
- `tokens.input` represents cumulative context tokens (not per-turn delta).

If a Gemini release breaks any of these, the parser will silently return null/empty and the card falls back to the minimal pill. Fix: update the field extraction in `gemini/session_history.rs`.

## Claude

Claude's **authoritative** live telemetry comes from the hook-driven `status_file` pipeline (see "Claude status-file pipeline" below): it carries Claude Code's own `display_name`, the real `context_window_size` (including the 1M-context variant), `used_percentage`, cost, and rate limits, and it stays the source of truth whenever it is flowing.

Claude **also** has a `session_history` hook, but as a **background-session fallback**, not a co-equal source. Claude Code only runs its statusLine command when its TUI paints (after an assistant message, `/compact`, a permission-mode change, or the `refreshInterval` timer), so a heavy resume can boot for a while before its first `status.json` write, and the board card would sit on the spawn-time model placeholder meanwhile. The transcript JSONL at `~/.claude/projects/<projectSlug>/<sessionId>.jsonl` is appended continuously regardless of painting, so Claude's history parser (`crates/main/agent/adapters/claude/sessions/src/claude/session_history_parser.rs`) tails it to derive a live model + token occupancy until `status.json` starts flowing.

The two sources never race: on the **first** successful `status.json` parse, `StatusFileReader` fires `on_first_status`, which detaches the transcript reader (see "Claude status-file pipeline" below), so `status.json`'s full usage replace cleanly supersedes the fallback's partial merge. If a background session is never opened, the fallback keeps the card current for its whole life.

The same transcript JSONL is still read on demand by `transcript_parser.rs` for the Transcript tab and for lifetime-token refinement (`refine_transcript_tokens` on exit paths), but both read paths are now bounded, and they run in the search worker (`transcript.task`, `transcript.usage`, plus `transcript.toolCounts` and `transcript.toolResultTokens` for the per-tool table, each scoped to one run's window because Claude appends every `--resume` to one file), so the core parses no transcript. A parse reads at most the most recent `MAX_PARSE_SOURCE_BYTES` (16MB) rather than the whole file, prepending a `truncated` system entry when it does; reading an unbounded transcript whole is what ran 0.74.0's main process out of memory. `refine_transcript_tokens` / `refine_transcript_tool_counts` stream the file instead of materializing it, and take turns through one lock in `session_metrics.rs`, so several sessions ending together can no longer each launch a concurrent whole-file read. The live Tokens read behind the tool-call popover (`read_transcript_tool_result_tokens`) is deliberately not queued, so it never waits behind a run-end backfill. Its fill of an earlier run's missing Tokens overtakes a fill the spawn queued that has not started yet, for the same reason. Both tool reads share a resumable per-path cursor that reads only appended bytes: it keeps the offset of the last complete line and the 64 bytes before it, and starts over when the file shrinks, its mtime goes back, its inode changes or those 64 bytes differ. An unchanged file is answered from `stat` without opening it. Both are scoped by the run's start and, for a run that has ended, its end, because Claude appends every `--resume` to the same transcript. The fallback tailing pipeline described above is unaffected.

### Where a Claude transcript is

Claude files a conversation under the slug of the folder it STARTED in, and a `--resume` from another folder keeps appending to that file. Measured on Claude Code 2.1.312: four task agents started in the project root (a race since fixed) were later resumed with their worktree as cwd, and every turn after that landed in the root-slug files, 472 lines of one of them carrying the worktree as their `cwd`. A path built from the session's current cwd then names a file that does not exist. Every read missed it: the turn end's reply, the auto_command check, the message trail, the viewer, `get_transcript`, the index, the archive, the hang check. The workflow those tasks ran stalled.

So every Claude read resolves its path through `ClaudeTranscriptLocator` (`claude/transcript/transcript_locator.rs`), in this order:

1. The path Claude reported for the conversation, when it is absolute, is named `<id>.jsonl` (a row from before a `/clear` fork names the other id), sits in a `projects/<slug>/` folder, and the file is there (a project relocation does not rewrite it). Generic readers pass it as the trailing `reported_path` of the transcript methods, from the session row's `transcript_path` or the live usage's `transcript_path`. A new row for a resumed conversation inherits the newest `transcript_path` of its `agent_session_id` at insert (`SessionRepository::insert`), so the report is there from the first turn end, before the new session's status line paints. A path the session's own agent had already reported when its row is written comes ahead of the inherited one, and the SessionStart hook fills a row that still has none (see the [`sessions` table](../../database/session-tables.md#sessions-table)).
2. The cwd-derived path (`locate_claude_transcript_file`, which stays the pure builder). A fresh session's file appears here, and this check is never cached.
3. Where an earlier search found it, checked again on every use, so a deleted file never reads as present.
4. The cwd's parent folders: `slug(parent)/<id>.jsonl` for each, up to the drive root. From `<root>/.kangentic/worktrees/<n>` this finds the root's file in three stats with no folder listing. That is both the case above and the enable-worktree one, where a suspended row's cwd is rewritten to the new worktree.
5. Every folder under the projects folder, from one listing of their transcripts (32 folders at a time) that answers every search for 30 s; the newest copy wins when a name sits in two folders. Session ids are UUIDs, so a hit is the conversation. One listing is what keeps a sweep cheap: the index and the archive ask for every conversation of a project, most of them deleted after 30 days, and a stat in every folder per conversation cost a full scan each. A conversation found nowhere is not searched for again for 30 s, steps 4 and 5 both, so the 500 ms locate poll of a fresh session and every turn end on a gone conversation cost one search per 30 s. A cached find whose file is gone drops the listing with it.

The cache is per process: the core and the search worker each keep one. The readers that must not wait (the background-shell and permission-rejection polls, the subagent folder's signature) take `ClaudeTranscriptLocator::peek`, which checks steps 1 to 3 and never searches. On a miss it starts the async find, unless one is running or a miss is still remembered, so the next 2 s poll has the answer. A WSL place searches the distro's home only after the cwd check has already read through the distro's share, so the search starts nothing the read did not.

`prove_conversation_gone` checks the path every reader would open before its own scan, so a conversation the locator finds is never proved gone. Where Kangentic can read a history and where Claude's `--resume` reads it are two questions: the migrate-on-resume below asks the narrower one (`find_resume`, steps 2 and 4 only), so a history under a renamed worktree's old slug still moves, and one under a parent folder's slug stays. That check also tries the cwd's physical path, since Claude slugs its real cwd and a project can be reached through a symlink. The launch report of a failed resume compares the transcript's folder with the names of those same folders (`resume_folder_names`), and decides nothing by it.

### What the fallback parser reads

The parser reads in append mode (the transcript is append-only JSONL) and keeps the **latest** qualifying assistant entry in the chunk - its per-message `usage` is the size of the prompt sent to the model on the most recent turn, i.e. the current context occupancy (distinct from the transcript's usage total, which sums a cumulative lifetime total and would over-report a live percentage).

An entry qualifies when `type === 'assistant'`, `isSidechain !== true` (subagent turns carry the subagent's context, not the main thread's), `message.model` is a real id (not `<synthetic>`, which Claude writes for API-error notices), and the input side (`input_tokens + cache_creation_input_tokens + cache_read_input_tokens`) is positive. No `message.id` dedupe is needed (latest-wins is equivalent); no compaction special-casing is needed (the `compact_boundary` line is a skipped `system` entry, and the first post-compaction assistant entry naturally carries the shrunken context, so the percentage drops on its own).

Fields depended on per assistant entry: `type`, `isSidechain`, `message.model`, and `message.usage.{input_tokens, cache_creation_input_tokens, cache_read_input_tokens, output_tokens}`. The parser emits token counts and the model ONLY - a **sparse** `SessionUsage` with no window size, used percentage, cost, rate limits, effort, reported-by-agent mark, session id or transcript path - so the shallow spread merge in the usage accumulator's `set_session_usage` never clobbers base values, and never sets `activity` or `events` (Claude's activity stays hooks-owned).

**The window is never derived from the model id.** Claude Code's effective context window depends on the account/plan, not the id: a plain `claude-opus-4-8` runs a 1M window on a 1M-entitled account (Max / Team / Enterprise auto-upgrade Opus to 1M) and 200K elsewhere, with no `[1m]` suffix to distinguish them. So the parser emits no window at all. The **authoritative** window comes exclusively from `status.json`.

The effective window is, however, an account+model CONSTANT (every real `status.json` on a 1M-entitled account reports 1M for that model), so `UsageAccumulator` remembers the window observed for each base model id (`record_known_window`, fed from any live `status.json` in `process_status_update`). When a session's only telemetry is the transcript fallback (tokens + model, no window), `set_session_usage` fills the window from that known account+model value, so a background/parked session whose own `statusLine` never painted - and thus never wrote `status.json` - still shows a correct percentage on the board without being opened. Learning the window also RETROACTIVELY back-fills and re-emits any already-cached background session of that model (an idle card that emitted before a sibling painted). When no window has ever been observed for the model this run, the merged window stays at the 0 "unknown size" sentinel and the card / ContextBar show the model name only, never a bar against a guess. `set_session_usage` is the single place a percentage is computed, and it degrades to the 0 sentinel if the used tokens ever exceeds the window (physically impossible, so the window is wrong).

The known-window map is also **hydrated at boot**, not just learned live: `apply_runtime_config` (called on every project-open and config-set) reads the persisted global config field `discoveredContextWindowsByAgent` - written from the same usage tick that feeds the model-picker's context-window badge - flattens it across agents, and pushes it through `hydrate_discovered_context_windows` of the session manager -> `hydrate_known_windows` of the telemetry and of `UsageAccumulator` (one `record_known_window` call per entry, so the same retroactive-refill-and-reemit behavior applies). This means a model's window learned in a *previous* run already fills a parked session's card on the very first paint of the board this run, with no live `status.json` needed at all. A live `status.json` this run still overrides the hydrated value (last-observation-wins), and the impossible-window degrade still protects against a stale persisted window (e.g. an entitlement drop).

**Resumes tail from EOF.** On a resume the transcript already holds the pre-suspend conversation, whose last entry is stale occupancy (Claude prunes / recomputes context on resume). The eager spawn-time attach passes `ReadFrom::End`, so the reader starts its byte cursor at end-of-file and only entries appended *after* the resume produce usage. Until a fresh entry appends, the card shows the spawn-time model seed alone.

**Assumptions that could break on CLI upgrades:** the `~/.claude/projects/<slug>/<sessionId>.jsonl` location, and the assistant-entry shape (`type`, `isSidechain`, `message.model`, `message.usage.*`). A format change makes the parser return no usage and the card falls back to the spawn-time model seed until `status.json` flows.

The `<projectSlug>` is computed by `claude_project_slug()` (in `transcript_parser.rs`), reproducing Claude Code's own algorithm: replace every non-alphanumeric character (so `/`, `\`, `:`, `.`, `_`, spaces, and unicode all become `-`), one-for-one and not collapsed, so `C:\Users` produces `C--Users` (one dash from `:`, one from `\`). If the sanitized result exceeds 200 characters it is truncated to 200 and a `-<base36 hash>` suffix (a Java-style string hash of the original, un-sanitized path) is appended to disambiguate; paths whose sanitized form is at most 200 characters (the overwhelming case) carry no suffix.

| cwd | Slug |
|---|---|
| `C:\Users\dev\project` | `C--Users-dev-project` |
| `/home/dev/project` | `-home-dev-project` |
| `C:\Users\dev\my.app` | `C--Users-dev-my-app` |
| `/home/dev/my_project` | `-home-dev-my-project` |
| `C:\Users\dev\proj\.kangentic\worktrees\feature-x` | `C--Users-dev-proj--kangentic-worktrees-feature-x` |

## Claude status-file pipeline (`status_file`)

The hook-based telemetry source is declared by the agent's runtime. Claude's is shown here; Antigravity declares the same pipeline, fed by a per-session status line (see [Antigravity](antigravity.md#live-telemetry)):

```rust
// crates/main/agent/bridge/src/claude.rs
impl AgentRuntime for ClaudeRuntime {
    fn status_file(&self) -> Option<Rc<dyn StatusFileHook>> { Some(Rc::new(ClaudeHooks)) }
    fn session_start_parser(&self) -> Option<fn(&str) -> Option<SessionStartReport>> { Some(parse_session_start) }
    // Background-session fallback (see the "Claude" section above).
    fn session_history(&self) -> Option<Rc<dyn SessionHistoryHook>> { Some(Rc::new(self.clone())) }
}
```

`StatusFileReader` (`crates/main/pty/lifecycle/src/readers/status_file_reader.rs`) takes the runtime's `status_file` hook at attach time and dispatches through its `parse_status` and `parse_event`. It contains no Claude-specific parsing code - swap the hook and the same reader serves any future adapter that wants to ride the same pipeline. A hook that has `parse_status_events` also gets each non-empty status write read against the session's previous one, and the events it returns are dispatched after the write's usage through the same callback as events-file lines (Antigravity's approval wait and plan mode, see [Antigravity](antigravity.md#live-telemetry)).

| Field | Semantics |
|-------|-----------|
| `parse_status(raw)` | Decode the rewritten contents of `status.json` into a `SessionUsage`. Returns null for partial or malformed content. |
| `parse_event(line)` | Decode a single appended line from `events.jsonl` into a `SessionEvent`. Returns null for blank/invalid lines. |
| `is_full_rewrite` | True for `status.json` (whole-file rewrite on every update). The events file is always append-only, tracked by a separate byte cursor regardless of this flag. |
| `parse_status_events(raw, previous_raw, now)` | Optional. Activity events a status write reports that no hook does, read against the session's previous readable write. Returns null for an unreadable write, so the reader keeps its last readable baseline. Antigravity's approval wait and plan mode. |
| `session_start_parser()` (on the runtime) | Optional. Reads a SessionStart hook's payload: the id it names, whether it moved the conversation (see [Mid-session fork reconcile](#mid-session-fork-reconcile-clear-moves-the-conversation-to-a-new-id)), and the transcript file it names when the adapter reports one (`transcript_path`, Claude only, from a payload read whole). |
| `confirm_background_move(moved)` (on the runtime) | Optional. Whether a SessionStart into the CLI's own background session moved the terminal's conversation there (Claude's `/bg`). |

**File paths** (`status.json`, `events.jsonl` under `.kangentic/sessions/<sessionId>/`) are caller-supplied at spawn time on `SpawnSessionInput` (`status_output_path`, `events_output_path`). They are runtime values, not static adapter metadata.

**The files are emptied before the agent starts.** `perform_spawn` awaits `reset_status_files` before it asks the terminal host for the PTY, and `attach()` writes nothing. A previous run's lines are never replayed, and lines the agent writes before the watchers arm are read rather than erased: `attach()` reads status.json at once, and the events poll finds anything past its cursor. The reset is asynchronous because 0.74.0, doing it synchronously in `attach()`, held its main thread 108 ms under a disk load. It truncates rather than unlinks, so the watcher arms on the file and not on the session directory (see `readers/file_watcher.rs`).

**First-status handoff (`on_first_status`).** `StatusFileHost` has an `on_first_status(session_id)` callback that fires once per attachment, immediately after the first successful `parse_status` dispatch. The session manager wires it to the history reader's `detach`, retiring the transcript fallback the moment `status.json` starts flowing (see the "Claude" section). The ordering is load-bearing: `on_first_status` fires *after* the usage callback, so the detach also cancels any transcript re-attach that the usage path's agent-session-id capture (change-sensitive on this channel; see "Mid-session fork reconcile" below) can trigger. The session manager additionally guards the re-attach on a captured id with `has_received_status`. This is capability-driven, not agent-named: adapters whose `parse_status` returns nothing (Codex, Gemini) never fire `on_first_status`, so nothing changes for them.

## Resume mechanisms (the resume artifact is not always the history file)

The sections above describe the **history file** each adapter reads for live telemetry and for
the `get_transcript` MCP feature, located by `locate_session_history_file` of its adapter. That is a separate question from **what `--resume` actually reads** to restore a
conversation. The two are usually the same file, but not always: Copilot's locator returns the
`events.jsonl` inside the session folder its resume reads, but the resume also needs the rest of
that folder in its own config home, and Cursor's locator returns the `agent-transcripts` JSONL its
`--resume` never reads, yet it persists resumable session state elsewhere on disk. So do not assume "history file" equals "resume file" - this section records the
resume side, audited separately.

**How this was audited:** empirically, from (a) the on-disk session stores that real CLI runs
left in this environment, (b) each adapter's command builder (the exact `--resume` form Kangentic
emits), (c) the adapters' history locators, and (d) the project relocation
modules for Codex and Copilot, which encode Kangentic's reverse-engineered model of how those
CLIs resolve a resume across a working-directory change. (Codex's binary was not on the audit
shell's PATH, so Codex is grounded in its on-disk rollout files plus the relocation module rather
than a live `--help` run.) Per-adapter parsers describe the history-file format; the resolution
behavior below is the resume contract.

### Per-adapter resume map

| Agent | Resume invocation | Where `--resume` reads | Keyed by | cwd-bound resume? | Same path as `locate_session_history_file`? | Prompt on resume |
|---|---|---|---|---|---|---|
| Claude | `claude --resume <id>` | `~/.claude/projects/<slug>/<id>.jsonl`, the slug of the folder the conversation started in | start folder's slug + id (and under the cwd's physical path on macOS and Linux) | no from a worktree of the folder it started in (measured on 2.1.312); other folders unmeasured | yes (found by id when it is not under the cwd's slug) | on the command line, after `--` |
| Codex | `codex resume <id> -C <cwd>` | `~/.codex/sessions/<YYYY>/<MM>/<DD>/rollout-<ts>-<id>.jsonl` | session id (filename scan) | no | yes | on the command line, positional `[PROMPT]` |
| Gemini | `gemini --resume <id>` / `--session-id <id>` | `~/.gemini/tmp/<project>/chats/session-<time>-<first 8 of id>.jsonl` (legacy `.json`) | cwd basename + id | yes | yes | on the command line, positional (`-p` non-interactive) |
| Qwen | `qwen --resume <id>` / `--session-id <id>` | `~/.qwen/projects/<slug(cwd)>/chats/<id>.jsonl` | cwd slug + id | yes | yes | on the command line, `-i` (`-p` non-interactive) |
| Kimi | `kimi --session <id>` | `~/.kimi-code/sessions/<workspaceId>/<id>/agents/main/wire.jsonl` | `session_index.jsonl` by id | yes | yes | typed once the TUI is ready (no prompt on an interactive launch) |
| Droid | `droid --resume <id>` | `~/.factory/sessions/<slug(cwd)>/<id>.jsonl` | cwd slug + id | yes | yes | on the command line, positional |
| OpenCode | `opencode --session <id>` | `~/.local/share/opencode/opencode.db` (+ `storage/session_diff/ses_<id>.json`) | session id (global DB) | no | yes (the DB) | typed once the TUI is ready |
| Kilo CLI | `kilo --session <id>` (`kilo attach <url> --session <id>` remote) | `<data>/kilo/kilo.db` | session id (global DB) | no | yes (the DB) | typed once the TUI is ready |
| Copilot | `copilot --session-id <id> --config-dir <session home>` | `<config home>/session-state/<id>/` (+ `session-store.db`); each Kangentic session has its own home, so a resume first brings the folder over from the session's earlier home (on an SSH host the relay copies it there: see [SSH remote hosts](../../platforms/ssh-remote.md#transcripts)) | session id (per config home) | no | yes (its `events.jsonl`) | typed once the TUI is ready |
| Cursor | `agent --resume=<id>` | `~/.cursor/chats/<chat-id-hash>/` | chat id (global) | no | **no** (the locator returns the `agent-transcripts` JSONL under `~/.cursor/projects/<slug>/`, which resume itself does not read) | typed once the CLI is ready |
| Aider | `aider --chat-history-file <file> --restore-chat-history` | `<cwd>/.aider.chat.history.<id>.md`, a file Kangentic names per session | caller-owned file name in the cwd | yes | yes | on the command line, `--message` (one reply, then Aider exits) |
| Warp | (no resume) | none | n/a | n/a | n/a | n/a |
| Grok Build | `grok --resume <id>` | 2.x: `~/.grok/agent-host/projects/<slug>/agent-transcripts/<id>/<id>.jsonl`; 1.x: `~/.grok/sessions/<encodeURIComponent(cwd)>/<id>/` (updates.jsonl + chat_history.jsonl) | 2.x slug of cwd + id, or 1.x URL-encoded cwd + id | yes | 1.x yes; 2.x locator returns the agent-host JSONL, which resume itself does not read | typed once the TUI is ready |
| Ollama | (no resume - `ollama run` has no CLI-level session ids) | none | n/a | n/a | n/a | n/a |
| Antigravity | `agy --conversation <id>` | `~/.gemini/antigravity-cli/conversations/<id>.db` (SQLite; the parseable transcript sits beside it under `brain/<id>/`) | conversation id (global store) | no | **no** (the locator returns the brain-dir `transcript.jsonl`, which resume itself does not read) | on the command line, `-i` (`-p` non-interactive) |
| Goose | `goose run -r -n <name>` / `goose session -r -n <name>` | Goose's own session store, resolved by name | caller-owned name (global store) | no | **no** (locator returns null; the shared `sessions.db` is read by name instead) | on the command line, `-t` |

Reading the table by class:

- **cwd-keyed per-session file that `--resume` reads:** Gemini, Qwen, Kimi, Droid, Grok 1.x. The
  resume target is a file under a directory derived from the cwd (basename, slug, a `sha256`
  prefix, or Grok 1.x's `encodeURIComponent`), so moving the project to a path with a different cwd-derived key,
  or deleting that file, makes the stored id unresolvable. These rows come from each relocation
  module's model of its CLI, not from a measured resume in another folder; Droid's and Grok's are
  the least certain.
- **keyed by the folder the conversation started in:** Claude. The file is named from the cwd of
  the conversation's FIRST session, and a `--resume` from a worktree of that folder keeps
  appending to it (measured on 2.1.312). Kangentic's reads find it by id wherever it is (see
  [Where a Claude transcript is](#where-a-claude-transcript-is)); moving the project still needs
  `on_project_relocated`.
- **id-keyed / global store (cwd-independent):** Codex, OpenCode, Copilot, Cursor, Antigravity,
  and Goose.
  Resume resolves by session id against a global location, so the working directory does not gate it.
  Codex scans `~/.codex/sessions/` by id (`codex-rs find_thread_path_by_id_str`; the per-rollout
  cwd only filters the interactive picker, which has an `--all` escape hatch). OpenCode keys the
  shared SQLite DB by session id. Copilot and Cursor attach by id; for Copilot the saved `cwd`
  only affects *where* the resumed session reopens, not whether it attaches, and Cursor's
  per-cwd `~/.cursor/projects/<slug>/` directory holds trust metadata and the `agent-transcripts`
  JSONL the conversation viewer reads, while the conversation `--resume` restores lives in
  `~/.cursor/chats/<chat-id-hash>/`. Goose resolves by the
  caller-supplied `--name` against Goose's own session store, so resume is cwd-independent.
  Kangentic reads that store's SQLite database by the same name for the transcript and usage, and
  `locate_session_history_file` returns nothing because the database is shared by every session. For an SSH place it returns the copy of the host's `goose session export` instead, which is the conversation's own file.
- **caller-named file in the cwd, no CLI session id:** Aider. Kangentic names each session's
  history `.aider.chat.history.<id>.md` with `--chat-history-file`, and `--restore-chat-history`
  reloads it. The file sits in the working directory, so it moves with the project, and a deleted
  worktree takes it along. Built from Aider's options reference and not yet run against a real
  Aider (see [Aider](aider.md#chat-history-and-resume)).
- **no resume at all:** Warp and Ollama. The `oz` one-shot runner streams and exits, and
  `ollama run` has no CLI-level session ids.

The last column is each adapter's `resume_prompt_delivery`. "On the command line" is `command-line`:
a resume that carries a message (a column's message, a plan continuation, held messages) passes it
on the resume command. "Typed" is `typed`: the CLI takes a prompt on a new session, but nothing it
documents says the prompt runs on a resumed one, so Kangentic types the message in once the agent
is ready. Even a `command-line` resume types its message when the launch would flatten its lines or
it is over the 6,000-character cap. See [How the resume prompt arrives](../../architecture/sessions/resume.md#how-the-resume-prompt-arrives).

### Why there is no `canResumeSession` transcript-presence guard

> Not to be confused with `assess_resume_conversation_with_evidence`
> (`crates/main/transition-engine/engine/src/resume/resume_conversation_guard.rs`), which DOES start a resume fresh, on
> both chokepoints, when it can prove the conversation never started or that the agent deleted it.
> It is deliberately narrower than the guard rejected here, and that narrowness is what makes it
> safe. It never derives a transcript path: the AGENT must have reported one (its status file, the
> SessionStart hook payload, or the copy on the session row). A deleted conversation also
> needs the adapter's own proof (`prove_conversation_gone`): for Claude, the reported
> file and the one every reader would open (the locator's, which looks past the cwd) both ENOENT,
> and no project folder holding the file, in the reported path's home or in the one the resume runs
> in, at least one of them searched; for Gemini, the hook-reported chat missing and no project's `chats` folder
> under Gemini's `tmp` holding a file for the id. Absence of evidence is never evidence, so a missing report leaves today's
> behavior untouched, which is exactly what keeps the mocked resumes below passing. A wrong
> verdict costs a new conversation, never data: the old record is kept and the new one opens on a
> recap. See [A resume the CLI cannot serve starts fresh instead](../../architecture/sessions/resume.md#a-resume-the-cli-cannot-serve-starts-fresh-instead). The
> rejection below still stands for the BLANKET form described in this section.

A natural-looking robustness idea is an optional `canResumeSession(agentSessionId, cwd)` adapter
method that returns `false` when the resume target is verifiably absent, plus a shared chokepoint
(`isResumeTranscriptMissing`) in both spawn paths that downgrades a doomed `--resume <id>` to a
clean fresh spawn. **That guard was built in full for Claude and then deliberately removed during
task #255 ("Done then back loses the Claude conversation"). Do not re-introduce it.** Two
empirical findings killed it:

1. **It broke the test suite.** In the Electron app, `mock-claude.js` (and the other agent mocks) never wrote a real
   native transcript at the located path, so a `canResumeSession` wired to the real locator
   returned `false` and downgraded *every* mocked resume to a fresh spawn - 10 E2E session-resume
   specs timed out waiting for `MOCK_CLAUDE_RESUMED:`. The only fix would be to make the mocks
   write under the real home directory, which breaks the rule that test
   writes stay in the temp folder.
2. **It traded a visible failure for silent conversation loss on the critical path.** The guard
   gated *every* resume on an access check of a computed path. Any slug-algorithm drift,
   long-path edge, transient filesystem hiccup, or future change to a CLI's storage layout would
   silently turn a recoverable resume into a fresh session - worse than the visible "No
   conversation found" it was meant to replace. The cwd-keyed agents above each have a *more*
   fragile locator than Claude's (Gemini basename collisions, Droid/Qwen slugs),
   so extending the guard to them would multiply that risk, not reduce it.

The actual root cause of the #255 bug was unrelated to a missing transcript: when Kangentic was
launched from inside a Claude Code session it leaked `CLAUDE_CODE_*` markers into spawned agents,
so a Claude spawned with `--session-id <id>` never persisted a transcript under that id and the
later `--resume` found nothing. The cure was `build_spawn_env` stripping `CLAUDECODE` plus every
`CLAUDE_CODE_*` identity marker (`crates/main/pty/lifecycle/src/spawn/pty_spawn.rs`, commit `4b236593`; the
exceptions are the keeplisted `CLAUDE_CODE_ALT_SCREEN_FULL_REPAINT` and `CLAUDE_CODE_SCROLL_SPEED`
renderer tuning flags, which carry no session identity), which makes every spawned Claude a clean
top-level session that persists its own resumable transcript. With that in place the resume
target reliably exists, so the presence guard earns nothing and was dropped.

The non-Claude agents never exhibited an analogous missing-resume-target failure: each captures
or owns its session id against a store the CLI itself writes, and none inherits the Claude env
leak. If a future, *demonstrated* resume regression for a specific agent ever needs a guard, scope
it to that one adapter with a mock that round-trips the resume artifact in the temp folder - do
not reinstate a blanket transcript-presence check on the shared spawn path.

### Migrate-on-resume after a worktree rename (not the `canResumeSession` guard)

A separate, narrower failure exists for the cwd-keyed agents: on installs from before 2026-07-30,
when a task's branch was renamed, its worktree directory was later recreated at a new path (the
folder followed the renamed branch). The re-spawned agent then runs with the new worktree as cwd, so
`--resume <id>` looks under the new cwd's slug and finds nothing - the transcript is intact, just
orphaned under the old slug. Today a worktree folder is chosen once, as the task's number, and never
moves (`task_worktree_folder_for` in `crates/main/git/core/src/worktree/task_worktree_folder.rs`), so only a worktree made
by an older install reaches this path. A worktree rename is a per-cwd relocation, so
`migrate_resume_cwd_if_renamed`
(`crates/main/transition-engine/engine/src/resume/resume_cwd_migration.rs`) reuses the same `on_project_relocated`
hook the project-move path uses to move the history to the new slug on the first resume,
before any empty transcript is written.

This is **not** the reverted `canResumeSession` guard, and does not reintroduce its problems:

1. It never downgrades resume to fresh. It performs a non-destructive directory rename, then issues
   the same `--resume <id>`. On any failure it degrades to the resume as it was before the rename: the
   CLI's own "No conversation found" is shown, and if the lineage has no turns the next start is fresh with
   the prompt it owed (see [Agent absence sweep](../../architecture/sessions/agent-absence-sweep.md)).
   Never silent loss.
2. It is gated on the old cwd differing from the new one. The mocked E2E resume specs keep cwd identical across spawns,
   so the helper returns early, before `locate_session_history_file` or `on_project_relocated` -
   the 10 specs that killed the old guard cannot be reached.
3. `locate_session_history_file` is used as a positive "already reachable? then skip" check, not as a
   gate that suppresses resume. An adapter that reads histories from more places than its CLI
   resumes from answers the check with `locate_resume_history_file` instead. Agents whose resume finds
   the file regardless of cwd no-op: Codex and OpenCode by id. Claude no-ops for a history under a
   parent folder's slug, which 2.1.312 resumed from a worktree, and still migrates one under a
   renamed worktree's old slug, which its locator reads but its resume was never measured to reach.
   Worktree folders no longer move (`create_worktree`), so the rename reaches the
   helper only from an older install.
4. A load-bearing guard restricts migration to an old cwd under
   `<projectPath>/.kangentic/worktrees/`. The enable-worktree flow resumes a session whose old cwd is
   the shared project root; relocating that would move the whole `~/.claude/projects/<root-slug>/`
   directory and orphan every other task's main-repo session.

Pre-existing orphans (a task that already failed a resume and wrote an empty transcript under the
new slug) are left to one-time manual recovery: copy the intact `<id>.jsonl` from the old slug
directory into the current worktree's slug directory. For Claude, a reader that has the path
Claude reported reads the reported file over such an orphan; one without it reads the orphan,
which sits at the cwd's own path.

### Mid-session fork reconcile (/clear moves the conversation to a new id)

**The invariant: a task points at the conversation its agent last said it moved to.**
Kangentic never chooses or guesses a session id. It follows the agent's own report, adopts it
idempotently (same-id reports are no-ops), and no path can turn a resume into a fresh session or
touch a transcript on disk. Everything in this section is that one rule enforced at two moments
(live, and at resume), plus the lockdown that keeps every other channel from moving the pointer.

When the user runs `/clear` inside a Claude session, the CLI **continues under a brand-new
session id**: later turns persist to a new `<slug(cwd)>/<newId>.jsonl` and the pre-clear file is
never touched again. The facts this design rests on:

- The **statusline payload flips to the new id within about one refresh** of the move.
  Kangentic's hook program (`status-bridge`) persists that payload verbatim as the session dir's
  `status.json`, so the live id is always on disk. The statusline reflects only the main REPL
  session, so subagent ids never reach it (validated live on v2.1.220 with
  `scripts/validate-clear-fork.mjs`).
- **The status file can have more than one writer.** Every process started with the session's
  `--settings` runs the statusLine and the hooks into the same session dir. Claude Code 2.1.316
  moved a live task into its background daemon (`claude daemon run --origin transient`, started
  through WMI, so outside the task PTY's process tree). The daemon started the moved
  conversation (`--fork-session --resume`) and an empty pre-warmed "spare" worker, both with the
  task's `--settings`. Their writes alternated about 0.6 s apart on every 10 s refresh. Read as
  one writer, each alternation was a /clear: a "Conversation moved" toast, a
  `sessions.agent_session_id` rewrite and the spare's zeros on the context bar, twice every 10 s,
  until the daemon retired the idle spare after 60 minutes.
- **The SessionStart hook says which id is the conversation.** Its payload carries `session_id`
  and `source`. The spare said `startup`, and the moved conversation said `fork` 236 ms later. A
  /clear sends `clear` (measured on 2.1.294 by `scripts/probe-claude-exit-paths.js`, about 720 ms
  after the command), a `/resume` choice sends `resume`, and a compaction sends `compact` with
  the id unchanged.
- `claude --resume <id>` **continues the same id** in current versions, so "reported id differs
  from stored id" means a move, never routine resume noise.

Kangentic tracks the move at two layers. Neither branches on an agent name. Both ride the
generic `status_file` capability: a `parse_status` that returns a live payload, which
Claude's, Antigravity's, OpenCode's and Kilo CLI's do today (every other `status_file` hook carries only
the events channel, since its `parse_status` returns nothing), and `session_start_parser`, which reads the
hook. Antigravity's parser reports no session id, so it has no `session_start_parser`. An adapter without one
follows every status id change, as before.

1. **Live reconcile.** `process_status_update`'s agent-session-id capture is
   **change-sensitive on the status-file channel**. Its first id-bearing write is the session's
   baseline and needs no hook, so a `--resume` that silently started fresh (a new id with
   `source: startup`) is still followed. After that, `ConversationSwitchGate`
   (`crates/main/activity-engine/tracking/src/conversation_switch_gate.rs`) adopts a different id only once a
   SessionStart whose `source` is not `startup` named it. The session manager hands every events
   batch to `note_session_start_hooks`. Either may land first. A write without a
   confirmation is held and stops before the usage cache, and the hook that confirms it applies
   the held usage at once. A confirmation is spent by the switch it allows, together with every
   older one, so a late write from a move it superseded is not adopted. One naming the current id
   is ignored, so a stale writer can never carry the pointer back. A replaced id returns only
   through a new hook that names it, as an in-terminal `/resume` to an earlier conversation
   sends. A background session's hook needs one more proof, that the conversation moved rather
   than a copy starting beside it ([Claude Code background sessions](#claude-code-background-sessions-bg)).
   An adopted id flows through the existing `recover_stale_session_id` chain to
   rewrite `sessions.agent_session_id` in place. The PTY-output and hook capture channels stay
   strictly **one-shot** (multi-shot output capture would reintroduce the OpenCode
   stale-flag-echo poisoning bug), and any capture closes them, so only the status file may
   later revise the id. The one exception is an adapter with no status id that declares
   `follows_session_start_moves` (Qwen, Kilo CLI, Droid): there a SessionStart that moves the
   conversation to a different id switches it directly, through the same `recover_stale_session_id`
   chain, and the session manager re-points the history tail at the new conversation's file. Qwen
   writes a cleared conversation's chat only at its next prompt, so that attach keeps locating for
   as long as the session runs. Until that prompt the card keeps the old conversation's usage,
   while the id, and so the next resume, already follow the move.
2. **Resume-time reconcile.** `reconcile_resume_agent_session_id`
   (`crates/main/transition-engine/engine/src/resume/resume_id_reconcile.rs`), run at both resume chokepoints
   (the transition engine's start before `migrate_resume_cwd_if_renamed`, and `prepare_agent_spawn` for startup
   recovery), reads the retiring record's own `.kangentic/sessions/<recordId>/status.json` and
   swaps the resumed id when the agent's last report disagrees with the DB. This covers the
   suspend race (suspend closes the status watcher before the CLI exits, so a move in the final
   ~2s can miss the live reconcile) and records from before the fix shipped. For an adapter with
   `session_start_parser` it applies the same rule: the record's own `events.jsonl` must hold a
   SessionStart that moved the conversation to the reported id, because a sibling writer can
   have written the status file last.

The resume-time reconcile is **not** the reverted `canResumeSession` guard. It reads only
Kangentic's own session directory (mock CLIs write no status.json, so mocked E2E resumes no-op
structurally), and it can only swap WHICH id is resumed, never downgrade resume to fresh. Its two
positive checks, the SessionStart hook and `locate_session_history_file` on the reported id (which
guards a crash right after the move), each keep the stored id on a miss, degrading to exactly
the prior behavior.

**A /clear without a hook is not followed.** A scan of 1,557 session dirs from v2.1.187 to
v2.1.220 recorded no `clear` SessionStart, while live runs of v2.1.220 and v2.1.294 sent one.
Status writes were the only fork signal while that question was open. With two writers they
cannot be, so a Claude build whose /clear sends no SessionStart keeps the pre-clear id live and
at resume, and its context bar keeps the pre-clear numbers until the session restarts.

Three accepted consequences, all deliberate: (a) lifetime token rollups partition by
`COALESCE(agent_session_id, id)`, so a forked record's lineage key follows the fork and the
pre-clear leg leaves the rollups (the pre-clear context is what the user chose to discard); (b)
the stitched task transcript view follows the reconciled id, so the pre-clear conversation drops
out of it (the file itself remains on disk under the old id); (c) the conversation retrieval
index keys document identity on `agent_session_id ?? id`
(`crates/main/retrieval/worker/src/conversation/indexer.rs`), so the semantic-search corpus
partitions at the fork the same way as (a): pre-clear chunks stay indexed under the old document
id, and post-fork turns index as a new document. Note for MCP consumers: a task's
`agentSessionId` can rotate mid-session, so do not cache it across turns.

### Claude Code background sessions (`/bg`)

`/bg` (or `/background`) in a task's terminal moves the conversation into a background session
that Claude Code's supervisor runs. Measured on 2.1.316 (2026-10-31), on a live task and in a
`/preview`:

- The supervisor starts through WMI (`claude daemon run --origin transient`, parent
  `WmiPrvSE.exe`), outside the task PTY's process tree, and works in the user's home folder. Each
  background session runs under its own `--bg-pty-host`, in the task's folder, carrying the
  task's `KANGENTIC_TASK_ID`. The supervisor sometimes also starts a pre-warmed spare with the
  task's `--settings` and retires it after 60 idle minutes. Both write the task's status file,
  which is why the [fork reconcile](#mid-session-fork-reconcile-clear-moves-the-conversation-to-a-new-id)
  needs the SessionStart hook.
- The conversation continues under a new id: the old session's SessionEnd fires, then a
  SessionStart with `source: fork` names the new id, and the old transcript's last record,
  `continued-in`, names it too. The task's PTY keeps a `claude agents` client.
- A Kangentic pause closes that client, and the background session keeps running. A plain
  `claude --resume` beside it would put two processes on one conversation.
- `claude agents --json` lists it (`kind: background`, the full `sessionId`, a `pid` while its
  process is alive) in about 220 ms. `claude stop <id>` ends it in about 450 ms through Claude's
  own exit: its SessionEnd hook ran, its process and its pty host were gone, and its conversation
  was kept. `claude daemon stop --any` stops every background session on the machine and is
  never the right tool for one task.
- A fork's transcript holds only its title and name until the background session's first turn.
  Stopped before one, `claude --resume <new id>` answers "No conversation found", while
  `claude --resume <old id>` resumes the whole conversation. A fork that has taken turns holds
  the full history.
- `/fork` starts a background COPY while the terminal keeps the original. Its SessionStart is
  identical to `/bg`'s (`source: fork`, the same fields), but no SessionEnd fires, the terminal
  keeps writing the original id, and the original transcript gets no `continued-in` record. That
  record is the only difference Kangentic can read. `/bg` does not always send a SessionEnd
  either: the live task's `/bg` recorded none.

So a SessionStart with `in_background_session` switches the live session only once
`confirm_background_move` finds the `continued-in` record naming the new id in the
current conversation's transcript, through the path its status reported. The record landed about
2 s before the hook on the live task, so the check runs at once and four more times (1.5, 4, 10
and 30 s later). Until it succeeds, the background session's writes are held like any other
unconfirmed writer's, so a move never proven keeps the pre-move numbers on the context bar until
the next Resume. The resume-time reconcile applies the same check before it follows a status report
from a background session. Measured in a `/preview`: after `/fork`, Kangentic followed the copy
before this check, and stays on the terminal's conversation with it.

Kangentic handles a `/bg` move with three more optional adapter members, all implemented by Claude
(`claude/background/background_sessions.rs`):

1. **Before a resume** (`reconcile_resume_agent_session_id`, at both resume chokepoints),
   `stop_background_session` stops the live background session holding the conversation, then
   `resolve_resumable_session_id` swaps a fork that took no turn for the conversation it continued
   (its `continued-in` predecessor). Measured end to end in a `/preview`: after `/bg` and a
   pause, Resume stopped the background session and resumed the original id, and the agent
   quoted the task's first message. The whole Resume took 1.4 s.
2. **On a terminal transition** (`reap_task_leftovers`, before the leftover reap),
   `stop_background_session` stops it for each of the task's three newest records. The reap would
   otherwise kill it with no exit of its own. It is not gated on "Stop leftover processes",
   because it ends the task's own agent rather than something the agent left running. Measured
   with a Done move after `/bg`: the background session's SessionEnd ran and its process was gone.
3. **For a Command Terminal** (`crates/main/ipc/task-lifecycle/src/command_terminals/command_terminal_background_session.rs`), which has
   no session record, and whose events file is deleted with its session directory.
   `background_session_of` reads the agent's own transcripts instead, with no CLI, and names the
   background session from either side of the move. Claude's names the session the
   conversation's own transcript continues in, while no turn follows that record, or the
   conversation itself when another transcript in its folder ends by continuing in it. `/bg`
   writes bookkeeping after the record (`cost-state`, `file-history-snapshot`, `last-prompt`),
   and a turn after it means a `--resume` of the conversation the move left took it up again. Listing and searching a folder of
   156 transcripts took 6 to 11 ms. The background session's own transcript need not exist: in a
   `/preview` one appeared 1.7 s after the move's record, one left idle for 30 s wrote none, and
   two stopped within seconds had none. So the search starts from the folder the cwd maps to,
   and `resolve_resumable_session_id` reads a missing transcript as one with no turn. On that
   evidence the terminal's end runs `stop_background_session` through the project's configured
   Claude: the leftover reaper starts the stop at the removal, while the registry row still
   names the agent and its place, and the reap waits for it. Measured in a `/preview`: a
   terminal stopped 25 s after `/bg`, and one stopped 37 ms after the live switch with no
   transcript written, each left its background session `stopped` in
   `claude agents --json --all`, the CLI's own stop. Before the search started from the cwd's
   folder, the second case was missed, the reap killed that session, and the CLI listed it
   `failed`. A terminal stopped between `/bg` and the live switch still holds the id the move
   left, and that conversation's transcript names the background session. An Earlier resume runs the stop
   through the spawn's own Claude before the command is built. A quit stops nothing, so this is
   what stops a background session a terminal open at the quit left running, from either row:
   one that took no turn wrote no transcript, and Earlier offers only the conversation it left.
   Measured in a `/preview` after an in-app restart: resuming that row left the background
   session `stopped`, and the start took 1.8 s, against 0.3 s for an ordinary resume.
   A row that is the background session resumes by the id `resolve_resumable_session_id` returns,
   claiming that one too, and refuses with `conversation-open` when another terminal holds it.
   The stop runs before the resolve, so the background session cannot take a turn between the
   two, and a refused start has stopped it already. The CLI's stop keeps its conversation. A
   row the move left keeps its own id, by decision: its transcript holds the conversation up to
   the move, and a background session that took turns has a row of its own beside it. The
   alternative, resuming the background session instead, would open a conversation other than
   the one the row shows. Neither path stops a background session a live terminal holds: the
   terminal `/bg` ran in shows it, and Earlier offers the row the move left while it runs.

The first two run only when the session record's own events file shows the conversation in a
background session (`background_session_holding_conversation`). Either a SessionStart with `in_background_session`
(Claude's `source: fork`) names the stored id, or one names another id that
`confirm_background_move` proves the stored conversation moved to. The second case is a pause or a
Done move between the background session's hook and its first status write, before the live
switch could follow it. A Resume then points the record at the background session, as the status
swap does. An ordinary resume runs no CLI. That matters because Claude Code's docs say
`claude agents` starts the supervisor on demand. The events file is streamed, never held whole,
and a resume reads it once for both of its checks. One stop (list, stop, and the wait for the
listing to show it gone) is bounded at 10 s in all. A terminal transition runs the stops for its
records two at a time, and after 20 s it starts no more of them and goes on to the reap.

A `/fork` copy is never stopped: the record follows the terminal's conversation, and no hook
names that id as a background session.

Decisions:
- The stop happens at the next Resume or terminal transition, not at the pause. The alternative,
  stopping at the pause, would keep a paused task from editing, at the cost of a CLI run on every
  pause of a task that used `/bg`.
- The Resume stops the background session and then runs `--resume`, rather than `claude attach`.
  An attached background session keeps the old record's `--settings`, so its hooks and status
  would land in a session folder Kangentic no longer watches.
- Kangentic does not set `CLAUDE_CODE_DISABLE_AGENT_VIEW`, which would turn `/bg` off for task
  sessions. That would block a Claude Code feature the user chose to use.

## Known gaps

### WSL on Windows

A CLI configured by its `\\wsl.localhost\<distro>\...` path keeps its history in the distro, and Kangentic reads it through the distro's share. Aider is the one whose file sits in the cwd on the Windows drive, read as before. The session row's `cli_target` records the distro home's share path (`homeUnc`) and the agent home overrides the distro's shell sets, such as `CODEX_HOME`. Each parser's locate rebuilds a place from it (`place_from_stored`) and looks under that home: Claude's `~/.claude/projects/<slug>/`, with the slug built from the `/mnt` path the CLI ran in, Codex's `<CODEX_HOME>/sessions/<date>/`, and the Gemini, Qwen Code and Grok folders. `FileWatcher` (`crates/main/pty/lifecycle/src/readers/file_watcher.rs`) tails the file with a one-second poll that runs beside the system's file watch whether or not the native watcher fires, which is why tailing over the share works. Background readers skip a stopped distro, since reading its share would start it (`may_read_place_unattended`). The conversation indexer and the transcript archive read it on a later pass, and the Command Terminal's Earlier list keeps the row without looking. OpenCode is the exception. Its SQLite WAL cannot be read over the share, so Kangentic asks the distro's own CLI (`opencode session list`, `opencode export`), as [OpenCode](opencode.md#wsl) describes. A Windows CLI run through a WSL shell has no `cli_target`, and its files stay in this machine's home, where they are read as before.

Two gaps remain. A worktree rename does not move a cwd-keyed CLI's history in a distro, such as Claude's. [Migrate-on-resume](#migrate-on-resume-after-a-worktree-rename-not-the-canresumesession-guard) logs and skips it, so that resume reports "No conversation found". Project relocation (`on_project_relocated`) also rewrites only this machine's files. For an OpenCode session in a distro, the Conversation viewer gets no pages and handoff gets no history file.

### Remote SSH sessions

The reader that follows a history file for the model and token figures stays off for a session on a host. The relay copies the transcript to this computer, for the conversation viewer, the search index and the ledger, and a resumed session's copy would read as fresh usage. See [Transcripts](../../platforms/ssh-remote.md#transcripts).

### Claude Code background sessions

Gaps that remain in how Kangentic handles a Claude background session
([Claude Code background sessions (`/bg`)](#claude-code-background-sessions-bg)):

- A paused task's background session keeps working until the task's next Resume or terminal
  transition, which stop it. The pause itself does not, by decision (above).
- The startup sweep of archived and To Do tasks does not stop one, by decision. A task reaches
  those lanes through a transition that already stopped it, so the sweep could only catch a stop
  that failed, and it would run the CLI at every launch for that.
- `claude stop` and `/fork` were measured on Windows only. A Claude in a WSL distro is listed and
  stopped through the distro, and its move check reads the transcript in the
  distro's home, both unmeasured. macOS and Linux are unmeasured.
- A terminal transition stops a background session through the project's configured Claude.
  A record whose Claude ran somewhere that path no longer reaches (the CLI path changed since) is
  not found in the listing, and the reap ends that session with no exit of its own.
- A fork that took no turn resumes by its predecessor only when the predecessor's transcript is
  in the fork's own project folder. A conversation started in the project root and moved from a
  worktree is not found, and that resume answers "No conversation found" as before.

### First-session race

If a task completes in less than ~1 second (before the PTY scraper captures the session UUID), the history file watcher never starts and the card never shows telemetry. See the backlog task "Zero-latency telemetry pill for Codex/Gemini" for a potential pre-snapshot + claim-registry design that eliminates this window. Gemini no longer has the race: it starts under the id the spawn chose (`--session-id`), so its reader attaches at spawn.

## Adding a new agent with a session history file

1. Write a parser module in the agent's own crate, below `crates/main/agent/adapters/`.
2. Implement `SessionHistoryHook` (`locate()`, `parser()`, `is_full_rewrite()`, which is true for an
   agent that writes the whole file again) and return it from `session_history()` of the agent's
   runtime in `crates/main/agent/bridge/src/agents/`.
3. Write recording tests in that crate's own test folder, with made-up history lines.
4. Document the file format in this doc.
5. Ensure one of the session id capture paths of `SessionIdStrategy` (hook, output, or folder scan) delivers a session ID that appears in the history filename - this is how we locate the file.
