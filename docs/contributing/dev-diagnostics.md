---
type: Reference
title: Dev diagnostics
description: "What the developer diagnostics of a build with the tools cost the core and the budget that holds them to it, what the stall watcher writes down now that there is no profiler of processor time, and the per-launch lag journal that keeps stalls, spikes, slow spans and the startup timeline readable after a restart."
tags: [contributing, diagnostics, performance, devtools]
sources:
  - resource: crates/devtools/main/src/lag/stall_profiler.rs
    title: What is written down for a stall
  - resource: crates/devtools/main/src/lag/budget.rs
    title: The cost budget
  - resource: crates/devtools/main/src/lag/journal.rs
    title: The journal's files and records
  - resource: crates/devtools/main/src/lag/reader.rs
  - resource: crates/devtools/main/src/lag/host.rs
  - resource: crates/main/diagnostics/src/lag/event_loop_lag.rs
    title: The lag monitor and its record sink
  - resource: crates/main/diagnostics/src/logs/log_mirror.rs
    title: Console log persistence, the core's and each window's
  - resource: crates/main/diagnostics/src/logs/ipc_recorder.rs
    title: Message recording and its payload cap
  - resource: scripts/measure-diagnostics-cost.mjs
---
# Dev diagnostics

A build with the feature `devtools`, which every preview is, runs a set of diagnostics that a build for users does not have. Work goes on in such a build all day, so each of them has to be cheap enough to leave on, and what they record has to still be there when a question comes up later. This page covers the budget that keeps them cheap and the journal that keeps their records.

They watch the core's own thread: the one that answers the window's messages and runs the services. Work that blocks belongs on another thread, and a hold of this one is what a person notices.

## The diagnostics

| Diagnostic | Switch | What it costs the core |
|---|---|---|
| Lag monitor (`crates/main/diagnostics/src/lag/event_loop_lag.rs`) | Always on in a build with the tools | A 100 ms timer and a 1 ms delay histogram |
| Stall profiler (`crates/devtools/main/src/lag/stall_profiler.rs`) | `developer.stallProfiler`, on by default | One look a second, a summary per stall |
| Spawn tracer (`crates/devtools/main/src/spawn_tracer.rs`) | Always on in a build with the tools | One timing per program the core's thread starts itself |
| Message recording (`crates/main/diagnostics/src/logs/ipc_recorder.rs`) | `developer.recordIpcTraffic` | One serialized line per message |
| Console log persistence (`crates/main/diagnostics/src/logs/log_mirror.rs`) | `developer.persistConsoleLogs` for info, debug and log lines. Errors and warnings are always kept | One serialized line per line kept, the core's and each window's |
| Lag journal (`crates/devtools/main/src/lag/journal.rs`) | Always on in a build with the tools | One serialized line per record |

Each one times its own work under a `diag:<name>` label. The lag monitor counts every span per label for the whole run, so the cost of each diagnostic is a number the app holds about itself, on the real workload. A crate that does not depend on the monitor opens a `tracing` span with the label as its name, and `crates/main/diagnostics/src/lag/span_layer.rs` times it the same way.

The spawn tracer knows the program and not who asked for it: every caller reads `unknown`. Most programs are started by the terminal host, which has its own spans.

## The budget

`crates/devtools/main/src/lag/budget.rs` turns those counts into a verdict, and the lag report carries it as `diagnostics`. Every read of `kangentic_devtools_event_loop_lag` is therefore a budget check.

- **No diagnostic work holds the core for 16 ms or more.** That is one frame at 60 Hz and the lag monitor's own line for a slow span.
- **All diagnostics together stay under 0.1% of the core's time.** The share is judged once the run is 10 minutes old, because a start is all bursts.
- **A delay of 75 ms or more in a window marked `stall-profiler` has a stall behind it.** The profiler notes the delay window that follows each summary. A long delay there is fine when it reacted to a real stall, and a defect when it fired on less.

`node scripts/measure-diagnostics-cost.mjs` prints the verdict for a running preview. It exits 0 when the budget holds, 1 on a violation, and 2 when no preview answers or an option is wrong. `--instance=<path>` reads another checkout's preview, `--port=<n>` skips the lockfile, and `--json` prints the verdict as JSON. `--watch=<minutes>` adds the processor share over a stretch of time.

### Measured

Ten minutes with a window open and every tool played, on 2026-12-26, while builds ran on the same computer: 38 ms on the core's thread, 0.006% of the time. The longest hold was 15 ms, one of the journal's 45. No other hold reached 4 ms.

Two lessons of 0.74.0 are built in:

- **A payload is counted only as far as the cap.** Recording once serialized every answer whole to learn whether it was over its 32 KB cap, which cost up to 5 ms for a task list of 2.2 MB. It counts to the cap and stops, which costs about 0.02 ms.
- **The page sends its lines to the core itself** (`crates/app/src/page/log.rs`), the errors nobody caught included. What a Browser pane's page and its popups print is not kept, because their console is the user's own app's.

## The stall profiler

Labelled spans name the work someone thought to wrap. For each stall of 75 ms or more this writes down when it was, how long it took and which labelled spans ran in it, into the lag report as `stallProfiler.profiles`.

It has no profile of the processor. 0.74.0 kept one of V8's running and saved it for each stall, with the heaviest functions. Rust has no such profiler, so a stall in code nobody labelled is a duration without a cause: put a span around the suspect and look again. The tools say so when they are asked for a profile. The switch and the fields kept their names.

75 ms is the lag monitor's line for a spike, so every recorded spike can have a summary. On Windows a timer ticks every 15.6 ms, so under about 65 ms the delay that is read and the time that was busy disagree. Stalls less than five seconds apart share one summary.

A reading is reset only after a delay it has reported. One that is reset on every look misses a stall that begins within one timer tick of it.

## The lag journal

A restart erases what is only in memory. When a freeze at the start of 0.74.0 was looked into, 18 of the last 19 starts had nothing left to read. So every record is also written to disk as it happens, one JSON line each, through the queue that the logs use. A launch owns two files under `<configDir>/logs/lag/`, named by its start time and process id:

- **`<launch>.launch.jsonl`** holds the header, the startup timeline and every record of the first five minutes. It is never rotated, so a run that lasts a week still has its launch.
- **`<launch>.jsonl`** holds everything after, rotated at 8 MB with one older slice kept as `.1`.

The newest 30 launches are kept.

| Record | From |
|---|---|
| `launch` | The header: versions, platform, and which Developer diagnostics were on |
| `startup` | The startup timeline's marks, in ms since process start |
| `spike` | A stall of 75 ms or more: the core's, the terminal host's, the page's |
| `span` | A labelled span of 16 ms or more: the core's, and those the terminal host and the search worker hand on |
| `window` | A 10 s delay window, when it held a block of 25 ms or more or carries a note. Every window, during the launch's first five minutes |
| `stall` | A stall profiler summary |
| `long-frame` | A long animation frame of the page with its scripts |
| `exit` | A clean quit |

Each record carries the process it is about. They still say `main`, `pty-host`, `worker` and `renderer`, as in 0.74.0. The core's and the terminal host's are written as they happen. The core takes the page's new records over the debugger of the inspection server, every 30 seconds. With that server off, and on macOS and Linux, where the core cannot drive its own page, the page's records stay in the page.

### Reading a launch back

`kangentic_devtools_event_loop_lag` lists the launches on disk as `launches`. Pass `launch` (`previous`, `current`, or an id from that list) to read one back in place of the live report, with `since` and `until` to narrow the time range and `limit` to cap each list. The files are read away from the core's thread, so reading megabytes of journal is not itself a stall.

`node scripts/measure-diagnostics-cost.mjs --launch=previous` prints a launch's startup timeline, stalls and worst spikes. The files are plain JSON lines, so they can also be read with no app running.

A preview keeps its journal across an in-app restart and loses it when the preview closes, like the rest of its data.
