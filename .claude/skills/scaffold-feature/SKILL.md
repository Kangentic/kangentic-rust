---
name: scaffold-feature
description: Plan and build a feature of the Rust app that goes through several layers, from the tables to the screen
allowed-tools: Read, Glob, Grep, Edit, Write, Bash(cargo:*), Bash(node:*), Agent
argument-hint: <feature-name> <what it does>
---

# Build a feature

**Usage:** `/scaffold-feature task-labels Colored labels on a task`

**Arguments:** $ARGUMENTS

**During the port there are no new features.** Something 0.74.0 has is ported with `port-module`. Something it does not
have ends on `Needs owner: <the feature>`. This page is for the time after parity, and for a part of 0.74.0 that no
card brought.

## 1. What it needs

| Layer | When | Where |
|-------|------|-------|
| Types | new data | `crates/shared/types/src/` |
| Tables | it is kept | the `add-migration` skill |
| Repository | new queries | `crates/main/db/repositories/src/` |
| Logic | always | the crate of its part. A new crate for a new part |
| Message | a screen asks or hears | the `add-ipc-endpoint` skill |
| Tool | an agent should do it too | `crates/main/agent/mcp-http/src/`, its command in `crates/main/agent/commands/src/`, and the manifest |
| Setting | the user chooses | `settings_registry.rs` and its tab (`.claude/rules/settings-tab-scope.md`) |
| Store | a screen holds a state | a store crate, such as `crates/renderer/stores/board` |
| Screen | it is seen | a crate below `crates/renderer/` |
| Text | it says something | `t!` and `msg!`, with the catalogs |
| Service | it runs by itself | `SERVICES` in `crates/main/core/src/startup/services.rs`, after the board |

Read each file you will change. Then write the plan as a numbered list, one line per file. A card that runs by itself
goes on. With a person there, show the plan first.

A design comes from the task's Design agent, never from here.

## 2. Build it, in this order

1. **Types and tables.** Everything else is checked against them by the compiler.
2. **Logic, with its tests.** It takes a trait for the disk, the clock, a process and the network. It knows no window
   and no message.
3. **Message, handler, push.**
4. **Store.** Plain methods, tested without a browser. State a live update must keep is in a `GlobalSignal`
   (`.claude/rules/rust-screens.md`).
5. **Screen,** with an example page and made-up data. See it with `cargo run -p kangentic-app -- live --pages kangentic-<crate>
   --unfocused`.
6. **Text** in every language, and the docs through `/sync-docs`.

## 3. Prove it

- A row in `tests/app/tests-plan.json` for each behavior, with the ways it can fail and the test for each
  (`.claude/rules/test-value.md`). The pull request fails on a new line that no test runs.
- The tests you wrote or changed, by name. The skill `port-module` (section 5) says how much more to compile.
- One screen test with each feature that is seen: `crates/port-tools/screen-tests/tests/screens/<feature>_rust_only.rs`, written as
  `docs/contributing/rust-app.md` says, and played with `node scripts/port-spec.mjs <feature>`. It takes the way a person
  takes through the feature. The cases of the logic stay in Rust. What needs the real core goes to
  `crates/port-tools/screen-tests/tests/end_to_end/files/`.
- A part in `crates/libraries/`: `node scripts/port-own-parts.mjs <part>` leaves no line open.
- What starts an agent or ends a process: `#[ignore = "needs the VM"]`. The pull request plays it in the container.
- The feature in the real app: `/preview`, then the `kangentic_devtools_*` tools. Look at it in `night` and `light`, at
  964x600, and by keyboard alone.
- Before and after for the start, when something new runs there (`.claude/rules/rust-start.md`).

## Look back before you finish

- No `unwrap`, `expect` or `panic!` outside tests.
- No name shortened, and the house style in every comment and text.
- No agent named outside its adapter (`.claude/rules/rust-agents.md`).
- A change of one task runs under its lock.
- A button is reached with Tab, an overlay closes with Escape, an icon comes from `ui-kit::icon`.
- Nothing new runs before the board can be used.

Report each file, what you ran, and what you could not prove here.
