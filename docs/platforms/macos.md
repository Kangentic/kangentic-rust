---
type: Reference
title: macOS
description: "macOS-only behavior: the hidden title bar and traffic lights, the App Nap opt-out held while an agent works, the hardened runtime rights and who signs the package, the two helpers that start terminals and shells, and the 1024-byte limit on a line typed into a shell that is still starting."
tags: [macos, app-nap, code-signing, spawn-helper, tty]
sources:
  - resource: crates/app/src/window/pages.rs
  - resource: crates/main/config/src/platform/app_nap.rs
  - resource: crates/main/config/src/platform/macos.rs
  - resource: crates/main/core/src/startup/awake.rs
  - resource: crates/main/retrieval/worker/src/worker/app_nap.rs
  - resource: crates/app/installer/entitlements.plist
  - resource: crates/main/pty/host/src/system_terminals/posix/spawned.rs
  - resource: crates/main/pty/lifecycle/src/spawn/shell_launch.rs
  - resource: crates/app/src/tooling/package.rs
  - resource: crates/main/pty/lifecycle/src/spawn/typed_launch.rs
---
# macOS

The app has been built to run on macOS. So far a script has installed, updated and started it on GitHub's Macs, and nobody has
used it on one. What this page reports as seen on one was seen with
0.74.0 or an earlier version of it.

## macOS Title Bar

The window has an overlay title bar with a hidden title, and the system keeps its three buttons over the page at
(12, 12) (`crates/app/src/window/pages.rs`). The page's title bar adds `pl-20` (80px of left padding) on macOS so nothing
renders under them. On Windows and Linux the window has no system frame, and the page draws its own minimize, maximize
and close buttons.

## App Nap while an agent works

On one Mac running macOS 27.0.1, versions before 0.74.0 saw timers fire 16 to 24 s late, the terminal host take 16 s to
answer a heartbeat, and the search worker latch off, each seconds to a minute after the window was hidden or lost focus
(Sentry DESKTOP-63 and DESKTOP-43, GitHub #991). That is App Nap. Two other projects measured the same clamp on macOS
27 about 30 s after an app left sight ([agent-hud-open#60](https://github.com/nicolasdmolina/agent-hud-open/pull/60),
[OmacVM#808](https://github.com/gillesgoetsch/OmacVM/pull/808)).
[Apple's energy guide](https://developer.apple.com/library/content/documentation/Performance/Conceptual/power_efficiency_guidelines_osx/AppNap.html)
says an app that holds an `NSProcessInfo` activity is not eligible for App Nap.

So the core, the terminal host and the search worker each hold one activity while an agent works
(`crates/main/config/src/platform/app_nap.rs`).

- **When.** The activity begins when any session is active (`is_active`) and ends 2 minutes (`TAIL`) after the last one
  goes idle, exits or is removed. A turn's end still has work to run: the column's turn-end automations and the
  transcript index start at idle. A session that goes active inside the tail cancels the end. An exit counts as idle,
  because a crash or a suspend in the middle of a turn sends no idle edge.
- **The terminal host** holds its own, because nobody has shown that another process's activity covers it. An agent on
  an SSH host counts too, because the terminal host carries its terminal. A dropped link ends nothing.
- **The search worker** begins and ends its own when the core tells it to, so the core's 2-minute tail applies. The
  worker starts lazily and again after a crash, and gets the current value each time
  (`crates/main/retrieval/worker/src/worker/app_nap.rs`).
- **The options.** `NSActivityUserInitiatedAllowingIdleSystemSleep` (`0x00EFFFFF`), so the activity alone lets the Mac
  idle-sleep with an agent running. Whether it does is [Stay awake](stay-awake.md)'s call.
- **Failures.** A failed begin or end makes that process's activity do nothing for the rest of the run. After the start
  settles, the core begins and ends one activity and asks the two other processes to do the same. It logs
  `[APP-NAP] main activity check passed` and the like for `pty host` and `retrieval worker`, or a `failed` or
  `skipped` line.

Two options were rejected:

- `NSAppSleepDisabled` in `Info.plist`. It opts out for the whole run, agent or not, and other projects report it does
  not reliably work on current macOS ([setuptts#10](https://github.com/VijaysinghPuwar/setuptts/pull/10)).
- A power assertion against idle sleep (Electron's `prevent-app-suspension` blocker). It also blocks idle sleep, and keeping the computer awake is its own switch ([Stay awake](stay-awake.md)).

### What a hidden Mac still does

The activity does not keep a hidden app scheduled on every Mac. A GitHub macOS 27 runner (`xcode-27`, arm64) showed no
clamp at all on a hidden app, so it could not tell a fix from no fix. The field events on 0.67.0 through 0.70.0, from
one Mac, showed gaps of 4 to 16 s with every activity held. The app therefore treats a gap that a process's own
watchdog reported (`process not scheduled for`, written for a check that is 3 s or more late) as scheduling:

- A search call that misses its budget in the background, with the worker's activity held, fails with
  `The retrieval worker is behind`, and the worker keeps its backlog. It is still killed when another connection holds a
  project database's write lock.
- A search worker that never says it is ready waits until the app is in front before it counts as a crash, when a gap
  was reported since the last ready and the core's activity is held.
- A terminal host heartbeat that stalls waits up to 10 s for the host's own gap line.

It does not add `NSActivityLatencyCritical`, which costs energy on every Mac and has no evidence behind it.

## Typed lines and the 1024-byte limit

macOS keeps 1024 bytes of a line in a tty's canonical mode (`MAX_CANON`) and drops the rest, the Enter included. A
spawn types its command 100 ms after the shell starts, so a shell still in its startup files (nvm, oh-my-zsh,
powerlevel10k) gets the line in that mode. The agent then never starts: the shell shows the command cut off with an
open quote, and nothing reports an error. It depends on timing as well as length. On one Mac a 1723-byte launch ran,
and a later 1590-byte resume of the same task stopped at exactly 1024 bytes.

`--append-system-prompt` with the browser policy took a Claude launch past that limit, and a long task prompt reaches
it too. So a command past 900 bytes goes in a launcher file in the session folder, and the shell is typed a short line
that runs it: see [A command too long to type](shells-and-paths.md#a-command-too-long-to-type).

## macOS Code Signing

The package is a DMG for macOS 13 or newer, with the hardened runtime and the four rights of
`crates/app/installer/entitlements.plist`:

| Right | For |
|-------|-----|
| `com.apple.security.cs.disable-library-validation` | The dictation and search libraries, which other people built |
| `com.apple.security.network.client` | Outgoing connections |
| `com.apple.security.network.server` | Agents ask the app over 127.0.0.1 |
| `com.apple.security.device.audio-input` | The microphone, for dictation |

0.74.0 also asked for JIT, unsigned executable memory and dyld variables. The app's own program needs none of them. Chromium
compiles scripts in its helper programs, so all three have the right to JIT (`crates/app/src/tooling/package/chromium.rs`).

**A package from this repository is not notarized.** Without `--signed` it gets a signature that counts on the computer that built
it, because an app with parts of Chromium does not start without one. How a release is signed is in
[Who signs](packaging-and-security.md#who-signs).

The Browser pane is Chromium inside the app. It encrypts its cookies with a key in the user's keychain, so macOS may ask
once for an entry with a name of Chromium's own. Its memory stays until the app's window closes, and counts as the window
program's.

### macOS: mach exception ports

A program started by another inherits its mach exception ports, so before 0.74.0 whatever an agent started from a terminal
reported its crashes to Kangentic's crash handler (Sentry DESKTOP-K, -N, -Q, -1D). Two small helpers start programs on
macOS:

- **Terminals.** A terminal's program is started by `posix_spawn`, which cannot give it a controlling terminal. So the
  app starts `agent-hook --in-this-terminal` in the terminal, which takes the terminal, changes folder and becomes the
  program (`crates/main/pty/host/src/system_terminals/posix/spawned.rs`). Without `agent-hook` beside the app,
  terminals start by `forkpty`. This helper does not clear exception ports, and the app has no crash handler of its
  own that a program could reach.
- **Shells that are not terminals.** The login shell that reads the environment at a start, shell shortcuts, run-script
  automations and the post-worktree script start as `[spawn-helper, '', file, ...args]`, and the helper clears the
  exception ports before it becomes the shell (`resolve_shell_launch` in
  `crates/main/pty/lifecycle/src/spawn/shell_launch.rs`). The package command compiles `spawn-helper` from 0.74.0's
  source and checks that it does its work (`crates/app/src/tooling/package.rs`). Windows and Linux launch directly.
