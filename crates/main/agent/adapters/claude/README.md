# Claude Code

- `adapter` installs Claude's hooks, parses its transcripts and its status, and knows its accounts and the files in its home folder.
- `sessions` has the adapter that the app asks (`claude/adapter.rs`). It finds the program, builds the command that starts it, and says which models there are.

Begin with `sessions`, which uses `adapter` and not the other way round. What Claude can do is in
[Claude Code](../../../../../docs/integrations/agents/claude-code.md).
