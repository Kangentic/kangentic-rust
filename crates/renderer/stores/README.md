# The state behind the screens

- `board` has the tasks, the columns and the state of the sessions.
- `app` has all the rest: settings, projects, the backlog, toasts, and what keeps the sessions in step with the core.

A store is a plain struct in a `GlobalSignal`, and its logic is methods that a test calls without a browser. More: [Stores](../../../docs/architecture/renderer/stores.md).
