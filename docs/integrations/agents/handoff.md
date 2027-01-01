---
type: Reference
title: Cross-agent handoff
description: "How a task moved to a column with a different agent gets the source agent's native session file passed by path: the three trigger conditions, the prompt wording, the handoffs table, the per-column passthrough toggle, and which TUI agents have a transcript cleaner."
tags: [handoff, agents, session-history, transcripts]
sources:
  - resource: crates/main/agent/adapters/codex/src/handoff/session_history_reference.rs
  - resource: crates/main/agent/adapters/codex/src/handoff/transcript_cleanup.rs
  - resource: crates/main/ipc/task-lifecycle/src/agents/agent_spawn/handoff.rs
  - resource: crates/main/db/repositories/src/handoffs.rs
  - resource: crates/main/db/database/src/schema.rs
    title: handoffs table
  - resource: crates/main/transition-engine/engine/src/spawn/agent_resolver.rs
---
# Cross-agent handoff

When a task moves to a column with a different agent (e.g. Claude Code to Codex), Kangentic locates the source agent's native session history file and passes its path to the target agent. This enables seamless continuation across different AI coding tools without losing progress.

## Overview

The handoff system uses a **session history passthrough** approach: instead of manufacturing a synthetic context document, it locates the source agent's native session file on disk and tells the target agent to read it directly.

| Component | File | Purpose |
|-----------|------|---------|
| Session History Reference | `crates/main/agent/adapters/codex/src/handoff/session_history_reference.rs` | Builds the prompt pointing the target agent to the session file |
| Transcript Cleanup | `crates/main/agent/adapters/codex/src/handoff/transcript_cleanup.rs` | Shared utilities for cleaning PTY transcripts |
| Handoff Repository | `crates/main/db/repositories/src/handoffs.rs` | Stores handoff audit trail in the database |

## When Handoff Triggers

`resolve_target_agent()` in `crates/main/transition-engine/engine/src/spawn/agent_resolver.rs` calls a start a handoff when both hold:

1. The task has a previous agent (`task.agent` is set)
2. The resolved target agent differs from `task.agent`

The history is passed when the column's toggle is on too ([Turning the handoff off](#turning-the-handoff-off)). An earlier session is not required. Without its
file the new agent is told that there is none.

If `task.agent` is null (fresh task, never spawned), no handoff occurs even if the target column has an agent override.

## Handoff Flow

```
Task moves to column with different agent_override
    |
    v
resolve_target_agent() detects isHandoff=true
    |
    v
The spawn enters the handoff path (ipc/lifecycle, agent_spawn/handoff.rs)
    |
    v
Locate source agent's native session file:
    |--- Claude: ~/.claude/projects/<slug>/<sessionId>.jsonl
    |--- Codex:  ~/.codex/sessions/<YYYY>/<MM>/<DD>/rollout-<ts>-<uuid>.jsonl
    |--- Gemini: ~/.gemini/tmp/<projectDir>/chats/session-<time>-<first 8 of id>.jsonl (legacy .json)
    |--- Aider:  <cwd>/.aider.chat.history.<sessionId>.md
    |
    v
build_session_history_reference() creates prompt with file path
    |
    v
The transition engine starts the target agent with:
    - session history prompt prepended to the task prompt
    - agentOverride set to target agent
    |
    v
Post-spawn: handoff DB record updated with target session ID
```

## Session History File Locations

Each agent adapter implements `locate_session_history_file(agent_session_id, cwd)` to find the native session file. The full per-agent table (file patterns + lookup methods for all 15 supported adapters) lives in [Session History File Location](adapter-interface.md#session-history-file-location); maintained there as the single source of truth.

## Prompt Delivery

`build_session_history_reference()` in `crates/main/agent/adapters/codex/src/handoff/session_history_reference.rs` builds a prompt that points the target agent to the source session file:

```
You are continuing work on this task that was previously handled by Claude Code.
Read the prior session history for context on what was done, decisions made, and current state.

<handoff_context>
  <source_agent>Claude Code</source_agent>
  <session_history_path>/home/user/.claude/projects/slug/session-id.jsonl</session_history_path>
</handoff_context>
```

For a target agent that Kangentic's MCP server is wired into (any adapter that declares `kangenticMcp`, not only Claude, except one whose first turn has no MCP tools, `kangenticMcpMissesFirstTurn`), it also says before the block: "You can also use the `kangentic_get_session_history` MCP tool to read the prior session content directly."

When the source agent has no session file to point at (Oz and Ollama return none, Goose has one only on an SSH host, and Aider has none until it writes the session's `.aider.chat.history.<id>.md`), the prompt falls back to: "No session history file is available. Check `git log` for prior changes on this branch."

The prompt is built entirely by `build_session_history_reference()` with no per-adapter customization needed.

## Database Storage

Handoff records are stored in the `handoffs` table for audit trail:

| Column | Type | Purpose |
|--------|------|---------|
| `id` | TEXT PK | Unique handoff ID |
| `task_id` | TEXT FK | Task being handed off |
| `from_session_id` | TEXT FK | Source session (nullable) |
| `to_session_id` | TEXT FK | Target session (filled post-spawn) |
| `from_agent` | TEXT | Source agent name |
| `to_agent` | TEXT | Target agent name |
| `trigger` | TEXT | What caused the handoff (`column_transition`) |
| `session_history_path` | TEXT | Absolute path to source session file (nullable) |
| `created_at` | TEXT | ISO timestamp |

## MCP Access

Claude Code sessions can access handoff metadata via the `kangentic_get_handoff_context` MCP tool, which returns the session history file path and handoff metadata. The `kangentic_get_transcript` tool provides structured access to session transcripts for Claude, Droid, Codex, Gemini, Qwen, Kimi, OpenCode, Kilo, Grok, Antigravity, Cursor, Copilot, and Goose sessions, and for Aider from the session's own chat history file (other agents fall back to raw scrollback). See [Session tools](../mcp-server/session-tools.md) for details.

## Turning the handoff off

Each column has a toggle "Hand off context when the agent changes" (default: **off**). When it is off, cross-agent transitions still detect the agent change and spawn the correct target agent, but no session history is passed - no file location, no handoff DB record. The new agent receives only the task title and description. When it already has an earlier conversation on this task that can be resumed, it resumes that conversation instead.

This is useful for workflows where independent review is desired. For example, a "Code Review" column with `agent_override` set to a different agent can disable passthrough so the reviewing agent assesses the code without being influenced by the previous agent's conversation or reasoning.

The toggle is a per-column setting in the Column Manager, on the Sessions card. The underlying DB field is `handoff_context` on the swimlanes table.

## Per-Agent Transcript Cleanup

A handoff names the agent's own session file, so nothing calls the cleaners below but their tests, as in 0.74.0.

TUI agents (Claude Code, Codex CLI, Gemini CLI, Qwen Code, Aider, Kimi Code, Droid, OpenCode, Kilo CLI, Grok Build, Antigravity CLI, Goose CLI) produce raw PTY output with agent-specific rendering artifacts. Antigravity's cleaner captures the last turn only (its responses carry no marker glyph, the same limitation as Gemini's redraw model). `crates/main/agent/common/src/agent/prompt/handoff.rs` has the shared functions (`filter_noise_lines`, `finalize_transcript`) the per-adapter cleaners use. The `clean_transcript_for_handoff` dispatcher (`crates/main/agent/adapters/codex/src/handoff/transcript_cleanup.rs`) routes by source agent id to the matching cleaner and falls back to `finalize_transcript` for an unknown id. Each agent's cleanup lives in its adapter crate, below `crates/main/agent/adapters/`.

GitHub Copilot CLI is also a TUI agent but does not yet have a cleaner of its own, so its handoff transcripts may contain rendering artifacts until one is added. Cursor CLI, Oz CLI (Warp) and Ollama stream plain text output (no alternate screen buffer) and do not need per-adapter cleanup. Goose CLI also draws inline, but its cleaner drops the startup banner and the context bar it prints after a turn, keeping the whole conversation since Goose has no prompt glyph to find the last turn by. Its patterns come from Goose's source, not a captured session.

## See Also

- [Agents](index.md) - Adapter interface, per-agent CLI details
- [Sessions](../../architecture/sessions/index.md) - Spawn flow, suspend, resume
- [Database](../../database/index.md) - Schema for handoffs table
- [MCP Server](../mcp-server/index.md) - `kangentic_get_handoff_context` and `kangentic_get_transcript` tools
