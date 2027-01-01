---
type: Reference
title: Diagnostics tools
description: "Read-only MCP tools for debugging Kangentic itself: query_db under query_only, tail_logs, get_recent_crashes, get_process_metrics, get_ipc_log (needs developer.recordIpcTraffic) and list_worktrees with ahead and behind counts."
tags: [mcp, diagnostics, logs]
sources:
  - resource: crates/main/agent/mcp-http/src/tools/diagnostics_tools.rs
  - resource: crates/main/agent/mcp-http/src/tools/session_tools.rs
    title: kangentic_query_db registration
  - resource: crates/main/agent/commands/src/board/query_db.rs
  - resource: crates/main/diagnostics/src/logs/log_mirror.rs
    title: The log files
  - resource: crates/main/diagnostics/src/crashes/crash_capture.rs
    title: The crash records
  - resource: crates/main/diagnostics/src/logs/ipc_recorder.rs
    title: The IPC log
  - resource: crates/main/git/worktrees/src/state/worktree_list.rs
    title: kangentic_list_worktrees enumeration
  - resource: crates/main/diagnostics/src/memory/process_metrics.rs
    title: kangentic_get_process_metrics snapshot
  - resource: crates/main/diagnostics/src/memory/process_list.rs
    title: Which processes are the app's
---
# Diagnostics tools

The logs, crashes, IPC traffic and process metrics are Kangentic's own, on the user's computer. Each answer carries `location: 'local'`, and on a project on an SSH host the text says so, so an agent there does not read them as its own machine's.

## kangentic_query_db

Run a read-only SQL query against the project database. The connection uses `PRAGMA query_only = ON` to prevent any write operations. Rows are returned as stored, so on a project on an SSH host a final line says what `worktree_path` and `cwd` hold: this computer's stand-in, and which folder that is on the host.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `sql` | string | Yes | SQL query to execute. A `SELECT`, `PRAGMA` or `WITH` statement |
| `project` | string | No | Query another project's database (name or UUID). |

It returns up to 100 rows as a markdown table. A cell is cut at 20,000 characters when the result
is one row, which is how an agent reads a long value such as a run's detail or a description, and
at 1,000 across several rows. When any cell was cut, the last line names the columns and says to
select one row or use `substr(column, start, length)`. The flat 120-character cut before task #952
cut the very values an agent asked for.

The app's SQLite is not built like 0.74.0's. One value may be 1 GB, where 0.74.0 stops at about 512 MB, and
`DELETE ... LIMIT` and `UPDATE ... LIMIT` are syntax errors. The connection refuses a write in both.

The tool description also tells the agent that each `sessions` row is one run of a conversation
and that a resume adds a row. `total_cost_usd` and `total_duration_ms` are cumulative for the whole
conversation as of that run, so the latest row of an `agent_session_id` is its total, never a SUM
across its rows. It lists `isolated_swimlane_id` and `start_head_sha` among the `sessions` columns.

## kangentic_tail_logs

Read recent lines from the kangentic console log at `<projectRoot>/.kangentic/logs/<YYYY-MM-DD>.log`, merged with the app's global fallback at `<configDir>/logs/<YYYY-MM-DD>.log` (where the app writes its log while no project is open, so a global subsystem such as the mobile bridge keeps its trace across the gap). The two files are combined and sorted by timestamp before the filters apply. Errors and warnings are always captured; `info`, `debug`, and `log` levels are captured only when `developer.persistConsoleLogs` is on. A line of the page carries `source: "renderer"` and `error`, `warn`, `info` or `debug`. A line of the core carries `source: "main"`, and its information lines have the level `log`, so a `level: "log"` filter matches the core's lines only. Nothing writes `preload`, because the app has no preload script. Useful for diagnosing "the action didn't work" or following up on an error line. Returns formatted text lines plus structured `items: LogEntry[]` for typed access.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `date` | string | No | Log date in `YYYY-MM-DD` format. Defaults to today (UTC). |
| `since` | string | No | Return only entries at or after `since` (ISO 8601). Compared as a time, so a bound with no milliseconds keeps the rest of its second and any offset works; one that is not a time is refused. |
| `level` | `error` \| `warn` \| `info` \| `debug` \| `log` | No | Filter by log level. |
| `source` | `main` \| `renderer` \| `preload` | No | Filter by log source. `main` is the core, `renderer` the page. |
| `limit` | integer | No | Maximum entries to return. Default 200, max 2000. |
| `project` | string | No | Project selector (name or UUID). Defaults to URL-path project. |

## kangentic_get_recent_crashes

List recent crash records from `<projectRoot>/.kangentic/logs/crashes/` (falling back to the app's own config directory for a crash recorded with no project open). Each record contains the timestamp, kind, stack, and version info captured at crash time. Always-on capture - no toggle required. The kinds keep 0.74.0's names: `main-uncaught-exception` (a panic in the core, with its backtrace, or a step of the program that failed with nobody to catch it), `main-unhandled-rejection` (work of the core that failed with nobody waiting for it, such as opening a project whose database is broken), `renderer-window-error` and `renderer-unhandled-rejection` (an error of the page), and `render-process-gone` and `gpu-process-gone` (a process of the web view ended). The tool's description also names `preload-error`, which the app does not write. The stack is not source-mapped. In the versions, a record of the core has the app version, and every other entry reads unknown.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `limit` | integer | No | Maximum records to return. Default 10, max 50. |
| `sinceTs` | string | No | Return only crashes at or after `sinceTs` (ISO 8601), compared as a time. One that is not a time is refused. |
| `project` | string | No | Project selector. |

## kangentic_get_process_metrics

Live snapshot of memory + CPU usage of each process of the app, plus version and uptime. Useful when investigating "why is kangentic slow / heavy" or filing a bug report. It is read on demand, is not project-scoped, and has no parameters.

The list holds the programs that run from the app's own file and the web view's processes below them (`crates/main/diagnostics/src/memory/process_list.rs`). Each entry's `type` keeps Electron's words. The core is `Browser`, the page's process `Tab`, the graphics process `GPU`, and the rest `Utility`. A `name` tells the utilities apart: `window`, `terminals`, `search-worker`, `embed-worker`, `dictation-worker`. Sizes are in KB. `privateBytes` is the Windows commit figure and is there on Windows only. `peakWorkingSetSize` equals `workingSetSize`, because the highest size is not read. `versions.electron`, `node` and `chrome` are empty.

`main` is the core. `rssBytes` is its working set. `heapTotalBytes`, `heapUsedBytes`, `externalBytes` and `arrayBuffersBytes` are 0, because the app has no JavaScript heap. `main.descriptorTable` is the lowest free slot in the core's file descriptor table, a floor on how many descriptors the core holds: `now`, read for this snapshot, and the probe's `latest` reading and the run's `peak`. A reading is `full` when the open found no free slot, and `latest` and `peak` are null before the probe's first reading. The probe reads every 5 minutes (`crates/main/diagnostics/src/memory/descriptor_table.rs`), so a number that climbs over a session points at a descriptor leak. On macOS and Linux `main.descriptorTable.kinds` counts the descriptors the core holds now by kind (`socket`, `pipe`, `eventfd`, `epoll`, `inotify`, `anon_other`, `memfd_shm`, `file`, `char_device`, `other`), so a climb can be traced to sockets, pipes or files. It is null on Windows and when the listing cannot be read.

## kangentic_get_ipc_log

Read recent IPC traffic from `<projectRoot>/.kangentic/logs/ipc-<YYYY-MM-DD>.jsonl`. Each entry has `channel`, `args`, `result`, `durationMs`, and (on failure) `error`. A `channel` is the name of a message (`crates/shared/types/src/ipc.rs`). A request of the page to the core leaves `direction` absent. A message the core pushes to the page (e.g. the `task:createdByAgent` board-invalidation events) sets `direction: "out"`, and a push dropped because the window was gone carries an `error` with name `PushDropped`. Only available when `developer.recordIpcTraffic` is on. Only channels that carry what an agent on the board can see anyway keep their `args` and `result` (`SAFE_CHANNELS` and `SAFE_PUSH_CHANNELS` in `crates/main/diagnostics/src/logs/ipc_recorder.rs`). Every other channel, settings writes, MCP config and auth among them, is stored as `{ redacted: true, channel }`. An oversized `args`/`result` payload (e.g. a large list) is stored as `{ truncated: true, serializedChars, preview }` instead of the full value, keeping each log line small. A payload far over the 32 KB cap is counted, not serialized, and the count stops at the cap: its marker carries `atLeast: true`, and `serializedChars` is then a lower bound. Recording a 2.2 MB task list in full cost 0.74.0's main process up to 5 ms a call.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `date` | string | No | Log date in `YYYY-MM-DD` format. Defaults to today (UTC). |
| `since` | string | No | Return only entries at or after `since` (ISO 8601), compared as a time. One that is not a time is refused. |
| `channel` | string | No | Filter to a single IPC channel (e.g. `task:create`). |
| `limit` | integer | No | Maximum entries to return. Default 200, max 2000. |
| `project` | string | No | Project selector. |

## kangentic_list_worktrees

Enumerate worktrees for one or every registered project. Each `WorktreeRecord` carries path, branch, the base branch its work is based on (`baseRef`: the task's own base, else the base it was cut from, else the project default; the main checkout included), dirty flag, commits ahead/behind that base (measured against `origin/<base>` first, then the local ref; the branch's own upstream only when no base resolves, which then says how current the branch is with its own remote rather than with the base), and last-commit timestamp. Pure read-only and never fetches: the counts are as current as the remote-tracking refs, which the background fetch scheduler keeps refreshed for the focused project. Useful for finding a task's branch, locating dirty work, or checking whether a tree is behind the base it was cut from.

Git runs in the terminal host, four or five runs per worktree, four worktrees at a time, so a walk does not hold the core. Those processes still add up across many projects, so pass `project` when one project is enough.

Each project and record carries `location`. On a project on an SSH host, `projectPath` and each `path` are the host's, with `shellFolder` and `localPath` for this computer's stand-in, and the facts are the host's git's. A worktree outside the project's folder, which a person made by hand, has no stand-in, so only what `git worktree list` printed is known of it. A host that cannot answer leaves `worktrees` empty and sets `error` on that project, which says nothing about what the host holds, and the walk goes on to the other projects.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `project` | string | No | Project selector. When omitted, enumerates worktrees across every registered project. |
