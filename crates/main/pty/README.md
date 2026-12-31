# Terminals

- `host` is the process that owns every terminal. A crash elsewhere ends none of them.
- `output` holds and thins out what a terminal wrote, and knows which processes belong to a task.
- `screen-grid` is a screen without a window, from which the app reads what a terminal shows.
- `lifecycle` starts, suspends and ends one.
- `sessions` has the list of all, and what runs in each.

What draws a terminal on the screen is `crates/libraries/terminal-view`. More: [Sessions](../../../docs/architecture/sessions/index.md).
