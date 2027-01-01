---
type: Reference
title: Auto-name (summarize)
description: How summarize names tasks and Command Terminals on the Automation agent, the per-agent title invocations (answer run or run_cli_print_summarize), the 30 second automatic rename, the hourly rate limit and the asked-task set, and how to add summarize to a new adapter.
tags: [agents, auto-name]
sources:
  - resource: crates/main/agent/common/src/agent/prompt/auto_name.rs
  - resource: crates/main/agent/common/src/agent/cli/cli_print.rs
  - resource: crates/main/agent/launch/src/answer.rs
    title: answer-run output parsing
  - resource: crates/main/agent/launch/src/launch/summarize_slots.rs
  - resource: crates/renderer/app/src/main_window/auto_name_scheduler.rs
  - resource: crates/renderer/components/common/src/text/name_from_prompt_button.rs
---
# Auto-name (summarize)

Suggests a task title from the task description, and names a Command Terminal from its first prompt, via each adapter's optional `summarize` method. Both run on the **Automation agent** (Settings > Workflows, `AppConfig.automation`), at its model and effort, never on the project's default agent: the project default was Opus at xhigh, the top tier for four to eight words. With no Automation agent, or one whose adapter has no `summarize` (Warp has no headless run; Aider and Ollama have headless answer runs but no summarize yet), naming is off: the page hides the button and never schedules the automatic rename, a Command Terminal keeps "Command Terminal N", and the core's handler refuses the call. A Command Terminal the user renamed (`session:renameTransient`) is never named: the namer returns before it spends an agent call or a rate-limit slot on it. The page and the core read the same predicate, `naming_agent_ready` (`crates/shared/content/src/retrieval/answer_agent.rs`), and the core resolves the agent through the resolver Condition checks use (`crates/main/automations/src/automation_agent.rs`), so the detection cache and the effort rule exist once.

## Surfaces

- **`<NameFromPromptButton>`** (`crates/renderer/components/common/src/text/name_from_prompt_button.rs`) is a square Sparkles icon button placed alongside the title input (not inside it). It exposes a `use_name_from_prompt_available()` function and is used by `NewTaskDialog` and `TaskDetailEditForm`. The button shows only when the Automation agent can name tasks (`naming_agent_ready`) and the description is non-empty.
- **Automatic rename** (`crates/renderer/app/src/main_window/auto_name_scheduler.rs`, scheduled from `crates/renderer/app/src/app.rs`) runs once per placeholder-titled task (`fix`, `wip`, etc., or empty), 30 seconds after its agent starts, in any project. It generates a title and applies it at the agent's next idle moment, never mid-turn, because the save also renames the task's branch and a branch cannot move under a running agent. It skips the save if the user renamed the task meanwhile. A timed "Task renamed" toast follows, only for the open project, and a click on it opens the task. The "already named" set is persisted in `autoNameAskedTaskIds` in the settings (drained on task delete), written only once a task proves nameable, so a restart never renames a task twice. The request carries the task's project and task ids, read when it was scheduled.

## Implementation

Implementations live next to each adapter. The run's `cwd` is the shared answer home (`ensure_answer_home_directory`), never the project: a title needs nothing from the repository, and a project root loads the agent's instructions into every call. Two shapes:

- **On the answer run.** Gemini, Copilot and OpenCode call their own `answer_from_context` with `build_summarize_prompt` and clean the reply with `title_from_answer` (`crates/main/agent/common/src/agent/prompt/auto_name.rs`). That run already carries the agent's read-only flags and removes the session it leaves, so naming gets both from one place. Each was measured turning the title prompt into a clean title there (2026-10-13: Gemini 3.6 s, OpenCode 7.1 s, Copilot 8.0 s). It runs under the answer run's 120 s bound rather than the title runner's 15 s.
- **On the title runner.** The rest call `run_cli_print_summarize` (`crates/main/agent/common/src/agent/prompt/auto_name.rs`), the title shape of the headless runner (`run_cli_print`, `crates/main/agent/common/src/agent/cli/cli_print.rs`). Each takes the model (and effort, where its answer run has one) and trust flags its own `answer_from_context` uses, plus those of that run's read-only and no-session flags that leave its mode alone. A mode change waits for a title measured in that mode: Antigravity's plan-mode answer run, given the title prompt, searched the web twice, tried a shell command and came back empty after 41 s and 36k tokens. Codex, Cursor, Grok, Qwen and Kimi could not be measured on the machine that tried (logged out, an outdated CLI, a provider error, no model set), so Cursor still runs with write tools and keeps its chat, and Kimi's `-p` rejects `--plan` and keeps its session. Grok names its title run's session with `-s <uuid>` (a headless flag its 17-sessions.md documents) and removes that session's folder afterwards, built from the docs and not yet run against a Grok.

| Agent | Invocation | Prompt delivery |
|-------|-----------|-----------------|
| Claude | `claude --print --no-session-persistence --permission-prompts none --tools '' --strict-mcp-config --settings <file> --output-format json [--model] [--effort]`, the answer run's flags (`answer_args`), with no plan mode, which rerouted a Haiku request to Sonnet | stdin |
| Codex | `codex exec --skip-git-repo-check --sandbox read-only --ephemeral [--model]` | stdin |
| Gemini | Its answer run: `gemini --skip-trust --output-format stream-json --approval-mode plan --session-id <uuid> [--model]`, the chat removed after | stdin (non-TTY headless) |
| Qwen Code | `qwen --output-format text --chat-recording=false [--model]` | stdin (non-TTY headless) |
| OpenCode | Its answer run: `opencode run --agent plan --format json --pure [--model]` on OpenCode 1. OpenCode 2 has no `--pure`, so it runs `--standalone` in its place, with the inline config denying `shell` and `edit`. The session is deleted after (with `--standalone` on V2) | stdin |
| Kilo CLI | Its answer run: `kilo run --agent plan --format json --pure [--model]` with `KILO_NO_DAEMON=1`, then `kilo session delete` | stdin |
| Kimi | `kimi [--model] --output-format stream-json -p <prompt>` | argument |
| Cursor | `agent --trust --output-format text [--model] -p "<prompt>"` | positional arg |
| Droid | `droid exec -o text [--model] [-r] "<prompt>"` | positional arg |
| Copilot | Its answer run: `copilot --silent --output-format json --stream off --session-id <uuid> --no-ask-user [--model] [--reasoning-effort]`, the session folder removed after | stdin |
| Grok Build | `grok --output-format plain --deny Write --deny Edit --deny Bash --no-subagents --disable-web-search --no-memory [--model] [--reasoning-effort] -s <uuid> -p "<prompt>"` (the `-s` session folder removed after) | positional arg |
| Antigravity | `agy -p "<prompt>" --output-format json [--model] [--effort]` through a hidden PTY (`agy -p` hangs without a TTY, upstream #318); runs in a pre-trusted scratch cwd so it never touches the project workspace's `agy -c` mapping. It removes the conversation the run made and reports the result's `usage` | flag arg |
| Warp | (no headless run) | n/a |
| Aider | (headless answer run only; summarize not wired) | n/a |
| Ollama | (headless answer run only; summarize not wired) | n/a |
| Goose CLI | Its answer run: `goose run -i - --no-session -q [--model]` with `GOOSE_MODE=chat` (no tools). Built from Goose's docs, not run against an installed Goose | stdin |

## Configuration knobs

- `autoNameAskedTaskIds` (a list of task ids) - persisted "don't re-ask" set, drained when a task is deleted (`drain_auto_name_asked_ids` in `crates/main/ipc/task-lifecycle/src/cleanup/task_delete.rs`, reached from the single delete, a workflow delete's never-started deletions, and the bulk delete handler in `task_crud.rs`).
- `autoNameRateLimitPerHour` (default 60, 0 disables) - sliding-window cap on summarize CLI calls per hour. One window is shared by task titles (`agent:summarize`) and Command Terminal names (`crates/main/agent/launch/src/launch/summarize_slots.rs`).

## Verification

`node scripts/probe-summarize.js` runs each detected adapter's `summarize()` against a sample description and reports success, timeout or format issues. It loads the adapters of the Electron build (`.vite/build/main.js`), so it shows what an upgraded agent CLI does with 0.74.0's invocation. The app's adapters are held to those by their recordings.

## Adding summarize to a new adapter

First run the title prompt through the adapter's own `answer_from_context` against the real CLI, in an empty folder. If it comes back as a clean title, `summarize` calls it with `build_summarize_prompt` and cleans the reply with `title_from_answer`, and the answer run's read-only flags and cleanup come with it. If it explores, comes back empty or runs long, call `run_cli_print_summarize` instead and choose its arguments, how the prompt is delivered and how the title is taken from the output.
