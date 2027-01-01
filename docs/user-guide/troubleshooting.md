---
type: Guide
title: Troubleshooting
description: "What to do when the app's window vanishes or stays blank because its graphics process fails: the agents go on, when Graphics acceleration goes off by itself, how to turn it off yourself, and what to attach to a bug report."
tags: [troubleshooting, gpu]
sources:
  - resource: crates/main/diagnostics/src/gpu/gpu_health.rs
  - resource: crates/main/startup/src/program/graphics.rs
  - resource: crates/app/src/window/crashes.rs
  - resource: crates/renderer/components/settings/tabs/src/performance_tab.rs
---
# Troubleshooting

## Graphics failures

A browser engine draws the app's window, with the graphics card and in a process of its own. Rarely, that process fails over and
over, or cannot be started again. Then the window can disappear with no message, or stay blank.

**Your agents go on.** They run in the app's core, which is not part of the window. Open the app again, and the
window shows them where they are.

When it happens again and again, turn graphics acceleration off: switch off **Graphics acceleration** in
**Settings > Performance** and choose **Restart now**. The app also does this by itself when graphics failures ended its last run.
You then get a toast that says so, and the setting has a note under it. On Windows it is enough that they ended the window, and the
next window opens without the card. On macOS and Linux it is rare, because a window that closes does not end the run. So do not
wait for it there.

When the window does not stay open long enough for that, restart the computer. Before you open the app, write
`"graphicsAccelerationEnabled": false` into `config.json` in this app's
[data folder](../contributing/rust-app.md#data-and-what-the-app-refuses): `%LOCALAPPDATA%\kangentic-port\app` on Windows,
`~/Library/Application Support/kangentic-port/app` on macOS, `~/.local/share/kangentic-port/app` on Linux. The folders named `kangentic` are 0.74.0's.
The restart comes first because the core goes on without a window and can write that file again.

What to expect while it is off:

- Terminals are drawn without WebGL, which is slower. Long-running agents with heavy output feel less smooth. Everything still works.
- Animations and the rest of the app are unaffected.
- Nothing turns it back on by itself. To try again, switch it on and choose **Restart now**. Running agents resume after the restart.

On Linux, the app draws without the graphics card by itself when the computer has none.

Kangentic does not find out the cause, and does not guess at one. A display driver is the usual culprit when the
window dies within seconds of opening, so update yours first. For a bug report, attach `gpu-health.json` from the
same folder. It lists each death of the graphics process and its reason. A death
while the computer shuts down is in there too, and does not count as a failure.

How it works on each system is in [GPU process failures](../platforms/gpu-failures.md).

Unrelated, despite the similar name: **Model acceleration** in Settings > Knowledge Graph controls where
the local search model runs, not how the app is drawn.
