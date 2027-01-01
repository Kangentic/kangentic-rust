# One crate for each service

A crate here knows one service: how somebody signs in, what can be imported, and how an issue there becomes a task here. `github-issues` and `azure-devops` ask through the
service's own command line program. `obsidian` reads a folder of notes, and `import-script` takes what a script of the user prints. The others ask the service's server.

Each implements `BoardAdapter` of `crates/main/boards/shared`. To add one, begin with `.claude/rules/boards-and-tools.md`, which says what else a new service needs.

What each can do is in [Boards](../../../../docs/integrations/boards.md).
