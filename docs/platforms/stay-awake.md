---
type: Reference
title: Stay awake
description: How Stay awake keeps the computer from idle-sleeping while any agent session runs - the rule (task, Command Terminal and workflow agents, local or SSH, battery or not), the per-OS mechanism (a system-required power request on Windows, a NoIdleSleepAssertion on macOS, a desktop service over D-Bus on Linux), what each OS lists, which Linux desktops honor it, what still sleeps the computer, and how it relates to macOS App Nap.
tags: [power, sleep, stay-awake, windows, macos, linux]
sources:
  - resource: crates/main/config/src/platform/stay_awake.rs
    title: StayAwakeHolder and the blockers
  - resource: crates/main/config/src/platform/windows.rs
  - resource: crates/main/config/src/platform/macos.rs
  - resource: crates/main/config/src/platform/linux.rs
  - resource: crates/main/core/src/startup/awake.rs
  - resource: crates/main/config/src/config/runtime.rs
  - resource: crates/renderer/components/settings/tabs/src/performance_tab.rs
---
# Stay awake

A laptop that idle-sleeps stops every agent mid-run, while the board still shows them working.
Stay awake (Settings > Performance, `stayAwake`, on by default) keeps the computer from going to
sleep on its own while any agent session is running, and lets it sleep as usual once none is
(task #1241).

## The rule

The computer stays awake while any session's status is `running`: a board task's agent, a Command
Terminal's, or a workflow's own agent, local or on an SSH host, on battery or plugged in. A
`queued`, `suspended` (paused) or `exited` session does not hold. There is no tail after the last
one stops and no timer for a session stuck in a wrong state, because running is a fact about the
process, not a guess about activity.

Two consequences follow, and both are intended:

- A task agent left idle at its prompt holds until the When idle timer pauses it (Performance >
  Pausing agents, on by default at 30 minutes), which is why the two cards sit together. With
  that timer off, it holds until the agent stops.
- A Command Terminal is never paused (`.claude/rules/command-terminal.md`), so an open one holds
  until it is closed.

A shell pane never holds. It runs no agent and is never paused, so a hidden one left open beside
its task would keep the computer awake until the task reached Done.

`StayAwakeHolder` keeps the set of running session ids from the session manager's change events. It
rebuilds the set from `list_sessions()` when it attaches, on every exit and removal, and whenever
the terminal host is lost or restarted. An exit rebuilds rather than dropping its id, because a late
exit from a terminal a respawn superseded would otherwise end the hold while an agent works. The
switch reaches it through `apply_stay_awake`, so a change applies at once. The core holds it, not
the window, so closing the window ends no hold while agents run. It logs
`[STAY-AWAKE] hold started` and `[STAY-AWAKE] hold released`.

## What still sleeps the computer

The hold stops idle sleep only. A closed lid, the Sleep command from the Start or Apple menu, and
critical battery still sleep the computer, and the screen still turns off. The switch's own line
does not say so; the settings search text and this page do.

On macOS the computer does not wait for the app before it sleeps or shuts down (`crates/app/src/window/mac_app.rs`). 0.74.0 had
written down the time by then.

## Per platform

### Windows

The core calls `PowerCreateRequest` once per run with a simple-string `REASON_CONTEXT`, then
`PowerSetRequest(PowerRequestSystemRequired)` to hold and `PowerClearRequest` to release. The type
matters. Chromium's own blocker, which 0.74.0 could have used through Electron, asks for
`PowerRequestExecutionRequired` only (`RequestType()` in
[`power_save_blocker_win.cc`](https://chromium.googlesource.com/chromium/src/+/refs/heads/main/services/device/wake_lock/power_save_blocker/power_save_blocker_win.cc)),
and [Microsoft's `PowerSetRequest` documentation](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-powersetrequest)
says an execution request implies `PowerRequestSystemRequired` only on S3 systems. A Modern
Standby laptop (S0 low power idle, most current Windows laptops) would still idle-sleep.

A failed set or clear closes the request handle, which ends the request. It is logged once, and from
then on a fallback makes the execution request, which still keeps an S3 machine awake.

`powercfg /requests` (an elevated prompt) lists the request under `SYSTEM:` on the app's program,
with the reason `Kangentic: an agent is running`.

On a Modern Standby machine on battery, Windows ends system requests five minutes after the sleep
timeout has passed (Microsoft's `PowerSetRequest` remarks). `powercfg /a` says whether a machine
is one.

### macOS

The core creates a `NoIdleSleepAssertion` with `IOPMAssertionCreateWithName`, the same type
Chromium makes for Electron. `pmset -g assertions` lists it with the reason
`Kangentic: an agent is running`, where 0.74.0's was named "Electron". Creating and releasing it
waits for another process, so both run on a thread where waiting blocks nothing.

App Nap is a separate mechanism with its own holder ([macOS](macos.md#app-nap-while-an-agent-works)):
the core, the terminal host and the search worker each hold an `NSProcessInfo` activity that allows
idle sleep while a session is active, local or on an SSH host. The App Nap and Stay awake modules do
not use each other. Held together they are harmless, since the assertion already makes the app
ineligible for App Nap, and with Stay awake off the activity still keeps the app out of App Nap.

### Linux

The core asks two services on the session bus, in Chromium's order, and keeps the first that agrees:

1. `org.gnome.SessionManager.Inhibit`, with the flag for "do not suspend". GNOME honors it.
2. `org.freedesktop.PowerManagement.Inhibit`. KDE Plasma and other desktops that implement the
   freedesktop PowerManagement service honor it.

Chromium asks the XDG portal first, for a sandboxed build only, and this app has none. On a desktop
that offers neither service (a bare window manager, many tiling setups) nothing is held, and the
computer sleeps on its own schedule. The log then still says `hold started`, because the holder does
not wait for the answer. A missing session bus and a service that refuses each log a
`[STAY-AWAKE]` warning.

## How it is checked

- `stays_awake_while_an_agent_runs` in `crates/main/config/src/platform/tests.rs` holds the rule
  against a fake blocker and made-up sessions.
- `asks_windows_and_then_the_fallback` beside it holds the order on Windows and the fallback.
  `windows_takes_and_gives_back_a_power_request` makes the real request, on Windows only. No test
  runs on a Modern Standby machine, so nothing shows the computer staying awake there.
- `config_tabs.rs` of the settings tabs' tests pins that the switch saves.
- `crates/main/config/tests/stay_awake_on_linux.rs` plays both Linux services on a real message bus and
  checks what each is asked, in the test container.
- On macOS nothing has run yet. `pmset -g assertions` while an agent runs is the check to make.
