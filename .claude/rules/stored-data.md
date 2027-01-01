---
paths:
  - "crates/main/config/**"
  - "crates/main/db/**"
  - "crates/main/git/core/src/worktree/task_worktree_folder.rs"
  - "crates/main/git/worktrees/src/removal/project_ownership*"
  - "crates/main/git/worktrees/src/removal/project_ownership/**"
  - "crates/main/ipc/**"
  - "crates/main/mobile-bridge/relay/src/uploads/**"
  - "crates/main/transition-engine/engine/src/cleanup/**"
---
# Rule: what is saved, where, and whose it is

A project's folder, its database and the team's file are read by other programs: 0.74.0, a second instance of the app, the app of a colleague. A wrong
write shows on another computer or weeks later. The worst ones deleted folders with work in them.

## The rule

- **A time is `Stamps::now()`** (`crates/main/db/database/src/stamps.rs`), which writes UTC the way JavaScript does. Never `CURRENT_TIMESTAMP` of SQLite and never a local
  time. The two sort differently as text, and the screen shows a time that is off by the time zone.
- **A write that fails is told and does not end the work around it.** A setting that could not be written stays in memory, is written again at the end, and the user hears of it
  once (`crates/main/config/src/config/write_failures.rs`). A new write that the user would miss does the same. A full disk is common.
- **A new thing in `kangentic.json` gets a new format number** in `crates/main/config/src/config/board/format.rs`, and the file says the lowest number that holds what it has. An older
  app then reads the file and leaves it alone. Without the number it writes the file back without your field, for the whole team.
- **Only a proven owner deletes in `.kangentic/`.** `verify_project_ownership` compares a mark in the folder with the database, and gives a `VerifiedOwnership`. Whatever
  deletes what no row names takes one. `sweep::VerifiedOwnership` is a public trait only because its crate lies below. Outside of tests, `project_ownership.rs` alone implements it.
  Never add another implementation.
- **What seems to belong to nobody is set aside and not deleted,** and a missing worktree never deletes a card.
- **A checkout that Kangentic did not make is no orphan.** A folder below `worktrees/` whose name is none of ours stays when it has a `.git`, when git lists a worktree inside it,
  or when its `.git` cannot be looked at. On a host it also stays when git lists it or cannot answer. A folder with another name and none of these, such as one named after a date, is set aside.
  A new kind of folder name joins `is_kangentic_worktree_folder` (`crates/main/git/core/src/worktree/task_worktree_folder.rs`), or its leftovers stay for ever.
- **Reading a project writes nothing into it.** A default that was only shown stays out of its `config.json`.
- **A change of a task, a session or a board names its project.** The page sends the project it showed when the user acted, and the core uses that one. The open project can be another one by
  then. Without the name the change lands on the wrong board, and the screen says that it worked.

## Enforcement (self-maintaining)

- **Test:** `crates/main/git/worktrees/src/removal/project_ownership.rs` holds that an empty database owns nothing, and `pruning.rs` of the recordings of `transition-engine` that a
  sweep of most of a folder is refused.
- **Test:** `worktrees.rs` beside it sweeps real worktrees that were made by hand, nested, moved and through a link, and `pruning.rs` the ones on a host and the failed looks.
- **Test:** the recordings of `config` hold which number the file gets for what it has today.
- **Agent:** `migration-safety` compares schema, types, file and tools.
- **Gap:** nothing sees a time from another clock, a new write that says nothing when it fails, a new field without a number, or a message without its project.
  `/code-review` reads for these.

## Scope

The databases, the settings, the team's file and the project's folder. Which fields of a column are shared is in `rust-board-fields.md`, and the lock of a task in `rust-agents.md`. The original's rules
have the history: `utc-timestamps.md`, `guarded-sync-writes.md`, `board-config-parity.md`, `project-folder-ownership.md` and `project-scoped-ipc.md`.
