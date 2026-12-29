---
name: add-ipc-endpoint
description: Add a message between a screen and the core of the Rust app, through every layer
allowed-tools: Read, Glob, Grep, Edit, Write, Bash(cargo:*), Bash(node:*), Agent
argument-hint: <CHANNEL_NAME> <what it does>
---

# Add an endpoint

**Usage:** `/add-ipc-endpoint TASK_DUPLICATE Copies a task under a new number`

**Arguments:** $ARGUMENTS

The layers, the three kinds and the pitfalls are in the `ipc-bridge` skill. Load it first. This is the order of work.

## Before you start

**During the port, a message is one that 0.74.0 has.** The table is compared with recordings of its bridge, so an
invented message fails a test, and it should. Find it in `src/shared/ipc-channels.ts`, its method in
`src/preload/preload.ts`, and its handler under `src/main/ipc/handlers/`. When it is not there, end on
`Needs owner: <what the message is for>`.

After parity, a new message is allowed. Then the recorded comparison needs a list of messages that are new on
purpose, beside the test in `crates/artifact-viewer`. Add that list with the first one.

## Steps

1. **Name.** `<DOMAIN>_<ACTION> = "domain:action";` in the `channels!` list of `crates/shared/types/src/ipc.rs`, beside its
   group. Most of the original's are there already.
2. **Types.** The fields and the answer, in the file of their subject in `crates/shared/types/src/`. An enum for a set of
   names, `Option` for what may be missing. Compare the JSON with a recording.
3. **Message.** One line in `crates/artifact-viewer/src/bridge/messages/table.rs`, in the module of its domain:
   - waits for an answer: `Invoke Duplicate "duplicate" = TASK_DUPLICATE { id: String } -> Task;`
   - no answer: `Send`
   - from the core to every window: a line under `pushes`
4. **Work.** A method in the crate of the part, with its logic tested there. What reaches the disk, a process or the
   network goes behind that crate's trait.
5. **Handler.** In `crates/main/ipc/handlers/src/register_all/messages/`, in the function of its part. `now` when nothing is
   waited for, `later` otherwise. A new function needs its arm in `registered` of `crates/main/ipc/handlers/src/tests/names.rs`.
6. **Core.** Only for a new part: make it in `crates/app/src/core/` and hand it over. It starts after the board
   (`.claude/rules/rust-start.md`).
7. **Screen.** The store crate asks with `core.request(..)`, or follows the push. A message that changes a task or a
   session carries the `project_id` of the moment the user clicked.
8. **Stand-in.** An answer in the `FakeCore` of each crate that asks.

## Check

```
cargo test -p kangentic-artifact-viewer messages
cargo test -p kangentic-ipc-handlers names
cargo test -p kangentic-app every_message
```

Then the tests and `cargo clippy --all-targets` of each crate you changed. For a screen crate run clippy again with
`--target wasm32-unknown-unknown`.

Last, start the `ipc-auditor` agent with the name of the message. It reads the layers with fresh eyes. Mend what it
finds.

## Report

Each layer with its file, the answer of `ipc-auditor`, and what is still open, such as a screen that does not use it
yet.
