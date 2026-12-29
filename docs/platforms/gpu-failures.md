---
type: Design
title: GPU process failures
description: What happens in the Rust app when the graphics process of its browser dies, why the core and the agents go on, how the setting graphicsAccelerationEnabled draws without the card on each system, when a terminal goes without WebGL, and what 0.74.0 taught about Chromium's fallback ladder and why --disable-gpu alone does not help.
tags: [gpu, chromium, recovery, linux]
sources:
  - resource: crates/main/diagnostics/src/gpu_health.rs
  - resource: crates/main/diagnostics/src/webgl_availability.rs
  - resource: crates/main/startup/src/program/graphics.rs
  - resource: crates/app/src/pages.rs
  - resource: crates/app/src/window.rs
  - resource: crates/app/src/window_crashes.rs
  - resource: crates/app/src/webkit/on_linux.rs
  - resource: crates/main/browser/chromium/src/lib.rs
  - resource: crates/main/browser/pane/src/windows/app_browser.rs
  - resource: crates/renderer/utils/text/src/terminal_webgl.rs
---
# GPU process failures

A browser engine draws with the graphics card in a process of its own. When that process cannot run, Chromium ends the whole
browser on purpose. In 0.74.0 the browser was the app, so every agent ended with it. Seven starts in a row died that way on one
Windows computer, each within 12 seconds, and its user never got in.

In the Rust app the browser is not the app. The core and the terminals are processes without a browser, so a
graphics process that crashes ends the window at most. The agents go on, and the next window shows them.

## What the app does on each system

| System | Who draws the app | When the graphics process dies |
|---|---|---|
| Windows | WebView2, one browser for the app's pages and the Browser panes | `crates/app/src/window_crashes.rs` hears it from the main window and tells the core, which writes it down. When the browser itself ends, the window's program waits at most 2 seconds until the core has heard of it, and ends. |
| Linux | WebKitGTK for the app's pages, a Chromium of our own for the Browser panes (`kangentic-chromium`) | WebKit tells only of a page that ended. A Chromium that ends takes the panes and leaves the app. |
| macOS | WebKit for the app's pages, Chromium inside the app for the Browser panes | WebKit tells only of a page. The Chromium of the panes is in the app's own process there, so its fatal would end the window. Nobody has tried it on a Mac. |

The core keeps each death in `gpu-health.json` in the data folder (`crates/main/diagnostics/src/gpu_health.rs`), and the next
start of the core reads it. Which deaths count is decided when the record is read:

- **A fault** is a death whose reason names a failure of the process itself. Kills and a lack of memory never count.
- **A Windows session that ends is no fault.** Windows refuses to start a graphics process while the session ends, and Chromium
  keeps trying. The exit codes `0xC000026B`, `0x40010004` and `0xC000013A` say so. Without them a shutdown with the app open
  read as a crash loop.
- **A death after the quit began is no fault either.** The record has it as `quitBegun`.
- **A loop** is three faults, with no more than five minutes between two deaths.

## Drawing without the card

**Settings > Performance > Graphics acceleration** is `graphicsAccelerationEnabled`. How an app draws is fixed before its first
window, so a change restarts the app, after a question.

- **Windows.** The browser starts with `--disable-gpu --in-process-gpu` (`browser_arguments` in `crates/app/src/pages.rs`). The
  second leaves out the graphics process, so nothing can crash there. The first keeps the display driver out of the process
  that has the work now. The panes are in the same browser and follow. WebView2 refuses a browser with other switches while the
  last one is still ending, so the start waits up to 10 seconds for that one (`wait_for_the_last_one` in
  `crates/main/browser/pane/src/windows/app_browser.rs`).
- **Linux.** WebKit starts with `WEBKIT_DISABLE_COMPOSITING_MODE`, and the Chromium of the panes gets the two switches above. The app does the
  same by itself on a computer where nobody can open a graphics card (`has_graphics_card` in `crates/app/src/webkit/on_linux.rs`, which
  looks at `/dev/dri/renderD*`, `/dev/nvidiactl` and `/dev/dxg`). WebKit uses OpenGL without asking whether there is a card, and then
  the processor works it out: 8 busy terminals dropped 43% of the frames, and 0.3% without it. A virtual machine can have the device and no card behind
  it. The app is slow there until somebody turns the setting off.
- **macOS.** The Chromium of the panes gets the two switches. WebKit has no switch for the window.

**The app can turn the setting off by itself.** When the core starts and finds that its last run ended without a word, that the graphics
process had failed in a loop, and that the last failure was in the 90 seconds before the end, it saves the setting as off with
`graphicsAccelerationOffBy: 'app'` and tells the user once (`resolve_graphics_mode` and `report_pending_gpu_escalation` in
`crates/main/startup/src/program/graphics.rs`). The app never turns it on again and names no cause, because nobody found out what
killed the process. This is what 0.74.0 does.

On Windows the core outlives its browser, so there it need not wait for a next start. When the window says that the browser ended,
the core decides by the same rule (`browser_ended`). It saves the setting and reports the failure, and the next window opens without the
card and tells the user.

## Terminals without WebGL

A terminal draws with WebGL when the page can have it, and with a canvas when it cannot. The app asks the page itself: it makes a canvas, asks for
`webgl2` and says `enabled` or `disabled_off` (`LOOK_AT_WEBGL` in `crates/app/src/core/app_program.rs`). A terminal whose page has no WebGL never tries, and
nothing is reported. One that had it and lost it tries again after 2, 10, 30, 30, 60 and then every 120 seconds, and only the failure
after that schedule is reported, as `WebglFallbackError` with the word above as `webgl.featureStatus`. The answer `gpuHealth:status`
waits at most 3 seconds for the page and then says `pending`, which counts as available.

0.74.0 asked Chromium for its list of features. It found out why the wait and the retry matter: on a Linux with no usable GPU every
terminal retried every two minutes for the whole run and filed a report. Measured on Electron 45.1.0 (2026-11-16):

| Machine | Before the first `gpu-info-update` | After it | `webgl2` context |
|---|---|---|---|
| WSL Ubuntu under xvfb, no GPU ("GPU access is disabled due to frequent crashes") | `disabled_off` | `disabled_off` | null |
| Same, `--enable-unsafe-swiftshader` | `disabled_off` | `unavailable_software` | yes |
| Same, `--ignore-gpu-blocklist` | `disabled_off` | `enabled` | yes |
| WSLg (blocklisted Mesa d3d12) | `disabled_off` | `disabled_off` | null |
| WSLg, `--ignore-gpu-blocklist` | `disabled_off` | `enabled` | yes |
| Windows, working NVIDIA GPU | `disabled_off` | `enabled` | yes |

`unavailable_software` comes with a working context, so it does not count as "no WebGL".

## What 0.74.0 taught about Chromium

The rest of this page is history. It was measured on Electron and explains the two switches, which Chromium still has. The Browser panes of
Linux and macOS and the whole app on Windows are drawn by a Chromium.

### Why --disable-gpu alone does not help

Chromium's own fallback ladder (`content/browser/gpu/gpu_data_manager_impl_private.cc`,
`GpuDataManagerImplPrivate::InitializeGpuModes`) pushes `DISPLAY_COMPOSITOR` and, if allowed,
`SOFTWARE_GL` onto `fallback_modes_` **before** checking `--disable-gpu`, and
`FallBackToNextGpuMode` pops from the back. So the full pop order is hardware GL ->
`SOFTWARE_GL` -> `DISPLAY_COMPOSITOR` -> empty list -> `LOG(FATAL)`
(`IntentionallyCrashBrowserForUnusableGpuProcess`, whose message - `"GPU process isn't usable.
Goodbye."` - is exactly what DESKTOP-W's minidump carried). A fallback driven by crashes or launch
failures goes through `FallBackToNextGpuModeDueToCrash`, which skips `SOFTWARE_GL` unless a feature
allows it. On Electron 41 that makes the fatal the sixth counted failure: three on hardware, then
three on `DISPLAY_COMPOSITOR` (measured on Linux, below). Either way the last rung is
`DISPLAY_COMPOSITOR`, which already runs without the display driver. `--disable-gpu` starts
Chromium lower in that same list: on `SOFTWARE_GL` where it is allowed, otherwise on
`DISPLAY_COMPOSITOR`. The Linux measurement below reads exactly like `DISPLAY_COMPOSITOR`, while
Windows reads like `SOFTWARE_GL`. Either way, a GPU process that cannot even launch reaches the
identical `LOG(FATAL)`, only faster. A launch failure is not something a rendering-mode flag can
route around. The same holds for DESKTOP-18's crash shape on Windows, because reaching the fatal at
all means the rungs below hardware had already been current and had already failed.

### Why a Linux launch failure left no trace before Electron 44

In 0.74.0 all of the app was Chromium on Linux too.

On Linux the GPU process is not launched directly. `GpuSandboxedProcessLauncherDelegate::GetZygote`
forks it from the unsandboxed zygote, so a GPU "launch failure" means
`ZygoteCommunication::ForkRequest` returned no process. When that zygote is gone, two things happen
at once:

- The running GPU process's death reads as a normal exit. `GetTerminationStatus` defaults to
  `TERMINATION_STATUS_NORMAL_TERMINATION` when the zygote cannot answer, and
  `BrowserChildProcessHostImpl::OnChildDisconnected` drops that status with no crash count and no
  observer call, so no `child-process-gone` fires.
- Every relaunch through the dead zygote fails to launch. Through Electron 41 none of those reached
  JS: `electron_api_app.cc` overrode `BrowserChildProcessCrashed` and `BrowserChildProcessKilled`
  but not `BrowserChildProcessLaunchFailed`. Electron 44 overrides it and emits
  `child-process-gone` with reason `launch-failed` for every relaunch Chromium survives. The one
  that ends in the fatal still does not reach JS, because Chromium runs the delegate that reaches
  the fatal before it notifies any observer.

Reproduced in Electron 41.10.7 on Ubuntu 24.04 under WSLg, with `--ignore-gpu-blocklist` so that
compositing starts on the GPU: SIGKILL the `--type=zygote --no-zygote-sandbox` process, then the GPU
process. The browser logged `Failed to send GetTerminationStatus message to zygote`, six
`GPU process launch failed: error_code=1002` inside 2 ms, and the fatal. JS saw no
`child-process-gone` at all. That is DESKTOP-W's stack, and it is why the 0.43.0 crash left
`gpu-health.json` empty. All three DESKTOP-W installs sent Sentry nothing but the fatal, 25 s,
3 min and 4 min into their runs. Why the zygote or its fork failed on those hosts is still unknown.
A dead zygote and a fork refused at the process limit produce the same stack, so each recorded
fallback on Linux carried the answer. Until the DESKTOP-29 fix no report held that
answer, because Sentry's depth limit turned each entry into `[Object]`. A report now has it as a
line in `modeChanges` ([Error reporting](../telemetry/error-reporting.md)).

The same steps on Electron 44.5.1, same machine (2026-10-04): six launch failures and the fatal
again, but the first five reached JS as `child-process-gone` with `launch-failed` (exit code 1002),
and `gpu-health.json` held all five as fault deaths when the process died. So on 44 the next launch
can see that the GPU ended the run, and the software-rendering recovery engages from the deaths
alone. The record of the fallback, described next, covers a machine that dies with no relaunch to fail.

What does reach JS is the fallback itself. Falling back to `DISPLAY_COMPOSITOR` calls
`OnGpuBlocked`, which notifies `gpu-info-update`, and `gpu_compositing` reads `disabled_software`
from then on. The notify is posted a full GPU launch round trip before the fatal, so the listener
runs first by queue order, not by a margin of time. In the reproduction, a synchronous write from
that listener was on disk before the process died, in the same millisecond as the fatal. Killing
the GPU process alone, with the zygote alive, walks the same ladder by crashes
instead: six SIGKILLs produced five `child-process-gone` events, the fallback's `gpu-info-update`
arrived 1 ms after the third, and the sixth kill, the fatal one, was never announced.

The Rust app has no such probe in use. `crates/main/diagnostics/src/linux_gpu_zygote.rs` holds it, and the core starts without one, because the browser that
draws the app on Linux has no zygote.

### The switch that works

`--in-process-gpu` removes the graphics process, so the code that ends the browser cannot be reached. It trades a hang of that process for a hang of
the browser, and the seven dead starts settled that: an app that hangs now and then beats one that cannot start. Measured on Electron 41
and again on 44.5.1, on Windows and on Linux under WSLg: with both switches no graphics process starts, and the window still paints.
macOS was not measured.

What is reported of all this is in [Error reporting (Sentry)](../telemetry/error-reporting.md).
