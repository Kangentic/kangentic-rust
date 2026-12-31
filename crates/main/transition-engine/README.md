# What a move does

- `engine` takes a card that moved to another column, and starts, keeps, suspends or resumes its agent.
- `session-startup` brings the agents of a project back when the app starts.

A move holds the lock of its task until everything is written. More: [Transition engine](../../../docs/architecture/automations/transition-engine.md) and
[Resume](../../../docs/architecture/sessions/resume.md).
