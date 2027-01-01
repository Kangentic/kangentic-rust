# Agents

Everything about the command line programs that do the work: Claude Code, Codex, OpenCode and the rest.

- [`adapters`](adapters/README.md) has a crate for each agent.
- `common` is what all of them share: finding the program, running it, its hooks.
- `launch` puts a start together: the prompt, the options, the answer to a plan.
- `core` has the list of agents, their conversations, the server that agents connect to, and `agent-hook`, the small program that an agent's hooks call.
- `mcp-http` describes the tools an agent can call, and `commands` does what they say.
- `bridge` hands one adapter to the terminals, the starts and the messages, each in the form it asks for.
- `preview-limits` picks the agent that a preview starts, and `no-agents` stands in for the agents where none may start.

Only `adapters`, `bridge`, `common`, `core` and `launch` may know an agent by its name. All other code, `mcp-http` and `commands` included, asks an adapter what it can do. A test
holds that (`crates/app/tests/rules.rs`).

More: [Agents](../../../docs/integrations/agents/index.md) and [MCP server](../../../docs/integrations/mcp-server/index.md).
