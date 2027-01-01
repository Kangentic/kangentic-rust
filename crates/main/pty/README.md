# Terminals

- `host` is the process that owns every terminal. A crash elsewhere ends none of them.
- `output` holds and thins out what a terminal wrote, and knows which processes belong to a task.
- `screen-grid` is a screen without a window, from which the app reads what a terminal shows.
- `lifecycle` has what a terminal is started with, what is typed into it, and what reads the agent's files while it runs.
- `sessions` has the list of all and what runs in each, and suspends and ends them.
- `session-access` hands the running sessions to each part of the app in the form it asks for, and types into them.

What draws a terminal on the screen is `crates/libraries/terminal-view`. More: [Sessions](../../../docs/architecture/sessions/index.md).
