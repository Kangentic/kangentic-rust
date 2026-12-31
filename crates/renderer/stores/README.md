# The state behind the screens

- `board` has the tasks, the columns and the sessions.
- `app` has all the rest: settings, projects, the backlog, toasts.

A store is a plain struct in a `GlobalSignal`, and its logic is methods that a test calls without a browser. More: [Stores](../../../docs/architecture/renderer/stores.md).
