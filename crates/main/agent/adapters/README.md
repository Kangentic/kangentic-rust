# One crate for each agent

A crate here says how one agent is started, how its files are read, how it is told to stop, and which models it has. `shared` is what several of them use.
Claude has two crates: `claude/adapter` starts it and installs its hooks, `claude/sessions` reads what it wrote.

To add one, read [Adapter interface](../../../../docs/integrations/agents/adapter-interface.md). It has each question the app asks of an adapter, and the page of an agent
that is there shows the answers.
