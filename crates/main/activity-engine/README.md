# Busy or waiting

- `engine` decides from the events of an agent whether it works, waits for the user or is done. It has no input or output of its own.
- `tracking` feeds it: the files that hooks write, the terminal's output and the shells an agent left running. A session on an SSH host has no
  process here, so of its shells only the transcript and their own time limits tell.

One place sorts the states, `crates/shared/domain/src/activity_engine.rs`. Ask it, and never compare with a single state.

More: [Activity](../../../docs/architecture/activity/index.md).
