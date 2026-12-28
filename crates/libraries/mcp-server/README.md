# kangentic-mcp-server

The HTTP server on which agents call tools. It stands in for `@modelcontextprotocol/sdk` and for the part of `zod` that checks a
tool's arguments. `rmcp` gives it the messages of the protocol.

- A tool is a `Definition`, with arguments from the builders of `schema`. A `ToolHost` hands each caller its `Tools`, and
  `McpServer::start` serves them. No tool of the app is in here.
- What an agent reads is the original's, word for word: the list, what is wrong with a call, and each refusal.
- **The recordings** in `fixtures/` hold those answers. Play them with
  `node scripts/port-record.mjs crates/libraries/mcp-server/fixtures/record.ts`.
- **Example:** `cargo run -p kangentic-mcp-server --example test_tools` serves a few tools and prints its address and token. It draws
  nothing, so it has no example page.
