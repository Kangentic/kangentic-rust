---
name: ipc-bridge
description: Checklist for a message between a screen and the core of the Rust app, through all of its layers
---

# Messages between a screen and the core

A screen runs in the window's page. The handlers run in the core, a process of its own. A message crosses the
window on its way. The compiler checks both ends, because both use one type. What it cannot check is in this
list.

During the port, a message is one the original has. `src/preload/preload.ts` decides which there are. A test
compares the table with recordings of it, so a message of your own fails.

## The layers

| # | Layer | File | What to add |
|---|-------|------|-------------|
| 1 | Name | `crates/shared/types/src/ipc.rs` | `TASK_MOVE = "task:move";` in the `channels!` list |
| 2 | Types | `crates/shared/types/src/` | the types of its fields and its answer |
| 3 | Message | `crates/shared/window-api/src/messages/table.rs` | one line under its module |
| 4 | Handler | `crates/main/ipc/handlers/src/register_all/messages/` | `now(..)` or `later(..)` in the function of its part |
| 5 | Work | the part's own crate, such as `crates/main/ipc/task-handlers` | what the message does |
| 6 | Core | `crates/main/core/` | the part, when it is new. An existing part needs nothing |
| 7 | Screen | a store crate such as `crates/renderer/stores/board`, or the screen itself | the question, and what follows it |
| 8 | Stand-in | `FakeCore` of the crates that draw it | an answer in `examples/pages/` and the tests |

Skip layer 4 or 6, and `every_message_that_the_original_sends_is_answered` in `crates/main/core/src/tests.rs`
fails. That test leaves out the messages of agents, such as `session:*`. The one after it has them, and runs in the container only.
Skip layer 8, and only that crate's example page and tests show it.

## Three kinds

**A question** waits for its answer. This is `Invoke` in the table:

```rust
Invoke Move "move" = TASK_MOVE { input: TaskMoveInput, project_id: Option<String> } -> ();
```

The handler is `now` when it does not wait for anything, and `later` when it does:

```rust
later(to, part, |part, page, asked: Move| async move {
    let project_id = asked.project_id.as_deref();
    part.move_from_page(Some(page), asked.input, project_id).await
});
```

The core polls each handler once before it takes the next message. So the work before the first `.await` keeps
the order in which a page asked. Do not put a `spawn` in front of it.

**A call without an answer** is `Send`. The page never learns that it failed, so the handler reports that.
`SendSync` is only for a window that is closing.

**A push** goes from the core to every window. It stands under `pushes` in the table:

```rust
OnAutoOpened "onAutoOpened" = PROJECT_AUTO_OPENED { project: Project };
```

The core sends it with `Pushes::send` (`crates/main/window/src/pushes.rs`). `send_push_to` reaches one page. A push
nobody follows is dropped, so nothing has to ask whether a window is there.

Output and keystrokes of a terminal are none of these. They have a connection of their own to the process that
holds the terminals (`.claude/rules/pty-host-out-of-process.md`).

## In a screen

```rust
let core = use_core();
core.request(&tasks::Move { input, project_id }).await?;
```

- **Carry the project.** A message that changes a task or a session takes the `project_id` the user saw when
  they clicked, not the one that is open when it arrives (`.claude/rules/project-scoped-ipc.md`).
- **A push names its project.** Compare it before you change a store. Pushes come for every project.
- **Keep the `Following`.** Dropping it stops the listening. That is also the whole cleanup.
- **Show the followed state,** not the answer. The answer can come before the push with the change.
- **Hold no `read()` or `write()` across the `.await`.**
- After another core has started, a follower gets the whole state again. `screen/reload.rs` in `crates/app`
  loads the lists. A store that is filled only by a question has to be in it.

## At the start

A message that a page sends by itself waits until the board can be used (`page/first_link.rs` of the app). Only the first
drawing's own questions go earlier, and those are a list. Read `.claude/rules/rust-start.md` before you add to it.

## Failures

A handler returns `Failure` with a name and a text. `link_failure` in
`crates/main/ipc/handlers/src/register_all/messages/failures.rs` gives an error the class name the original has. A
screen compares that name, never the text. A new error type that a screen has to tell apart goes there too.

## What a handler never does

- Trust its input. A path, an id or a URL is checked as the original checks it.
- Start a program on the core's desk thread. All handlers share that thread.
- Hold a `RefCell` borrow across an `.await`.

## Pitfalls

1. **The answer is missing in `FakeCore`.** The example page shows the failure text, and a walk differs there.
2. **`Option` for what may be absent.** `undefined` and `null` are one `None` here. A field that is always sent is
   not an `Option`.
3. **A field in the wrong case.** The table writes camelCase by itself. A type of `shared-types` needs its own
   `#[serde(rename_all = "camelCase")]`, unless the original has it in snake_case, as `Task` has.
4. **A new method beside `messages!`.** Everything goes in the table. The test does not see a message that is
   written by hand.

## Check

```
cargo test -p kangentic-window-api messages
cargo test -p kangentic-ipc-handlers names
cargo test -p kangentic-core every_message
```

After a change here, start the `ipc-auditor` agent. The step by step way to add one is the `add-ipc-endpoint`
skill.
