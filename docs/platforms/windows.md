---
type: Reference
title: Windows
description: "Windows-only behavior: the title bar and the upper edge that lie over the page, the taskbar identity, the variable Chromium uses to reach its crash handler and why children start without it, the newer console the app ships and what Windows 10's own sends for a clear and the alt screen, the node a bash profile adds, the MSVC runtime shipped beside onnxruntime, core.longpaths for worktrees, and why MAX_PATH rarely binds and where it does (ninja, CMake)."
tags: [windows, aumid, conpty, msvc-runtime, long-paths]
sources:
  - resource: crates/main/browser/app-window/src/system/windows/top_edge.rs
  - resource: crates/main/browser/chromium/src/app_side/window/win32.rs
  - resource: crates/app/src/window/taskbar.rs
  - resource: crates/main/startup/src/windows/app_window.rs
  - resource: crates/main/agent/common/src/shared/child_env.rs
  - resource: crates/app/src/terminal_host.rs
  - resource: crates/main/pty/host/src/system_terminals/console_library.rs
  - resource: crates/main/pty/output/src/buffer/spawn_handoff.rs
  - resource: crates/main/agent/launch/src/hooks/node.rs
  - resource: crates/app/src/tooling/package/libraries.rs
  - resource: crates/main/transcription/src/library_file.rs
  - resource: crates/main/git/core/src/worktree/windows_path_budget.rs
---
# Windows

## What lies over the page

[Chromium](chromium.md) draws the window's page in a window of its own, inside the app's. That window belongs to another process and gets every press. So the app
lays two windows without a picture over it:

- **The title bar.** The page says which parts of it move the window. A press there goes to the app's window as one on its caption, so dragging, the double click and
  the menu of the system work as with any title bar (`app_side/window/win32/title_cover.rs`).
- **The upper edge** (`top_edge.rs`), where a press makes the window higher, and at either end wider too. Windows keeps the other three edges outside of the page.

The three buttons are the page's own, as in 0.74.0. So the large one shows no snap layouts under the mouse, and `Win+Z` and dragging to an edge do.

## Windows Taskbar Identity (AUMID)

Windows groups a window's taskbar button and names its notifications by the AppUserModelID (AUMID) of its process. The
app sets it before the first window is made (`name_process` in `crates/app/src/window/taskbar.rs`): `com.kangentic.port` for
an installed app and `com.kangentic.port.dev` for one that runs from a checkout.

The folder dialog keeps the system's own word on its button, and the number on the taskbar button has no text for a
screen reader.

## PTY children and Crashpad's handler

Chromium's browser process puts the pipe of its crash handler in its environment, as `CHROME_CRASHPAD_PIPE_NAME`, and a
Chromium or Electron program that inherits the variable reports its crashes to that handler. Before 0.74.0 every
terminal inherited it, so another program's crash reached Kangentic's crash reports (Sentry DESKTOP-1S, VS Code's
`code` CLI).

The app's own crash reports do not use Crashpad. It still starts every child without the variable, which it can inherit from whatever
started it (`child_process_env` and `without_own_process_variables` in `crates/main/agent/common/src/shared/child_env.rs`).

## Windows 10's ConPTY

The app ships Microsoft's newer console, `conpty.dll` with `OpenConsole.exe`, and gives every terminal that one on
Windows 10 and 11 alike (`crates/app/src/terminal_host.rs`,
`crates/main/pty/host/src/system_terminals/console_library.rs`). When the files are missing or cannot be loaded, the
terminals get the console built into Windows. A shell's exit is read from its process, not from its console.
0.74.0 used the built-in console.

Every agent launch types the shell's clear in front of the agent command, and that clear is how the app tells the
shell's output from the agent's (`find_spawn_handoff_clear`, see
[Output streaming](../architecture/sessions/output-streaming.md)). The built-in console of Windows 10 draws it
differently from Windows 11's, and the detector still reads both. `scripts/probe-conpty-handoff-shape.js` measured it
with 0.74.0 on Windows 10 LTSC 2021 (10.0.19044) under KVM, with pwsh 7, Windows PowerShell 5.1 and cmd each typing the
real prelude in front of a stub agent:

- **The clear.** No `\x1b[2J` and no `\x1b[3J` reach the stream. Each shell's clear arrives as a blank repaint:
  cursor-home, `\x1b[K\r\n` on every row but the last, then `\x1b[K\x1b[H`. A run of at least three blank rows ending
  with the cursor home counts as the clear. A shell's own redraw before the typed line runs never ends that way,
  because the cursor sits after the prompt. A detector that looked for the escapes only never saw an agent start there
  (Sentry DESKTOP-2J and DESKTOP-4J).
- **The alt screen.** `\x1b[?1049h` and `\x1b[?1049l` never reach the stream. The console draws the alternate buffer as
  the same blank repaint followed by the agent's text, so a fullscreen agent's alt-screen entry is not a start sign.
- **The start.** The console sends `\x1b[2J\x1b[m\x1b[H` with no `\x1b[?9001h` in front of it, and the window title
  ends in BEL.

Windows 10 22H2 (10.0.19045) gave the same shapes for cmd and Windows PowerShell 5.1. Its pwsh 7 cells never ran the
stub, so pwsh 7 there is unmeasured. In the same run the newer console sent `\x1b[H\x1b[2J\x1b[3J` and passed
`\x1b[?1049h` through, as Windows 11 does.

## Windows: hooks that start node

A hook of the app needs no node. Every hook and status-line command runs the app's own `agent-hook` program. In 0.74.0
they run `node`. A node that only a bash profile adds (an nvm or fnm line in `.bash_profile`) was once missing for every
hook of a session started from PowerShell (Sentry DESKTOP-76, #1021, measured with
`scripts/probe-claude-hook-node.js`), so 0.74.0 looks for it.

The app still looks for that node, because its folder is on the `PATH` of every session and of every search for a CLI,
which a user of 0.74.0 can rely on (`HookNode` in `crates/main/agent/launch/src/hooks/node.rs`). When `node` is not on
its own `PATH`, it runs Git for Windows' `bash.exe` as a login shell, never a bare `bash`, which can be WSL's. It reads
the path that `type -P node` prints and adds that folder after everything already on `PATH`. The login shell gets 10 s.
`KANGENTIC_SHELL_ENV=off` skips it. macOS and Linux need none of this, because the login shell's `PATH` is merged at the
start.

## The MSVC runtime beside onnxruntime

The embedding worker loads `onnxruntime.dll`, which asks for Microsoft's C++ runtime (`MSVCP140.dll`,
`VCRUNTIME140.dll` and their companions). A computer may not have it, or may have one older than the tools
onnxruntime was built with. Before 0.74.0 shipped the runtime, the worker then failed to load on every start, and
semantic search fell back to keyword matches (Sentry DESKTOP-38). This app ships it beside the library too. The
search worker and dictation both open their library so that Windows looks beside it first (`crates/main/transcription/src/library_file.rs`), before System32.
The app's own program and `agent-hook` carry the runtime inside them.

The package command (`crates/app/src/tooling/package/libraries.rs`) reads the import tables of the libraries in a folder and
copies each runtime DLL they ask for beside them, from the newest redistributable folder of the build computer
(`VCToolsRedistDir`, or an install that `vswhere` reports). It goes on until nothing is missing, because a runtime DLL
can ask for another. It refuses a runtime older than the linker version the libraries record, and a computer with no
redistributable folder. `--without-runtime` builds a package for this computer only, without it. Building one for others
needs Visual Studio's C++ redistributable component, version 14.44 or newer for onnxruntime 1.30.0.

If the library still cannot load on a user's computer, the embedding client starts no more workers for the rest of the
run (`latch_on_load_failure` in `crates/main/agent/common/src/utility_process/restart_policy.rs`). See
[Knowledge Graph index and workers](../architecture/knowledge-graph.md).

## Windows Long Paths

Git worktrees live under `.kangentic/worktrees/<n>/`, which can push deeply nested file paths past Windows' default
260-character limit. The app enables `core.longpaths=true` on Windows during worktree creation, both as a per-command
flag for `git worktree add` and in the worktree's local git config. This turns on the `\\?\` extended-length path
prefix, which allows paths up to 32,767 characters. macOS and Linux are unaffected (1024 to 4096 byte `PATH_MAX`). See
[Worktree creation](../architecture/worktrees/worktree-creation.md#windows-long-paths).

## Windows MAX_PATH is mostly not the wall people expect

It is tempting to treat 260 as a hard ceiling for everything inside a worktree. Measurement says
otherwise. Taken on 2026-07-30 inside a 98-character Kangentic worktree of a React Native / Expo
project, with `node_modules` a real directory rather than a junction:

| | |
|---|---|
| Files | 75,133 |
| Longest absolute path | **337** |
| Files already over MAX_PATH (260) | **1,958** |
| `npm install`, `expo prebuild`, Gradle | all completed |
| `LongPathsEnabled` | `0` |

Node, the JVM and Git route around MAX_PATH with the `\\?\` prefix, so they are unaffected by the
registry setting and unaffected by depth at these scales. **A length-based warning would have fired
on that healthy tree and told the user nothing true.**

### The limit that does bind is still MAX_PATH, applied to a string you never see

The one thing that failed in that worktree was the native compile. It is tempting to blame CMake's
`CMAKE_OBJECT_PATH_MAX` (250 on Windows), because that warning floods the log. Measurement says
otherwise: raising it to 1000 took the warnings from **402 to zero and the build failed
identically**, so it is a policy warning the build routinely survives, not the cause.

The real mechanism is MAX_PATH applied to a composed path that never appears in any log:

```
ninja explain: output ../prefab/arm64-v8a/prefab/lib/aarch64-linux-android/cmake/
               ReactAndroid/ReactAndroidConfig.cmake of phony edge with no inputs doesn't exist
```

That file exists. Its normalized absolute path is 254 characters. But ninja stats it **relative to
the build directory**, and Windows measures the composed string *before* collapsing the `..`:

| | |
|---|---|
| build directory | 170 |
| relative path | 96 |
| **what Windows actually resolves** | **267** |
| normalized path that exists on disk | 254 |

The stat fails, ninja concludes a required output is missing, re-runs the generator, and loops until
`ninja: error: manifest 'build.ninja' still dirty after 100 tries` - a message that names no path, no
limit, and no file.

A second, independent case appears once the first is cleared: CMake hashes leading components of an
object name to fit its own limit, but when even the hashed floor exceeds that limit it gives up and
emits the **full** unshortened name (395 characters, where the floor would have been 254), and ninja
reports `Filename longer than 260 characters`.

Both are MAX_PATH, and both scale with the checkout root, which is why a short root works:

| Checkout | Root | Native build |
|---|---|---|
| `C:\kw` | 5 | builds |
| The project at its normal location | 48 | builds |
| Kangentic worktree, numeric scheme | 73 | fails |
| Kangentic worktree, pre-numeric scheme | 98 | fails |

The practical limit for a given project can only be found by building it, and it moves with the
toolchain: the binding module here was whichever one had the deepest build directory combined with
the longest prefab dependency name.

### What Kangentic does about it

It keeps its own overhead small and bounded, and otherwise stays out of the way. The numeric worktree
folder took Kangentic's contribution from about 49 characters to about 24 (`\.kangentic\worktrees\`
plus a short number); see
[Worktree Directory Naming](../architecture/worktrees/worktree-lifecycle.md#worktree-directory-naming).

There is deliberately **no path-length threshold, no proactive warning, and no configurable worktree
root**. A length check fires on length rather than on the presence of a native toolchain, so it warns
the majority about a failure they will never see, and it cannot observe the case that actually breaks
(the overflow surfaces inside Gradle, in the agent's terminal).

A short worktree root **does** help, as the table above shows, but it can never be a guarantee:
Kangentic controls neither where the user's project lives nor how deep a toolchain builds beneath it.
Bounding its own contribution is the honest limit of what it can promise.

`crates/main/git/core/src/worktree/windows_path_budget.rs` therefore holds no reserves. It recognizes a path-length failure
**after** one has happened, from the error text (`ENAMETOOLONG`, "filename or extension is too long",
"Filename too long", "Filename longer than", "manifest 'build.ninja' still dirty after"), matching
through a wrapped cause chain, and `describe_worktree_path_length_cause` appends an explanation so the
user is not left reading raw git output. It does nothing off Windows.

The CMake `CMAKE_OBJECT_PATH_MAX` strings are deliberately **not** in that list. They are a policy
warning builds routinely survive: measured, they fired 402 times on a build that failed for the ninja
reason above, and zero times on a build that still failed after the limit was raised.

A project whose native toolchain cannot fit has two options, and the second is usually
better. It can live at a shorter path, which is a property of the project's location rather than of
Kangentic. Or it can point the toolchain's build output somewhere short: Android's
`externalNativeBuild.cmake.buildStagingDirectory`, for instance, moves `.cxx` out of the source tree
and takes checkout depth out of the calculation entirely, which fixes the case at **any** depth
rather than buying a fixed number of characters.

Note that Node resolves through the worktree's `node_modules` junction using the pre-resolution
path, so a tool inside a worktree sees the worktree path even though the junction target lives at
the project root. A junction is not a way around any of this.
